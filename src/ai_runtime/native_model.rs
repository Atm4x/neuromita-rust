//! Native model executable process, with one long-lived correlated IPC session.
//! This owner does not install runtimes, interpret tensors, or infer model readiness from disk.

use std::{
    ffi::OsString,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use super::native_speech::NativeSpeechCapability;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};
use uuid::Uuid;

const PROTOCOL_VERSION: u32 = 1;
const MAX_FRAME_BYTES: usize = 1024 * 1024;
const MAX_SPEECH_FRAME_BYTES: usize = 24 * 1024 * 1024;
const MAX_WORKER_ERROR_CHARS: usize = 2048;
pub(crate) const WORKER_PRECOMPILE_DEADLINE: Duration = Duration::from_secs(180);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeBackend {
    Cpu,
    Cuda,
    Wgpu,
    Onnx,
    Flex,
    Trt,
}

impl NativeBackend {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Cuda => "cuda",
            Self::Wgpu => "wgpu",
            Self::Onnx => "onnx",
            Self::Flex => "flex",
            Self::Trt => "trt",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativePhase {
    Started,
    Loaded,
    Warm,
    Ready,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeFailure {
    Process,
    Timeout,
    Protocol,
    Worker,
}

impl NativeFailure {
    fn from_error(error: &NativeModelError) -> Self {
        match error {
            NativeModelError::Timeout { .. } => Self::Timeout,
            NativeModelError::Protocol => Self::Protocol,
            NativeModelError::Remote { .. } => Self::Worker,
            _ => Self::Process,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeModelSnapshot {
    pub model_id: String,
    pub backend: NativeBackend,
    pub session_id: Uuid,
    pub phase: NativePhase,
    pub last_failure: Option<NativeFailure>,
}

#[derive(Debug, Clone)]
pub struct NativeModelLaunch {
    pub model_id: String,
    pub executable: PathBuf,
    pub executable_sha256: [u8; 32],
    pub model_directory: PathBuf,
    pub runtime_directory: PathBuf,
    pub backend: NativeBackend,
    pub request_timeout: Duration,
    pub speech_contract_version: Option<u32>,
    pub speech_capabilities: Vec<NativeSpeechCapability>,
}

#[derive(Debug, Error)]
pub enum NativeModelError {
    #[error("invalid native model launch configuration: {0}")]
    Invalid(&'static str),
    #[error("native model filesystem/process failure: {0}")]
    Io(#[from] std::io::Error),
    #[error("native model executable does not match its pinned SHA-256")]
    Integrity,
    #[error("native worker timed out during {operation} after {deadline:?}")]
    Timeout {
        operation: &'static str,
        deadline: Duration,
    },
    #[error("native model process exited unexpectedly")]
    Exited,
    #[error("native model IPC protocol mismatch")]
    Protocol,
    #[error("native worker rejected {operation}: {detail}")]
    Remote {
        operation: &'static str,
        detail: String,
    },
    #[error("native model operation is invalid in the current lifecycle phase")]
    Phase,
}

#[derive(Serialize)]
struct WorkerRequest<'a> {
    version: u32,
    id: Uuid,
    command: &'a str,
    payload: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkerResponse {
    version: u32,
    id: Uuid,
    ok: bool,
    result: Value,
    error: Option<String>,
}

fn valid_model_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn check_path(path: &Path, directory: bool) -> Result<(), NativeModelError> {
    if !path.is_absolute() {
        return Err(NativeModelError::Invalid("paths must be absolute"));
    }
    for ancestor in path.ancestors() {
        let metadata = std::fs::symlink_metadata(ancestor)?;
        if metadata.file_type().is_symlink() {
            return Err(NativeModelError::Invalid(
                "symlink in managed native model path",
            ));
        }
    }
    let metadata = std::fs::symlink_metadata(path)?;
    if (directory && !metadata.is_dir()) || (!directory && !metadata.is_file()) {
        return Err(NativeModelError::Invalid("wrong native model path kind"));
    }
    Ok(())
}

impl NativeModelLaunch {
    pub fn validate(&self) -> Result<(), NativeModelError> {
        if !valid_model_id(&self.model_id) || self.request_timeout.is_zero() {
            return Err(NativeModelError::Invalid("model id or deadline"));
        }
        self.validate_files()
    }

    fn validate_files(&self) -> Result<(), NativeModelError> {
        check_path(&self.executable, false)?;
        let mut input = std::fs::File::open(&self.executable)?;
        if input.metadata()?.len() > 512 * 1024 * 1024 {
            return Err(NativeModelError::Invalid(
                "native executable exceeds size limit",
            ));
        }
        let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
        let mut buffer = [0u8; 65536];
        loop {
            let read = input.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            digest.update(&buffer[..read]);
        }
        if digest.finish().as_ref() != self.executable_sha256 {
            return Err(NativeModelError::Integrity);
        }
        check_path(&self.model_directory, true)?;
        check_path(&self.runtime_directory, true)?;
        Ok(())
    }
}

async fn read_frame(
    stdout: &mut BufReader<ChildStdout>,
    max_bytes: usize,
) -> Result<Vec<u8>, NativeModelError> {
    let mut result = Vec::new();
    loop {
        let bytes = stdout.fill_buf().await?;
        if bytes.is_empty() {
            return Err(NativeModelError::Exited);
        }
        let count = bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(bytes.len(), |index| index + 1);
        if result.len() + count > max_bytes {
            return Err(NativeModelError::Protocol);
        }
        result.extend_from_slice(&bytes[..count]);
        stdout.consume(count);
        if result.ends_with(b"\n") {
            return Ok(result);
        }
    }
}

async fn exchange(
    stdin: &mut BufWriter<ChildStdin>,
    stdout: &mut BufReader<ChildStdout>,
    command: &'static str,
    payload: Value,
    max_bytes: usize,
) -> Result<Value, NativeModelError> {
    let id = Uuid::new_v4();
    let request = serde_json::to_vec(&WorkerRequest {
        version: PROTOCOL_VERSION,
        id,
        command,
        payload,
    })
    .map_err(|_| NativeModelError::Protocol)?;
    if request.len() + 1 > max_bytes {
        return Err(NativeModelError::Protocol);
    }
    stdin.write_all(&request).await?;
    stdin.write_all(b"\n").await?;
    stdin.flush().await?;
    let bytes = read_frame(stdout, max_bytes).await?;
    let response: WorkerResponse =
        serde_json::from_slice(&bytes).map_err(|_| NativeModelError::Protocol)?;
    if response.version != PROTOCOL_VERSION || response.id != id {
        return Err(NativeModelError::Protocol);
    }
    if !response.ok || response.error.is_some() {
        let detail = response.error.as_deref().map(str::trim).filter(|error| !error.is_empty())
            .unwrap_or("worker returned no error details")
            .chars().take(MAX_WORKER_ERROR_CHARS)
            .map(|character| if character.is_control() { ' ' } else { character })
            .collect();
        return Err(NativeModelError::Remote { operation: command, detail });
    }
    Ok(response.result)
}

pub struct NativeModelProcess {
    child: Child,
    stdin: BufWriter<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    launch: NativeModelLaunch,
    session_id: Uuid,
    phase: NativePhase,
    last_failure: Option<NativeFailure>,
    vendor_contract: Option<VendorWorkerContract>,
    asr_capabilities: Option<super::speech::AsrCapabilities>,
    precompile_profiles: bool,
}

#[derive(Clone, Copy)]
pub(super) enum VendorWorkerContract {
    Beats,
    Silero,
    OmniVoice,
    Whisper,
    Semantic,
    GigaAm,
    F5,
    FishSpeech,
    Rvc,
}

impl VendorWorkerContract {
    fn advertises_contract(self, capabilities: &Value) -> bool {
        let field = match self {
            Self::Beats => "beats_contract_version",
            Self::Silero => "silero_contract_version",
            Self::OmniVoice | Self::F5 | Self::FishSpeech => "tts_contract_version",
            Self::Whisper => "asr_contract_version",
            Self::Semantic => "semantic_contract_version",
            Self::GigaAm => "gigaam_contract_version",
            Self::Rvc => {
                let capability = &capabilities["rvc_capability"];
                return capability["kind"] == "voice_conversion"
                    && capability["hot_voice_switch"] == true
                    && capability["output_sample_rate_hz"] == 40_000;
            }
        };
        capabilities.get(field).and_then(Value::as_u64) == Some(1)
    }

    fn identity_key(self) -> &'static str {
        match self {
            Self::Rvc => "name",
            _ => "model_id",
        }
    }
}

fn gigaam_asr_capabilities(caps: &Value) -> Result<super::speech::AsrCapabilities, NativeModelError> {
    use super::speech::{AsrCapabilities, AsrStreamingCapability};
    let capability = caps.get("gigaam_capability").filter(|value| !value.is_null());
    if capability.is_some_and(|value| !value.is_object()) { return Err(NativeModelError::Protocol); }
    let Some(stream) = capability.and_then(|value| value.get("streaming")).filter(|value| !value.is_null()) else {
        return Ok(AsrCapabilities::default());
    };
    if stream["pcm_format"] != "f32le" || stream["sample_rate_hz"] != 16_000 || stream["channels"] != 1 || stream["max_active_streams"] != 1 {
        return Err(NativeModelError::Protocol);
    }
    let bytes = stream["max_packet_bytes"].as_u64().filter(|n| *n >= 4 && *n <= 8 * 1024 * 1024 && n % 4 == 0).ok_or(NativeModelError::Protocol)?;
    let samples = stream["max_utterance_samples"].as_u64().filter(|n| *n >= bytes / 4 && *n <= 16_000 * 600).ok_or(NativeModelError::Protocol)?;
    Ok(AsrCapabilities { streaming: Some(AsrStreamingCapability { sample_rate_hz: 16_000, max_packet_samples: (bytes / 4) as usize, max_utterance_samples: samples as usize }) })
}

#[cfg(test)]
#[test]
fn gigaam_streaming_capability_is_attested_not_inferred_from_version() {
    assert!(gigaam_asr_capabilities(&json!({"model_id":"gigaam_v4_rnnt"})).unwrap().streaming.is_none());
    assert!(gigaam_asr_capabilities(&json!({"gigaam_capability":{"streaming":null}})).unwrap().streaming.is_none());
    let mut caps = json!({"model_id":"arbitrary","gigaam_capability":{"streaming":{"pcm_format":"f32le","sample_rate_hz":16000,"channels":1,"max_packet_bytes":640000,"max_utterance_samples":4800000,"max_active_streams":1}}});
    assert_eq!(gigaam_asr_capabilities(&caps).unwrap().streaming.unwrap().max_packet_samples, 160000);
    caps["gigaam_capability"]["streaming"]["max_packet_bytes"] = json!(3);
    assert!(gigaam_asr_capabilities(&caps).is_err());
}

impl NativeModelProcess {
    pub async fn start(launch: NativeModelLaunch) -> Result<Self, NativeModelError> {
        launch.validate()?;
        let arguments = vec![
            "--model-dir".into(),
            launch.model_directory.as_os_str().into(),
            "--runtime-dir".into(),
            launch.runtime_directory.as_os_str().into(),
            "--backend".into(),
            launch.backend.as_str().into(),
        ];
        let (mut process, capabilities) = Self::spawn(launch, arguments, None).await?;
        let supported = capabilities
            .get("backends")
            .and_then(Value::as_array)
            .is_some_and(|backends| {
                backends
                    .iter()
                    .any(|backend| backend.as_str() == Some(process.launch.backend.as_str()))
            });
        let speech_attested = match process.launch.speech_contract_version {
            None => {
                capabilities.get("speech_contract_version").is_none()
                    && capabilities.get("speech_capabilities").is_none()
            }
            Some(version) => {
                capabilities
                    .get("speech_contract_version")
                    .and_then(Value::as_u64)
                    == Some(version as u64)
                    && capabilities
                        .get("speech_capabilities")
                        .cloned()
                        .and_then(|value| {
                            serde_json::from_value::<Vec<NativeSpeechCapability>>(value).ok()
                        })
                        .is_some_and(|attested| attested == process.launch.speech_capabilities)
            }
        };
        if capabilities.get("model_id").and_then(Value::as_str)
            != Some(process.launch.model_id.as_str())
            || !supported
            || !speech_attested
        {
            process.invalidate(NativeFailure::Protocol).await;
            return Err(NativeModelError::Protocol);
        }
        Ok(process)
    }

    pub(super) async fn start_vendor(
        launch: NativeModelLaunch,
        arguments: Vec<OsString>,
        contract: VendorWorkerContract,
        service: Option<&str>,
    ) -> Result<Self, NativeModelError> {
        launch.validate_files()?;
        let mut args = vec![OsString::from("--backend"), launch.backend.as_str().into()];
        args.extend(arguments);
        let (mut process, caps) = Self::spawn(launch, args, Some(contract)).await?;
        let backend = process.launch.backend.as_str();
        let backend_matches = caps.get("backend").map_or_else(
            || {
                caps.get("backends")
                    .and_then(Value::as_array)
                    .is_some_and(|list| list.iter().any(|value| value.as_str() == Some(backend)))
            },
            |value| value.as_str() == Some(backend),
        );
        let model_matches = matches!(contract, VendorWorkerContract::Silero)
            || caps.get(contract.identity_key()).and_then(Value::as_str)
                == Some(process.launch.model_id.as_str());
        if !contract.advertises_contract(&caps)
            || !backend_matches
            || !model_matches
            || service.is_some_and(|expected| {
                caps.get("service").and_then(Value::as_str) != Some(expected)
            })
        {
            process.invalidate(NativeFailure::Protocol).await;
            return Err(NativeModelError::Protocol);
        }
        process.asr_capabilities = match contract {
            VendorWorkerContract::Whisper => Some(Default::default()),
            VendorWorkerContract::GigaAm => match gigaam_asr_capabilities(&caps) {
                Ok(capability) => Some(capability),
                Err(error) => { process.invalidate(NativeFailure::Protocol).await; return Err(error); }
            },
            _ => None,
        };
        Ok(process)
    }

    pub(super) fn asr_capabilities(&self) -> Option<super::speech::AsrCapabilities> {
        self.asr_capabilities
    }

    pub(super) async fn asr_stream_command(&mut self, command: &'static str, payload: Value) -> Result<Value, NativeModelError> {
        if self.phase != NativePhase::Ready || !self.asr_capabilities.is_some_and(|caps| caps.streaming.is_some())
            || !matches!(command, "stream_start" | "stream_push" | "stream_finish" | "stream_cancel") {
            return Err(NativeModelError::Phase);
        }
        self.request(command, payload).await
    }

    fn silero(&self) -> bool {
        matches!(self.vendor_contract, Some(VendorWorkerContract::Silero))
    }

    fn empty_tts_ack(&self) -> bool {
        matches!(
            self.vendor_contract,
            Some(VendorWorkerContract::F5 | VendorWorkerContract::FishSpeech)
        )
    }

    async fn spawn(
        launch: NativeModelLaunch,
        arguments: Vec<OsString>,
        vendor_contract: Option<VendorWorkerContract>,
    ) -> Result<(Self, Value), NativeModelError> {
        let mut command = Command::new(&launch.executable);
        #[cfg(windows)]
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        command
            .arg("--ipc-stdio")
            .args(arguments)
            .current_dir(&launch.model_directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().ok_or(NativeModelError::Protocol)?;
        let stdout = child.stdout.take().ok_or(NativeModelError::Protocol)?;
        let mut process = Self {
            child,
            stdin: BufWriter::new(stdin),
            stdout: BufReader::new(stdout),
            launch,
            session_id: Uuid::new_v4(),
            phase: NativePhase::Started,
            last_failure: None,
            vendor_contract,
            asr_capabilities: None,
            precompile_profiles: false,
        };
        let capabilities = process.request("capabilities", json!({})).await?;
        process.precompile_profiles = capabilities["precompile_profiles"] == true;
        Ok((process, capabilities))
    }

    pub(super) async fn precompile(&mut self, payload: Value) -> Result<Value, NativeModelError> {
        if self.phase != NativePhase::Ready {
            return Err(NativeModelError::Phase);
        }
        if !matches!(self.vendor_contract, Some(VendorWorkerContract::FishSpeech))
            || self.launch.backend != NativeBackend::Trt || !self.precompile_profiles
        {
            return Err(NativeModelError::Invalid("worker does not support TensorRT profile precompilation"));
        }
        self.request("precompile", payload).await
    }

    pub fn speech_capabilities(&self) -> &[NativeSpeechCapability] {
        &self.launch.speech_capabilities
    }

    pub(super) fn vendor_contract(&self) -> Option<VendorWorkerContract> {
        self.vendor_contract
    }

    pub fn snapshot(&self) -> NativeModelSnapshot {
        NativeModelSnapshot {
            model_id: self.launch.model_id.clone(),
            backend: self.launch.backend,
            session_id: self.session_id,
            phase: self.phase,
            last_failure: self.last_failure,
        }
    }

    pub fn poll_liveness(&mut self) -> NativeModelSnapshot {
        if !matches!(self.phase, NativePhase::Failed | NativePhase::Stopped) {
            match self.child.try_wait() {
                Ok(None) => (),
                Ok(Some(_)) | Err(_) => {
                    self.phase = NativePhase::Failed;
                    self.last_failure = Some(NativeFailure::Process);
                    let _ = self.child.start_kill();
                }
            }
        }
        self.snapshot()
    }

    pub(super) async fn terminate(mut self) -> Result<(), NativeModelError> {
        if self.child.try_wait()?.is_none() {
            self.child.start_kill()?;
            let deadline = Duration::from_secs(2);
            timeout(deadline, self.child.wait())
                .await
                .map_err(|_| NativeModelError::Timeout { operation: "terminate", deadline })??;
        }
        Ok(())
    }

    pub fn process_id(&self) -> Option<u32> {
        self.child.id()
    }

    pub(super) async fn invalidate(&mut self, cause: NativeFailure) {
        self.phase = NativePhase::Failed;
        self.last_failure = Some(cause);
        let _ = self.child.start_kill();
        let _ = timeout(Duration::from_secs(2), self.child.wait()).await;
    }

    async fn request(&mut self, command: &'static str, payload: Value) -> Result<Value, NativeModelError> {
        if self.phase == NativePhase::Failed || self.phase == NativePhase::Stopped {
            return Err(NativeModelError::Phase);
        }
        match self.child.try_wait() {
            Ok(None) => (),
            Ok(Some(_)) => {
                self.invalidate(NativeFailure::Process).await;
                return Err(NativeModelError::Exited);
            }
            Err(error) => {
                self.invalidate(NativeFailure::Process).await;
                return Err(NativeModelError::Io(error));
            }
        }
        let speech_frame = command == "infer"
            && self.launch.speech_contract_version.is_some()
            && matches!(
                payload.get("kind").and_then(Value::as_str),
                Some("tts" | "asr")
            );
        let limit = if speech_frame {
            MAX_SPEECH_FRAME_BYTES
        } else {
            MAX_FRAME_BYTES
        };
        let deadline = if command == "precompile" {
            WORKER_PRECOMPILE_DEADLINE
        } else if matches!(command, "stream_start" | "stream_push" | "stream_finish" | "stream_cancel") {
            self.launch.request_timeout.min(Duration::from_secs(10))
        } else if matches!(command, "warmup" | "infer")
            && (matches!(self.vendor_contract, Some(VendorWorkerContract::F5))
                || (self.launch.backend == NativeBackend::Trt
                    && matches!(self.vendor_contract, Some(VendorWorkerContract::FishSpeech))))
        {
            self.launch.request_timeout.max(Duration::from_secs(180))
        } else {
            self.launch.request_timeout
        };
        match timeout(
            deadline,
            exchange(&mut self.stdin, &mut self.stdout, command, payload, limit),
        )
        .await
        {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => {
                self.invalidate(NativeFailure::from_error(&error)).await;
                Err(error)
            }
            Err(_) => {
                self.invalidate(NativeFailure::Timeout).await;
                Err(NativeModelError::Timeout { operation: command, deadline })
            }
        }
    }

    pub async fn load(&mut self) -> Result<(), NativeModelError> {
        if self.phase != NativePhase::Started {
            return Err(NativeModelError::Phase);
        }
        let payload = if self.silero()
            || self.empty_tts_ack()
            || matches!(self.vendor_contract, Some(VendorWorkerContract::Rvc))
        {
            json!({})
        } else {
            json!({"model_id":self.launch.model_id})
        };
        let result = self.request("load", payload).await?;
        let loaded = if self.empty_tts_ack() {
            result == json!({})
        } else if self.silero() {
            result["phase"] == "loaded"
        } else {
            result["loaded"] == true
        };
        if !loaded {
            self.invalidate(NativeFailure::Protocol).await;
            return Err(NativeModelError::Protocol);
        }
        self.phase = NativePhase::Loaded;
        Ok(())
    }

    pub async fn warmup(&mut self) -> Result<(), NativeModelError> {
        if self.phase != NativePhase::Loaded {
            return Err(NativeModelError::Phase);
        }
        let result = self.request("warmup", json!({})).await?;
        let warmed = if self.empty_tts_ack() {
            result == json!({})
        } else if self.silero() {
            result["phase"] == "ready"
        } else {
            result["warm"] == true
        };
        if !warmed {
            self.invalidate(NativeFailure::Protocol).await;
            return Err(NativeModelError::Protocol);
        }
        self.phase = NativePhase::Warm;
        Ok(())
    }

    pub async fn refresh(&mut self) -> Result<NativeModelSnapshot, NativeModelError> {
        let result = self.request("status", json!({})).await?;
        if self.phase == NativePhase::Warm || self.phase == NativePhase::Ready {
            let identity_optional = matches!(
                self.vendor_contract,
                Some(VendorWorkerContract::Silero | VendorWorkerContract::FishSpeech)
            );
            let identity_key = self
                .vendor_contract
                .map_or("model_id", VendorWorkerContract::identity_key);
            if result.get("phase").and_then(Value::as_str) != Some("ready")
                || (!identity_optional
                    && result.get(identity_key).and_then(Value::as_str)
                        != Some(self.launch.model_id.as_str()))
                || (self.vendor_contract.is_some()
                    && result
                        .get("backend")
                        .is_some_and(|value| value != self.launch.backend.as_str()))
            {
                self.invalidate(NativeFailure::Protocol).await;
                return Err(NativeModelError::Protocol);
            }
            self.phase = NativePhase::Ready;
        }
        Ok(self.snapshot())
    }

    pub(super) async fn silero_source_speaker(
        &mut self,
        preferred: &str,
    ) -> Result<(String, u32), NativeModelError> {
        if !self.silero() || self.phase != NativePhase::Ready {
            return Err(NativeModelError::Phase);
        }
        let result = self.request("status", json!({})).await?;
        let speakers = result["speaker_names"]
            .as_array()
            .ok_or(NativeModelError::Protocol)?;
        let speaker = speakers
            .iter()
            .filter_map(Value::as_str)
            .filter(|speaker| {
                !speaker.is_empty() && speaker.len() <= 128 && !speaker.contains('\0')
            })
            .filter(|speaker| preferred.is_empty() || *speaker == preferred)
            .min_by_key(|speaker| (*speaker != "default", *speaker))
            .ok_or(NativeModelError::Protocol)?;
        let rate = result["sample_rates"]
            .as_array()
            .ok_or(NativeModelError::Protocol)?
            .iter()
            .filter_map(Value::as_u64)
            .filter(|rate| matches!(rate, 8000 | 16000 | 24000 | 48000))
            .max()
            .ok_or(NativeModelError::Protocol)?;
        Ok((speaker.to_owned(), rate as u32))
    }

    pub(super) async fn set_rvc_voice(
        &mut self,
        voice: &Path,
        index: Option<&Path>,
    ) -> Result<(), NativeModelError> {
        if !matches!(self.vendor_contract, Some(VendorWorkerContract::Rvc))
            || self.phase != NativePhase::Ready
        {
            return Err(NativeModelError::Phase);
        }
        let voice = voice.canonicalize()?;
        let index = index.map(Path::canonicalize).transpose()?;
        let payload = json!({"voice":voice,"index":index});
        let result = self.request("set_voice", payload.clone()).await?;
        if result["loaded"] != true
            || result["warm"] != false
            || result["voice"] != payload["voice"]
            || result["index"] != payload["index"]
        {
            self.invalidate(NativeFailure::Protocol).await;
            return Err(NativeModelError::Protocol);
        }
        self.phase = NativePhase::Loaded;
        self.warmup().await?;
        self.refresh().await?;
        Ok(())
    }

    pub async fn infer(&mut self, payload: Value) -> Result<Value, NativeModelError> {
        if self.phase != NativePhase::Ready {
            return Err(NativeModelError::Phase);
        }
        self.request("infer", payload).await
    }

    pub async fn unload(&mut self) -> Result<(), NativeModelError> {
        if !matches!(
            self.phase,
            NativePhase::Loaded | NativePhase::Warm | NativePhase::Ready
        ) {
            return Err(NativeModelError::Phase);
        }
        self.request("unload", json!({})).await?;
        self.phase = NativePhase::Started;
        Ok(())
    }

    pub async fn shutdown(mut self) -> Result<(), NativeModelError> {
        if matches!(
            self.poll_liveness().phase,
            NativePhase::Failed | NativePhase::Stopped
        ) {
            return self.terminate().await;
        }
        let grace = self.launch.request_timeout.min(SHUTDOWN_GRACE);
        let result = timeout(grace, async {
            exchange(
                &mut self.stdin,
                &mut self.stdout,
                "shutdown",
                json!({}),
                MAX_FRAME_BYTES,
            )
            .await?;
            if self.child.wait().await?.success() {
                Ok(())
            } else {
                Err(NativeModelError::Exited)
            }
        })
        .await
        .unwrap_or(Err(NativeModelError::Timeout { operation: "shutdown", deadline: grace }));
        match result {
            Ok(()) => {
                self.phase = NativePhase::Stopped;
                Ok(())
            }
            Err(error) => {
                tracing::warn!(model = %self.launch.model_id, pid = ?self.child.id(), %error,
                    "graceful worker shutdown failed; terminating process");
                self.terminate().await
            }
        }
    }
}

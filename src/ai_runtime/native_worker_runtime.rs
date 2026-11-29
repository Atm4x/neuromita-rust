//! Versioned CUDA libraries for Windows native workers. The NVIDIA driver is system-owned.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

use reqwest::Url;
use serde::{Deserialize, Serialize};
use tokio::{io::AsyncWriteExt, sync::mpsc};
use tokio_util::sync::CancellationToken;

use super::{
    native_https::{
        DownloadSize, DownloadStage, NativeHttpsError, NativeHttpsPackageTransfer,
        NativeTransferPhase, NativeTransferProgress, ensure_not_cancelled,
    },
    native_package_install::NativePackageInstallResult,
    native_registry::{NativeFileRef, check_path, parse_sha256, verify_file},
    native_vendor_release::{archive_member, supported},
    native_worker_weights::{LocalWorkerArtifact, copy_local},
};

const SOURCE: &str = "https://developer.download.nvidia.com/compute/cuda/redist";
const VERSION: &str = "12.8.1";
const DIRECTORY: &str = "cuda-12.8.1";
const MAX_TENSORRT_DLL_BYTES: u64 = 512 * 1024 * 1024;
pub(super) const REVISION: &str =
    "a63302a077f0248a743a1a7caa7dbd80d0fac56c6cfa9c41fa05fac9b7e5eda5";
const LICENSE_HASH: &str = "e2c71babfd18a8e69542dd7e9ca018f9caa438094001a58e6bc4d8c999bf0d07";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TensorRtRuntime {
    pub library: NativeFileRef,
    pub cuda_runtime: NativeFileRef,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TensorRtRuntimeImport {
    pub library: LocalWorkerArtifact,
    pub cuda_runtime: LocalWorkerArtifact,
}

impl TensorRtRuntimeImport {
    pub(super) async fn from_paths(
        library: PathBuf,
        cuda_runtime: PathBuf,
        stop: &CancellationToken,
    ) -> Result<Self, NativeHttpsError> {
        Ok(Self {
            library: LocalWorkerArtifact::fingerprint(library, None, MAX_TENSORRT_DLL_BYTES, stop)
                .await?,
            cuda_runtime: LocalWorkerArtifact::fingerprint(
                cuda_runtime,
                None,
                MAX_TENSORRT_DLL_BYTES,
                stop,
            )
            .await?,
        })
    }

    pub(super) fn plan(&self) -> TensorRtRuntime {
        TensorRtRuntime {
            library: self.library.file.clone(),
            cuda_runtime: self.cuda_runtime.file.clone(),
        }
    }
}

impl TensorRtRuntime {
    pub(crate) fn revision(&self) -> Result<String, NativeHttpsError> {
        if !matches!(
            self.library.path.as_str(),
            "tensorrt_rtx_1_7.dll" | "tensorrt_rtx.dll"
        ) || self.cuda_runtime.path != "cudart64_12.dll"
        {
            return Err(NativeHttpsError::Invalid(
                "expected TensorRT-RTX 1.7 and CUDA 12 runtime DLLs",
            ));
        }
        for file in [&self.library, &self.cuda_runtime] {
            if !(1..=MAX_TENSORRT_DLL_BYTES).contains(&file.size_bytes) {
                return Err(NativeHttpsError::Invalid(
                    "invalid TensorRT runtime file size",
                ));
            }
            parse_sha256(&file.sha256)?;
        }
        let fields = serde_json::to_vec(self)?;
        let hash = ring::digest::digest(&ring::digest::SHA256, &fields);
        Ok(hash
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }

    fn directory(&self, root: &Path) -> Result<PathBuf, NativeHttpsError> {
        Ok(root.join("tensorrt-rtx").join(self.revision()?))
    }

    fn verify(&self, directory: &Path) -> Result<(), NativeHttpsError> {
        verify_file(directory, &self.library)?;
        verify_file(directory, &self.cuda_runtime)?;
        Ok(())
    }

    pub(super) fn arguments(&self, root: &Path) -> Result<Vec<OsString>, NativeHttpsError> {
        let directory = self.directory(root)?;
        self.verify(&directory)?;
        Ok(vec![
            "--backend-path".into(),
            directory.as_os_str().into(),
            "--trt-dll".into(),
            directory.join(&self.library.path).into_os_string(),
            "--cuda-runtime-dll".into(),
            directory.join(&self.cuda_runtime.path).into_os_string(),
        ])
    }
}

pub(super) async fn import_tensorrt(
    root: &Path,
    inputs: &TensorRtRuntimeImport,
    plan: &TensorRtRuntime,
    stop: &CancellationToken,
) -> Result<bool, NativeHttpsError> {
    let target = plan.directory(root)?;
    if target.try_exists()? {
        plan.verify(&target)?;
        return Ok(true);
    }
    let family = root.join("tensorrt-rtx");
    if !family.try_exists()? {
        tokio::fs::create_dir(&family).await?;
    }
    check_path(&family, true)?;
    let staging = DownloadStage::new(&family, "runtime")?;
    for input in [&inputs.library, &inputs.cuda_runtime] {
        let source = input
            .source
            .as_deref()
            .ok_or(NativeHttpsError::Invalid("runtime source is missing"))?;
        copy_local(
            source,
            &staging.package.join(&input.file.path),
            &input.file,
            stop,
        )
        .await?;
    }
    ensure_not_cancelled(stop)?;
    std::fs::rename(&staging.package, target)?;
    Ok(false)
}

#[derive(Clone, Copy, Serialize)]
struct RuntimeFile {
    member: &'static str,
    path: &'static str,
    size_bytes: u64,
    sha256: &'static str,
}

impl RuntimeFile {
    fn reference(self) -> NativeFileRef {
        NativeFileRef {
            path: self.path.into(),
            size_bytes: self.size_bytes,
            sha256: self.sha256.into(),
        }
    }
}

struct Component {
    id: &'static str,
    stem: &'static str,
    size_bytes: u64,
    sha256: &'static str,
    files: &'static [RuntimeFile],
}

impl Component {
    fn url(&self) -> String {
        format!("{SOURCE}/{}/windows-x86_64/{}.zip", self.id, self.stem)
    }
}

const COMPONENTS: &[Component] = &[
    Component {
        id: "cuda_cudart",
        stem: "cuda_cudart-windows-x86_64-12.8.90-archive",
        size_bytes: 3_037_735,
        sha256: "4a39058fd8519444a81cfc7ae055d136f48d1a31ffa41ae255b35b2edd61e13b",
        files: &[
            RuntimeFile {
                member: "bin/cudart64_12.dll",
                path: "bin/cudart64_12.dll",
                size_bytes: 573_952,
                sha256: "c2c9a9c22a9bcba90e261825968836787b331038047a26770cffb7a583c28344",
            },
            RuntimeFile {
                member: "LICENSE",
                path: "cudart-license.txt",
                size_bytes: 63_021,
                sha256: LICENSE_HASH,
            },
        ],
    },
    Component {
        id: "cuda_nvrtc",
        stem: "cuda_nvrtc-windows-x86_64-12.8.93-archive",
        size_bytes: 305_588_898,
        sha256: REVISION,
        files: &[
            RuntimeFile {
                member: "bin/nvrtc64_120_0.dll",
                path: "bin/nvrtc64_120_0.dll",
                size_bytes: 86_728_192,
                sha256: "02d2d7ef4690bf1a55dda1d3ac94c86ce8d16920071c87bcd3e70e94ef346e93",
            },
            RuntimeFile {
                member: "bin/nvrtc-builtins64_128.dll",
                path: "bin/nvrtc-builtins64_128.dll",
                size_bytes: 6_356_480,
                sha256: "a7afa2a40cbd3f922a33d8bf71c13cb26ca707c7016a9bc5fcde36759ba668f5",
            },
            RuntimeFile {
                member: "LICENSE",
                path: "nvrtc-license.txt",
                size_bytes: 63_021,
                sha256: LICENSE_HASH,
            },
        ],
    },
];

pub(super) fn cuda_arguments(root: &Path) -> Result<Vec<std::ffi::OsString>, NativeHttpsError> {
    let mut arguments = vec![
        "--backend-path".into(),
        root.join(DIRECTORY).join("bin").into_os_string(),
    ];
    arguments.extend(cuda_dll_arguments(root, COMPONENTS.iter())?);
    Ok(arguments)
}

pub(super) fn nvrtc_arguments(root: &Path) -> Result<Vec<OsString>, NativeHttpsError> {
    cuda_dll_arguments(
        root,
        COMPONENTS
            .iter()
            .filter(|component| component.id == "cuda_nvrtc"),
    )
}

fn cuda_dll_arguments<'a>(
    root: &Path,
    components: impl Iterator<Item = &'a Component>,
) -> Result<Vec<OsString>, NativeHttpsError> {
    let runtime = root.join(DIRECTORY);
    let mut arguments = Vec::new();
    for file in components
        .flat_map(|component| component.files)
        .filter(|file| file.path.ends_with(".dll"))
    {
        verify_file(&runtime, &file.reference())?;
        arguments.push("--runtime-dll".into());
        arguments.push(runtime.join(file.path).into_os_string());
    }
    Ok(arguments)
}

#[derive(Serialize)]
struct RuntimeArchive {
    url: String,
    size_bytes: u64,
    sha256: &'static str,
    files: &'static [RuntimeFile],
}

#[derive(Serialize)]
pub struct CudaRuntimePlan {
    version: &'static str,
    pub revision: &'static str,
    supported: bool,
    published: bool,
    system_driver_required: bool,
    archives: Vec<RuntimeArchive>,
}

pub(super) fn plan(root: &Path) -> CudaRuntimePlan {
    CudaRuntimePlan {
        version: VERSION,
        revision: REVISION,
        supported: supported(),
        published: check_path(&root.join(DIRECTORY), true).is_ok(),
        system_driver_required: true,
        archives: COMPONENTS
            .iter()
            .map(|c| RuntimeArchive {
                url: c.url(),
                size_bytes: c.size_bytes,
                sha256: c.sha256,
                files: c.files,
            })
            .collect(),
    }
}

pub(super) async fn install(
    root: &Path,
    stop: &CancellationToken,
    progress: &mpsc::UnboundedSender<NativeTransferProgress>,
) -> Result<NativePackageInstallResult, NativeHttpsError> {
    if !supported() {
        return Err(NativeHttpsError::Invalid(
            "CUDA worker runtime requires Windows x64",
        ));
    }
    let target = root.join(DIRECTORY);
    let result = NativePackageInstallResult {
        model_id: "cuda".into(),
        manifest_sha256: parse_sha256(REVISION)?,
        reused_package: false,
        new_runtime_files: COMPONENTS
            .iter()
            .map(|component| component.files.len())
            .sum(),
    };
    if target.try_exists()? {
        check_path(&target, true)?;
        for file in COMPONENTS.iter().flat_map(|component| component.files) {
            ensure_not_cancelled(stop)?;
            verify_file(&target, &file.reference())?;
        }
        return Ok(NativePackageInstallResult {
            reused_package: true,
            new_runtime_files: 0,
            ..result
        });
    }
    let stage = DownloadStage::new(root, "cuda")?;
    tokio::fs::create_dir(stage.package.join("bin")).await?;
    let client = NativeHttpsPackageTransfer::with_idle_timeout(Duration::from_secs(30))?;
    let total = COMPONENTS
        .iter()
        .map(|component| component.size_bytes)
        .sum();
    let mut transferred = 0;
    for component in COMPONENTS {
        let archive = stage.root.join(format!("{}.zip", component.id));
        let url = Url::parse(&component.url())
            .map_err(|_| NativeHttpsError::Invalid("invalid NVIDIA redistributable URL"))?;
        client
            .fetch_verified(
                url,
                &archive,
                &parse_sha256(component.sha256)?,
                DownloadSize::exact(component.size_bytes),
                stop,
                Some((progress, transferred, total)),
            )
            .await?;
        transferred += component.size_bytes;
        for file in component.files {
            let member = format!("{}/{}", component.stem, file.member);
            let bytes = archive_member(&archive, &member, &file.reference(), stop).await?;
            let mut output = tokio::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(stage.package.join(file.path))
                .await?;
            output.write_all(&bytes).await?;
            output.sync_all().await?;
        }
    }
    ensure_not_cancelled(stop)?;
    let _ = progress.send(NativeTransferProgress {
        phase: NativeTransferPhase::Publishing,
        transferred_bytes: transferred,
        planned_bytes: Some(total),
    });
    std::fs::rename(&stage.package, target)?;
    Ok(result)
}

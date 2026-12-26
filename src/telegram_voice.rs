//! Telegram user-session voice conversation coordinator.
//! The MTProto client and its authorization are supplied by the application.
//! This module does not use the Telegram Bot API or play audio.
use crate::voice::{
    AudioArtifact, AudioFormat, VoiceError, VoiceFuture, VoiceOptions, VoiceProvider,
};
use std::{
    collections::VecDeque,
    future::Future,
    pin::Pin,
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    process::Command,
    sync::{Mutex, RwLock},
    time::{Instant, sleep, timeout},
};
use tokio_util::sync::CancellationToken;

pub type TelegramFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, TelegramError>> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelegramError {
    Disconnected,
    Unauthorized,
    InvalidCode,
    ExpiredCode,
    InvalidPassword,
    PythonUnavailable,
    TelethonUnavailable,
    Unavailable,
    Network,
    Timeout,
    InvalidMedia,
    MediaTooLarge,
    DecoderUnavailable,
    DecodeFailed,
}
impl std::fmt::Display for TelegramError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Mp3,
    VoiceOgg,
    Other,
}

#[derive(Debug, Clone)]
pub struct Incoming {
    pub id: i64,
    pub peer: String,
    pub outgoing: bool,
    pub kind: Option<MediaKind>,
    /// Bot replies may carry the original outgoing Telegram message ID.
    pub reply_to_id: Option<i64>,
}

/// Must be implemented by an authorized *user* MTProto session; a Bot API
/// token is not a valid implementation of this transport.
pub trait TelegramTransport: Send + Sync {
    fn ready(&self) -> TelegramFuture<'_, ()>;
    fn latest<'a>(&'a self, peer: &'a str) -> TelegramFuture<'a, i64>;
    fn send<'a>(&'a self, peer: &'a str, text: &'a str) -> TelegramFuture<'a, i64>;
    fn recent<'a>(&'a self, peer: &'a str, after: i64) -> TelegramFuture<'a, Vec<Incoming>>;
    fn download<'a>(&'a self, peer: &'a str, id: i64, limit: usize) -> TelegramFuture<'a, Vec<u8>>;
}

/// Production decoder using a locally installed FFmpeg executable. The output
/// is always owned PCM16 WAV; the source is never passed to playback directly.
/// The FFmpeg executable must be provisioned explicitly by the host installer.
pub struct FfmpegTelegramDecoder {
    executable: std::path::PathBuf,
}

impl FfmpegTelegramDecoder {
    pub fn new(executable: impl Into<std::path::PathBuf>) -> Self {
        Self {
            executable: executable.into(),
        }
    }
}

impl TelegramDecoder for FfmpegTelegramDecoder {
    fn decode(&self, kind: MediaKind, bytes: Vec<u8>) -> TelegramFuture<'_, AudioArtifact> {
        Box::pin(async move {
            if !matches!(kind, MediaKind::Mp3 | MediaKind::VoiceOgg) || bytes.is_empty() {
                return Err(TelegramError::InvalidMedia);
            }
            if bytes.len() > 32 * 1024 * 1024 {
                return Err(TelegramError::MediaTooLarge);
            }
            // -t bounds output duration to 120 seconds (~21 MiB at 44.1 kHz stereo PCM16).
            let mut child = Command::new(&self.executable)
                .args([
                    "-nostdin",
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-i",
                    "pipe:0",
                    "-t",
                    "120",
                    "-vn",
                    "-ac",
                    "2",
                    "-ar",
                    "44100",
                    "-c:a",
                    "pcm_s16le",
                    "-f",
                    "wav",
                    "pipe:1",
                ])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|_| TelegramError::DecoderUnavailable)?;
            let mut stdin = child.stdin.take().ok_or(TelegramError::DecodeFailed)?;
            let write = tokio::spawn(async move {
                let result = stdin.write_all(&bytes).await;
                drop(stdin);
                result
            });
            let output = child
                .wait_with_output()
                .await
                .map_err(|_| TelegramError::DecodeFailed)?;
            let write_result = write.await.map_err(|_| TelegramError::DecodeFailed)?;
            if !output.status.success() || write_result.is_err() {
                return Err(TelegramError::DecodeFailed);
            }
            let wav = output.stdout;
            if wav.len() < 44
                || wav.len() > 24 * 1024 * 1024
                || &wav[0..4] != b"RIFF"
                || &wav[8..12] != b"WAVE"
            {
                return Err(TelegramError::InvalidMedia);
            }
            Ok(AudioArtifact {
                format: AudioFormat::Wave,
                bytes: Arc::from(wav),
            })
        })
    }
}

pub trait TelegramDecoder: Send + Sync {
    fn decode(&self, kind: MediaKind, bytes: Vec<u8>) -> TelegramFuture<'_, AudioArtifact>;
}

#[derive(Clone)]
pub struct TelegramConfig {
    pub peer: String,
    pub wait: Duration,
    pub interval: Duration,
    pub poll: Duration,
    pub max_media_bytes: usize,
}
impl TelegramConfig {
    pub fn validate(&self) -> Result<(), TelegramError> {
        if !self.peer.starts_with('@')
            || self.peer.len() > 256
            || self.peer.len() < 2
            || self.wait.is_zero()
            || self.wait > Duration::from_secs(600)
            || self.interval > Duration::from_secs(600)
            || self.poll.is_zero()
            || self.max_media_bytes == 0
            || self.max_media_bytes > 32 * 1024 * 1024
        {
            return Err(TelegramError::Unavailable);
        }
        Ok(())
    }
}

/// Voice settings may contain a bare voice ID or a complete legacy
/// `/speaker voice` command. Never concatenate another slash-command to it.
fn normalize_speaker_command(value: &str) -> Result<Option<String>, TelegramError> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let voice = value.strip_prefix("/speaker ").unwrap_or(value).trim();
    if voice.is_empty()
        || voice.len() > 100
        || voice
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '/')
    {
        return Err(TelegramError::Unavailable);
    }
    Ok(Some(format!("/speaker {voice}")))
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Outstanding {
    #[default]
    None,
    One(i64),
    Uncertain,
}

#[derive(Default)]
pub(crate) struct Conversation {
    last_send: Option<Instant>,
    send_times: VecDeque<Instant>,
    speaker: Option<String>,
    initialized: Option<Weak<dyn TelegramTransport>>,
    outstanding: Outstanding,
}

impl Conversation {
    // Bot commands and text both count against Telegram's rolling send budget.
    fn permitted_at(&mut self, now: Instant, interval: Duration) -> Instant {
        while self
            .send_times
            .front()
            .is_some_and(|t| *t + Duration::from_secs(60) <= now)
        {
            self.send_times.pop_front();
        }
        let mut due = now;
        if let Some(last) = self.last_send {
            due = due.max(last + interval);
        }
        if self.send_times.len() >= 20
            && let Some(first) = self.send_times.front()
        {
            due = due.max(*first + Duration::from_secs(60));
        }
        due
    }
    fn record_send(&mut self, at: Instant) {
        while self
            .send_times
            .front()
            .is_some_and(|t| *t + Duration::from_secs(60) <= at)
        {
            self.send_times.pop_front();
        }
        self.last_send = Some(at);
        self.send_times.push_back(at);
    }
}
pub struct TelegramVoiceService {
    transport: Arc<dyn TelegramTransport>,
    decoder: Arc<dyn TelegramDecoder>,
    config: TelegramConfig,
    /// Serializes all work sharing a Telegram bot conversation.
    conversation: Arc<Mutex<Conversation>>,
}

impl TelegramVoiceService {
    pub fn new(
        transport: Arc<dyn TelegramTransport>,
        decoder: Arc<dyn TelegramDecoder>,
        config: TelegramConfig,
    ) -> Result<Self, TelegramError> {
        Self::with_conversation(transport, decoder, config, Arc::default())
    }

    pub(crate) fn with_conversation(
        transport: Arc<dyn TelegramTransport>,
        decoder: Arc<dyn TelegramDecoder>,
        config: TelegramConfig,
        conversation: Arc<Mutex<Conversation>>,
    ) -> Result<Self, TelegramError> {
        config.validate()?;
        Ok(Self {
            transport,
            decoder,
            config,
            conversation,
        })
    }

    async fn reserve_send(&self, state: &mut Conversation) {
        let due = state.permitted_at(Instant::now(), self.config.interval);
        if let Some(delay) = due.checked_duration_since(Instant::now()) {
            sleep(delay).await;
        }
        // Count uncertain sends: the network can fail after Telegram accepted a message.
        state.record_send(Instant::now());
    }

    async fn command(&self, state: &mut Conversation, text: &str) -> Result<i64, TelegramError> {
        self.reserve_send(state).await;
        self.transport.send(&self.config.peer, text).await
    }

    pub async fn speak(&self, text: &str, speaker: &str) -> Result<AudioArtifact, TelegramError> {
        if text.trim().is_empty() {
            return Err(TelegramError::Unavailable);
        }
        let mut state = self.conversation.lock().await;
        self.transport.ready().await?;
        let mut watermark = self.transport.latest(&self.config.peer).await?;
        let transport = Arc::downgrade(&self.transport);
        if !state
            .initialized
            .as_ref()
            .is_some_and(|previous| previous.ptr_eq(&transport))
        {
            state.speaker = None;
            state.initialized = None;
            // All audited bots receive /start; the Silero format is MP3.
            watermark = watermark.max(self.command(&mut state, "/start").await?);
            if self.config.peer.eq_ignore_ascii_case("@silero_voice_bot") {
                watermark = watermark.max(self.command(&mut state, "/mp3").await?);
            }
            state.initialized = Some(transport);
        }
        if let Some(command) = normalize_speaker_command(speaker)?
            && state.speaker.as_deref() != Some(command.as_str())
        {
            state.speaker = None;
            watermark = watermark.max(self.command(&mut state, &command).await?);
            state.speaker = Some(command);
        }
        // CrazyMita expects one *prefixed message*, not two separate sends.
        let text = if self.config.peer.eq_ignore_ascii_case("@CrazyMitaAIbot") {
            format!("/voice {text}")
        } else {
            text.to_owned()
        };
        self.reserve_send(&mut state).await;
        // A dropped send can still reach the bot. Until its audio is identified,
        // a higher message ID alone cannot distinguish a late, unthreaded reply.
        let mut previous = std::mem::replace(&mut state.outstanding, Outstanding::Uncertain);
        let allow_untagged = previous == Outstanding::None;
        let sent = self.transport.send(&self.config.peer, &text).await?;
        if allow_untagged {
            state.outstanding = Outstanding::One(sent);
        }
        watermark = watermark.max(sent);
        let deadline = Instant::now() + self.config.wait;
        loop {
            let left = deadline
                .checked_duration_since(Instant::now())
                .ok_or(TelegramError::Timeout)?;
            let mut messages = timeout(left, self.transport.recent(&self.config.peer, watermark))
                .await
                .map_err(|_| TelegramError::Timeout)??;
            messages.retain(|msg| {
                msg.id > watermark
                    && !msg.outgoing
                    && msg.peer == self.config.peer
                    && matches!(msg.kind, Some(MediaKind::Mp3 | MediaKind::VoiceOgg))
            });
            if let Outstanding::One(old) = previous
                && messages.iter().any(|msg| msg.reply_to_id == Some(old))
            {
                previous = Outstanding::None;
                state.outstanding = Outstanding::One(sent);
            }
            let exact = messages
                .iter()
                .filter(|msg| msg.reply_to_id == Some(sent))
                .min_by_key(|msg| msg.id);
            let selected = exact.or_else(|| {
                let mut untagged = messages.iter().filter(|msg| msg.reply_to_id.is_none());
                let only = untagged.next()?;
                (allow_untagged && untagged.next().is_none()).then_some(only)
            });
            if let Some(msg) = selected
                && let Some(kind) = msg.kind
            {
                state.outstanding = previous;
                let left = deadline
                    .checked_duration_since(Instant::now())
                    .ok_or(TelegramError::Timeout)?;
                let bytes = timeout(
                    left,
                    self.transport
                        .download(&self.config.peer, msg.id, self.config.max_media_bytes),
                )
                .await
                .map_err(|_| TelegramError::Timeout)??;
                if bytes.is_empty() {
                    return Err(TelegramError::InvalidMedia);
                }
                if bytes.len() > self.config.max_media_bytes {
                    return Err(TelegramError::MediaTooLarge);
                }
                let left = deadline
                    .checked_duration_since(Instant::now())
                    .ok_or(TelegramError::Timeout)?;
                let audio = timeout(left, self.decoder.decode(kind, bytes))
                    .await
                    .map_err(|_| TelegramError::Timeout)??;
                if audio.format != AudioFormat::Wave || audio.bytes.is_empty() {
                    return Err(TelegramError::InvalidMedia);
                }
                return Ok(audio);
            }
            let left = deadline
                .checked_duration_since(Instant::now())
                .ok_or(TelegramError::Timeout)?;
            sleep(left.min(self.config.poll)).await;
        }
    }
}
/// Core receives this stable provider once; the GUI may install an explicitly
/// authorized Telegram session without replacing character-owned runtime state.
#[derive(Default)]
pub struct DynamicTelegramVoice {
    current: RwLock<Option<(Arc<dyn VoiceProvider>, CancellationToken)>>,
}
impl DynamicTelegramVoice {
    pub async fn install(&self, provider: Arc<dyn VoiceProvider>) {
        let mut current = self.current.write().await;
        if let Some((_, cancellation)) = current.take() {
            cancellation.cancel();
        }
        *current = Some((provider, CancellationToken::new()));
    }
    pub async fn clear(&self) {
        if let Some((_, cancellation)) = self.current.write().await.take() {
            cancellation.cancel();
        }
    }
}
impl VoiceProvider for DynamicTelegramVoice {
    fn synthesize(&self, text: Arc<str>, options: VoiceOptions) -> VoiceFuture<'_> {
        Box::pin(async move {
            let (provider, cancellation) = self
                .current
                .read()
                .await
                .clone()
                .ok_or(VoiceError::Unavailable)?;
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => Err(VoiceError::Unavailable),
                result = provider.synthesize(text, options) => result,
            }
        })
    }
}

impl VoiceProvider for TelegramVoiceService {
    fn synthesize(&self, text: Arc<str>, options: VoiceOptions) -> VoiceFuture<'_> {
        Box::pin(async move {
            self.speak(&text, &options.voice)
                .await
                .map_err(|e| VoiceError::Generation(e.to_string()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    #[derive(Default)]
    struct Fake {
        sent: Mutex<Vec<String>>,
        ids: Mutex<VecDeque<i64>>,
        replies: Mutex<VecDeque<Vec<Incoming>>>,
        polled: tokio::sync::Notify,
        downloads: Mutex<Vec<i64>>,
    }
    impl TelegramTransport for Fake {
        fn ready(&self) -> TelegramFuture<'_, ()> {
            Box::pin(async { Ok(()) })
        }
        fn latest<'a>(&'a self, _: &'a str) -> TelegramFuture<'a, i64> {
            Box::pin(async { Ok(10) })
        }
        fn send<'a>(&'a self, _: &'a str, msg: &'a str) -> TelegramFuture<'a, i64> {
            Box::pin(async move {
                self.sent.lock().await.push(msg.into());
                Ok(self.ids.lock().await.pop_front().unwrap_or(11))
            })
        }
        fn recent<'a>(&'a self, _: &'a str, _: i64) -> TelegramFuture<'a, Vec<Incoming>> {
            Box::pin(async move {
                self.polled.notify_one();
                tokio::task::yield_now().await;
                Ok(self.replies.lock().await.pop_front().unwrap_or_default())
            })
        }
        fn download<'a>(&'a self, _: &'a str, id: i64, _: usize) -> TelegramFuture<'a, Vec<u8>> {
            Box::pin(async move {
                self.downloads.lock().await.push(id);
                Ok(id.to_le_bytes().to_vec())
            })
        }
    }
    struct Decoder;
    impl TelegramDecoder for Decoder {
        fn decode(&self, _: MediaKind, bytes: Vec<u8>) -> TelegramFuture<'_, AudioArtifact> {
            Box::pin(async move {
                Ok(AudioArtifact {
                    format: AudioFormat::Wave,
                    bytes: Arc::from(bytes),
                })
            })
        }
    }
    fn setup(fake: Arc<Fake>) -> TelegramVoiceService {
        TelegramVoiceService::new(
            fake,
            Arc::new(Decoder),
            TelegramConfig {
                peer: "@silero_voice_bot".into(),
                wait: Duration::from_millis(30),
                interval: Duration::ZERO,
                poll: Duration::from_millis(1),
                max_media_bytes: 1024,
            },
        )
        .unwrap()
    }
    fn audio(id: i64, peer: &str) -> Incoming {
        Incoming {
            id,
            peer: peer.into(),
            outgoing: false,
            kind: Some(MediaKind::Mp3),
            reply_to_id: None,
        }
    }
    struct PendingProvider;
    impl VoiceProvider for PendingProvider {
        fn synthesize(&self, _: Arc<str>, _: VoiceOptions) -> VoiceFuture<'_> {
            Box::pin(std::future::pending())
        }
    }

    #[tokio::test]
    async fn disconnect_cancels_ongoing_telegram_generation() {
        let router = Arc::new(DynamicTelegramVoice::default());
        router.install(Arc::new(PendingProvider)).await;
        let running = Arc::clone(&router);
        let task = tokio::spawn(async move {
            running
                .synthesize(
                    Arc::from("hello"),
                    VoiceOptions {
                        voice: "mita".into(),
                        character: None,
                        volume: crate::settings::Volume::new(100).unwrap(),
                    },
                )
                .await
        });
        tokio::task::yield_now().await;
        router.clear().await;
        let result = timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(result, Err(VoiceError::Unavailable)));
    }

    #[test]
    fn rolling_rate_limit_includes_commands_and_recovers_after_window() {
        let start = Instant::now();
        let mut state = Conversation::default();
        for n in 0..20 {
            state.record_send(start + Duration::from_millis(n));
        }
        let due = state.permitted_at(start + Duration::from_secs(1), Duration::ZERO);
        assert_eq!(due, start + Duration::from_secs(60));
        let recovered = state.permitted_at(start + Duration::from_secs(61), Duration::ZERO);
        assert_eq!(recovered, start + Duration::from_secs(61));
    }

    #[tokio::test]
    async fn missing_decoder_is_an_error_not_fake_audio() {
        let decoder = FfmpegTelegramDecoder::new("/nonexistent/neuromita-ffmpeg");
        let result = decoder.decode(MediaKind::Mp3, vec![1, 2, 3]).await;
        assert_eq!(result.unwrap_err(), TelegramError::DecoderUnavailable);
    }

    #[tokio::test]
    async fn stale_foreign_media_ignored_and_wav_returned() {
        let fake = Arc::new(Fake::default());
        fake.replies.lock().await.push_back(vec![
            audio(9, "@silero_voice_bot"),
            audio(12, "@other"),
            audio(13, "@silero_voice_bot"),
        ]);
        let artifact = setup(fake.clone()).speak("hello", "mita").await.unwrap();
        assert_eq!(artifact.format, AudioFormat::Wave);
        assert_eq!(*fake.downloads.lock().await, [13]);
    }
    #[tokio::test]
    async fn no_reply_is_a_failure() {
        let fake = Arc::new(Fake::default());
        assert_eq!(
            setup(fake).speak("hello", "mita").await.unwrap_err(),
            TelegramError::Timeout
        );
    }
    #[tokio::test]
    async fn speaker_command_is_sent_only_when_changed() {
        let fake = Arc::new(Fake::default());
        fake.replies
            .lock()
            .await
            .push_back(vec![audio(12, "@silero_voice_bot")]);
        fake.replies
            .lock()
            .await
            .push_back(vec![audio(13, "@silero_voice_bot")]);
        let service = setup(fake.clone());
        service.speak("first", "mita").await.unwrap();
        service.speak("second", "mita").await.unwrap();
        assert_eq!(
            *fake.sent.lock().await,
            vec!["/start", "/mp3", "/speaker mita", "first", "second"]
        );
    }
    #[test]
    fn legacy_speaker_command_is_not_double_prefixed() {
        assert_eq!(
            normalize_speaker_command("/speaker mita").unwrap(),
            Some("/speaker mita".to_owned())
        );
        assert_eq!(
            normalize_speaker_command("mita").unwrap(),
            Some("/speaker mita".to_owned())
        );
        assert_eq!(normalize_speaker_command("").unwrap(), None);
        assert!(normalize_speaker_command("/start").is_err());
        assert!(normalize_speaker_command("mita\n/start").is_err());
    }

    #[tokio::test]
    async fn crazy_bot_receives_voice_as_text_prefix_not_separate_command() {
        let fake = Arc::new(Fake::default());
        fake.replies
            .lock()
            .await
            .push_back(vec![audio(12, "@CrazyMitaAIbot")]);
        let config = TelegramConfig {
            peer: "@CrazyMitaAIbot".into(),
            wait: Duration::from_millis(50),
            interval: Duration::ZERO,
            poll: Duration::from_millis(1),
            max_media_bytes: 1024,
        };
        let service =
            TelegramVoiceService::new(fake.clone(), Arc::new(Decoder), config.clone()).unwrap();
        service.speak("hello", "").await.unwrap();
        assert_eq!(*fake.sent.lock().await, vec!["/start", "/voice hello"]);
    }

    #[tokio::test]
    async fn late_audio_explicitly_replying_to_old_text_is_ignored() {
        let fake = Arc::new(Fake::default());
        let mut old = audio(13, "@silero_voice_bot");
        old.reply_to_id = Some(10);
        let mut current = audio(14, "@silero_voice_bot");
        current.reply_to_id = Some(11);
        fake.replies.lock().await.push_back(vec![old, current]);
        setup(fake.clone()).speak("new", "mita").await.unwrap();
        assert_eq!(*fake.downloads.lock().await, [14]);
    }

    fn reply(id: i64, sent: i64) -> Incoming {
        Incoming {
            reply_to_id: Some(sent),
            ..audio(id, "@silero_voice_bot")
        }
    }

    #[tokio::test]
    async fn c4_parallel_turns_prefer_their_own_reply_over_unthreaded_audio() {
        let fake = Arc::new(Fake::default());
        fake.ids.lock().await.extend([11, 12, 13, 14, 17, 18]);
        fake.replies.lock().await.extend([
            vec![audio(15, "@silero_voice_bot"), reply(16, 14)],
            vec![reply(19, 14), reply(20, 18)],
        ]);
        let service = setup(fake.clone());
        let (first, second) =
            tokio::join!(service.speak("one", "alice"), service.speak("two", "bob"));
        assert_eq!(&*first.unwrap().bytes, &16_i64.to_le_bytes());
        assert_eq!(&*second.unwrap().bytes, &20_i64.to_le_bytes());
        assert_eq!(*fake.downloads.lock().await, [16, 20]);
    }

    #[tokio::test]
    async fn c4_cancelled_turn_cannot_leak_unthreaded_audio_after_reconnect() {
        let old = Arc::new(Fake::default());
        let service = setup(old.clone());
        tokio::select! {
            _ = old.polled.notified() => {}
            result = service.speak("abandoned", "mita") => panic!("{result:?}"),
        }
        let next = Arc::new(Fake::default());
        next.ids.lock().await.extend([12, 13, 14, 15, 19]);
        next.replies.lock().await.extend([
            vec![audio(16, "@silero_voice_bot"), reply(17, 11)],
            vec![reply(18, 15)],
            vec![audio(20, "@silero_voice_bot")],
        ]);
        let reconnected = TelegramVoiceService::with_conversation(
            next.clone(),
            Arc::new(Decoder),
            service.config,
            service.conversation,
        )
        .unwrap();
        reconnected.speak("fresh", "mita").await.unwrap();
        reconnected.speak("again", "mita").await.unwrap();
        assert_eq!(*next.downloads.lock().await, [18, 20]);
        assert_eq!(
            *next.sent.lock().await,
            ["/start", "/mp3", "/speaker mita", "fresh", "again"]
        );
    }

    #[tokio::test]
    async fn c4_timeout_does_not_make_late_audio_the_next_result() {
        let fake = Arc::new(Fake::default());
        let service = setup(fake.clone());
        assert_eq!(
            service.speak("old", "").await.unwrap_err(),
            TelegramError::Timeout
        );
        fake.ids.lock().await.push_back(12);
        fake.replies
            .lock()
            .await
            .extend([vec![audio(13, "@silero_voice_bot")], vec![reply(14, 12)]]);
        service.speak("new", "").await.unwrap();
        assert_eq!(*fake.downloads.lock().await, [14]);
    }
}

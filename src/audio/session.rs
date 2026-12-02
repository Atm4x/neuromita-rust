//! Speech session: captured PCM16 -> VAD/PTT -> ASR -> player message -> reply -> playback.
//! One application-owned worker performs transcript dispatch; the capture path is bounded.

use std::{
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use thiserror::Error;
use tokio::{sync::{mpsc, watch}, time::timeout};
use tokio_util::sync::CancellationToken;

use crate::{
    ai_runtime::speech::{AsrStreamInput, AsrStreamingCapability, Transcript},
    character::CharacterId,
    interaction::UserInput,
    request::{
        ChatApiState, ReplyRequest, RequestHandle, RequestOutcome, RequestSource, RequestState,
    },
    voice::AudioArtifact,
};

use super::{
    device::{AudioCapture, AudioPlayback, DeviceError},
    segment::{SegmentError, SpeechSegment, SpeechSegmenter, VoiceGate},
    ticket::{SpeechStream, SpeechTicket},
};

#[derive(Debug, Error)]
pub enum SpeechSessionError {
    #[error(transparent)]
    Audio(#[from] DeviceError),
    #[error(transparent)]
    Segment(#[from] SegmentError),
    #[error("ASR failed: {0}")]
    Asr(String),
    #[error("conversation failed: {0}")]
    Conversation(String),
    #[error("speech dispatch channel was closed")]
    DispatchClosed,
    #[error("speech processing queue is full")]
    QueueFull,
    #[error("speech task failed: {0}")]
    Task(String),
}

pub type SpeechFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, SpeechSessionError>> + Send + 'a>>;

pub trait SpeechTranscriber: Send + Sync {
    fn transcribe<'a>(&'a self, wav: &'a [u8]) -> SpeechFuture<'a, Transcript>;

    fn streaming_capability(&self) -> SpeechFuture<'_, Option<AsrStreamingCapability>> {
        Box::pin(async { Ok(None) })
    }

    fn transcribe_stream<'a>(
        &'a self, _input: mpsc::Receiver<AsrStreamInput>,
        _partial: &'a watch::Sender<String>, _stop: &'a CancellationToken,
    ) -> SpeechFuture<'a, Transcript> {
        Box::pin(async { Err(SpeechSessionError::Asr("Streaming is not supported".into())) })
    }
}

pub trait SpeechConversation: Send + Sync {
    fn partial(&self, _ticket: &SpeechTicket, _text: Option<&str>) {}
    fn reply_streamed<'a>(
        &'a self,
        ticket: &'a SpeechTicket,
        transcript: &'a Transcript,
    ) -> SpeechFuture<'a, Option<AudioArtifact>> {
        self.reply(ticket, transcript)
    }
    fn reply<'a>(
        &'a self,
        ticket: &'a SpeechTicket,
        transcript: &'a Transcript,
    ) -> SpeechFuture<'a, Option<AudioArtifact>>;
}

struct CancelUnfinished<'a> {
    request: &'a RequestHandle,
    finished: bool,
}

impl Drop for CancelUnfinished<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.request.cancel();
        }
    }
}

pub struct ChatReplyTarget {
    api: Arc<ChatApiState>,
    character: CharacterId,
    source: RequestSource,
}

impl ChatReplyTarget {
    pub fn capture(
        character: CharacterId,
        source: RequestSource,
    ) -> Result<Self, SpeechSessionError> {
        let bindings = crate::runtime::current()
            .map_err(|_| SpeechSessionError::Conversation("application unavailable".into()))?;
        Ok(Self::bound(Arc::clone(&bindings.chat), character, source))
    }

    pub(crate) fn bound(
        api: Arc<ChatApiState>,
        character: CharacterId,
        source: RequestSource,
    ) -> Self {
        Self {
            api,
            character,
            source,
        }
    }
}

impl SpeechConversation for ChatReplyTarget {
    fn reply<'a>(
        &'a self,
        ticket: &'a SpeechTicket,
        transcript: &'a Transcript,
    ) -> SpeechFuture<'a, Option<AudioArtifact>> {
        Box::pin(async move {
            let input = UserInput::new(transcript.text.clone())
                .map_err(|error| SpeechSessionError::Conversation(error.to_string()))?;
            let Some(handle) = ticket.admit(|| {
                let event = self.api.publish_message(self.character, input)?;
                self.api
                    .send(ReplyRequest::new(self.character, event, self.source))
            }) else {
                return Ok(None);
            };
            let handle =
                handle.map_err(|error| SpeechSessionError::Conversation(error.to_string()))?;
            let mut cancellation = CancelUnfinished {
                request: &handle,
                finished: false,
            };
            let snapshot = handle
                .wait()
                .await
                .map_err(|error| SpeechSessionError::Conversation(error.to_string()))?;
            cancellation.finished = true;
            match &snapshot.state {
                RequestState::Finished(RequestOutcome::Success(result)) => Ok(result.audio.clone()),
                RequestState::Finished(RequestOutcome::VoiceGenerationFailed { error, .. }) => {
                    Err(SpeechSessionError::Conversation(error.to_string()))
                }
                RequestState::Finished(RequestOutcome::TextGenerationFailed(error)) => {
                    Err(SpeechSessionError::Conversation(error.to_string()))
                }
                RequestState::Finished(RequestOutcome::InternalError(error)) => {
                    Err(SpeechSessionError::Conversation(error.to_string()))
                }
                RequestState::Cancelled => {
                    Err(SpeechSessionError::Conversation("reply cancelled".into()))
                }
                _ => Err(SpeechSessionError::Conversation(
                    "reply has no terminal outcome".into(),
                )),
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeechControl {
    PushToTalk(bool),
    Reset,
    CancelPlayback,
}

struct PlaybackState(Arc<AtomicBool>);
impl Drop for PlaybackState {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

enum RecognitionInput {
    Batch(SpeechSegment),
    Streaming(mpsc::Receiver<AsrStreamInput>),
}

struct QueuedSegment {
    input: RecognitionInput,
    ticket: SpeechTicket,
}

struct StreamFeed {
    send: mpsc::Sender<AsrStreamInput>,
    sent: usize,
    cancel: CancellationToken,
}

struct CaptureDispatch {
    capability: Option<AsrStreamingCapability>,
    minimum: usize,
    active: Option<StreamFeed>,
}

impl CaptureDispatch {
    fn new(capability: Option<AsrStreamingCapability>, bounds: (usize, usize)) -> Result<Self, SpeechSessionError> {
        if let Some(cap) = capability && (cap.sample_rate_hz != super::vad::SAMPLE_RATE_HZ || cap.max_packet_samples == 0 || bounds.1 > cap.max_utterance_samples) {
            return Err(SpeechSessionError::Asr("Capture limits exceed negotiated ASR streaming capability".into()));
        }
        Ok(Self { capability, minimum: bounds.0, active: None })
    }

    fn reset(&mut self) {
        if let Some(feed) = self.active.take() { feed.cancel.cancel(); }
    }

    fn step(&mut self, completed: Option<SpeechSegment>, pending: &[i16], queue: &mpsc::Sender<QueuedSegment>, stream: &Arc<SpeechStream>) -> Result<(), SpeechSessionError> {
        let Some(cap) = self.capability else {
            if let Some(segment) = completed { queue_segment(queue, segment, stream)?; }
            return Ok(());
        };
        let finished = completed.is_some();
        let samples = completed.as_ref().map_or(pending, |s| s.samples.as_slice());
        if samples.is_empty() {
            self.reset();
            return Ok(());
        }
        if self.active.is_none() {
            if samples.len() < self.minimum { return Ok(()); }
            let (send, receive) = mpsc::channel(128);
            let ticket = stream.ticket();
            let cancel = ticket.cancellation();
            queue.try_send(QueuedSegment { input: RecognitionInput::Streaming(receive), ticket }).map_err(queue_error)?;
            self.active = Some(StreamFeed { send, sent: 0, cancel });
        }
        let feed = self.active.as_mut().expect("stream feed admitted");
        let packet = cap.max_packet_samples.min(1024);
        if feed.sent > samples.len() { return Err(SpeechSessionError::Asr("ASR capture packet cursor regressed".into())); }
        while samples.len() - feed.sent >= packet || (finished && feed.sent < samples.len()) {
            let end = (feed.sent + packet).min(samples.len());
            feed.send.try_send(AsrStreamInput::Samples(samples[feed.sent..end].to_vec())).map_err(queue_error)?;
            feed.sent = end;
        }
        if finished {
            feed.send.try_send(AsrStreamInput::Finish).map_err(queue_error)?;
            self.active = None;
        }
        Ok(())
    }
}

fn queue_error<T>(error: mpsc::error::TrySendError<T>) -> SpeechSessionError {
    match error {
        mpsc::error::TrySendError::Full(_) => SpeechSessionError::QueueFull,
        mpsc::error::TrySendError::Closed(_) => SpeechSessionError::DispatchClosed,
    }
}

struct PartialProjection<'a> {
    destination: &'a dyn SpeechConversation,
    ticket: &'a SpeechTicket,
}
impl Drop for PartialProjection<'_> {
    fn drop(&mut self) { self.destination.partial(self.ticket, None); }
}

async fn recognize_stream(transcriber: &dyn SpeechTranscriber, conversation: &dyn SpeechConversation, ticket: &SpeechTicket, input: mpsc::Receiver<AsrStreamInput>, stop: &CancellationToken) -> Result<Transcript, SpeechSessionError> {
    let (partial, mut updates) = watch::channel(String::new());
    let _projection = PartialProjection { destination: conversation, ticket };
    let mut inference = transcriber.transcribe_stream(input, &partial, stop);
    loop {
        tokio::select! {
            biased;
            result = &mut inference => return result,
            changed = updates.changed() => {
                if changed.is_err() { return inference.await; }
                let text = updates.borrow_and_update().clone();
                if !stop.is_cancelled() && ticket.is_current() { conversation.partial(ticket, Some(&text)); }
            }
        }
    }
}

fn queue_segment(
    send: &mpsc::Sender<QueuedSegment>,
    segment: SpeechSegment,
    stream: &Arc<SpeechStream>,
) -> Result<(), SpeechSessionError> {
    send.try_send(QueuedSegment {
        input: RecognitionInput::Batch(segment),
        ticket: stream.ticket(),
    })
    .map_err(queue_error)
}

#[derive(Clone)]
pub struct SpeechInputHandler {
    transcriber: Arc<dyn SpeechTranscriber>,
    conversation: Arc<dyn SpeechConversation>,
    playback: Arc<dyn AudioPlayback>,
}

impl SpeechInputHandler {
    pub fn new(
        transcriber: Arc<dyn SpeechTranscriber>,
        conversation: Arc<dyn SpeechConversation>,
        playback: Arc<dyn AudioPlayback>,
    ) -> Self {
        Self {
            transcriber,
            conversation,
            playback,
        }
    }

    pub async fn run<G: VoiceGate + 'static>(
        self,
        capture: impl AudioCapture,
        segmenter: SpeechSegmenter<G>,
        controls: mpsc::Receiver<SpeechControl>,
        stop: CancellationToken,
    ) -> Result<(), SpeechSessionError> {
        self.run_with_drain_timeout(capture, segmenter, controls, stop, Duration::from_secs(30))
            .await
    }

    async fn run_with_drain_timeout<G: VoiceGate + 'static>(
        self,
        mut capture: impl AudioCapture,
        mut segmenter: SpeechSegmenter<G>,
        mut controls: mpsc::Receiver<SpeechControl>,
        stop: CancellationToken,
        drain_timeout: Duration,
    ) -> Result<(), SpeechSessionError> {
        let capability = self.transcriber.streaming_capability().await?;
        let mut dispatch = CaptureDispatch::new(capability, segmenter.streaming_bounds())?;
        let stream = SpeechStream::new(stop.clone());
        let (send, mut receive) = mpsc::channel::<QueuedSegment>(2);
        let worker_stop = stop.clone();
        let capture_stream = Arc::clone(&stream);
        let playing = Arc::new(AtomicBool::new(false));
        let worker_playing = Arc::clone(&playing);
        let playback_token = Arc::new(Mutex::new(None::<CancellationToken>));
        let worker_playback_token = Arc::clone(&playback_token);
        let active_turn = Arc::new(Mutex::new(None::<CancellationToken>));
        let worker_active_turn = Arc::clone(&active_turn);
        let worker = tokio::spawn(async move {
            while let Some(QueuedSegment { input, ticket }) = receive.recv().await {
                if worker_stop.is_cancelled() {
                    return Ok(());
                }
                if !ticket.is_current() {
                    continue;
                }
                let turn_stop = ticket.cancellation().child_token();
                if let Ok(mut active) = worker_active_turn.lock() {
                    *active = Some(turn_stop.clone());
                }
                let streamed = matches!(&input, RecognitionInput::Streaming(_));
                let transcript = match input {
                    RecognitionInput::Batch(segment) => {
                        let wav = segment.as_wav()?;
                        tokio::select! {
                            biased;
                            _ = turn_stop.cancelled() => continue,
                            _ = worker_stop.cancelled() => return Ok(()),
                            result = self.transcriber.transcribe(&wav) => result?,
                        }
                    }
                    RecognitionInput::Streaming(input) => {
                        let result = recognize_stream(self.transcriber.as_ref(), self.conversation.as_ref(), &ticket, input, &turn_stop).await;
                        if turn_stop.is_cancelled() || !ticket.is_current() { continue; }
                        result?
                    }
                };
                if transcript.text.trim().is_empty() {
                    continue;
                }
                let reply = if streamed { self.conversation.reply_streamed(&ticket, &transcript) }
                    else { self.conversation.reply(&ticket, &transcript) };
                let audio = tokio::select! {
                    biased;
                    _ = turn_stop.cancelled() => continue,
                    _ = worker_stop.cancelled() => return Ok(()),
                    result = reply => result?,
                };
                if let Some(audio) = audio {
                    let playing_token = turn_stop.child_token();
                    if let Ok(mut active) = worker_playback_token.lock() {
                        *active = Some(playing_token.clone());
                    }
                    worker_playing.store(true, Ordering::Release);
                    let _playing = PlaybackState(Arc::clone(&worker_playing));
                    let result = self.playback.play(audio, playing_token).await;
                    if let Ok(mut active) = worker_playback_token.lock() {
                        *active = None;
                    }
                    result?;
                }
                if let Ok(mut active) = worker_active_turn.lock() {
                    *active = None;
                }
            }
            Ok::<(), SpeechSessionError>(())
        });
        let mut worker = tokio_util::task::AbortOnDropHandle::new(worker);
        let mut worker_finished = None;
        let mut controls_open = true;
        let capture_result = loop {
            tokio::select! {
                biased;
                _ = stop.cancelled() => break Ok(()),
                result = &mut worker => {
                    worker_finished = Some(result);
                    break Ok(());
                }
                control = controls.recv(), if controls_open => {
                    match control {
                        Some(SpeechControl::PushToTalk(pressed)) => {
                            let new_press = pressed && !segmenter.is_pressed();
                            if new_press {
                                capture_stream.invalidate();
                                dispatch.reset();
                            }
                            if new_press && let Ok(active) = active_turn.lock()
                                && let Some(token) = active.as_ref() { token.cancel(); }
                            if new_press && let Ok(active) = playback_token.lock()
                                && let Some(token) = active.as_ref() {
                                    token.cancel();
                            }
                            let completed = segmenter.set_pressed(pressed);
                            if let Err(error) = dispatch.step(completed, segmenter.pending_samples(), &send, &capture_stream) { break Err(error); }
                        }
                        Some(SpeechControl::Reset | SpeechControl::CancelPlayback) => {
                            capture_stream.invalidate();
                            if let Ok(active) = active_turn.lock()
                                && let Some(token) = active.as_ref() { token.cancel(); }
                            if let Ok(active) = playback_token.lock()
                                && let Some(token) = active.as_ref() {
                                    token.cancel();
                            }
                            segmenter.reset();
                            dispatch.reset();
                        },
                        None => controls_open = false,
                    }
                }
                frame = capture.next_frame() => {
                    match frame {
                        Ok(Some(frame)) => {
                            if playing.load(Ordering::Acquire) {
                                segmenter.suppress_playback_echo();
                                dispatch.reset();
                                continue;
                            }
                            let completed = segmenter.process(frame);
                            if let Err(error) = dispatch.step(completed, segmenter.pending_samples(), &send, &capture_stream) { break Err(error); }
                        }
                        Ok(None) => {
                            let completed = segmenter.flush();
                            if let Err(error) = dispatch.step(completed, segmenter.pending_samples(), &send, &capture_stream) { break Err(error); }
                            break Ok(());
                        }
                        Err(error) => break Err(error.into()),
                    }
                }
            }
        };
        dispatch.reset();
        drop(send);
        if capture_result.is_err() || stop.is_cancelled() {
            stop.cancel();
            if capability.is_none() { worker.abort(); }
        }
        let dispatch = match match worker_finished {
            Some(result) => result,
            None => match timeout(drain_timeout, &mut worker).await {
                Ok(result) => result,
                Err(_) => {
                    stop.cancel();
                    worker.abort();
                    return Err(SpeechSessionError::Task(
                        "speech dispatch drain exceeded 30 seconds".into(),
                    ));
                }
            },
        } {
            Ok(result) => result,
            Err(error) if stop.is_cancelled() && error.is_cancelled() => Ok(()),
            Err(error) => Err(SpeechSessionError::Task(error.to_string())),
        };
        capture_result?;
        dispatch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{
        device::{DeviceFuture, SilentPlayback},
        segment::{SegmentConfig, SpeechMode},
        vad::{FRAME_SAMPLES, MonoPcm16Frame, VoiceDecision},
    };
    use std::sync::Mutex;

    struct Gate;
    impl VoiceGate for Gate {
        fn inspect(&mut self, f: &MonoPcm16Frame) -> VoiceDecision {
            VoiceDecision {
                probability: f32::from(f[0] != 0),
                speech: f[0] != 0,
            }
        }
        fn reset(&mut self) {}
    }
    struct Capture(Vec<MonoPcm16Frame>);
    impl AudioCapture for Capture {
        fn next_frame(&mut self) -> DeviceFuture<'_, Option<MonoPcm16Frame>> {
            Box::pin(async {
                Ok(if self.0.is_empty() {
                    None
                } else {
                    Some(self.0.remove(0))
                })
            })
        }
    }
    struct Asr;
    impl SpeechTranscriber for Asr {
        fn transcribe<'a>(&'a self, bytes: &'a [u8]) -> SpeechFuture<'a, Transcript> {
            Box::pin(async move {
                assert_eq!(&bytes[0..4], b"RIFF");
                Ok(Transcript {
                    text: "hello from microphone".into(),
                    language: Some("en".into()),
                })
            })
        }
    }
    struct Chat(Arc<Mutex<Vec<String>>>);
    impl SpeechConversation for Chat {
        fn reply<'a>(
            &'a self,
            ticket: &'a SpeechTicket,
            transcript: &'a Transcript,
        ) -> SpeechFuture<'a, Option<AudioArtifact>> {
            Box::pin(async move {
                ticket.admit(|| self.0.lock().unwrap().push(transcript.text.clone()));
                Ok(None)
            })
        }
    }
    #[tokio::test]
    async fn automatic_session_sends_single_segment_through_asr_and_chat() {
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let frames = [
            vec![[0; FRAME_SAMPLES]; 4],
            vec![[100; FRAME_SAMPLES]; 5],
            vec![[0; FRAME_SAMPLES]; 4],
        ]
        .concat();
        let config = SegmentConfig {
            mode: SpeechMode::Automatic,
            pre_roll_frames: 3,
            start_voice_frames: 2,
            end_silence_frames: 3,
            min_segment_frames: 2,
            max_segment_frames: 25,
        };
        let session = SpeechInputHandler::new(
            Arc::new(Asr),
            Arc::new(Chat(Arc::clone(&delivered))),
            Arc::new(SilentPlayback),
        );
        let (_send, controls) = mpsc::channel(2);
        session
            .run(
                Capture(frames),
                SpeechSegmenter::new(Gate, config).unwrap(),
                controls,
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(&*delivered.lock().unwrap(), &["hello from microphone"]);
    }

    struct SignalledCapture {
        frames: mpsc::Receiver<MonoPcm16Frame>,
        consumed: mpsc::UnboundedSender<()>,
    }

    impl AudioCapture for SignalledCapture {
        fn next_frame(&mut self) -> DeviceFuture<'_, Option<MonoPcm16Frame>> {
            Box::pin(async {
                let frame = self.frames.recv().await;
                if frame.is_some() {
                    let _ = self.consumed.send(());
                }
                Ok(frame)
            })
        }
    }

    struct StreamingFixture(Arc<Mutex<Vec<i16>>>);
    impl SpeechTranscriber for StreamingFixture {
        fn transcribe<'a>(&'a self, _: &'a [u8]) -> SpeechFuture<'a, Transcript> {
            panic!("batch inference in streaming mode")
        }
        fn streaming_capability(&self) -> SpeechFuture<'_, Option<AsrStreamingCapability>> {
            Box::pin(async { Ok(Some(AsrStreamingCapability { sample_rate_hz: 16000, max_packet_samples: 512, max_utterance_samples: 16000 })) })
        }
        fn transcribe_stream<'a>(&'a self, mut input: mpsc::Receiver<AsrStreamInput>, partial: &'a watch::Sender<String>, stop: &'a CancellationToken) -> SpeechFuture<'a, Transcript> {
            Box::pin(async move {
                loop {
                    tokio::select! {
                        _ = stop.cancelled() => return Err(SpeechSessionError::Asr("cancelled".into())),
                        packet = input.recv() => match packet {
                            Some(AsrStreamInput::Samples(samples)) => {
                                assert!(samples.len() <= 512);
                                self.0.lock().unwrap().extend(samples);
                                partial.send_replace("hello".into());
                            }
                            Some(AsrStreamInput::Finish) => return Ok(Transcript { text: "hello world".into(), language: None }),
                            Some(AsrStreamInput::Cancel) => return Err(SpeechSessionError::Asr("cancelled".into())),
                            None => return Err(SpeechSessionError::DispatchClosed),
                        }
                    }
                }
            })
        }
    }

    #[tokio::test]
    async fn streaming_capture_publishes_before_finish_and_admits_final_once() {
        let pcm = Arc::new(Mutex::new(Vec::new()));
        let hub = Arc::new(crate::audio::transcript_bridge::SpeechTranscriptHub::default());
        let mut partial = hub.observe_partial();
        let mut final_events = hub.subscribe();
        let session = SpeechInputHandler::new(
            Arc::new(StreamingFixture(pcm.clone())),
            hub.destination(CharacterId::Crazy, 7),
            Arc::new(SilentPlayback),
        );
        let config = SegmentConfig { mode: SpeechMode::Automatic, pre_roll_frames: 2, start_voice_frames: 1, end_silence_frames: 2, min_segment_frames: 2, max_segment_frames: 25 };
        let (frames, receive) = mpsc::channel(16);
        let (consumed, _observed) = mpsc::unbounded_channel();
        let (_control, controls) = mpsc::channel(2);
        let task = tokio::spawn(session.run(SignalledCapture { frames: receive, consumed }, SpeechSegmenter::new(Gate, config).unwrap(), controls, CancellationToken::new()));
        for value in [0, 100, 200, 300] { frames.send([value; FRAME_SAMPLES]).await.unwrap(); }
        timeout(Duration::from_secs(2), partial.wait_for(|p| p.as_ref().is_some_and(|p| p.text == "hello"))).await.unwrap().unwrap();
        assert!(final_events.try_recv().is_err());
        for _ in 0..2 { frames.send([0; FRAME_SAMPLES]).await.unwrap(); }
        drop(frames);
        timeout(Duration::from_secs(3), task).await.unwrap().unwrap().unwrap();
        let final_event = final_events.try_recv().unwrap();
        assert_eq!(final_event.transcript.text, "hello world");
        assert!(final_event.streamed);
        assert_eq!(final_event.selection_revision, 7);
        assert!(final_events.try_recv().is_err());
        assert!(partial.borrow().is_none());
        let expected = [0, 100, 200, 300, 0, 0].into_iter().flat_map(|v| std::iter::repeat_n(v, FRAME_SAMPLES)).collect::<Vec<_>>();
        assert_eq!(*pcm.lock().unwrap(), expected);
    }

    struct BlockFirstAsr {
        calls: Arc<std::sync::atomic::AtomicUsize>,
        first_started: Arc<tokio::sync::Notify>,
    }

    impl SpeechTranscriber for BlockFirstAsr {
        fn transcribe<'a>(&'a self, _wav: &'a [u8]) -> SpeechFuture<'a, Transcript> {
            Box::pin(async move {
                let call = self.calls.fetch_add(1, Ordering::SeqCst);
                if call == 0 {
                    self.first_started.notify_one();
                    std::future::pending::<()>().await;
                }
                Ok(Transcript {
                    text: format!("utterance {call}"),
                    language: Some("en".into()),
                })
            })
        }
    }

    async fn invalidation_rejects_queued_segments_and_late_asr_before_dispatch(
        control: SpeechControl,
    ) {
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let first_started = Arc::new(tokio::sync::Notify::new());
        let session = SpeechInputHandler::new(
            Arc::new(BlockFirstAsr {
                calls: Arc::clone(&calls),
                first_started: Arc::clone(&first_started),
            }),
            Arc::new(Chat(Arc::clone(&delivered))),
            Arc::new(SilentPlayback),
        );
        let config = SegmentConfig {
            mode: SpeechMode::Automatic,
            pre_roll_frames: 0,
            start_voice_frames: 2,
            end_silence_frames: 3,
            min_segment_frames: 2,
            max_segment_frames: 25,
        };
        let (frames_send, frames_receive) = mpsc::channel(64);
        let (consumed_send, mut consumed_receive) = mpsc::unbounded_channel();
        let (control_send, control_receive) = mpsc::channel(8);
        let task = tokio::spawn(session.run(
            SignalledCapture {
                frames: frames_receive,
                consumed: consumed_send,
            },
            SpeechSegmenter::new(Gate, config).unwrap(),
            control_receive,
            CancellationToken::new(),
        ));
        let utterance = [vec![[100; FRAME_SAMPLES]; 5], vec![[0; FRAME_SAMPLES]; 4]].concat();
        for frame in utterance.iter().copied().chain(utterance.iter().copied()) {
            frames_send.send(frame).await.unwrap();
        }
        for _ in 0..utterance.len() * 2 {
            tokio::time::timeout(Duration::from_secs(2), consumed_receive.recv())
                .await
                .unwrap()
                .unwrap();
        }
        tokio::time::timeout(Duration::from_secs(2), first_started.notified())
            .await
            .unwrap();
        control_send.send(control).await.unwrap();
        for &frame in &utterance {
            frames_send.send(frame).await.unwrap();
        }
        drop(frames_send);
        tokio::time::timeout(Duration::from_secs(3), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(&*delivered.lock().unwrap(), &["utterance 1"]);
    }

    #[tokio::test]
    async fn reset_rejects_queued_segments_and_late_asr_before_dispatch() {
        invalidation_rejects_queued_segments_and_late_asr_before_dispatch(SpeechControl::Reset)
            .await;
    }

    #[tokio::test]
    async fn ptt_press_rejects_queued_segments_and_late_asr_before_dispatch() {
        invalidation_rejects_queued_segments_and_late_asr_before_dispatch(
            SpeechControl::PushToTalk(true),
        )
        .await;
    }

    struct DropFlag(Arc<AtomicBool>);

    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }

    struct HangingAsr(Arc<AtomicBool>);

    impl SpeechTranscriber for HangingAsr {
        fn transcribe<'a>(&'a self, _: &'a [u8]) -> SpeechFuture<'a, Transcript> {
            Box::pin(async move {
                let _guard = DropFlag(Arc::clone(&self.0));
                std::future::pending::<Result<Transcript, SpeechSessionError>>().await
            })
        }
    }

    #[tokio::test]
    async fn stalled_asr_cannot_hold_session_shutdown_open() {
        let released = Arc::new(AtomicBool::new(false));
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let session = SpeechInputHandler::new(
            Arc::new(HangingAsr(Arc::clone(&released))),
            Arc::new(Chat(Arc::clone(&delivered))),
            Arc::new(SilentPlayback),
        );
        let config = SegmentConfig {
            mode: SpeechMode::Automatic,
            pre_roll_frames: 0,
            start_voice_frames: 2,
            end_silence_frames: 3,
            min_segment_frames: 2,
            max_segment_frames: 25,
        };
        let frames = [vec![[100; FRAME_SAMPLES]; 5], vec![[0; FRAME_SAMPLES]; 4]].concat();
        let (_controls_send, controls_receive) = mpsc::channel(2);
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            session.run_with_drain_timeout(
                Capture(frames),
                SpeechSegmenter::new(Gate, config).unwrap(),
                controls_receive,
                CancellationToken::new(),
                Duration::from_millis(40),
            ),
        )
        .await
        .expect("dispatch deadline should terminate the session");
        assert!(
            matches!(result, Err(SpeechSessionError::Task(message)) if message.contains("drain exceeded"))
        );
        tokio::time::timeout(Duration::from_secs(1), async {
            while !released.load(Ordering::Acquire) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("aborted ASR future should be dropped");
        assert!(delivered.lock().unwrap().is_empty());
    }
}

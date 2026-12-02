use std::{
    collections::{BTreeMap, VecDeque},
    future::{Future, pending},
    pin::Pin,
    sync::Arc,
    time::Duration,
};

use neuromita::{
    presentation::{CaptureBufferScope, CapturePreview, ChatSelection, ConversationPresenter, SpeechChatPresenter},
    video_capture::{CameraDevice, CapturedJpeg, VideoSource},
    request::{RequestHandle, RequestOutcome, RequestState},
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::runtime::ChatOrigin;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BufferSource { Screen, Camera }

pub const ANALYSIS_INTERVALS_SECS: [u32; 4] = [5, 15, 30, 60];

pub struct AnalysisView {
    pub count: u8,
    pub interval_secs: u32,
    pub pending: bool,
}

pub struct BufferView {
    pub source: BufferSource,
    pub frames: usize,
    pub origin: ChatOrigin,
    pub analysis: Option<AnalysisView>,
}

#[derive(Clone)]
pub enum Action {
    ListCameras,
    Screen(u8),
    Camera(Uuid, usize, u8),
    Discard,
    StartScreenBuffer,
    StartCameraBuffer(Uuid, usize),
    StopBuffer(BufferSource),
    StopBuffers,
    StageBuffer(BufferSource, u8),
    StartAnalysis(BufferSource, u8, u32),
    StopAnalysis(BufferSource),
    Commit(Uuid, String),
    #[cfg(feature = "gui")]
    Save(String),
}

pub struct View {
    pub available: bool,
    pub cameras: Vec<String>,
    pub camera_ids: Vec<String>,
    pub camera_inventory: Uuid,
    pub busy: bool,
    pub frames: Arc<[CapturedJpeg]>,
    pub preview_id: Option<Uuid>,
    pub preview_origin: Option<ChatOrigin>,
    pub status: String,
    pub buffers: Vec<BufferView>,
}

impl View {
    pub fn camera_index(&self, id: &str) -> Option<usize> {
        self.camera_ids.iter().position(|candidate| candidate == id).filter(|&i| i < self.cameras.len())
    }
}

enum ResultKind {
    Cameras(Result<Vec<CameraDevice>, String>),
    Capture(Result<CapturePreview, String>),
    Buffer(Result<CapturedJpeg, String>),
    #[cfg(feature = "rune-ui")]
    AutoSend(String, Result<CapturePreview, String>),
}

pub struct Completion {
    id: Uuid,
    result: ResultKind,
}

struct Job {
    id: Uuid,
    auto_send: bool,
    buffer: Option<BufferSource>,
    origin: ChatOrigin,
    cancellation: CancellationToken,
    future: Pin<Box<dyn Future<Output = ResultKind> + Send>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

struct Staged<T> {
    id: Uuid,
    origin: ChatOrigin,
    value: T,
}

async fn commit_staged<T, R>(
    staged: &mut Option<Staged<T>>,
    origin: ChatOrigin,
    id: Uuid,
    commit: impl AsyncFnOnce(&T) -> Result<R, String>,
) -> Result<R, String> {
    let preview = staged.as_ref().ok_or("Нет подготовленного снимка")?;
    if preview.origin != origin || preview.id != id {
        return Err("Снимок устарел. Проверьте текущий предварительный просмотр".into());
    }
    let result = commit(&preview.value).await?;
    *staged = None;
    Ok(result)
}

struct AnalysisSession {
    count: u8,
    interval_secs: u32,
    due: Instant,
    pending: Option<RequestHandle>,
}

impl AnalysisSession {
    fn new(count: u8, interval_secs: u32) -> Result<Self, String> {
        if count == 0 || count > neuromita::video_capture::MAX_CAPTURE_FRAMES || !ANALYSIS_INTERVALS_SECS.contains(&interval_secs) {
            return Err("Invalid periodic analysis frame count or interval".into());
        }
        Ok(Self { count, interval_secs, due: Instant::now(), pending: None })
    }

    fn defer(&mut self, now: Instant) {
        self.due = now + Duration::from_secs(u64::from(self.interval_secs));
    }

    fn ready(&mut self, now: Instant, available_frames: usize) -> Result<bool, String> {
        if let Some(handle) = &self.pending {
            let snapshot = handle.snapshot();
            if !snapshot.is_resolved() { return Ok(false); }
            if !matches!(snapshot.state, RequestState::Finished(RequestOutcome::Success(_))) {
                return Err("Periodic analysis stopped: the preceding request did not succeed".into());
            }
            self.pending = None;
            self.defer(now);
        }
        Ok(now >= self.due && available_frames >= usize::from(self.count))
    }

    fn view(&self) -> AnalysisView {
        AnalysisView { count: self.count, interval_secs: self.interval_secs, pending: self.pending.as_ref().is_some_and(|handle| !handle.snapshot().is_resolved()) }
    }
}

impl Drop for AnalysisSession {
    fn drop(&mut self) {
        if let Some(handle) = &self.pending { let _ = handle.cancel(); }
    }
}

struct BufferSession {
    origin: ChatOrigin,
    scope: CaptureBufferScope,
    frames: VecDeque<CapturedJpeg>,
    due: Instant,
    analysis: Option<AnalysisSession>,
}

impl BufferSession {
    fn push(&mut self, frame: CapturedJpeg) {
        if self.frames.len() == usize::from(neuromita::video_capture::MAX_CAPTURE_FRAMES) {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }
}

pub struct State {
    presenter: ConversationPresenter,
    cameras: Vec<CameraDevice>,
    camera_inventory: Uuid,
    preview: Option<Staged<CapturePreview>>,
    job: Option<Job>,
    buffers: BTreeMap<BufferSource, BufferSession>,
    status: String,
}

impl State {
    pub fn new(presenter: ConversationPresenter) -> Self {
        Self {
            presenter,
            cameras: Vec::new(),
            camera_inventory: Uuid::new_v4(),
            preview: None,
            job: None,
            buffers: BTreeMap::new(),
            status: String::new(),
        }
    }

    pub fn clear(&mut self) -> Option<(ChatOrigin, Uuid)> {
        self.buffers.clear();
        self.clear_foreground()
    }

    fn clear_foreground(&mut self) -> Option<(ChatOrigin, Uuid)> {
        self.interrupt_buffer();
        let cancelled = self.job.take().filter(|job| job.auto_send).map(|job| (job.origin, job.id));
        self.preview = None;
        self.status.clear();
        cancelled
    }

    pub fn view(&self) -> View {
        View {
            available: self.presenter.can_capture_video(),
            cameras: self
                .cameras
                .iter()
                .map(|camera| camera.name.clone())
                .collect(),
            camera_ids: self.cameras.iter().map(|camera| camera.id().to_owned()).collect(),
            camera_inventory: self.camera_inventory,
            busy: self.foreground_busy(),
            frames: self
                .preview
                .as_ref()
                .map(|p| p.value.frames())
                .unwrap_or_default(),
            preview_id: self.preview.as_ref().map(|p| p.id),
            preview_origin: self.preview.as_ref().map(|p| p.origin),
            status: self.status.clone(),
            buffers: self.buffers.iter().map(|(&source, session)| BufferView { source, frames: session.frames.len(), origin: session.origin, analysis: session.analysis.as_ref().map(AnalysisSession::view) }).collect(),
        }
    }

    pub async fn action(
        &mut self,
        origin: ChatOrigin,
        action: Action,
        speech: &SpeechChatPresenter,
    ) -> Option<String> {
        match action {
            Action::Discard => { let _ = self.clear_foreground(); },
            Action::StopBuffers => self.stop_buffers(),
            Action::StopBuffer(source) => self.stop_buffer(source),
            Action::StartScreenBuffer => self.start_buffer(origin, BufferSource::Screen, VideoSource::Screen),
            Action::StartCameraBuffer(inventory, index) => {
                if inventory == self.camera_inventory && let Some(camera) = self.cameras.get(index).cloned() {
                    self.start_buffer(origin, BufferSource::Camera, VideoSource::Camera(camera));
                } else { self.status = "Camera inventory changed; choose the source again".into(); }
            }
            Action::StageBuffer(source, count) => self.stage_buffer(origin, source, count),
            Action::StartAnalysis(source, count, interval) => self.start_analysis(origin, source, count, interval, speech).await,
            Action::StopAnalysis(source) => {
                if let Some(session) = self.buffers.get_mut(&source).filter(|session| session.origin == origin) {
                    session.analysis = None;
                }
            },
            Action::Commit(id, text) => return self.commit(origin, id, text, speech).await,
            #[cfg(feature = "gui")]
            Action::Save(text) => {
                if let Some(id) = self.preview.as_ref().map(|p| p.id) {
                    return self.commit(origin, id, text, speech).await;
                }
            }
            action => {
                if self.foreground_busy() || self.preview.is_some() {
                    self.status = "Завершите или отмените текущий захват".into();
                    return None;
                }
                self.interrupt_buffer();
                self.status.clear();
                match action {
                    Action::ListCameras => {
                        self.cameras.clear();
                        self.camera_inventory = Uuid::new_v4();
                        let presenter = self.presenter.clone();
                        self.start(origin, move |stop| async move {
                            ResultKind::Cameras(
                                presenter
                                    .list_cameras(&stop)
                                    .await
                                    .map_err(|e| e.to_string()),
                            )
                        });
                    }
                    Action::Screen(count) => self.grab(origin, VideoSource::Screen, count),
                    Action::Camera(inventory, index, count) => {
                        if inventory == self.camera_inventory
                            && let Some(camera) = self.cameras.get(index).cloned()
                        {
                            self.grab(origin, VideoSource::Camera(camera), count);
                        } else {
                            self.status = "Список камер изменился. Выберите источник снова".into();
                        }
                    }
                    _ => unreachable!(),
                }
            }
        }
        None
    }

    fn foreground_busy(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.buffer.is_none())
    }

    fn interrupt_buffer(&mut self) {
        if let Some(source) = self.job.as_ref().and_then(|job| job.buffer) {
            self.job = None;
            if let Some(session) = self.buffers.get_mut(&source) {
                session.due = Instant::now() + session.scope.interval();
            }
        }
    }

    fn stop_buffer(&mut self, source: BufferSource) {
        if self.job.as_ref().and_then(|job| job.buffer) == Some(source) { self.job = None; }
        self.buffers.remove(&source);
    }

    pub fn invalidate_buffers(&mut self, revision: u64) -> bool {
        let stale: Vec<_> = self.buffers.iter().filter(|(_, session)| session.scope.settings_revision() != revision).map(|(&source, _)| source).collect();
        for &source in &stale { self.stop_buffer(source); }
        if !stale.is_empty() { self.status = "Capture settings changed; start a new buffer".into(); }
        !stale.is_empty()
    }

    fn stop_buffers(&mut self) {
        self.interrupt_buffer();
        self.buffers.clear();
    }

    fn start_buffer(&mut self, origin: ChatOrigin, key: BufferSource, source: VideoSource) {
        if self.foreground_busy() || self.preview.is_some() { return; }
        if self.buffers.contains_key(&key) { return; }
        match self.presenter.capture_buffer_scope(origin.character, source) {
            Ok(scope) => {
                self.status.clear();
                self.buffers.insert(key, BufferSession { origin, scope, frames: VecDeque::new(), due: Instant::now(), analysis: None });
            }
            Err(error) => self.status = error,
        }
    }

    async fn start_analysis(&mut self, origin: ChatOrigin, source: BufferSource, count: u8, interval: u32, speech: &SpeechChatPresenter) {
        if self.foreground_busy() || self.preview.is_some() { return; }
        let result = async {
            speech.check_periodic_capture(ChatSelection { character: origin.character, revision: origin.selection_revision }).await?;
            let session = self.buffers.get_mut(&source).filter(|session| session.origin == origin).ok_or("Start the local buffer before enabling periodic analysis")?;
            if session.analysis.is_none() {
                session.analysis = Some(AnalysisSession::new(count, interval)?);
            }
            Ok::<(), String>(())
        }.await;
        match result { Ok(()) => self.status.clear(), Err(error) => self.status = error }
    }

    async fn analyze_buffer(&mut self, source: BufferSource, speech: &SpeechChatPresenter) {
        let Some(session) = self.buffers.get_mut(&source) else { return; };
        let Some(analysis) = session.analysis.as_mut() else { return; };
        let now = Instant::now();
        match analysis.ready(now, session.frames.len()) {
            Ok(false) => return,
            Err(error) => { session.analysis = None; self.status = error; return; }
            Ok(true) => {}
        }
        let frames = session.frames.iter().skip(session.frames.len() - usize::from(analysis.count)).cloned().collect();
        analysis.defer(now);
        let expected = ChatSelection { character: session.origin.character, revision: session.origin.selection_revision };
        match speech.send_periodic_capture(expected, &session.scope, frames).await {
            Ok(handle) => analysis.pending = handle,
            Err(error) => { session.analysis = None; self.status = error; }
        }
    }

    fn stage_buffer(&mut self, origin: ChatOrigin, source: BufferSource, count: u8) {
        if self.foreground_busy() || self.preview.is_some() { return; }
        self.interrupt_buffer();
        let result = (|| {
            let session = self.buffers.get(&source).filter(|session| session.origin == origin).ok_or("Buffer is no longer active")?;
            if count == 0 || usize::from(count) > session.frames.len() { return Err("Requested buffered frames are not ready".into()); }
            let frames = session.frames.iter().skip(session.frames.len() - usize::from(count)).cloned().collect();
            self.presenter.stage_capture_buffer(&session.scope, frames)
        })();
        match result {
            Ok(value) => { self.status.clear(); self.preview = Some(Staged { id: Uuid::new_v4(), origin, value }); }
            Err(error) => self.status = error,
        }
    }

    async fn commit(
        &mut self,
        origin: ChatOrigin,
        id: Uuid,
        text: String,
        speech: &SpeechChatPresenter,
    ) -> Option<String> {
        match commit_staged(&mut self.preview, origin, id, async |preview| {
            speech
                .commit_capture(
                    ChatSelection {
                        character: origin.character,
                        revision: origin.selection_revision,
                    },
                    preview,
                    text.clone(),
                )
                .await
        })
        .await
        {
            Ok(_) => {
                self.status.clear();
                Some(text)
            }
            Err(error) => {
                self.status = error;
                None
            }
        }
    }

    fn start<F: Future<Output = ResultKind> + Send + 'static>(
        &mut self,
        origin: ChatOrigin,
        run: impl FnOnce(CancellationToken) -> F,
    ) {
        let cancellation = CancellationToken::new();
        self.job = Some(Job {
            id: Uuid::new_v4(),
            auto_send: false,
            buffer: None,
            origin,
            future: Box::pin(run(cancellation.clone())),
            cancellation,
        });
    }

    fn grab(&mut self, origin: ChatOrigin, source: VideoSource, count: u8) {
        let presenter = self.presenter.clone();
        self.start(origin, move |stop| async move {
            ResultKind::Capture(
                presenter
                    .prepare_capture(origin.character, source, count, &stop)
                    .await,
            )
        });
    }

    #[cfg(feature = "rune-ui")]
    pub fn start_auto_send(&mut self, origin: ChatOrigin, ticket: Uuid, text: String) -> Result<(), String> {
        if self.foreground_busy() || self.preview.is_some() {
            return Err("Finish or discard the current capture first".into());
        }
        if !self.presenter.can_capture_video() {
            return Err("Screen capture is unavailable; message was not sent".into());
        }
        neuromita::request::UserInput::new(text.clone()).map_err(|error| error.to_string())?;
        self.interrupt_buffer();
        let presenter = self.presenter.clone();
        self.status.clear();
        self.start(origin, move |stop| async move {
            ResultKind::AutoSend(text, presenter.prepare_auto_capture(origin.character, &stop).await)
        });
        let job = self.job.as_mut().expect("capture just started");
        job.id = ticket;
        job.auto_send = true;
        Ok(())
    }

    #[cfg(feature = "rune-ui")]
    pub fn cancel_auto_send(&mut self, origin: ChatOrigin, ticket: Uuid) -> bool {
        if self.job.as_ref().is_some_and(|job| job.auto_send && job.id == ticket && job.origin == origin) {
            self.job = None;
            true
        } else { false }
    }

    pub async fn next(&mut self) -> Completion {
        if self.job.is_none() && self.preview.is_none() {
            if let Some((&source, session)) = self.buffers.iter().min_by_key(|(_, session)| session.due) {
                tokio::time::sleep_until(session.due).await;
                let origin = session.origin;
                let scope = session.scope.clone();
                let presenter = self.presenter.clone();
                self.start(origin, move |stop| async move {
                    ResultKind::Buffer(presenter.capture_buffer_frame(&scope, &stop).await)
                });
                self.job.as_mut().expect("buffer job just started").buffer = Some(source);
            }
        }
        match self.job.as_mut() {
            Some(job) => Completion {
                id: job.id,
                result: job.future.as_mut().await,
            },
            None => pending().await,
        }
    }

    pub async fn complete(&mut self, completion: Completion, _speech: &SpeechChatPresenter) -> Option<(ChatOrigin, String, Result<(), String>)> {
        if !self.job.as_ref().is_some_and(|job| job.id == completion.id) {
            return None;
        }
        let job = self.job.take().expect("matching capture job");
        match completion.result {
            ResultKind::Cameras(Ok(cameras)) => self.cameras = cameras,
            ResultKind::Capture(Ok(preview)) => {
                self.preview = Some(Staged {
                    id: job.id,
                    origin: job.origin,
                    value: preview,
                })
            }
            ResultKind::Buffer(result) => {
                let source = job.buffer.expect("buffer result belongs to a buffer job");
                match result {
                    Ok(frame) => {
                        if let Some(session) = self.buffers.get_mut(&source) {
                            session.push(frame);
                            session.due = Instant::now() + session.scope.interval();
                        }
                        self.analyze_buffer(source, _speech).await;
                    },
                    Err(error) => { self.stop_buffer(source); self.status = error; }
                }
            }
            ResultKind::Cameras(Err(error)) | ResultKind::Capture(Err(error)) => {
                self.status = error
            }
            #[cfg(feature = "rune-ui")]
            ResultKind::AutoSend(text, result) => {
                let result = match result {
                    Ok(preview) => _speech.commit_auto_capture(ChatSelection { character: job.origin.character, revision: job.origin.selection_revision }, &preview, text.clone()).await.map(|_| ()),
                    Err(error) => Err(error),
                };
                if let Err(error) = &result { self.status = error.clone(); }
                return Some((job.origin, text, result));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuromita::character::CharacterId;

    fn origin(revision: u64) -> ChatOrigin {
        ChatOrigin {
            character: CharacterId::Crazy,
            selection_revision: revision,
        }
    }

    #[tokio::test]
    async fn rejected_commit_retains_preview_and_only_success_consumes_it() {
        let id = Uuid::new_v4();
        let mut staged = Some(Staged {
            id,
            origin: origin(3),
            value: vec![1, 2, 3],
        });
        assert!(
            commit_staged(&mut staged, origin(3), id, async |_| Err::<(), _>(
                "write failed".into()
            ))
            .await
            .is_err()
        );
        assert_eq!(staged.as_ref().unwrap().value, [1, 2, 3]);
        assert!(
            commit_staged::<_, ()>(&mut staged, origin(5), id, async |_| panic!(
                "stale A-B-A commit"
            ))
            .await
            .is_err()
        );
        assert!(
            commit_staged::<_, ()>(&mut staged, origin(3), Uuid::new_v4(), async |_| panic!(
                "stale preview commit"
            ))
            .await
            .is_err()
        );
        assert_eq!(
            commit_staged(&mut staged, origin(3), id, async |v| Ok(v.len())).await,
            Ok(3)
        );
        assert!(staged.is_none());
        assert!(
            commit_staged::<_, ()>(&mut staged, origin(3), id, async |_| panic!(
                "duplicate commit"
            ))
            .await
            .is_err()
        );
    }

    #[test]
    fn periodic_analysis_validates_limits_and_does_not_catch_up() {
        assert!(AnalysisSession::new(0, 5).is_err());
        assert!(AnalysisSession::new(neuromita::video_capture::MAX_CAPTURE_FRAMES + 1, 5).is_err());
        assert!(AnalysisSession::new(1, 0).is_err());
        let mut session = AnalysisSession::new(3, 5).unwrap();
        let now = Instant::now();
        assert!(!session.ready(now, 2).unwrap());
        assert!(session.ready(now, 3).unwrap());
        session.defer(now);
        assert!(!session.ready(now + Duration::from_secs(4), 4).unwrap());
        let late = now + Duration::from_secs(300);
        assert!(session.ready(late, 4).unwrap());
        session.defer(late);
        assert!(!session.ready(late, 4).unwrap());
    }

    #[test]
    fn dropping_capture_job_cancels_its_token() {
        let cancellation = CancellationToken::new();
        let job = Job {
            id: Uuid::new_v4(),
            auto_send: false,
            buffer: None,
            origin: origin(1),
            cancellation: cancellation.clone(),
            future: Box::pin(pending()),
        };
        assert!(!cancellation.is_cancelled());
        drop(job);
        assert!(cancellation.is_cancelled());
    }
}

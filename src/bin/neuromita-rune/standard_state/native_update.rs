use super::super::state::State;
use crate::desktop_common::{runtime::Command, receipt_task::NativeUpdateOperation};
use neuromita::updater::check::{NativeDownloadResult as Download,NativeUpdateResult as Check};
use uuid::Uuid;

#[derive(Default)]
pub(in crate::desktop) struct NativeUpdateUi {
    pending: Option<NativeUpdateOperation>,
    pub checked: Option<Result<Check,String>>,
    pub download: Option<Result<Download,String>>,
    review: Option<Download>,
    pub error: Option<String>,
}
impl NativeUpdateUi {
    pub fn pending(&self) -> Option<NativeUpdateOperation> { self.pending }
    pub fn busy(&self) -> bool { self.pending.is_some() }
    pub fn review(&self) -> Option<&Download> { self.review.as_ref() }
    pub fn can_install(&self) -> bool { !self.busy() && matches!(self.download,Some(Ok(Download::Verified{..}))) }
    pub fn can_download(&self) -> bool { !self.busy() && matches!(self.checked,Some(Ok(Check::Available{..}))) }
    pub fn close_review(&mut self) { self.review=None; }
    fn begin_transfer(&mut self, operation: NativeUpdateOperation) {
        debug_assert!(!self.busy());
        self.pending=Some(operation);
        self.download=None;
        self.review=None;
        self.error=None;
    }
    pub(in crate::desktop) fn begin_check(&mut self, ticket: Uuid) { self.begin_transfer(NativeUpdateOperation::Check(ticket)); }
    pub(in crate::desktop) fn begin_download(&mut self, ticket: Uuid) { self.begin_transfer(NativeUpdateOperation::Download(ticket)); }
    pub fn observe_checked(&mut self, ticket: Uuid, result: Result<Check,String>) -> bool {
        if self.pending != Some(NativeUpdateOperation::Check(ticket)) { return false; }
        self.pending=None;
        self.checked=Some(result);
        true
    }
    pub fn observe_downloaded(&mut self, ticket: Uuid, result: Result<Download,String>) -> bool {
        if self.pending != Some(NativeUpdateOperation::Download(ticket)) { return false; }
        self.pending=None;
        self.review=None;
        self.download=Some(result);
        true
    }
    fn open_review(&mut self) {
        if self.can_install() {
            self.review=self.download.as_ref().and_then(|r|r.as_ref().ok()).cloned();
            self.error=None;
        }
    }
    fn reviewed(&self) -> Option<&Download> {
        self.review.as_ref().filter(|review| self.can_install() && self.download.as_ref().and_then(|r|r.as_ref().ok())==Some(*review))
    }
    fn begin_prepare(&mut self,ticket:Uuid) {
        debug_assert!(self.reviewed().is_some());
        self.pending=Some(NativeUpdateOperation::Prepare(ticket));
        self.review=None;
        self.error=None;
    }
    pub fn finish_prepare(&mut self,ticket:Uuid) -> bool {
        if self.pending != Some(NativeUpdateOperation::Prepare(ticket)) { return false; }
        self.pending=None;
        true
    }
    pub fn interrupted(&mut self,error:&str) {
        match self.pending.take() {
            None => {},
            Some(NativeUpdateOperation::Check(_)) => self.checked=Some(Err(error.into())),
            Some(NativeUpdateOperation::Download(_)) => self.download=Some(Err(error.into())),
            Some(NativeUpdateOperation::Prepare(_)) => self.error=Some(error.into()),
        }
        self.review=None;
    }
}
impl State {
    pub fn update_busy(&self) -> bool { self.update_ui.busy() }
    pub fn can_install_update(&self) -> bool { self.engine_live() && self.update_ui.can_install() }
    pub fn check_update(&mut self) {
        let ticket=Uuid::new_v4();
        if self.engine_live() && !self.update_ui.busy() && self.dispatch(Command::CheckNativeUpdate(ticket)) { self.update_ui.begin_check(ticket); }
    }
    pub fn download_update(&mut self) {
        let ticket=Uuid::new_v4();
        if self.engine_live() && self.update_ui.can_download() && self.dispatch(Command::DownloadNativeUpdate(ticket)) { self.update_ui.begin_download(ticket); }
    }
    pub fn review_update(&mut self) { if self.engine_live() { self.update_ui.open_review(); } }
    pub fn prepare_update(&mut self) {
        if !self.can_install_update() { return; }
        let Some(review)=self.update_ui.reviewed().cloned() else { self.update_ui.close_review(); return; };
        let ticket=Uuid::new_v4();
        if self.dispatch(Command::PrepareNativeUpdate(ticket,review)) { self.update_ui.begin_prepare(ticket); }
    }
}

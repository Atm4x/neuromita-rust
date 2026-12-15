use super::super::state::State;
use crate::desktop_common::contracts::{Command, DatasetOperation, dataset::{Action as DatasetAction, DatasetView}};
use rune::TextEdit;

pub(in crate::desktop) struct DatasetDraft {
    pub base:Option<Option<neuromita::finetune::FineTuneSettings>>,
    pub directory:TextEdit,pub max_records:TextEdit,pub enabled:bool,pub limited:bool,pub conflict:bool,
}
impl Default for DatasetDraft {fn default()->Self{Self{base:None,directory:TextEdit::new(""),max_records:TextEdit::new("10000"),enabled:false,limited:false,conflict:false}}}
impl DatasetDraft {
    pub fn value(&self)->Result<neuromita::finetune::FineTuneSettings,String>{
        use neuromita::finetune::{FineTuneSettings,Retention};
        let retention=if self.limited{Retention::limited(self.max_records.text.trim().parse().map_err(|_|"Invalid retention limit")?).map_err(|e|e.to_string())?}else{Retention::Unlimited};
        FineTuneSettings::new(self.directory.text.trim().into(),self.enabled,retention).map_err(|e|e.to_string())
    }
    pub fn dirty(&self)->bool{self.base.as_ref().is_some_and(|base|self.value().ok().as_ref()!=base.as_ref())}
    pub fn load(&mut self,view:&DatasetView){self.base=Some(view.config.clone());let config=view.config.as_ref();self.enabled=config.is_some_and(|v|v.enabled);self.directory.replace_text(config.map_or(&view.default_directory,|v|&v.data_dir).to_string_lossy());let limit=config.and_then(|v|v.retention.max_records());self.limited=limit.is_some();self.max_records.replace_text(limit.unwrap_or(10000).to_string());self.conflict=false;}
    pub fn observe(&mut self,view:&DatasetView){if self.base.as_ref()==Some(&view.config){return;}if self.base.is_none()||!self.dirty()||self.value().ok()==view.config{self.load(view)}else{self.conflict=true;}}
}

pub(in crate::desktop) struct DatasetBrowser {
    pub session: uuid::Uuid,
    pub start: TextEdit, pub end: TextEdit, pub model: TextEdit,
    pub characters: std::collections::BTreeSet<String>,
    pub rating: neuromita::finetune::RatingFilter, pub outcome: neuromita::finetune::OutcomeFilter,
    pub format: neuromita::finetune::ExportFormat,
    pub delete: Option<neuromita::finetune::SampleId>,
    pub preview: Option<neuromita::finetune::SampleId>,
    pub rating_combo: rune_kit::ComboboxState,
}
impl DatasetBrowser {
    pub fn new(filters: &neuromita::finetune::SampleFilters) -> Self {
        let date = |v: Option<neuromita::finetune::UtcTimestamp>| v.map(|v|v.to_rfc3339()[..10].to_owned()).unwrap_or_default();
        Self {session:uuid::Uuid::new_v4(),start:TextEdit::new(date(filters.range.start)),end:TextEdit::new(date(filters.range.end)),model:TextEdit::new(filters.models.first().cloned().unwrap_or_default()),characters:filters.characters.iter().cloned().collect(),rating:filters.rating,outcome:filters.outcome,format:neuromita::finetune::ExportFormat::RawJsonl,delete:None,preview:None,rating_combo:Default::default()}
    }
    pub fn filters(&self) -> Result<neuromita::finetune::SampleFilters,String> {
        use neuromita::finetune::{SampleFilters,TimeRange,UtcTimestamp};
        let parse=|text:&str,end:bool|{let text=text.trim();if text.is_empty(){Ok(None)}else{UtcTimestamp::parse(&format!("{text}T{}Z",if end{"23:59:59.999999999"}else{"00:00:00"})).map(Some)}};
        let range=TimeRange::new(parse(&self.start.text,false).map_err(|e|e.to_string())?,parse(&self.end.text,true).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
        Ok(SampleFilters{range,characters:self.characters.iter().cloned().collect(),models:(!self.model.text.trim().is_empty()).then(||self.model.text.trim().to_owned()).into_iter().collect(),rating:self.rating,outcome:self.outcome})
    }
}

#[derive(PartialEq,Eq)]
struct FolderDraft {
    base: Option<Option<neuromita::finetune::FineTuneSettings>>,
    directory: String,
    max_records: String,
    enabled: bool,
    limited: bool,
    conflict: bool,
}
impl From<&DatasetDraft> for FolderDraft {
    fn from(draft: &DatasetDraft) -> Self {
        Self { base:draft.base.clone(),directory:draft.directory.text.clone(),max_records:draft.max_records.text.clone(),enabled:draft.enabled,limited:draft.limited,conflict:draft.conflict }
    }
}
struct FolderIntent { ticket:uuid::Uuid, draft:FolderDraft }

#[derive(Default)]
pub(in crate::desktop) struct DatasetUi {
    operation: Option<DatasetOperation>,
    folder: Option<FolderIntent>,
    pub browser: Option<DatasetBrowser>,
    pub view: Option<Result<Box<DatasetView>,String>>,
    pub draft: DatasetDraft,
    pub clear: bool,
    pub export: Option<Result<neuromita::finetune::ExportReport,String>>,
}
impl DatasetUi {
    pub fn busy(&self) -> bool { self.operation.is_some() }
    pub fn folder_pending(&self) -> bool { self.folder.is_some() }
    fn begin_folder(&mut self) -> Option<uuid::Uuid> {
        if self.busy() || self.folder_pending() || self.draft.conflict || self.draft.base.is_none() { return None; }
        let ticket=uuid::Uuid::new_v4();
        self.folder=Some(FolderIntent {ticket,draft:FolderDraft::from(&self.draft)});
        Some(ticket)
    }
    fn finish_folder(&mut self,ticket:uuid::Uuid,path:Option<std::path::PathBuf>) -> bool {
        if self.folder.as_ref().is_none_or(|intent|intent.ticket!=ticket) { return false; }
        let intent=self.folder.take().expect("matching folder intent");
        if !self.busy() && FolderDraft::from(&self.draft)==intent.draft && let Some(path)=path {
            self.draft.directory.replace_text(path.to_string_lossy());
        }
        true // Matching dialog completion releases the disabled trigger, even if cancelled or stale draft.
    }
    fn begin_query(&mut self, ticket: uuid::Uuid) {
        debug_assert!(!self.busy());
        self.operation=Some(DatasetOperation::Query(ticket));
        self.folder=None;
        self.clear=false;
        if let Some(browser)=&mut self.browser { browser.delete=None; browser.preview=None; }
    }
    fn begin_export(&mut self, ticket: uuid::Uuid) {
        debug_assert!(!self.busy());
        self.operation=Some(DatasetOperation::Export(ticket));
        self.folder=None;
        self.export=None;
    }
    pub fn observe_query(&mut self, ticket: uuid::Uuid, result: Result<Box<DatasetView>,String>) -> bool {
        if self.operation != Some(DatasetOperation::Query(ticket)) { return false; }
        self.operation=None;
        self.clear=self.clear && result.as_ref().is_ok_and(|v|v.active.as_ref().is_some_and(|a|a.clear_revision.is_some()));
        if let Ok(view)=&result { self.draft.observe(view); }
        self.view=Some(result);
        true
    }
    pub fn observe_export(&mut self, ticket: uuid::Uuid, result: Result<neuromita::finetune::ExportReport,String>) -> bool {
        if self.operation != Some(DatasetOperation::Export(ticket)) { return false; }
        self.operation=None;
        self.export=Some(result);
        true
    }
    pub fn close_popups(&mut self) { self.clear=false; self.browser=None; self.folder=None; }
    pub fn interrupted(&mut self, error: &str) {
        match self.operation.take() {
            None => {},
            Some(DatasetOperation::Query(_)) => self.view=Some(Err(error.into())),
            Some(DatasetOperation::Export(_)) => self.export=Some(Err(error.into())),
        }
        self.close_popups();
    }
}

impl State {
    pub fn choose_dataset_folder(&mut self,tx:&mut rune::Tx) {
        use super::super::{state::Page,settings_state::Tab};
        if !self.engine_live() || self.page!=Page::Settings || self.settings_ui.tab!=Tab::Section(neuromita::settings::SettingsArea::Datasets) { tx.live_only(); return; }
        let Some(ticket)=self.dataset_ui.begin_folder() else { tx.live_only(); return; };
        tx.open_folder(rune::FileDialogOptions::default(),move|s:&mut State,result,tx| {
            // Cancel/error retains the original draft, as before. Navigation and intervening edits fence the answer.
            if !s.dataset_ui.finish_folder(ticket,result.ok().flatten()) { tx.live_only(); }
        });
    }
    pub fn dataset_active(&self)->Option<&crate::desktop_common::contracts::dataset::ActiveDataset>{self.dataset_ui.view.as_ref()?.as_ref().ok()?.active.as_ref()}
    pub fn dataset_query(&mut self,action:DatasetAction,query:crate::desktop_common::contracts::dataset::Query){
        let ticket = uuid::Uuid::new_v4();
        if self.engine_live()&&!self.dataset_ui.busy()&&self.dispatch(Command::Dataset(ticket,action,query)){
            self.dataset_ui.begin_query(ticket);
        }
    }
    pub fn dataset_action(&mut self,action:DatasetAction){let query=self.dataset_active().map(|v|v.query.clone()).unwrap_or_default();self.dataset_query(action,query);}
    pub fn review_dataset_clear(&mut self){
        if self.dataset_ui.busy(){return;}
        let Some(active)=self.dataset_active()else{return;};
        self.dataset_action(DatasetAction::ReviewClear{directory:active.directory.clone()});
        if self.dataset_ui.busy(){self.dataset_ui.clear=true;}
    }
    pub fn confirm_dataset_clear(&mut self,directory:&std::path::Path,revision:&neuromita::finetune::DatasetRevision){
        if !self.dataset_ui.clear||self.dataset_ui.busy(){return;}
        if !self.dataset_active().is_some_and(|active|active.directory==directory&&active.clear_revision.as_ref()==Some(revision)){return;}
        self.dataset_action(DatasetAction::Clear{directory:directory.to_owned(),revision:revision.clone()});
    }
    pub fn refresh_dataset(&mut self){self.dataset_action(DatasetAction::Refresh);}
    pub fn save_dataset(&mut self){let draft=&self.dataset_ui.draft;if draft.conflict{return;}if let (Some(expected),Ok(next))=(draft.base.clone(),draft.value()){self.dataset_action(DatasetAction::Save{expected,next});}}
    pub fn open_dataset_browser(&mut self){if !self.engine_live()||self.dataset_ui.busy(){return;}if let Some(active)=self.dataset_active(){self.dataset_ui.browser=Some(DatasetBrowser::new(&active.query.filters));self.dataset_ui.clear=false;}}
    pub fn inspect_dataset_sample(&mut self,id:neuromita::finetune::SampleId){
        if self.dataset_ui.busy()||self.dataset_ui.browser.is_none(){return;}
        let Some(active)=self.dataset_active().filter(|v|v.samples.rows.iter().any(|r|r.id==id))else{return;};
        self.dataset_action(DatasetAction::Inspect{directory:active.directory.clone(),id});
        if self.dataset_ui.busy(){if let Some(b)=&mut self.dataset_ui.browser{b.preview=Some(id);}}
    }
    pub fn apply_dataset_filters(&mut self){if let Some(filters)=self.dataset_ui.browser.as_ref().and_then(|b|b.filters().ok()){self.dataset_query(DatasetAction::Refresh,crate::desktop_common::contracts::dataset::Query{filters,offset:0});}}
    pub fn export_dataset(&mut self,format:neuromita::finetune::ExportFormat,path:std::path::PathBuf){
        if !self.engine_live()||self.dataset_ui.busy(){return;}
        let Some(active)=self.dataset_active()else{return;};
        let ticket = uuid::Uuid::new_v4();
        if self.dispatch(Command::ExportDataset(ticket,format,path,active.directory.clone(),active.query.filters.clone())){self.dataset_ui.begin_export(ticket);}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dataset_receipts_require_matching_ticket_and_operation() {
        let mut ui=DatasetUi::default();
        let first = uuid::Uuid::new_v4();
        let export = uuid::Uuid::new_v4();
        let next = uuid::Uuid::new_v4();
        ui.begin_query(first);
        assert!(ui.observe_query(first, Ok(Box::new(DatasetView{config:None,default_directory:"original".into(),active:None}))));
        ui.begin_export(export);
        assert!(!ui.observe_query(first, Err("late query".into())));
        assert!(!ui.observe_export(first, Err("wrong ticket".into())));
        assert!(ui.busy());
        ui.interrupted("connection lost");
        assert!(!ui.busy());
        assert!(ui.view.as_ref().unwrap().is_ok());
        assert!(matches!(&ui.export,Some(Err(e)) if e=="connection lost"));
        assert!(!ui.observe_export(export, Err("late export".into())));
        ui.begin_query(next);
        assert!(!ui.observe_export(next, Err("wrong kind".into())));
        assert!(!ui.observe_query(first, Err("late same-kind query".into())));
        assert!(ui.busy());
        ui.interrupted("query lost");
        assert!(matches!(&ui.view,Some(Err(e)) if e=="query lost"));
        assert!(!ui.observe_query(next, Err("late after interruption".into())));
        let retry = uuid::Uuid::new_v4();
        ui.begin_query(retry);
        assert!(!ui.observe_query(next, Err("late same-kind query after interruption".into())));
        assert!(ui.observe_query(retry, Err("actual rejection".into())));
        assert!(!ui.busy());
        assert!(matches!(&ui.view,Some(Err(e)) if e=="actual rejection"));
    }
}

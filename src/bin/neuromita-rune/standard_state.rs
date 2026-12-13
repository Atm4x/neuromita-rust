//! Drafts and operation states for the smaller native settings pages.
use super::{settings_state::Edit, state::{Connection,State}};
use neuromita::{presentation::StandardSettingsEdit as Section, settings::{AppSettings,HistoryGenerationMode,McpSettings}};
use rune::TextEdit;
use neuromita::reminders::TimeZoneId;
use std::collections::BTreeMap;
pub(super) mod beat_cache;
pub(super) mod dataset;
pub(super) mod native_update;

#[derive(Clone,Copy,Debug,Eq,PartialEq,Ord,PartialOrd)]
pub(super) enum Number { ChatFont, BubbleWidth, ToolDepth, Dedup, Results, Content, Window }
impl Number {
    const ALL:[Self;7]=[Self::ChatFont,Self::BubbleWidth,Self::ToolDepth,Self::Dedup,Self::Results,Self::Content,Self::Window];
    pub fn key(self)->&'static str { match self {Self::ChatFont=>"chat-font",Self::BubbleWidth=>"chat-bubble-width",Self::ToolDepth=>"tool-depth",Self::Dedup=>"dedup-threshold",Self::Results=>"rag-results",Self::Content=>"rag-chars",Self::Window=>"rag-window"} }
    fn bounds(self)->(u32,u32,u32) {match self {Self::ChatFont=>(6,96,1),Self::BubbleWidth=>(0,8192,50),Self::ToolDepth=>(1,5,1),Self::Dedup=>(500,1000,10),Self::Results=>(1,8,1),Self::Content=>(64,1200,16),Self::Window=>(1,64,1)}}
    fn value(self,v:&AppSettings)->u32 {match self {Self::ChatFont=>v.interface.font_size.into(),Self::BubbleWidth=>v.interface.chat_presentation.max_bubble_width.into(),Self::ToolDepth=>v.tools.max_depth.into(),Self::Dedup=>v.memory.threshold_per_mille.into(),Self::Results=>v.history_generation.max_results.into(),Self::Content=>v.history_generation.max_content_chars.into(),Self::Window=>v.history_generation.active_messages.into()}}
    fn display(self,n:u32)->String {if matches!(self,Self::Dedup) {format!("{}.{:03}",n/1000,n%1000)}else{n.to_string()}}
    fn parse(self,text:&str)->Option<u32> {
        let t=text.trim();
        if !matches!(self,Self::Dedup) {return t.parse().ok();}
        let (whole,frac)=t.split_once('.').unwrap_or((t,""));
        if whole.is_empty()||!whole.bytes().all(|b|b.is_ascii_digit())||frac.len()>3||!frac.bytes().all(|b|b.is_ascii_digit()) {return None;}
        super::numeric_policy::parse_decimal(t,3,false,false)
    }
    fn edit(self,v:&AppSettings,n:u32)->Section {match self {
        Self::ChatFont=>Section::InterfaceFontSize(n as u16),
        Self::BubbleWidth=>{let mut p=v.interface.chat_presentation;p.max_bubble_width=n as u16;Section::ChatPresentation(p)},
        Self::ToolDepth=>{let mut p=v.tools.clone();p.max_depth=n as u8;Section::Tools(p)},
        Self::Dedup=>{let mut p=v.memory;p.threshold_per_mille=n as u16;Section::Memory(p)},
        _=>{let mut p=v.history_generation;match self {Self::Results=>p.max_results=n as u8,Self::Content=>p.max_content_chars=n as u16,Self::Window=>p.active_messages=n as u8,_=>unreachable!()}Section::History(p)}
    }}
}

pub(super) struct McpDraft {
    base:Option<McpSettings>,
    pub endpoint:TextEdit,
    pub enabled:bool,
    pub write:bool,
    pub content:bool,
    pub conflict:bool,
}
impl Default for McpDraft {fn default()->Self {Self{base:None,endpoint:TextEdit::new(""),enabled:false,write:false,content:false,conflict:false}}}
impl McpDraft {
    pub fn value(&self)->McpSettings {McpSettings{enabled:self.enabled,endpoint:self.endpoint.text.trim().into(),allow_write:self.write,allow_content:self.content}}
    pub fn dirty(&self)->bool {self.base.as_ref().is_some_and(|v|v!=&self.value())}
    pub fn load(&mut self,v:&McpSettings){self.base=Some(v.clone());self.endpoint.replace_text(&v.endpoint);self.enabled=v.enabled;self.write=v.allow_write;self.content=v.allow_content;self.conflict=false;}
    fn observe(&mut self,v:&McpSettings){if self.base.as_ref()==Some(v){return;}if !self.dirty()||self.value()==*v{self.load(v)}else{self.conflict=true;}}
}

#[derive(Default)]
pub(super) struct WebDraft {
    base: Option<(Option<String>,Vec<String>)>,
    pub endpoint: TextEdit,
    pub hosts: TextEdit,
    pub conflict: bool,
}
impl WebDraft {
    fn configuration(v:&neuromita::generation::WebToolSettings)->(Option<String>,Vec<String>){
        (v.search_endpoint.clone(),v.reader_allowed_hosts.clone())
    }
    fn candidate(&self)->(Option<String>,Vec<String>){
        let endpoint=self.endpoint.text.trim();
        let hosts=self.hosts.text.split(',').map(str::trim).filter(|s|!s.is_empty()).map(str::to_ascii_lowercase).collect();
        ((!endpoint.is_empty()).then(||endpoint.to_owned()),hosts)
    }
    pub fn dirty(&self)->bool{self.base.as_ref().is_some_and(|base|base!=&self.candidate())}
    pub fn load(&mut self,v:&neuromita::generation::WebToolSettings){
        self.base=Some(Self::configuration(v));self.endpoint.replace_text(v.search_endpoint.as_deref().unwrap_or(""));self.hosts.replace_text(v.reader_allowed_hosts.join(", "));self.conflict=false;
    }
    fn observe(&mut self,v:&neuromita::generation::WebToolSettings){
        if self.base.as_ref().is_some_and(|(endpoint, hosts)| endpoint == &v.search_endpoint && hosts == &v.reader_allowed_hosts) { return; }
        if !self.dirty() || self.candidate() == Self::configuration(v) { self.load(v) } else { self.conflict = true; }
    }
    pub fn value(&self, current:&neuromita::generation::ToolSettings)->Result<neuromita::generation::ToolSettings,String>{
        let (endpoint,hosts)=self.candidate();
        let mut next=current.clone();next.web.search_endpoint=endpoint;next.web.reader_allowed_hosts=hosts;
        let mut check=next.web.clone();check.enabled=true;check.search_enabled=check.search_endpoint.is_some();check.reader_enabled=!check.reader_allowed_hosts.is_empty();
        check.validate().map_err(|e|e.to_string())?;
        if next.web.search_endpoint.is_none(){next.web.search_enabled=false;}
        if next.web.reader_allowed_hosts.is_empty(){next.web.reader_enabled=false;}
        next.web.enabled=next.web.search_enabled||next.web.reader_enabled;
        next.validate().map_err(|e|e.to_string())?;Ok(next)
    }
}

struct NumberDraft {
    observed: u32,
    editor: TextEdit,
}

#[derive(Default)]
pub(super) struct NumberDrafts {
    fields: BTreeMap<Number, NumberDraft>,
    pending: Option<Number>,
}
impl NumberDrafts {
    pub fn get(&self, field: Number) -> Option<&TextEdit> { self.fields.get(&field).map(|d| &d.editor) }
    pub fn get_mut(&mut self, field: Number) -> Option<&mut TextEdit> { self.fields.get_mut(&field).map(|d| &mut d.editor) }
    fn observe(&mut self, values: &AppSettings) {
        for field in Number::ALL {
            let value = field.value(values);
            let draft = self.fields.entry(field).or_insert_with(|| NumberDraft {
                observed: value, editor: TextEdit::new(field.display(value)),
            });
            if draft.observed != value {
                draft.observed = value;
                draft.editor.replace_text(field.display(value));
            }
        }
    }
    fn submit(&mut self, field: Number, value: u32, pending: bool) {
        let Some(draft) = self.fields.get_mut(&field) else { return; };
        draft.editor.replace_text(field.display(if pending { value } else { draft.observed }));
        self.pending = pending.then_some(field);
    }
    pub(super) fn finish_if_idle(&mut self, locked: bool) { if !locked { self.reject(); } }
    pub(super) fn reject(&mut self) {
        if let Some(field) = self.pending.take() {
            if let Some(draft) = self.fields.get_mut(&field) {
                draft.editor.replace_text(field.display(draft.observed));
            }
        }
    }
}

#[derive(Default)]
pub(super) struct McpUi {
    pub draft: McpDraft,
    pub status: Option<neuromita::mcp::McpStatus>,
}
impl McpUi {
    pub(super) fn observe_status(&mut self, status: neuromita::mcp::McpStatus) -> bool {
        if self.status.as_ref().is_some_and(|s| s.active == status.active && s.endpoint == status.endpoint && s.error == status.error) { return false; }
        self.status = Some(status);
        true
    }
}

#[derive(Default)]
pub(super) struct KnowledgeUi {
    pub embedding_combo: rune_kit::ComboboxState,
    pub reranker_combo: rune_kit::ComboboxState,
    pub last_history_mode: Option<HistoryGenerationMode>,
}
impl KnowledgeUi {
    fn observe(&mut self, mode: HistoryGenerationMode) {
        if mode != HistoryGenerationMode::Off { self.last_history_mode = Some(mode); }
    }
    pub(super) fn close(&mut self) { self.embedding_combo.close(); self.reranker_combo.close(); }
}

#[derive(Default)]
pub(super) struct ReminderUi {
    pub zone: TextEdit,
    observed: Option<TimeZoneId>,
}
impl ReminderUi {
    fn observe(&mut self, zone: &TimeZoneId) {
        if self.observed.as_ref() != Some(zone) {
            self.zone.replace_text(zone.as_str());
            self.observed = Some(zone.clone());
        }
    }
}

impl State {
    pub(super) fn observe_standard(&mut self, values: &AppSettings) {
        self.numeric_ui.observe(values);
        self.mcp_ui.draft.observe(&values.mcp);
        self.web_ui.observe(&values.tools.web);
        self.reminders_ui.observe(&values.reminders.timezone);
        self.knowledge_ui.observe(values.history_generation.mode);
    }
    pub(super) fn interrupt_standard(&mut self) {
        self.numeric_ui.reject();
        self.knowledge_ui.last_history_mode = None;
        self.knowledge_ui.close();
        self.mcp_ui.status = None;
        self.camera_combo.close();
        self.beat_ui.interrupt();
    }
    pub fn standard_editable(&self)->bool { (self.preview||matches!(self.connection,Connection::Connected(_)))&&!self.settings_locked() }
    pub fn save_standard(&mut self,edit:Section){if self.standard_editable(){self.edit_settings(Edit::Standard(edit));}}
    pub(super) fn standard_number_enabled(&self, f:Number) -> bool {
        self.standard_editable() && self.settings.as_ref().is_some_and(|snapshot| {
            let v=&snapshot.values;
            match f {
                Number::ToolDepth=>v.tools.enabled,
                Number::Dedup=>v.memory.model_add_dedup_enabled,
                Number::Results|Number::Content|Number::Window=>v.history_generation.mode!=HistoryGenerationMode::Off,
                _=>true,
            }
        })
    }
    pub(super) fn standard_number_at(&mut self, epoch:u64, f:Number, step:i32) {
        use super::{settings_state::Tab,state::Page};
        let tab = if matches!(f,Number::ChatFont|Number::BubbleWidth) { Tab::General }
            else { Tab::Section(neuromita::settings::SettingsArea::Models) };
        if self.page == Page::Settings && self.settings_ui.tab == tab && self.navigation_epoch() == epoch {
            self.standard_number(f,step);
        }
    }
    pub(super) fn standard_number(&mut self,f:Number,step:i32){
        if !self.standard_number_enabled(f){return;}
        let Some(v)=self.settings.as_ref().map(|s|&s.values)else{return;};
        let Some(edit)=self.numeric_ui.get_mut(f)else{return;};let (min,max,inc)=f.bounds();let old=f.value(v);
        let n=if step==0{f.parse(&edit.text).filter(|n|(min..=max).contains(n))}else{Some((i64::from(old)+i64::from(step)*i64::from(inc)).clamp(i64::from(min),i64::from(max)) as u32)};
        let Some(n)=n else{self.error=Some(format!("{}: {}–{}",f.key(),f.display(min),f.display(max)));return;};
        let action=f.edit(v,n);self.save_standard(action);
        self.numeric_ui.submit(f,n,self.settings_ui.pending.is_some());
    }
    pub(super) fn choose_knowledge_model(&mut self, epoch: u64, service: neuromita::ai_runtime::AiService, reference: &neuromita::settings::InstalledWorkerReference) {
        use neuromita::{ai_runtime::AiService, settings::SettingsArea};
        use super::{settings_state::Tab, state::Page};
        if self.page != Page::Settings || self.settings_ui.tab != Tab::Section(SettingsArea::Models)
            || self.navigation_epoch() != epoch || !self.standard_editable() || self.hub.busy()
            || super::settings_kit::worker_choices_loading(self)
            || !matches!(service, AiService::Embedding | AiService::Reranker)
            || (service == AiService::Reranker && self.settings.as_ref().is_none_or(|s| s.values.native_knowledge.0.is_none()))
        { return; }
        let receipt = self.hub.packages.iter().flat_map(|p| &p.models).flat_map(|m| &m.receipts)
            .find(|r| r.service == service && r.selectable && &r.reference == reference).cloned();
        if let Some(receipt) = receipt { self.hub_select(receipt); }
    }
    pub(super) fn choose_camera(&mut self, epoch: u64, inventory: uuid::Uuid, index: Option<usize>) {
        use neuromita::settings::SettingsArea;
        use super::{settings_state::Tab, state::Page};
        if self.page != Page::Settings || self.settings_ui.tab != Tab::Section(SettingsArea::Images)
            || self.navigation_epoch() != epoch || !self.standard_editable() || !self.camera_controls_ready()
        { return; }
        let Some(view) = self.sandbox_ui.capture.as_ref().filter(|v| v.camera_inventory == inventory) else { return; };
        let device = match index {
            None => None,
            Some(i) => {
                let Some(device) = view.camera_ids.get(i).filter(|_| i < view.cameras.len()) else { return; };
                Some(device.clone())
            }
        };
        let Some(values) = self.settings.as_ref() else { return; };
        let mut next = values.values.capture.clone();
        next.camera.device_id = device;
        self.save_standard(Section::Capture(next));
    }
    pub fn save_mcp_draft(&mut self){if !self.standard_editable()||self.mcp_ui.draft.conflict||!self.mcp_ui.draft.dirty(){return;}self.save_standard(Section::Mcp(self.mcp_ui.draft.value()));}
    pub fn save_web_draft(&mut self){
        if !self.standard_editable()||self.web_ui.conflict||!self.web_ui.dirty(){return;}
        let Some(v)=self.settings.as_ref()else{return;};
        match self.web_ui.value(&v.values.tools){Ok(next)=>self.save_standard(Section::Tools(next)),Err(e)=>self.error=Some(e)}
    }
    pub fn save_reminder_zone(&mut self) {
        if !self.standard_editable() { return; }
        let Some(v) = self.settings.as_ref() else { return; };
        let mut next = v.values.reminders.clone();
        match TimeZoneId::parse(&self.reminders_ui.zone.text) {
            Ok(zone) => { next.timezone = zone; self.save_standard(Section::Reminders(next)); }
            Err(error) => self.error = Some(error.to_string()),
        }
    }


}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_draft_roundtrip_and_external_mcp_conflict() {
        let v = AppSettings::initial_profile();
        let mut numbers = NumberDrafts::default(); numbers.observe(&v);
        assert_eq!(Number::Dedup.parse("0.850"),Some(850));
        assert_eq!(Number::Dedup.parse("0.8501"),None);
        let mut mcp = McpDraft::default(); mcp.observe(&v.mcp);
        let mut web = WebDraft::default(); web.observe(&v.tools.web);
        mcp.enabled = !mcp.enabled;
        let mut next = v.clone(); next.mcp.allow_content = !next.mcp.allow_content; mcp.observe(&next.mcp);
        assert!(mcp.conflict); mcp.load(&next.mcp); assert!(!mcp.dirty() && !mcp.conflict);
        web.endpoint.replace_text("https://search.example.org/search");
        web.hosts.replace_text("Docs.Example.org");
        let draft=web.value(&v.tools).unwrap(); assert_eq!(draft.web.reader_allowed_hosts,["docs.example.org"]); assert!(!draft.web.enabled);
        web.endpoint.replace_text("http://search.example.org/search"); assert!(web.value(&v.tools).is_err());
        next.tools.web.search_endpoint=Some("https://other.example.org/search".into()); web.observe(&next.tools.web); assert!(web.conflict);
        web.load(&next.tools.web); assert!(!web.dirty() && !web.conflict);
    }
    #[test]
    fn numeric_draft_rejection_preserves_other_and_unsubmitted_fields() {
        let v = AppSettings::initial_profile();
        let mut numbers = NumberDrafts::default(); numbers.observe(&v);
        numbers.get_mut(Number::BubbleWidth).unwrap().replace_text("777");
        numbers.get_mut(Number::ChatFont).unwrap().replace_text("18");
        numbers.reject(); numbers.observe(&v);
        assert_eq!(numbers.get(Number::ChatFont).unwrap().text,"18");
        assert_eq!(numbers.get(Number::BubbleWidth).unwrap().text,"777");
        numbers.submit(Number::ChatFont,18,true);
        numbers.reject();
        assert_eq!(numbers.get(Number::ChatFont).unwrap().text,Number::ChatFont.display(Number::ChatFont.value(&v)));
        assert_eq!(numbers.get(Number::BubbleWidth).unwrap().text,"777");
        let mut external = v.clone(); external.interface.font_size = 24;
        numbers.submit(Number::ChatFont,20,true); numbers.observe(&external); numbers.finish_if_idle(false);
        numbers.get_mut(Number::ChatFont).unwrap().replace_text("25"); numbers.reject();
        assert_eq!(numbers.get(Number::ChatFont).unwrap().text,"25");
        assert_eq!(numbers.get(Number::BubbleWidth).unwrap().text,"777");
    }
}

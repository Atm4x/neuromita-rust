//! Drafts and operation states for the smaller native settings pages.
use super::{settings_state::Edit, state::{Connection,State}};
use crate::desktop_common::{runtime::Command,dataset::{Action as DatasetAction,DatasetView}};
use neuromita::{character::CharacterId, games::chess::{ChessDifficulty,ChessProjection,ChessResult}, presentation::{ChessAction,StandardSettingsEdit as Section}, settings::{AppSettings,HistoryGenerationMode,McpSettings}, updater::check::{NativeUpdateResult,NativeDownloadResult}};
use rune::TextEdit;
use neuromita::{games::{UserGameCommand, seabattle::Orientation}, reminders::{TimeZoneId}};
use crate::desktop_common::runtime::SeaBattleView;
use std::collections::BTreeMap;

#[derive(Clone,Copy,Debug,Eq,PartialEq,Ord,PartialOrd)]
pub(super) enum Number { ChatFont, BubbleWidth, Interval, Quality, ScreenWidth, ScreenHeight, CameraInterval, CameraQuality, CameraWidth, CameraHeight, GameCameraFrames, ToolDepth, Dedup, Results, Content, Window }
impl Number {
    const ALL:[Self;16]=[Self::ChatFont,Self::BubbleWidth,Self::Interval,Self::Quality,Self::ScreenWidth,Self::ScreenHeight,Self::CameraInterval,Self::CameraQuality,Self::CameraWidth,Self::CameraHeight,Self::GameCameraFrames,Self::ToolDepth,Self::Dedup,Self::Results,Self::Content,Self::Window];
    pub fn key(self)->&'static str { match self {Self::ChatFont=>"chat-font",Self::BubbleWidth=>"chat-bubble-width",Self::Interval=>"capture-interval",Self::Quality=>"capture-quality",Self::ScreenWidth=>"capture-screen-width",Self::ScreenHeight=>"capture-screen-height",Self::CameraInterval=>"capture-camera-interval",Self::CameraQuality=>"capture-camera-quality",Self::CameraWidth=>"capture-camera-width",Self::CameraHeight=>"capture-camera-height",Self::GameCameraFrames=>"capture-game-camera-frames",Self::ToolDepth=>"tool-depth",Self::Dedup=>"dedup-threshold",Self::Results=>"rag-results",Self::Content=>"rag-chars",Self::Window=>"rag-window"} }
    fn bounds(self)->(u32,u32,u32) {match self {Self::ChatFont=>(6,96,1),Self::BubbleWidth=>(0,8192,50),Self::Interval|Self::CameraInterval=>(100,60_000,100),Self::Quality|Self::CameraQuality=>(1,100,1),Self::ScreenWidth|Self::ScreenHeight|Self::CameraWidth|Self::CameraHeight=>(2,4096,16),Self::GameCameraFrames=>(1,4,1),Self::ToolDepth=>(1,5,1),Self::Dedup=>(500,1000,10),Self::Results=>(1,8,1),Self::Content=>(64,1200,16),Self::Window=>(1,64,1)}}
    fn value(self,v:&AppSettings)->u32 {match self {Self::ChatFont=>v.interface.font_size.into(),Self::BubbleWidth=>v.interface.chat_presentation.max_bubble_width.into(),Self::Interval=>v.capture.interval_ms,Self::Quality=>v.capture.jpeg_quality.into(),Self::ScreenWidth=>v.capture.screen_size.width.into(),Self::ScreenHeight=>v.capture.screen_size.height.into(),Self::CameraInterval=>v.capture.camera.interval_ms,Self::CameraQuality=>v.capture.camera.jpeg_quality.into(),Self::CameraWidth=>v.capture.camera.size.width.into(),Self::CameraHeight=>v.capture.camera.size.height.into(),Self::GameCameraFrames=>v.capture.game_camera.frames_to_send.into(),Self::ToolDepth=>v.tools.max_depth.into(),Self::Dedup=>v.memory.threshold_per_mille.into(),Self::Results=>v.history_generation.max_results.into(),Self::Content=>v.history_generation.max_content_chars.into(),Self::Window=>v.history_generation.active_messages.into()}}
    fn display(self,n:u32)->String {if matches!(self,Self::Dedup|Self::Interval|Self::CameraInterval) {format!("{}.{:03}",n/1000,n%1000)}else{n.to_string()}}
    fn parse(self,text:&str)->Option<u32> {
        let t=text.trim();
        if !matches!(self,Self::Dedup|Self::Interval|Self::CameraInterval) {return t.parse().ok();}
        let (whole,frac)=t.split_once('.').unwrap_or((t,""));
        if whole.is_empty()||!whole.bytes().all(|b|b.is_ascii_digit())||frac.len()>3||!frac.bytes().all(|b|b.is_ascii_digit()) {return None;}
        whole.parse::<u32>().ok()?.checked_mul(1000)?.checked_add(if frac.is_empty(){0}else{frac.parse::<u32>().ok()?*10u32.pow(3-frac.len() as u32)})
    }
    fn edit(self,v:&AppSettings,n:u32)->Section {match self {
        Self::ChatFont=>Section::InterfaceFontSize(n as u16),
        Self::BubbleWidth=>{let mut p=v.interface.chat_presentation;p.max_bubble_width=n as u16;Section::ChatPresentation(p)},
        Self::Interval|Self::Quality|Self::ScreenWidth|Self::ScreenHeight|Self::CameraInterval|Self::CameraQuality|Self::CameraWidth|Self::CameraHeight|Self::GameCameraFrames=>{
            let mut p=v.capture.clone();match self {
                Self::Interval=>p.interval_ms=n,Self::Quality=>p.jpeg_quality=n as u8,
                Self::ScreenWidth=>p.screen_size.width=n as u16,Self::ScreenHeight=>p.screen_size.height=n as u16,
                Self::CameraInterval=>p.camera.interval_ms=n,Self::CameraQuality=>p.camera.jpeg_quality=n as u8,
                Self::CameraWidth=>p.camera.size.width=n as u16,Self::CameraHeight=>p.camera.size.height=n as u16,
                Self::GameCameraFrames=>p.game_camera.frames_to_send=n as u8,
                _=>unreachable!(),
            }Section::Capture(p)
        },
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

#[derive(Clone, PartialEq, Eq)]
pub(super) struct ChessUi {
    pub character:Option<CharacterId>, pub pending:bool, pub game:Option<Box<ChessProjection>>, pub error:Option<String>,
    pub white:bool,pub difficulty:ChessDifficulty,pub selected:Option<String>,pub promotion:String,
}
impl Default for ChessUi {fn default()->Self{Self{character:None,pending:false,game:None,error:None,white:true,difficulty:ChessDifficulty::Medium,selected:None,promotion:"q".into()}}}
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
        let config=Self::configuration(v);
        if self.base.as_ref()==Some(&config){return;}
        if !self.dirty()||self.candidate()==config{self.load(v)}else{self.conflict=true;}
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

#[derive(Clone, PartialEq, Eq)]
pub(super) struct SeaBattleUi {
    pub character: Option<CharacterId>,
    pub view: Option<SeaBattleView>,
    pub pending: bool,
    pub error: Option<String>,
    pub length: u8,
    pub orientation: Orientation,
    pub auto_reactions: bool,
}
impl Default for SeaBattleUi {
    fn default() -> Self {
        Self { character: None, view: None, pending: false, error: None, length: 4, orientation: Orientation::Horizontal, auto_reactions: true }
    }
}

pub(super) struct DatasetDraft {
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

pub(super) struct DatasetBrowser {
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

#[derive(Default)]
pub(super) struct StandardUi {
    pub numbers:BTreeMap<Number,TextEdit>, last:BTreeMap<Number,u32>,
    pub camera_combo:rune_kit::ComboboxState,
    pub beat_ticket:Option<uuid::Uuid>,
    pub beat_indexing:bool,
    pub beat_cancelling:bool,
    pub beat_view:Option<Result<neuromita::game_link::BeatCacheView,String>>,
    pub beat_progress:Option<neuromita::music::batch::BatchSummary>,
    pub beat_result:Option<Result<neuromita::music::batch::BatchSummary,String>>,
    pub asset_ticket:Option<uuid::Uuid>,
    pub asset_inventory:Option<Result<neuromita::presentation::AssetInventorySummary,String>>,
    pub last_history_mode: Option<HistoryGenerationMode>,
    pub web:WebDraft,
    pub mcp:McpDraft, pub mcp_status:Option<neuromita::mcp::McpStatus>,
    pub chess:ChessUi,
    pub sea_battle: SeaBattleUi,
    pub reminder_zone: TextEdit,
    last_reminder_zone: Option<TimeZoneId>,
    pub checking_update:bool,pub downloading_update:bool,pub update:Option<Result<NativeUpdateResult,String>>,pub download:Option<Result<NativeDownloadResult,String>>,
    pub update_review:Option<NativeDownloadResult>,
    pub update_ticket:Option<uuid::Uuid>,
    pub update_error:Option<String>,
    pub dataset_browser:Option<DatasetBrowser>,
    pub dataset_busy:bool,pub dataset:Option<Result<Box<DatasetView>,String>>,pub dataset_draft:DatasetDraft,pub dataset_clear:bool,pub dataset_export:Option<Result<neuromita::finetune::ExportReport,String>>,
}
impl StandardUi {
    pub fn observe(&mut self,v:&AppSettings){
        for f in Number::ALL {let value=f.value(v);if self.last.insert(f,value)!=Some(value){self.numbers.entry(f).or_insert_with(||TextEdit::new("")).replace_text(f.display(value));}}
        self.mcp.observe(&v.mcp);
        self.web.observe(&v.tools.web);
        if self.last_reminder_zone.as_ref() != Some(&v.reminders.timezone) {
            self.reminder_zone.replace_text(v.reminders.timezone.as_str());
            self.last_reminder_zone = Some(v.reminders.timezone.clone());
        }
        if v.history_generation.mode!=HistoryGenerationMode::Off { self.last_history_mode=Some(v.history_generation.mode); }
    }
    pub fn reload_numbers(&mut self,v:&AppSettings){self.last.clear();self.last_reminder_zone=None;self.observe(v);}
    pub fn interrupted(&mut self,error:&str){
        self.last_history_mode=None;
        self.mcp_status=None;
        self.asset_ticket=None;self.asset_inventory=None;self.camera_combo.close();
        self.beat_ticket=None;self.beat_indexing=false;self.beat_cancelling=false;self.beat_view=None;self.beat_progress=None;self.beat_result=None;
        if self.chess.pending {self.chess.error=Some(error.into());} self.chess.pending=false;
        self.sea_battle = SeaBattleUi::default();
        if self.checking_update {self.update=Some(Err(error.into()));}self.checking_update=false;
        if self.downloading_update {self.download=Some(Err(error.into()));}self.downloading_update=false;
        self.update_review=None;
        if self.update_ticket.take().is_some(){self.update_error=Some(error.into());}
        if self.dataset_busy {self.dataset=Some(Err(error.into()));}self.dataset_busy=false;self.dataset_clear=false;self.dataset_browser=None;
    }
}
impl State {
    pub fn standard_editable(&self)->bool { (self.preview||matches!(self.connection,Connection::Connected(_)))&&!self.settings_locked() }
    pub fn save_standard(&mut self,edit:Section){if self.standard_editable(){self.edit_settings(Edit::Standard(edit));}}
    pub fn beat_cache(&mut self,index:bool){
        if !self.engine_live() || self.standard_ui.beat_ticket.is_some(){return;}
        let ticket=uuid::Uuid::new_v4();
        if self.dispatch(Command::BeatCache(ticket,index)){
            self.standard_ui.beat_ticket=Some(ticket);self.standard_ui.beat_indexing=index;self.standard_ui.beat_cancelling=false;
            if index {self.standard_ui.beat_progress=None;self.standard_ui.beat_result=None;}
        }
    }
    pub fn cancel_beat_index(&mut self){
        if self.standard_ui.beat_indexing&&!self.standard_ui.beat_cancelling {
            if let Some(ticket)=self.standard_ui.beat_ticket {if self.dispatch(Command::CancelBeatIndex(ticket)){self.standard_ui.beat_cancelling=true;}}
        }
    }
    pub fn standard_number(&mut self,f:Number,step:i32){
        if !self.standard_editable(){return;}
        let Some(v)=self.settings.as_ref().map(|s|&s.values)else{return;};
        if (f==Number::ToolDepth&&!v.tools.enabled)||(f==Number::Dedup&&!v.memory.model_add_dedup_enabled)||(matches!(f,Number::Results|Number::Content|Number::Window)&&v.history_generation.mode==HistoryGenerationMode::Off){return;}
        let Some(edit)=self.standard_ui.numbers.get_mut(&f)else{return;};let (min,max,inc)=f.bounds();let old=f.value(v);
        let n=if step==0{f.parse(&edit.text).filter(|n|(min..=max).contains(n))}else{Some((i64::from(old)+i64::from(step)*i64::from(inc)).clamp(i64::from(min),i64::from(max)) as u32)};
        let Some(n)=n else{edit.replace_text(f.display(old));self.error=Some(format!("{}: {}–{}",f.key(),f.display(min),f.display(max)));return;};
        edit.replace_text(f.display(n));let action=f.edit(v,n);self.save_standard(action);
    }
    pub fn inspect_assets(&mut self){
        if !self.engine_live()||self.standard_ui.asset_ticket.is_some(){return;}
        let ticket=uuid::Uuid::new_v4();
        if self.dispatch(Command::InspectAssets(ticket)){self.standard_ui.asset_ticket=Some(ticket);self.standard_ui.asset_inventory=None;}
    }
    pub fn asset_inventory_result(&mut self,ticket:uuid::Uuid,result:Result<neuromita::presentation::AssetInventorySummary,String>)->bool {
        if self.standard_ui.asset_ticket!=Some(ticket){return false;}
        self.standard_ui.asset_ticket=None;self.standard_ui.asset_inventory=Some(result);true
    }
    pub fn save_mcp_draft(&mut self){if !self.standard_editable()||self.standard_ui.mcp.conflict||!self.standard_ui.mcp.dirty(){return;}self.save_standard(Section::Mcp(self.standard_ui.mcp.value()));}
    pub fn save_web_draft(&mut self){
        if !self.standard_editable()||self.standard_ui.web.conflict||!self.standard_ui.web.dirty(){return;}
        let Some(v)=self.settings.as_ref()else{return;};
        match self.standard_ui.web.value(&v.values.tools){Ok(next)=>self.save_standard(Section::Tools(next)),Err(e)=>self.error=Some(e)}
    }
    pub fn save_reminder_zone(&mut self) {
        if !self.standard_editable() { return; }
        let Some(v) = self.settings.as_ref() else { return; };
        let mut next = v.values.reminders.clone();
        match TimeZoneId::parse(&self.standard_ui.reminder_zone.text) {
            Ok(zone) => { next.timezone = zone; self.save_standard(Section::Reminders(next)); }
            Err(error) => self.error = Some(error.to_string()),
        }
    }
    pub fn sea_battle_action(&mut self, command: Option<UserGameCommand>) {
        if !self.engine_live() || self.standard_ui.sea_battle.pending { return; }
        let id = if command.is_none() {
            let Some(selection) = self.selection else { return; };
            selection.character
        } else {
            let Some(id) = self.standard_ui.sea_battle.character else { return; };
            id
        };
        let action = if let Some(command) = command {
            let Some(view) = &self.standard_ui.sea_battle.view else { return; };
            Some((view.key, command))
        } else { None };
        if self.dispatch(Command::SeaBattle(id, action)) {
            let ui = &mut self.standard_ui.sea_battle;
            if ui.character != Some(id) { ui.view = None; }
            ui.character = Some(id);
            ui.pending = true;
            ui.error = None;
        }
    }
    pub fn chess_action(&mut self,action:ChessAction){
        if !self.engine_live()||self.standard_ui.chess.pending{return;}
        if matches!(action,ChessAction::Inspect){let Some(selection)=self.selection else{return;};self.standard_ui.chess.character=Some(selection.character);self.standard_ui.chess.game=None;}
        if self.standard_ui.chess.character.is_none(){return;}
        if self.dispatch(Command::Chess(action)){self.standard_ui.chess.pending=true;self.standard_ui.chess.error=None;self.standard_ui.chess.selected=None;}
    }
    pub fn chess_square(&mut self,square:String){
        let ui=&mut self.standard_ui.chess;if ui.pending{return;}
        let Some(game)=&ui.game else{return;};if !game.player_turn()||game.view.result!=ChessResult::Ongoing{return;}
        if ui.selected.as_ref()==Some(&square){ui.selected=None;return;}
        if let Some(from)=ui.selected.clone(){let prefix=format!("{from}{square}");let promotion=ui.promotion.clone();if game.view.legal_uci.iter().any(|uci|uci==&prefix||uci==&format!("{prefix}{promotion}")){self.chess_action(ChessAction::Move{from,to:square,promotion});return;}}
        if game.view.legal_uci.iter().any(|uci|uci.starts_with(&square)){ui.selected=Some(square);}
    }
    pub fn dataset_active(&self)->Option<&crate::desktop_common::dataset::ActiveDataset>{self.standard_ui.dataset.as_ref()?.as_ref().ok()?.active.as_ref()}
    pub fn dataset_query(&mut self,action:DatasetAction,query:crate::desktop_common::dataset::Query){
        if self.engine_live()&&!self.standard_ui.dataset_busy&&self.dispatch(Command::Dataset(action,query)){
            self.standard_ui.dataset_busy=true;self.standard_ui.dataset_clear=false;
            if let Some(browser)=&mut self.standard_ui.dataset_browser{browser.delete=None;browser.preview=None;}
        }
    }
    pub fn dataset_action(&mut self,action:DatasetAction){let query=self.dataset_active().map(|v|v.query.clone()).unwrap_or_default();self.dataset_query(action,query);}
    pub fn refresh_dataset(&mut self){self.dataset_action(DatasetAction::Refresh);}
    pub fn save_dataset(&mut self){let draft=&self.standard_ui.dataset_draft;if draft.conflict{return;}if let (Some(expected),Ok(next))=(draft.base.clone(),draft.value()){self.dataset_action(DatasetAction::Save{expected,next});}}
    pub fn open_dataset_browser(&mut self){if !self.engine_live()||self.standard_ui.dataset_busy{return;}if let Some(active)=self.dataset_active(){self.standard_ui.dataset_browser=Some(DatasetBrowser::new(&active.query.filters));self.standard_ui.dataset_clear=false;}}
    pub fn inspect_dataset_sample(&mut self,id:neuromita::finetune::SampleId){
        if self.standard_ui.dataset_busy||self.standard_ui.dataset_browser.is_none(){return;}
        let Some(active)=self.dataset_active().filter(|v|v.samples.rows.iter().any(|r|r.id==id))else{return;};
        self.dataset_action(DatasetAction::Inspect{directory:active.directory.clone(),id});
        if self.standard_ui.dataset_busy{if let Some(b)=&mut self.standard_ui.dataset_browser{b.preview=Some(id);}}
    }
    pub fn apply_dataset_filters(&mut self){if let Some(filters)=self.standard_ui.dataset_browser.as_ref().and_then(|b|b.filters().ok()){self.dataset_query(DatasetAction::Refresh,crate::desktop_common::dataset::Query{filters,offset:0});}}
    pub fn export_dataset(&mut self,format:neuromita::finetune::ExportFormat,path:std::path::PathBuf){
        if !self.engine_live()||self.standard_ui.dataset_busy{return;}
        let Some(active)=self.dataset_active()else{return;};
        if self.dispatch(Command::ExportDataset(format,path,active.directory.clone(),active.query.filters.clone())){self.standard_ui.dataset_busy=true;self.standard_ui.dataset_export=None;}
    }
    pub fn update_busy(&self)->bool { let u=&self.standard_ui;u.checking_update||u.downloading_update||u.update_ticket.is_some() }
    pub fn can_install_update(&self)->bool {
        self.engine_live()&&!self.update_busy()&&matches!(self.standard_ui.download,Some(Ok(NativeDownloadResult::Verified{..})))
    }
    pub fn check_update(&mut self){if self.engine_live()&&!self.update_busy()&&self.dispatch(Command::CheckNativeUpdate){self.standard_ui.checking_update=true;self.standard_ui.download=None;self.standard_ui.update_review=None;self.standard_ui.update_error=None;}}
    pub fn download_update(&mut self){if self.engine_live()&&!self.update_busy()&&matches!(self.standard_ui.update,Some(Ok(NativeUpdateResult::Available{..})))&&self.dispatch(Command::DownloadNativeUpdate){self.standard_ui.downloading_update=true;self.standard_ui.download=None;self.standard_ui.update_review=None;self.standard_ui.update_error=None;}}
    pub fn review_update(&mut self){if self.can_install_update(){self.standard_ui.update_review=self.standard_ui.download.as_ref().and_then(|r|r.as_ref().ok()).cloned();self.standard_ui.update_error=None;}}
    pub fn prepare_update(&mut self){
        if !self.can_install_update(){return;}
        let Some(review)=self.standard_ui.update_review.clone() else{return;};
        if self.standard_ui.download.as_ref().and_then(|r|r.as_ref().ok())!=Some(&review){self.standard_ui.update_review=None;return;}
        let ticket=uuid::Uuid::new_v4();
        if self.dispatch(Command::PrepareNativeUpdate(ticket,review)){
            self.standard_ui.update_ticket=Some(ticket);self.standard_ui.update_review=None;self.standard_ui.update_error=None;
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_draft_roundtrip_and_external_mcp_conflict() {
        let v=AppSettings::initial_profile();let mut ui=StandardUi::default();ui.observe(&v);
        assert_eq!(Number::Dedup.parse("0.850"),Some(850));
        assert_eq!(Number::Dedup.parse("0.8501"),None);
        assert_eq!(Number::Interval.parse("5.125"),Some(5125));
        assert_eq!(Number::CameraInterval.parse("60"),Some(60_000));
        assert_eq!(Number::CameraInterval.parse("4294967295.000"),None);
        ui.numbers.get_mut(&Number::Quality).unwrap().replace_text("invalid");ui.reload_numbers(&v);
        assert_eq!(ui.numbers[&Number::Quality].text,Number::Quality.display(Number::Quality.value(&v)));
        ui.mcp.enabled=!ui.mcp.enabled;
        let mut next=v.clone();next.mcp.allow_content=!next.mcp.allow_content;ui.observe(&next);
        assert!(ui.mcp.conflict);ui.mcp.load(&next.mcp);assert!(!ui.mcp.dirty()&&!ui.mcp.conflict);
        ui.web.endpoint.replace_text("https://search.example.org/search");
        ui.web.hosts.replace_text("Docs.Example.org");
        let draft=ui.web.value(&v.tools).unwrap();assert_eq!(draft.web.reader_allowed_hosts,["docs.example.org"]);assert!(!draft.web.enabled);
        ui.web.endpoint.replace_text("http://search.example.org/search");assert!(ui.web.value(&v.tools).is_err());
        next.tools.web.search_endpoint=Some("https://other.example.org/search".into());ui.observe(&next);assert!(ui.web.conflict);
        ui.web.load(&next.tools.web);assert!(!ui.web.dirty()&&!ui.web.conflict);

    }
}

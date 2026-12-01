//! Drafts and operation states for the smaller native settings pages.
use super::{settings_state::Edit, state::{Connection,State}};
use crate::desktop_common::{capture, runtime::{Command,DatasetView}};
use neuromita::{character::CharacterId, games::chess::{ChessDifficulty,ChessProjection,ChessResult}, presentation::{ChessAction,StandardSettingsEdit as Section}, settings::{AppSettings,HistoryGenerationMode,McpSettings}, updater::check::{NativeUpdateResult,NativeDownloadResult}};
use rune::TextEdit;
use std::collections::BTreeMap;

#[derive(Clone,Copy,Debug,Eq,PartialEq,Ord,PartialOrd)]
pub(super) enum Number { Interval, Quality, ToolDepth, Dedup, Results, Content, Window }
impl Number {
    const ALL:[Self;7]=[Self::Interval,Self::Quality,Self::ToolDepth,Self::Dedup,Self::Results,Self::Content,Self::Window];
    pub fn key(self)->&'static str { match self {Self::Interval=>"capture-interval",Self::Quality=>"capture-quality",Self::ToolDepth=>"tool-depth",Self::Dedup=>"dedup-threshold",Self::Results=>"rag-results",Self::Content=>"rag-chars",Self::Window=>"rag-window"} }
    fn bounds(self)->(u32,u32,u32) {match self {Self::Interval=>(100,5000,100),Self::Quality=>(1,100,1),Self::ToolDepth=>(1,5,1),Self::Dedup=>(500,1000,10),Self::Results=>(1,8,1),Self::Content=>(64,1200,16),Self::Window=>(1,64,1)}}
    fn value(self,v:&AppSettings)->u32 {match self {Self::Interval=>v.capture.interval_ms,Self::Quality=>v.capture.jpeg_quality.into(),Self::ToolDepth=>v.tools.max_depth.into(),Self::Dedup=>v.memory.threshold_per_mille.into(),Self::Results=>v.history_generation.max_results.into(),Self::Content=>v.history_generation.max_content_chars.into(),Self::Window=>v.history_generation.active_messages.into()}}
    fn display(self,n:u32)->String {if self==Self::Dedup {format!("{}.{:03}",n/1000,n%1000)}else{n.to_string()}}
    fn parse(self,text:&str)->Option<u32> {
        let t=text.trim();
        if self!=Self::Dedup {return t.parse().ok();}
        let (whole,frac)=t.split_once('.').unwrap_or((t,""));
        if !matches!(whole,"0"|"1")||frac.len()>3||!frac.bytes().all(|b|b.is_ascii_digit()) {return None;}
        Some(whole.parse::<u32>().ok()?*1000+if frac.is_empty(){0}else{frac.parse::<u32>().ok()?*10u32.pow(3-frac.len() as u32)})
    }
    fn edit(self,v:&AppSettings,n:u32)->Section {match self {
        Self::Interval|Self::Quality=>{let mut p=v.capture.clone();if self==Self::Interval{p.interval_ms=n;}else{p.jpeg_quality=n as u8;}Section::Capture(p)},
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

pub(super) struct ChessUi {
    pub character:Option<CharacterId>, pub pending:bool, pub game:Option<Box<ChessProjection>>, pub error:Option<String>,
    pub white:bool,pub difficulty:ChessDifficulty,pub selected:Option<String>,pub promotion:String,
}
impl Default for ChessUi {fn default()->Self{Self{character:None,pending:false,game:None,error:None,white:true,difficulty:ChessDifficulty::Medium,selected:None,promotion:"q".into()}}}
#[derive(Default)]
pub(super) struct StandardUi {
    pub numbers:BTreeMap<Number,TextEdit>, last:BTreeMap<Number,u32>,
    pub mcp:McpDraft, pub mcp_status:Option<neuromita::mcp::McpStatus>,
    pub chess:ChessUi, pub capture:Option<capture::View>,
    pub checking_update:bool,pub downloading_update:bool,pub update:Option<Result<NativeUpdateResult,String>>,pub download:Option<Result<NativeDownloadResult,String>>,
    pub dataset_busy:bool,pub dataset:Option<Result<Option<Box<DatasetView>>,String>>,pub dataset_export:Option<Result<neuromita::finetune::ExportReport,String>>,
}
impl StandardUi {
    pub fn observe(&mut self,v:&AppSettings){
        for f in Number::ALL {let value=f.value(v);if self.last.insert(f,value)!=Some(value){self.numbers.entry(f).or_insert_with(||TextEdit::new("")).replace_text(f.display(value));}}
        self.mcp.observe(&v.mcp);
    }
    pub fn reload_numbers(&mut self,v:&AppSettings){self.last.clear();self.observe(v);}
    pub fn interrupted(&mut self,error:&str){
        self.mcp_status=None;self.capture=None;
        if self.chess.pending {self.chess.error=Some(error.into());} self.chess.pending=false;
        if self.checking_update {self.update=Some(Err(error.into()));}self.checking_update=false;
        if self.downloading_update {self.download=Some(Err(error.into()));}self.downloading_update=false;
        if self.dataset_busy {self.dataset=Some(Err(error.into()));}self.dataset_busy=false;
    }
}
impl State {
    pub fn standard_editable(&self)->bool { (self.preview||matches!(self.connection,Connection::Connected(_)))&&!self.settings_locked() }
    pub fn save_standard(&mut self,edit:Section){if self.standard_editable(){self.edit_settings(Edit::Standard(edit));}}
    pub fn standard_number(&mut self,f:Number,step:i32){
        if !self.standard_editable(){return;}
        let Some(v)=self.settings.as_ref().map(|s|&s.values)else{return;};
        if (f==Number::ToolDepth&&!v.tools.enabled)||(f==Number::Dedup&&!v.memory.model_add_dedup_enabled)||(matches!(f,Number::Results|Number::Content|Number::Window)&&v.history_generation.mode==HistoryGenerationMode::Off){return;}
        let Some(edit)=self.standard_ui.numbers.get_mut(&f)else{return;};let (min,max,inc)=f.bounds();let old=f.value(v);
        let n=if step==0{f.parse(&edit.text).filter(|n|(min..=max).contains(n))}else{Some((i64::from(old)+i64::from(step)*i64::from(inc)).clamp(i64::from(min),i64::from(max)) as u32)};
        let Some(n)=n else{edit.replace_text(f.display(old));self.error=Some(format!("{}: {}–{}",f.key(),f.display(min),f.display(max)));return;};
        edit.replace_text(f.display(n));let action=f.edit(v,n);self.save_standard(action);
    }
    pub fn save_mcp_draft(&mut self){if !self.standard_editable()||self.standard_ui.mcp.conflict||!self.standard_ui.mcp.dirty(){return;}self.save_standard(Section::Mcp(self.standard_ui.mcp.value()));}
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
    pub fn capture_action(&mut self,action:capture::Action){if !self.engine_live(){return;}if let Some(origin)=self.origin(){self.dispatch(Command::Capture(origin,action));}}
    pub fn refresh_dataset(&mut self){if self.engine_live()&&!self.standard_ui.dataset_busy&&self.dispatch(Command::RefreshDataset){self.standard_ui.dataset_busy=true;}}
    pub fn export_dataset(&mut self,format:neuromita::finetune::ExportFormat,path:std::path::PathBuf){if self.engine_live()&&!self.standard_ui.dataset_busy&&matches!(self.standard_ui.dataset,Some(Ok(Some(_))))&&self.dispatch(Command::ExportDataset(format,path)){self.standard_ui.dataset_busy=true;self.standard_ui.dataset_export=None;}}
    pub fn check_update(&mut self){if self.engine_live()&&!self.standard_ui.checking_update&&!self.standard_ui.downloading_update&&self.dispatch(Command::CheckNativeUpdate){self.standard_ui.checking_update=true;self.standard_ui.download=None;}}
    pub fn download_update(&mut self){if self.engine_live()&&!self.standard_ui.checking_update&&!self.standard_ui.downloading_update&&matches!(self.standard_ui.update,Some(Ok(NativeUpdateResult::Available{..})))&&self.dispatch(Command::DownloadNativeUpdate){self.standard_ui.downloading_update=true;self.standard_ui.download=None;}}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_draft_roundtrip_and_external_mcp_conflict() {
        let v=AppSettings::initial_profile();let mut ui=StandardUi::default();ui.observe(&v);
        assert_eq!(Number::Dedup.parse("0.850"),Some(850));
        assert_eq!(Number::Dedup.parse("0.8501"),None);
        ui.numbers.get_mut(&Number::Quality).unwrap().replace_text("invalid");ui.reload_numbers(&v);
        assert_eq!(ui.numbers[&Number::Quality].text,Number::Quality.display(Number::Quality.value(&v)));
        ui.mcp.enabled=!ui.mcp.enabled;
        let mut next=v.clone();next.mcp.allow_content=!next.mcp.allow_content;ui.observe(&next);
        assert!(ui.mcp.conflict);ui.mcp.load(&next.mcp);assert!(!ui.mcp.dirty()&&!ui.mcp.conflict);
    }
}

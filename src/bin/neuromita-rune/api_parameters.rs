//! Schema-driven preset form and the PyQt field/JSON definition editor.
use super::{file_work::FileWork, settings_kit as sk, state::{Page, State}, settings_state::Tab, strings as tr, theme::*};
use neuromita::{generation::parameter_schema::{self as ps, Document, Schema, Kind, Dialect, Localized, MAX_SCHEMA_BYTES}, presentation::PresetView};
use rune::{El, TextEdit, TextStyle, ScrollSpec, FileDialogOptions, col, row, el, text_input};
use rune_kit::headless::{SelectOption, SelectState};
use serde_json::json;
use std::{collections::BTreeMap, io::Read, path::PathBuf};

fn text(s: &State, ru: &str, en: &str) -> String { if s.locale.as_str()=="ru" { ru.into() } else { en.into() } }
fn localized(s: &State, l: &Localized, fallback: &str) -> String { let v=l.text(s.locale.as_str()); if v.is_empty() { fallback.into() } else { v.into() } }

#[derive(Default)]
pub(super) struct ParametersDraft {
    base: Option<Document>,
    automatic_model: Option<String>,
    fields: BTreeMap<String,TextEdit>,
    pub open: Option<String>,
    pub dialog: Option<SchemaDialog>,
    file_epoch: u64,
    file_work: Option<(SchemaIntent, FileWork<SchemaReceipt>)>,
}
impl ParametersDraft {
    pub(super) fn file_pending(&self) -> bool { self.file_work.is_some() }
    pub fn from_record(record: &PresetView) -> Option<Document> {
        if let Some(d)=&record.parameters { return Some(d.clone()); }
        let mut d=ps::for_model(record.template_id,&record.model)?;
        if record.template_id=="gemini" && record.advanced_values.contains_key("thinking_level") && !d.values.contains_key("thinking_level") {
            d=ps::for_provider(record.template_id)?;
        }
        // Existing native options were already explicit; the recommendation must not silently change transport capabilities.
        d.schema.supports=ps::Supports::default();
        d.enabled.clear();
        for (id,value,on) in [("temperature",serde_json::from_str(&record.temperature.to_string()).unwrap_or(json!(1.0)),record.send_temperature),("max_tokens",json!(record.max_output_tokens),record.send_max_output_tokens)] {
            if d.values.contains_key(id) { d.values.insert(id.into(),value); if on { d.enabled.insert(id.into()); } }
        }
        for (id,value) in &record.advanced_values {
            if let Some(f)=d.schema.fields.iter_mut().find(|f| f.id==*id) {
                let value=f.parse_text(value);
                if *id=="thinking_level" && let Some(choices)=&mut f.choices && !choices.contains(&value) { choices.insert(0,value.clone()); }
                d.values.insert((*id).into(),value); d.enabled.insert((*id).into());
            }
        }
        Some(d)
    }
    pub fn load(&mut self, document: Option<Document>) {
        self.fields=document.as_ref().map(|d| d.schema.fields.iter().map(|f|(f.id.clone(),TextEdit::new(f.display(d.value(f))))).collect()).unwrap_or_default();
        self.base=document; self.automatic_model=None; self.close_popups();
    }
    pub fn load_defaults(&mut self, provider:&str, model:&str) {
        self.load(ps::for_model(provider,model));
        if provider=="gemini" {self.automatic_model=Some(model.trim().into());}
    }
    pub fn model_changed(&mut self, provider:&str, model:&str) {
        let Some(old)=self.automatic_model.as_ref() else{return;};
        if old==model.trim(){return;}
        if self.document()==ps::for_model(provider,old) {self.load_defaults(provider,model);}
        else{self.automatic_model=None;}
    }
    pub fn close_popups(&mut self) { self.open=None; self.dialog=None; self.file_epoch=self.file_epoch.wrapping_add(1); }
    pub fn document(&self) -> Option<Document> {
        let mut d=self.base.clone()?;
        for f in &d.schema.fields { d.values.insert(f.id.clone(),f.parse_text(&self.fields[&f.id].text)); }
        Some(d)
    }
    pub fn edit(&self) -> Result<Document,&'static str> {
        let d=self.document().ok_or("schema")?; d.compile(d.schema.dialect).map_err(|_|"parameter schema")?; Ok(d)
    }
    pub fn dirty(&self, record: &PresetView) -> bool {
        self.document()!=Self::from_record(record)
    }
    pub fn replace(&mut self, schema: Schema) -> Result<(),String> {
        let mut d=self.document().ok_or("No active parameter schema")?;
        schema.validate(d.schema.dialect).map_err(|e|e.to_string())?;
        d.change_schema(schema); self.load(Some(d)); Ok(())
    }
    fn toggle(&mut self,id: &str) {
        if let Some(d)=&mut self.base {
            if !d.enabled.remove(id) {
                if let Some(g)=d.schema.fields.iter().find(|f|f.id==id).and_then(|f|f.exclusive_group.as_ref()) {
                    for f in &d.schema.fields { if f.exclusive_group.as_ref()==Some(g) { d.enabled.remove(&f.id); } }
                }
                d.enabled.insert(id.into());
            }
            if self.open.as_ref().is_some_and(|open| !d.enabled.contains(open)) { self.open = None; }
        }
    }
    fn open_editor(&mut self,locale: &str) {
        if let Some(d)=self.document() { self.close_popups(); self.dialog=Some(SchemaDialog::new(d.schema,locale)); }
    }
    fn apply_editor(&mut self) {
        let Some(dialog)=&mut self.dialog else { return; };
        match dialog.definition() {
            Ok(schema) => { if let Err(e)=self.replace(schema) { if let Some(d)=&mut self.dialog { d.error=Some(e); } } }
            Err(e) => dialog.error=Some(e),
        }
    }
}

#[derive(Clone, PartialEq)]
struct SchemaIntent {
    epoch: u64,
    selected: Option<neuromita::generation::PresetId>,
    provider: String,
    model: String,
    base: Document,
    raw_fields: BTreeMap<String, String>,
}

impl SchemaIntent {
    fn capture(s: &State) -> Option<Self> {
        let ui = &s.api_ui;
        let draft = &ui.parameters;
        if s.page != Page::Settings || s.settings_ui.tab != Tab::Section(neuromita::settings::SettingsArea::Api)
            || !ui.generation || ui.busy() || draft.dialog.is_some() || draft.file_work.is_some() { return None; }
        Some(Self { epoch: draft.file_epoch, selected: ui.selected, provider: ui.template.clone(),
            model: ui.field(super::api_state::Field::Model).text.clone(),
            base: draft.base.clone()?, raw_fields: draft.fields.iter().map(|(id, edit)| (id.clone(), edit.text.clone())).collect() })
    }

    fn current(&self, s: &State) -> bool {
        let ui = &s.api_ui;
        let draft = &ui.parameters;
        s.page == Page::Settings && s.settings_ui.tab == Tab::Section(neuromita::settings::SettingsArea::Api)
            && ui.generation && !ui.busy() && draft.dialog.is_none() && draft.file_epoch == self.epoch
            && ui.selected == self.selected && ui.template == self.provider
            && ui.field(super::api_state::Field::Model).text == self.model
            && draft.fields.len() == self.raw_fields.len()
            && draft.fields.iter().all(|(id, edit)| self.raw_fields.get(id) == Some(&edit.text))
            && draft.base.as_ref() == Some(&self.base)
    }
}

#[derive(Clone, Copy)]
enum SchemaFileKind { Import, Export }
enum SchemaReceipt { Imported(Schema), Exported }

fn read_schema(path: PathBuf, dialect: Dialect) -> Result<Schema, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(|e| e.to_string())?.take((MAX_SCHEMA_BYTES + 1) as u64)
        .read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Schema::read(&bytes, dialect).map_err(|e| e.to_string())
}

fn write_schema(path: PathBuf, schema: Schema) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&schema).map_err(|e| e.to_string())?;
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

fn start_schema_file(s: &mut State, tx: &mut rune::Tx, intent: SchemaIntent, result: rune::FileDialogResult, kind: SchemaFileKind) {
    if !intent.current(s) || s.api_ui.parameters.file_work.is_some() { tx.live_only(); return; }
    let path = match result {
        Ok(Some(path)) => path,
        Ok(None) => { tx.live_only(); return; }
        Err(error) => { s.api_ui.error = Some(error.to_string()); return; }
    };
    let schema = intent.base.schema.clone();
    let work = FileWork::spawn("neuromita-schema-file", s.resource_handle(), move || match kind {
        SchemaFileKind::Import => read_schema(path, schema.dialect).map(SchemaReceipt::Imported),
        SchemaFileKind::Export => write_schema(path, schema).map(|()| SchemaReceipt::Exported),
    });
    match work {
        Ok(work) => { s.api_ui.parameters.file_work = Some((intent, work)); s.api_ui.error = None; tx.request_poll(); }
        Err(error) => s.api_ui.error = Some(error),
    }
}

impl State {
    pub(super) fn poll_schema_file(&mut self) -> bool {
        let Some(receipt) = self.api_ui.parameters.file_work.as_ref().and_then(|(_, work)| work.poll()) else { return false; };
        let (intent, _) = self.api_ui.parameters.file_work.take().expect("polled schema file");
        let visible = self.page == Page::Settings
            && self.settings_ui.tab == Tab::Section(neuromita::settings::SettingsArea::Api)
            && self.api_ui.generation && !self.onboarding.requires_consent && !self.onboarding.requires_guide;
        if intent.current(self) {
            self.api_ui.error = match receipt {
                Ok(SchemaReceipt::Imported(schema)) => self.api_ui.parameters.replace(schema).err(),
                Ok(SchemaReceipt::Exported) => None,
                Err(error) => Some(error),
            };
        }
        visible
    }
}

pub(super) fn toolbar(s: &State, enabled: bool) -> El {
    let enabled=enabled && s.api_ui.parameters.base.is_some();
    let files_enabled=enabled && !s.api_ui.parameters.file_pending();
    row().gap(10.0).items_center()
        .child(sk::button_enabled("api-import",s.t(tr::api_import()),Some('\u{f56f}'),false,files_enabled, |visual| visual.h(40.0)).on_press(|s: &mut State,tx: &mut rune::Tx| {
            let Some(intent) = SchemaIntent::capture(s) else { tx.live_only(); return; };
            tx.open_file(FileDialogOptions { title:s.t(tr::api_import()),..Default::default() }.filter("JSON",&["json"]),move |s: &mut State,result,tx| start_schema_file(s,tx,intent,result,SchemaFileKind::Import));
        }).build())
        .child(sk::button_enabled("api-export",s.t(tr::api_export()),Some('\u{f56e}'),false,files_enabled, |visual| visual.h(40.0)).on_press(|s: &mut State,tx: &mut rune::Tx| {
            let Some(intent) = SchemaIntent::capture(s) else { tx.live_only(); return; };
            tx.save_file(FileDialogOptions { title:s.t(tr::api_export()),file_name:Some(format!("{}.json",intent.base.schema.id)),..Default::default() }.filter("JSON",&["json"]),move |s: &mut State,result,tx| start_schema_file(s,tx,intent,result,SchemaFileKind::Export));
        }).build())
        .child(sk::button_enabled("api-customize",s.t(tr::api_customize()),Some('\u{f1de}'),false,enabled, |visual| visual.h(40.0)).on_press(|s: &mut State| { let locale=s.locale.as_str().to_owned(); s.api_ui.parameters.open_editor(&locale); }).build())
}

fn check(key: &str, on: bool, enabled: bool, title: String, action: impl Fn(&mut State) + 'static) -> El {
    let visual = el().key(key).size(18.0,18.0).radius(4.0).center().fill(c(if on && enabled { ACCENT } else { SETTINGS_FIELD })).border(1.0,c(SETTINGS_FIELD_BORDER)).opacity(if enabled {1.0} else {0.55}).children(on.then(||sk::glyph('\u{f00c}',11.0,if enabled {TEXT} else {MUTED})));
    rune_kit::headless::Checkbox::new(on, visual).label(title).disabled(!enabled).on_toggle(action).build()
}
pub(super) fn form(s: &State, enabled: bool, layer: &mut Vec<El>) -> El {
    let draft=&s.api_ui.parameters;
    let Some(d)=&draft.base else { return col(); };
    let mut body=col().w_full().gap(0.0);
    let note=d.schema.description.text(s.locale.as_str());
    if !note.is_empty() { body=body.child(sk::hint(note.to_owned())); }
    if let Some(error)=draft.document().and_then(|d|d.compile(d.schema.dialect).err()) { body=body.child(label(error.to_string(),12.0,400.0,DANGER).wrap()); }
    for f in &d.schema.fields {
        let id=f.id.clone(); let title=localized(s,&f.title,&id); let key=format!("api-param-{id}"); let on=d.enabled.contains(&id); let active=enabled&&on;
        let edit=&draft.fields[&id];
        let control=if let Some(choices)=&f.choices {
            let trigger=sk::field_trigger(s,&key,edit.text.clone(),None).h(40.0).opacity(if active {1.0}else{0.65});
            let options=choices.iter().enumerate().map(|(i,v)| SelectOption::new(i.to_string(),f.display(v))).collect::<Vec<_>>();
            let current=options.iter().find(|o| o.label()==edit.text).map(|o|o.id().to_owned());
            let selected=s.api_ui.selected;
            let epoch=draft.file_epoch;
            let select=sk::form_select(&format!("api-choice-{id}"),trigger,title.clone(),current.as_deref(),options,active,180.0)
                .current_label(Some(edit.text.clone())).open(draft.open.as_ref()==Some(&id))
                .on_toggle({let id=id.clone();move |s:&mut State| {
                    let busy=s.api_ui.busy();
                    let draft=&mut s.api_ui.parameters;
                    if s.api_ui.selected==selected && !busy && draft.file_epoch==epoch && draft.base.as_ref().is_some_and(|d| d.enabled.contains(&id)) { draft.open=(draft.open.as_ref()!=Some(&id)).then(||id.clone()); }
                }})
                .on_close({let id=id.clone();move |s:&mut State| {let draft=&mut s.api_ui.parameters;if draft.file_epoch==epoch && draft.open.as_ref()==Some(&id){draft.open=None;}}})
                .on_choose({let id=id.clone();move |s:&mut State,option,_| {
                    let busy=s.api_ui.busy();
                    let draft=&mut s.api_ui.parameters;
                    if busy || s.api_ui.selected!=selected || draft.file_epoch!=epoch || draft.open.as_ref()!=Some(&id) {return;}
                    let value=draft.base.as_ref().and_then(|d|d.schema.fields.iter().find(|f| f.id==id && d.enabled.contains(&id)))
                        .and_then(|f|f.choices.as_ref()?.get(option.parse::<usize>().ok()?).map(|v|f.display(v)));
                    if let Some(value)=value && let Some(edit)=draft.fields.get_mut(&id){edit.replace_text(value);draft.open=None;}
                }});
            select.build(layer)
        } else if f.kind==Kind::Boolean {
            let checked=edit.text=="true"; let id=id.clone();
            row().w_full().h(40.0).gap(8.0).items_center().child(check(&key,checked,active,title.clone(),move |s: &mut State|s.api_ui.parameters.fields.get_mut(&id).unwrap().replace_text(if checked {"false"}else{"true"}))).child(label(s.t(tr::settings_on()),12.0,400.0,if active {TEXT}else{MUTED}))
        } else {
            let id=id.clone(); sk::line_edit(edit,&key,&title,f.display(&f.default),active,move |s: &mut State|s.api_ui.parameters.fields.get_mut(&id).unwrap())
        };
        let toggle=check(&format!("api-send-{id}"),on,enabled,s.t(tr::api_send_parameter()),{let id=id.clone();move |s: &mut State|s.api_ui.parameters.toggle(&id)});
        body=body.child(row().key(format!("api-parameter-{id}")).w_full().min_h(60.0).py(10.0).gap(16.0).items_center()
            .child(col().grow(1.0).min_w(0.0).gap(4.0).child(row().gap(8.0).items_center().child(sk::ink(title).wrap()).child(label(f.path.last().unwrap().clone(),11.0,400.0,MUTED).wrap())).child(sk::hint(localized(s,&f.description,""))))
            .child(toggle).child(col().w(180.0).min_w(0.0).child(control)));
    }
    for (i,(title,key,on)) in [(text(s,"Нативная JSON-схема","Native JSON schema"),"structured_output",d.structured()),(text(s,"Нативные инструменты","Native tools"),"tools_native",d.native_tools()),(text(s,"Поддержка стриминга","Streaming support"),"streaming",d.streaming())].into_iter().enumerate() {
        body=body.child(row().w_full().min_h(50.0).gap(16.0).items_center().child(col().grow(1.0).min_w(0.0).child(sk::ink(title.clone()).wrap()).child(sk::hint(key)))
            .child(col().w(180.0).child(row().gap(8.0).items_center().child(check(&format!("api-support-{key}"),on,enabled,title,move |s: &mut State| { if let Some(d)=&mut s.api_ui.parameters.base { match i {0=>d.support_overrides.structured_output=Some(!on),1=>d.support_overrides.tools_native=Some(!on),_=>d.support_overrides.streaming=Some(!on)} } })).child(sk::hint(text(s,"Поддерживается","Supported"))))));
    }
    body
}

#[derive(Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
enum Editor { Title, Path, Default, Minimum, Maximum, Choices, Description }
const EDITORS: [Editor;7]=[Editor::Title,Editor::Path,Editor::Default,Editor::Minimum,Editor::Maximum,Editor::Choices,Editor::Description];
const KINDS: [Kind;6]=[Kind::Number,Kind::Integer,Kind::Boolean,Kind::String,Kind::Array,Kind::Object];
fn kind_name(k: Kind)->String { serde_json::to_value(k).unwrap().as_str().unwrap().into() }
pub(super) struct SchemaDialog {
    schema: Schema,
    selected: Option<usize>,
    fields: BTreeMap<Editor,TextEdit>,
    kind: Kind,
    kind_select: SelectState,
    json_tab: bool,
    json: TextEdit,
    error: Option<String>,
    locale: String,
}
impl SchemaDialog {
    #[cfg(test)]
    pub(crate) fn selected_index(&self) -> Option<usize> { self.selected }

    fn new(schema: Schema,locale: &str) -> Self {
        let mut d=Self { schema,selected:None,fields:EDITORS.into_iter().map(|f|(f,TextEdit::new(""))).collect(),kind:Kind::Number,kind_select:Default::default(),json_tab:false,json:TextEdit::new(""),error:None,locale:locale.into() };
        d.load(0); d
    }
    fn load(&mut self,i:usize) {
        self.selected=(!self.schema.fields.is_empty()).then(||i.min(self.schema.fields.len()-1)); self.kind_select.close();
        let Some(f)=self.selected.map(|i|&self.schema.fields[i]) else {return;}; self.kind=f.kind;
        let path=if self.schema.dialect==Dialect::GeminiGenerateContent { &f.path[1..] } else { &f.path[..] };
        for (k,v) in [(Editor::Title,if f.title.text(&self.locale).is_empty(){f.id.clone()}else{f.title.text(&self.locale).into()}),(Editor::Path,path.join(".")),(Editor::Default,f.display(&f.default)),(Editor::Minimum,f.minimum.map(|v|v.to_string()).unwrap_or_default()),(Editor::Maximum,f.maximum.map(|v|v.to_string()).unwrap_or_default()),(Editor::Choices,f.choices.as_ref().map(|v|serde_json::to_string(v).unwrap()).unwrap_or_default()),(Editor::Description,f.description.text(&self.locale).into())] { self.fields.get_mut(&k).unwrap().replace_text(v); }
    }
    fn commit(&mut self)->Result<(),String> {
        let Some(i)=self.selected else {return Ok(());};
        let mut f=self.schema.fields[i].clone(); let get=|k|self.fields[&k].text.as_str();
        for (value,new) in [(&mut f.title,get(Editor::Title)),(&mut f.description,get(Editor::Description))] {
            if value.text(&self.locale)!=new { let mut m=match value { Localized::Translations(m)=>m.clone(),Localized::Plain(s)=>BTreeMap::from([("en".into(),s.clone())]) }; m.insert(self.locale.clone(),new.into()); *value=Localized::Translations(m); }
        }
        f.kind=self.kind; f.path=get(Editor::Path).split('.').map(|s|s.trim().into()).collect();
        if self.schema.dialect==Dialect::GeminiGenerateContent && f.path.first().is_none_or(|s|s!="generationConfig") {f.path.insert(0,"generationConfig".into());}
        f.default=if f.kind==Kind::String {json!(get(Editor::Default))}else{serde_json::from_str(get(Editor::Default)).map_err(|e|e.to_string())?};
        let numeric=matches!(f.kind,Kind::Number|Kind::Integer);
        let bound=|k| -> Result<Option<f64>,String> { let s=get(k).trim(); if !numeric||s.is_empty(){Ok(None)}else{s.parse::<f64>().map(Some).map_err(|e|e.to_string())} };
        f.minimum=bound(Editor::Minimum)?; f.maximum=bound(Editor::Maximum)?;
        if !numeric {f.special_values.clear();} if !matches!(f.kind,Kind::String|Kind::Array){f.min_length=None;f.max_length=None;}
        f.choices=if get(Editor::Choices).trim().is_empty(){None}else{Some(serde_json::from_str(get(Editor::Choices)).map_err(|e|e.to_string())?)};
        self.schema.fields[i]=f; Ok(())
    }
    fn select(&mut self,i:usize) { match self.commit(){Ok(())=>{self.error=None;self.load(i)},Err(e)=>self.error=Some(e)} }
    fn add(&mut self) { if let Err(e)=self.commit(){self.error=Some(e);return;} let id=(1..).map(|i|format!("parameter_{i}")).find(|id|!self.schema.fields.iter().any(|f|&f.id==id)).unwrap(); let mut path=vec![id.clone()];if self.schema.dialect==Dialect::GeminiGenerateContent{path.insert(0,"generationConfig".into());} self.schema.fields.push(serde_json::from_value(json!({"id":id,"path":path,"type":"number","default":1.0})).unwrap()); self.load(self.schema.fields.len()-1); self.error=None; }
    fn remove(&mut self) {if let Some(i)=self.selected {self.schema.fields.remove(i); self.load(i); self.error=None;}}
    fn definition(&mut self)->Result<Schema,String> { if self.json_tab {Schema::read(self.json.text.as_bytes(),self.schema.dialect).map_err(|e|e.to_string())}else{self.commit()?;self.schema.validate(self.schema.dialect).map_err(|e|e.to_string())?;Ok(self.schema.clone())} }
    fn tab(&mut self,json_tab:bool) { if self.json_tab==json_tab{return;} match self.definition(){Ok(schema)=>{self.kind_select.close();self.schema=schema;self.json_tab=json_tab;self.error=None;if json_tab{self.json.replace_text(serde_json::to_string_pretty(&self.schema).unwrap());}else{self.load(0);}},Err(e)=>self.error=Some(e)} }
}
fn area<S:'static>(edit:&TextEdit,key:&str,title:&str,height:f32,access:impl for<'a> Fn(&'a mut S)->&'a mut TextEdit+'static)->El {
    col().w_full().h(height).shrink().min_h(0.0).radius(8.0).fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_BORDER)).padding(8.0).scroll(ScrollSpec::default())
        .child(text_input(edit,TextStyle::new(12.0,400.0).lh(18.0)).key(key).label(title).w_full().min_h(24.0).wrap_anywhere().color(c(TEXT)).on_edit(access))
}
pub(super) fn dialog(s:&State,layer:&mut Vec<El>) {
    let Some(d)=&s.api_ui.parameters.dialog else{return;}; let mut popups=Vec::new();
    use rune_kit::headless::{TabActivation, TabItem, Tabs};
    let tabs = Tabs::new("api-schema-navigation")
        .label(text(s,"Редактор схемы","Schema editor"))
        .activation(TabActivation::Manual).selected(usize::from(d.json_tab))
        .tablist(row().w_full().gap(4.0))
        .tabs([(false,text(s,"Параметры","Parameters")),(true,"JSON".into())].into_iter().map(|(json,title)| {
            let key = if json { "api-schema-tab-json" } else { "api-schema-tab-fields" };
            let trigger = row().key(key).h(38.0).px(18.0).items_center().radius(8.0)
                .focus_ring(2.0, 1.0, c(ACCENT)).fill(c(if d.json_tab==json { SETTINGS_BUTTON } else { SETTINGS_FIELD }))
                .child(sk::ink(title.clone()));
            let item = TabItem::new(key,title).trigger(trigger);
            if d.json_tab==json { item.controls("api-schema-tab-panel") } else { item }
        }))
        .on_select(|s:&mut State,_,key| {
            if let Some(dialog)=&mut s.api_ui.parameters.dialog { dialog.tab(key=="api-schema-tab-json"); }
        }).build_tablist();
    let content=if d.json_tab {area(&d.json,"api-schema-json","JSON",440.0,|s:&mut State|&mut s.api_ui.parameters.dialog.as_mut().unwrap().json)}else{
        let mut sidebar=col().w(244.0).gap(8.0).shrink();
        let epoch = s.navigation_epoch();
        let file_epoch = s.api_ui.parameters.file_epoch;
        let preset = s.api_ui.selected;
        let fields = col().w_full().gap(2.0).children(d.schema.fields.iter().enumerate().map(|(i,f)| {
            let id = f.id.clone();
            let title = localized(s,&f.title,&f.id);
            let visual = row().key(format!("api-schema-field-{i}")).w_full().min_h(32.0).px(8.0)
                .items_center().radius(5.0).fill(c(if d.selected==Some(i){ACCENT_SOFT}else{SETTINGS_FIELD}))
                .child(label(title.clone(),12.0,400.0,TEXT).wrap());
            rune_kit::headless::Button::new(visual).label(title).on_press(move |s:&mut State| {
                if !s.api_scope(epoch) || !s.api_ui.generation || s.api_ui.selected != preset || s.api_ui.parameters.file_epoch != file_epoch { return; }
                if let Some(d) = &mut s.api_ui.parameters.dialog && !d.json_tab && d.schema.fields.get(i).is_some_and(|f| f.id == id) { d.select(i); }
            }).build()
        }));
        sidebar=sidebar.child(col().w_full().h(350.0).shrink().min_h(80.0).border(1.0,c(SETTINGS_BORDER)).radius(8.0).padding(5.0).scroll(ScrollSpec::default()).child(fields)).child(row().gap(6.0).child(sk::button("api-schema-add",text(s,"Добавить параметр","Add parameter"),Some('\u{f067}'),false, std::convert::identity).on_press(|s:&mut State|s.api_ui.parameters.dialog.as_mut().unwrap().add()).build()).child(sk::button_enabled("api-schema-remove",text(s,"Удалить","Remove"),None,false,d.selected.is_some(), std::convert::identity).on_press(|s:&mut State|s.api_ui.parameters.dialog.as_mut().unwrap().remove()).build()));
        let mut editor=col().grow(1.0).min_w(0.0).gap(12.0);
        if d.selected.is_some() {
            for (field,title,key) in [(Editor::Title,text(s,"Название","Name"),"title"),(Editor::Path,text(s,"Ключ параметра","Parameter key"),"path"),(Editor::Default,text(s,"Значение по умолчанию","Default value"),"default"),(Editor::Minimum,text(s,"Минимум","Minimum"),"minimum"),(Editor::Maximum,text(s,"Максимум","Maximum"),"maximum"),(Editor::Choices,text(s,"Допустимые значения (JSON)","Allowed values (JSON)"),"choices"),(Editor::Description,text(s,"Описание","Description"),"description")] {
                if field==Editor::Default {
                    let title=text(s,"Тип значения","Value type");
                    let current=kind_name(d.kind);
                    let options=KINDS.into_iter().map(|kind| {let name=kind_name(kind); SelectOption::new(name.clone(),name)});
                    let epoch=s.api_ui.parameters.file_epoch;
                    let selected=d.selected;
                    let select=sk::form_select("api-schema-kind",sk::field_trigger(s,"api-schema-kind",current.clone(),None),title.clone(),Some(&current),options,true,180.0)
                        .open(d.kind_select.is_open())
                        .on_toggle(move |s:&mut State| {if s.api_ui.parameters.file_epoch==epoch && let Some(d)=&mut s.api_ui.parameters.dialog && d.selected==selected {d.kind_select.toggle();}})
                        .on_close(move |s:&mut State| {if s.api_ui.parameters.file_epoch==epoch && let Some(d)=&mut s.api_ui.parameters.dialog && d.selected==selected {d.kind_select.close();}})
                        .on_choose(move |s:&mut State,id,_| {if s.api_ui.parameters.file_epoch==epoch && let Some(d)=&mut s.api_ui.parameters.dialog && d.selected==selected && d.kind_select.is_open() && let Some(kind)=KINDS.into_iter().find(|kind|kind_name(*kind)==id) {d.kind=kind;d.kind_select.close();}});
                    editor=editor.child(row().w_full().gap(10.0).items_center().child(sk::ink(title).w(148.0).wrap()).child(col().grow(1.0).min_w(0.0).child(select.build(&mut popups))));
                }
                let enabled=!matches!(field,Editor::Minimum|Editor::Maximum)||matches!(d.kind,Kind::Number|Kind::Integer);
                let input=if field==Editor::Description{area(&d.fields[&field],"api-schema-description",&title,86.0,move|s:&mut State|s.api_ui.parameters.dialog.as_mut().unwrap().fields.get_mut(&field).unwrap())}else{sk::line_edit(&d.fields[&field],&format!("api-schema-{key}"),&title,String::new(),enabled,move|s:&mut State|s.api_ui.parameters.dialog.as_mut().unwrap().fields.get_mut(&field).unwrap())};
                editor=editor.child(row().w_full().gap(10.0).items_center().child(sk::ink(title).w(148.0).wrap()).child(col().grow(1.0).min_w(0.0).child(input)));
            }
        }
        row().w_full().gap(16.0).items_start().child(sidebar).child(editor)
    };
    let title=s.t(tr::api_customize());
    let panel=col().key("api-schema-dialog").role("dialog").label(&title).w_full().max_w(820.0).min_h(0.0).shrink().radius(12.0).fill(c(BACKGROUND)).border(1.0,c(SETTINGS_BORDER)).padding(18.0).gap(12.0)
        .child(label(title,18.0,600.0,TEXT)).child(sk::hint(text(s,"Формат параметров определяется подключением. Здесь можно добавлять и изменять поля только этого пресета.","The connection determines the parameter format. Add and edit fields for this preset here.")))
        .child(tabs).child(col().key("api-schema-tab-panel").role("tabpanel").labelled_by(if d.json_tab { "api-schema-tab-json" } else { "api-schema-tab-fields" }).w_full().min_h(0.0).shrink().scroll(ScrollSpec::default()).child(content)).children(d.error.as_ref().map(|e|label(e.clone(),12.0,400.0,DANGER).wrap()))
        .child(row().gap(10.0).child(spacer()).child(sk::button("api-schema-cancel",s.t(tr::api_cancel()),None,false, std::convert::identity).on_press(|s:&mut State|s.api_ui.parameters.dialog=None).build()).child(sk::button("api-schema-save",s.t(tr::api_save()),None,true, std::convert::identity).on_press(|s:&mut State|s.api_ui.parameters.apply_editor()).build()))
        .modal(false,|s:&mut State|s.api_ui.parameters.dialog=None);
    layer.push(el().absolute(0.0,0.0).w_full().h_full().fill(sk::form_kit().c.scrim).a11y_hidden()); layer.push(col().absolute(0.0,0.0).w_full().h_full().padding(16.0).center().child(panel));layer.extend(popups);
}

#[cfg(test)]
mod file_tests {
    use super::*;
    use std::time::{Duration, Instant};

    struct TempFile(PathBuf);
    impl Drop for TempFile { fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); } }
    fn input(bytes: &[u8]) -> TempFile {
        let path = std::env::temp_dir().join(format!("neuromita-schema-{}.json", uuid::Uuid::new_v4()));
        std::fs::write(&path, bytes).unwrap(); TempFile(path)
    }
    fn fixture() -> State {
        let mut s = State::fixture();
        s.navigate(Page::Settings);
        s.select_settings_tab(Tab::Section(neuromita::settings::SettingsArea::Api));
        s.api_ui.selected = Some(neuromita::generation::PresetId(1));
        s.api_ui.template = "ollama".into();
        s.api_ui.generation = true;
        s.api_ui.parameters.load(ps::for_model("ollama", "fixture"));
        assert!(SchemaIntent::capture(&s).is_some());
        s
    }
    fn drain(s: &mut State) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while s.api_ui.parameters.file_pending() {
            s.poll_schema_file();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    #[test]
    fn schema_file_receipt_is_fenced_against_navigation_and_raw_edits() {
        let mut s = fixture();
        let original = s.api_ui.parameters.document().unwrap();
        let mut replacement = original.schema.clone(); replacement.revision += 1;
        let file = input(&serde_json::to_vec(&replacement).unwrap());
        let intent = SchemaIntent::capture(&s).unwrap();
        start_schema_file(&mut s, &mut rune::Tx::default(), intent, Ok(Some(file.0.clone())), SchemaFileKind::Import);
        assert!(s.api_ui.parameters.file_pending());
        let field = s.api_ui.parameters.fields.values_mut().next().unwrap();
        field.replace_text("42");
        let edited = s.api_ui.parameters.document().unwrap();
        drain(&mut s);
        assert_eq!(s.api_ui.parameters.document().unwrap(), edited);
        let intent = SchemaIntent::capture(&s).unwrap();
        start_schema_file(&mut s, &mut rune::Tx::default(), intent, Ok(Some(file.0.clone())), SchemaFileKind::Import);
        s.navigate(Page::Home); s.navigate(Page::Settings);
        drain(&mut s);
        assert_eq!(s.api_ui.parameters.document().unwrap(), edited);
        let intent = SchemaIntent::capture(&s).unwrap();
        start_schema_file(&mut s, &mut rune::Tx::default(), intent, Ok(Some(file.0.clone())), SchemaFileKind::Import);
        drain(&mut s);
        assert_eq!(s.api_ui.parameters.document().unwrap().schema, replacement);
    }
    #[test]
    fn schema_file_hidden_receipt_does_not_rebuild_root() {
        let mut s = fixture();
        let original = s.api_ui.parameters.document().unwrap();
        let mut replacement = original.schema.clone(); replacement.revision += 1;
        let file = input(&serde_json::to_vec(&replacement).unwrap());
        let intent = SchemaIntent::capture(&s).unwrap();
        start_schema_file(&mut s, &mut rune::Tx::default(), intent, Ok(Some(file.0.clone())), SchemaFileKind::Import);
        assert!(s.api_ui.parameters.file_pending());
        s.navigate(Page::Home);
        let mut rt = rune::Runtime::new(s, super::super::view, (1120.0,680.0), rune::Env::new(true,1.0));
        rt.frame(0.016); rt.settle_all(); rt.frame(0.016);
        let baseline = rt.stats.rebuilds;
        rt.poll = Some(State::poll_resources);
        let deadline = Instant::now()+Duration::from_secs(5);
        while rt.state.api_ui.parameters.file_pending() {
            rt.frame(0.016);
            assert!(Instant::now()<deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        rt.frame(0.016);
        assert_eq!(rt.stats.rebuilds, baseline);
        assert_eq!(rt.state.api_ui.parameters.document().unwrap(), original);
        println!("hidden schema receipt: 0 root rebuilds; original document preserved");
    }

    #[test]
    fn schema_file_oversize_and_cancel_preserve_draft() {
        let mut s = fixture();
        let original = s.api_ui.parameters.document().unwrap();
        let intent = SchemaIntent::capture(&s).unwrap();
        start_schema_file(&mut s, &mut rune::Tx::default(), intent, Ok(None), SchemaFileKind::Import);
        assert!(!s.api_ui.parameters.file_pending());
        let file = input(&vec![b' '; MAX_SCHEMA_BYTES + 1]);
        let intent = SchemaIntent::capture(&s).unwrap();
        start_schema_file(&mut s, &mut rune::Tx::default(), intent, Ok(Some(file.0.clone())), SchemaFileKind::Import);
        drain(&mut s);
        assert!(s.api_ui.error.as_deref().is_some_and(|e| e.contains("too large")));
        assert_eq!(s.api_ui.parameters.document().unwrap(), original);
    }
}

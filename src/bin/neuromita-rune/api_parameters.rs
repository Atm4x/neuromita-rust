//! Schema-driven preset form and the PyQt field/JSON definition editor.
use super::{settings_kit as sk, state::State, strings as tr, theme::*};
use neuromita::{generation::parameter_schema::{self as ps, Document, Schema, Kind, Dialect, Localized, MAX_SCHEMA_BYTES}, presentation::PresetView};
use rune::{El, TextEdit, TextStyle, ScrollSpec, FileDialogOptions, col, row, el, text_input};
use rune_kit::{Menu, MenuItem};
use serde_json::json;
use std::{collections::BTreeMap, io::Read};

fn text(s: &State, ru: &str, en: &str) -> String { if s.locale.as_str()=="ru" { ru.into() } else { en.into() } }
fn localized(s: &State, l: &Localized, fallback: &str) -> String { let v=l.text(s.locale.as_str()); if v.is_empty() { fallback.into() } else { v.into() } }

#[derive(Default)]
pub(super) struct ParametersDraft {
    base: Option<Document>,
    automatic_model: Option<String>,
    fields: BTreeMap<String,TextEdit>,
    pub open: Option<String>,
    pub dialog: Option<SchemaDialog>,
}
impl ParametersDraft {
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
    pub fn close_popups(&mut self) { self.open=None; self.dialog=None; }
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
        }
    }
    fn open_editor(&mut self,locale: &str) {
        if let Some(d)=self.document() { self.open=None; self.dialog=Some(SchemaDialog::new(d.schema,locale)); }
    }
    fn apply_editor(&mut self) {
        let Some(dialog)=&mut self.dialog else { return; };
        match dialog.definition() {
            Ok(schema) => { if let Err(e)=self.replace(schema) { if let Some(d)=&mut self.dialog { d.error=Some(e); } } }
            Err(e) => dialog.error=Some(e),
        }
    }
}

pub(super) fn toolbar(s: &State, enabled: bool) -> El {
    let enabled=enabled && s.api_ui.parameters.base.is_some();
    row().gap(10.0).items_center()
        .child(sk::button_enabled("api-import",s.t(tr::api_import()),Some('\u{f56f}'),false,enabled).h(40.0).on_press(|s: &mut State,tx: &mut rune::Tx| {
            let id=s.api_ui.selected; let provider=s.api_ui.template.clone();
            tx.open_file(FileDialogOptions { title:s.t(tr::api_import()),..Default::default() }.filter("JSON",&["json"]),move |s: &mut State,result,_| {
                if s.api_ui.selected!=id || s.api_ui.template!=provider || s.api_ui.busy() { return; }
                let result=(|| -> Result<(),String> {
                    let Some(path)=result.map_err(|e|e.to_string())? else { return Ok(()); };
                    let mut bytes=Vec::new(); std::fs::File::open(path).map_err(|e|e.to_string())?.take((MAX_SCHEMA_BYTES+1) as u64).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
                    let dialect=s.api_ui.parameters.base.as_ref().ok_or("No schema")?.schema.dialect;
                    s.api_ui.parameters.replace(Schema::read(&bytes,dialect).map_err(|e|e.to_string())?)
                })(); s.api_ui.error=result.err();
            });
        }))
        .child(sk::button_enabled("api-export",s.t(tr::api_export()),Some('\u{f56e}'),false,enabled).h(40.0).on_press(|s: &mut State,tx: &mut rune::Tx| {
            let Some(d)=s.api_ui.parameters.document() else { return; };
            let bytes=serde_json::to_vec_pretty(&d.schema).expect("validated schema");
            tx.save_file(FileDialogOptions { title:s.t(tr::api_export()),file_name:Some(format!("{}.json",d.schema.id)),..Default::default() }.filter("JSON",&["json"]),move |s: &mut State,result,_| {
                s.api_ui.error=match result { Ok(Some(path))=>std::fs::write(path,&bytes).err().map(|e|e.to_string()), Ok(None)=>None, Err(e)=>Some(e.to_string()) };
            });
        }))
        .child(sk::button_enabled("api-customize",s.t(tr::api_customize()),Some('\u{f1de}'),false,enabled).h(40.0).on_press(|s: &mut State| { let locale=s.locale.as_str().to_owned(); s.api_ui.parameters.open_editor(&locale); }))
}
fn check(_s: &State,key: &str,on: bool,enabled: bool,title: String) -> El {
    el().key(key).role("checkbox").label(title).checked(on).size(18.0,18.0).radius(4.0).center().fill(c(if on && enabled { ACCENT } else { SETTINGS_FIELD })).border(1.0,c(SETTINGS_FIELD_BORDER)).focusable(enabled).disabled(!enabled).opacity(if enabled {1.0} else {0.55}).children(on.then(||sk::glyph('\u{f00c}',11.0,if enabled {TEXT} else {MUTED})))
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
            let trigger=sk::field_trigger(s,&key,edit.text.clone(),None).h(40.0).role("combobox").label(&title).focusable(active).disabled(!active).opacity(if active {1.0}else{0.65}).on_press({let id=id.clone();move |s: &mut State| s.api_ui.parameters.open=Some(id.clone())});
            let mut menu=Menu::new(format!("api-choice-{id}")).trigger(trigger).min_width(180.0).open(draft.open.as_ref()==Some(&id)).on_close(|s: &mut State|s.api_ui.parameters.open=None);
            for (i,v) in choices.iter().enumerate() { let id=id.clone(); let value=f.display(v); menu=menu.item(MenuItem::new(value.clone()).key(format!("api-choice-{id}-{i}")).checked(value==edit.text).on_select(move |s: &mut State| { s.api_ui.parameters.fields.get_mut(&id).unwrap().replace_text(value.clone()); s.api_ui.parameters.open=None; })); }
            menu.build(&sk::form_kit(),layer)
        } else if f.kind==Kind::Boolean {
            let checked=edit.text=="true"; let id=id.clone();
            row().w_full().h(40.0).gap(8.0).items_center().child(check(s,&key,checked,active,title.clone()).on_press(move |s: &mut State|s.api_ui.parameters.fields.get_mut(&id).unwrap().replace_text(if checked {"false"}else{"true"}))).child(label(s.t(tr::settings_on()),12.0,400.0,if active {TEXT}else{MUTED}))
        } else {
            let id=id.clone(); sk::line_edit(edit,&key,&title,f.display(&f.default),active,false,false,move |s: &mut State|s.api_ui.parameters.fields.get_mut(&id).unwrap())
        };
        let toggle=check(s,&format!("api-send-{id}"),on,enabled,s.t(tr::api_send_parameter())).on_press({let id=id.clone();move |s: &mut State|s.api_ui.parameters.toggle(&id)});
        body=body.child(row().key(format!("api-parameter-{id}")).w_full().min_h(60.0).py(10.0).gap(16.0).items_center()
            .child(col().grow(1.0).min_w(0.0).gap(4.0).child(row().gap(8.0).items_center().child(sk::ink(title).wrap()).child(label(f.path.last().unwrap().clone(),11.0,400.0,MUTED).wrap())).child(sk::hint(localized(s,&f.description,""))))
            .child(toggle).child(col().w(180.0).min_w(0.0).child(control)));
    }
    for (i,(title,key,on)) in [(text(s,"Нативная JSON-схема","Native JSON schema"),"structured_output",d.structured()),(text(s,"Нативные инструменты","Native tools"),"tools_native",d.native_tools()),(text(s,"Поддержка стриминга","Streaming support"),"streaming",d.streaming())].into_iter().enumerate() {
        body=body.child(row().w_full().min_h(50.0).gap(16.0).items_center().child(col().grow(1.0).min_w(0.0).child(sk::ink(title.clone()).wrap()).child(sk::hint(key)))
            .child(col().w(180.0).child(row().gap(8.0).items_center().child(check(s,&format!("api-support-{key}"),on,enabled,title).on_press(move |s: &mut State| { if let Some(d)=&mut s.api_ui.parameters.base { match i {0=>d.support_overrides.structured_output=Some(!on),1=>d.support_overrides.tools_native=Some(!on),_=>d.support_overrides.streaming=Some(!on)} } })).child(sk::hint(text(s,"Поддерживается","Supported"))))));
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
    kind_open: bool,
    json_tab: bool,
    json: TextEdit,
    error: Option<String>,
    locale: String,
}
impl SchemaDialog {
    fn new(schema: Schema,locale: &str) -> Self {
        let mut d=Self { schema,selected:None,fields:EDITORS.into_iter().map(|f|(f,TextEdit::new(""))).collect(),kind:Kind::Number,kind_open:false,json_tab:false,json:TextEdit::new(""),error:None,locale:locale.into() };
        d.load(0); d
    }
    fn load(&mut self,i:usize) {
        self.selected=(!self.schema.fields.is_empty()).then(||i.min(self.schema.fields.len()-1)); self.kind_open=false;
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
    fn tab(&mut self,json_tab:bool) { if self.json_tab==json_tab{return;} match self.definition(){Ok(schema)=>{self.schema=schema;self.json_tab=json_tab;self.error=None;if json_tab{self.json.replace_text(serde_json::to_string_pretty(&self.schema).unwrap());}else{self.load(0);}},Err(e)=>self.error=Some(e)} }
}
fn area<S:'static>(edit:&TextEdit,key:&str,height:f32,access:impl for<'a> Fn(&'a mut S)->&'a mut TextEdit+'static)->El {
    col().w_full().h(height).shrink().min_h(0.0).radius(8.0).fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_BORDER)).padding(8.0).scroll(ScrollSpec::default())
        .child(text_input(edit,TextStyle::new(12.0,400.0).lh(18.0)).key(key).w_full().min_h(24.0).wrap_anywhere().color(c(TEXT)).on_edit(access))
}
pub(super) fn dialog(s:&State,layer:&mut Vec<El>) {
    let Some(d)=&s.api_ui.parameters.dialog else{return;}; let mut popups=Vec::new();
    let tabs=row().w_full().gap(4.0).children([(false,text(s,"Параметры","Parameters")),(true,"JSON".into())].into_iter().map(|(json,title)|row().key(if json{"api-schema-tab-json"}else{"api-schema-tab-fields"}).h(38.0).px(18.0).items_center().radius(8.0).fill(c(if d.json_tab==json{SETTINGS_BUTTON}else{SETTINGS_FIELD})).role("tab").label(&title).focusable(true).child(sk::ink(title)).on_press(move|s:&mut State|{if let Some(d)=&mut s.api_ui.parameters.dialog{d.tab(json)}})));
    let content=if d.json_tab {area(&d.json,"api-schema-json",440.0,|s:&mut State|&mut s.api_ui.parameters.dialog.as_mut().unwrap().json)}else{
        let mut sidebar=col().w(244.0).gap(8.0).shrink();
        let fields=col().w_full().gap(2.0).children(d.schema.fields.iter().enumerate().map(|(i,f)|row().key(format!("api-schema-field-{i}")).role("button").focusable(true).w_full().min_h(32.0).px(8.0).items_center().radius(5.0).fill(c(if d.selected==Some(i){ACCENT_SOFT}else{SETTINGS_FIELD})).child(label(localized(s,&f.title,&f.id),12.0,400.0,TEXT).wrap()).on_press(move|s:&mut State|s.api_ui.parameters.dialog.as_mut().unwrap().select(i))));
        sidebar=sidebar.child(col().w_full().h(350.0).shrink().min_h(80.0).border(1.0,c(SETTINGS_BORDER)).radius(8.0).padding(5.0).scroll(ScrollSpec::default()).child(fields)).child(row().gap(6.0).child(sk::button("api-schema-add",text(s,"Добавить параметр","Add parameter"),Some('\u{f067}'),false).on_press(|s:&mut State|s.api_ui.parameters.dialog.as_mut().unwrap().add())).child(sk::button_enabled("api-schema-remove",text(s,"Удалить","Remove"),None,false,d.selected.is_some()).on_press(|s:&mut State|s.api_ui.parameters.dialog.as_mut().unwrap().remove())));
        let mut editor=col().grow(1.0).min_w(0.0).gap(12.0);
        if d.selected.is_some() {
            for (field,title,key) in [(Editor::Title,text(s,"Название","Name"),"title"),(Editor::Path,text(s,"Ключ параметра","Parameter key"),"path"),(Editor::Default,text(s,"Значение по умолчанию","Default value"),"default"),(Editor::Minimum,text(s,"Минимум","Minimum"),"minimum"),(Editor::Maximum,text(s,"Максимум","Maximum"),"maximum"),(Editor::Choices,text(s,"Допустимые значения (JSON)","Allowed values (JSON)"),"choices"),(Editor::Description,text(s,"Описание","Description"),"description")] {
                if field==Editor::Default {let trigger=sk::field_trigger(s,"api-schema-kind",kind_name(d.kind),None).role("combobox").focusable(true).on_press(|s:&mut State|{let d=s.api_ui.parameters.dialog.as_mut().unwrap();d.kind_open=!d.kind_open;}); let mut menu=Menu::new("api-schema-kinds").trigger(trigger).open(d.kind_open).min_width(180.0).on_close(|s:&mut State|s.api_ui.parameters.dialog.as_mut().unwrap().kind_open=false);for k in KINDS {menu=menu.item(MenuItem::new(kind_name(k)).checked(k==d.kind).on_select(move|s:&mut State|{let d=s.api_ui.parameters.dialog.as_mut().unwrap();d.kind=k;d.kind_open=false;}));}editor=editor.child(row().w_full().gap(10.0).items_center().child(sk::ink(text(s,"Тип значения","Value type")).w(148.0).wrap()).child(col().grow(1.0).min_w(0.0).child(menu.build(&sk::form_kit(),&mut popups))));}
                let enabled=!matches!(field,Editor::Minimum|Editor::Maximum)||matches!(d.kind,Kind::Number|Kind::Integer);
                let input=if field==Editor::Description{area(&d.fields[&field],"api-schema-description",86.0,move|s:&mut State|s.api_ui.parameters.dialog.as_mut().unwrap().fields.get_mut(&field).unwrap())}else{sk::line_edit(&d.fields[&field],&format!("api-schema-{key}"),&title,String::new(),enabled,false,false,move|s:&mut State|s.api_ui.parameters.dialog.as_mut().unwrap().fields.get_mut(&field).unwrap())};
                editor=editor.child(row().w_full().gap(10.0).items_center().child(sk::ink(title).w(148.0).wrap()).child(col().grow(1.0).min_w(0.0).child(input)));
            }
        }
        row().w_full().gap(16.0).items_start().child(sidebar).child(editor)
    };
    let title=s.t(tr::api_customize());
    let panel=col().key("api-schema-dialog").role("dialog").label(&title).w_full().max_w(820.0).min_h(0.0).shrink().radius(12.0).fill(c(BACKGROUND)).border(1.0,c(SETTINGS_BORDER)).padding(18.0).gap(12.0)
        .child(label(title,18.0,600.0,TEXT)).child(sk::hint(text(s,"Формат параметров определяется подключением. Здесь можно добавлять и изменять поля только этого пресета.","The connection determines the parameter format. Add and edit fields for this preset here.")))
        .child(tabs).child(col().w_full().min_h(0.0).shrink().scroll(ScrollSpec::default()).child(content)).children(d.error.as_ref().map(|e|label(e.clone(),12.0,400.0,DANGER).wrap()))
        .child(row().gap(10.0).child(spacer()).child(sk::button("api-schema-cancel",s.t(tr::api_cancel()),None,false).on_press(|s:&mut State|s.api_ui.parameters.dialog=None)).child(sk::button("api-schema-save",s.t(tr::api_save()),None,true).on_press(|s:&mut State|s.api_ui.parameters.apply_editor())))
        .modal(false,|s:&mut State|s.api_ui.parameters.dialog=None);
    layer.push(el().absolute(0.0,0.0).w_full().h_full().fill(sk::form_kit().c.scrim).a11y_hidden()); layer.push(col().absolute(0.0,0.0).w_full().h_full().padding(16.0).center().child(panel));layer.extend(popups);
}

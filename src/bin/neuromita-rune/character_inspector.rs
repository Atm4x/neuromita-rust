//! Local data inspector. History and memory delegate to their existing editors.
use super::{image_policy::{physical_side, static_limits}, settings_kit as sk, state::State, theme::*};
use crate::desktop_common::contracts::{Command, InspectorAction, InspectorOutcome};
use neuromita::{character::{CharacterId, character_definition}, presentation::character_inspector::{InspectorFilter, InspectorKind, InspectorQuery, InspectorRow, InspectorSnapshot}};
use rune::{AppHandle, El, FileDialogOptions, Image, ImageCache, ScrollSpec, SurfaceFit, TextEdit, col, el, row};
use rune_kit::{Combobox, ComboboxOption, ComboboxState, Dialog};
use uuid::Uuid;
use std::sync::Arc;
const PAGE: usize = 50;
const PREVIEW_PT: f32 = 160.0;
const PREVIEW_CAP: u32 = 512;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab { History, Memory, Variables, Images, Embeddings }
impl Tab {
    fn kind(self) -> Option<InspectorKind> { match self { Self::History|Self::Memory => None, Self::Variables => Some(InspectorKind::Variables), Self::Images => Some(InspectorKind::Images), Self::Embeddings => Some(InspectorKind::Embeddings) } }
    fn key(self) -> &'static str { match self { Self::History=>"history",Self::Memory=>"memory",Self::Variables=>"variables",Self::Images=>"images",Self::Embeddings=>"embeddings" } }
    fn title(self,s:&State)->String { match self {Self::History=>local(s,"История","History"),Self::Memory=>local(s,"Память","Memories"),Self::Variables=>local(s,"Переменные","Variables"),Self::Images=>local(s,"Изображения","Images"),Self::Embeddings=>"Embedding".into()} }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending { Read, Image, Export }
pub(super) struct InspectorUi {
    session: Uuid, tab: Tab, pub snapshot: Option<Box<InspectorSnapshot>>, pending: Option<(Uuid, Pending)>, pub error: Option<String>, notice: Option<String>, query: InspectorQuery,
    filter_text: TextEdit, filter_column: usize, filter_exact: bool, search: TextEdit, filter_combo: ComboboxState, operator_combo: ComboboxState, search_combo: ComboboxState,
    extended: bool, wrap: bool, offset: usize, selected: Option<usize>, image: Option<Image>,
    cache: ImageCache, preview_side: u32, decoded_side: Option<u32>, ready_observed: bool,
}
impl InspectorUi {
    fn new(tab: Tab, handle: Option<AppHandle<State>>) -> Self {
        let waker: rune::Waker = Arc::new(move || { if let Some(handle) = &handle { handle.wake(); } });
        Self {session:Uuid::new_v4(),tab,snapshot:None,pending:None,error:None,notice:None,query:Default::default(),filter_text:TextEdit::new(""),filter_column:0,filter_exact:false,search:TextEdit::new(""),filter_combo:Default::default(),operator_combo:Default::default(),search_combo:Default::default(),extended:false,wrap:false,offset:0,selected:None,image:None,
            cache: ImageCache::new(waker), preview_side: physical_side(PREVIEW_PT, 1.0, PREVIEW_CAP), decoded_side: None, ready_observed: false }
    }
    fn kind(&self)->InspectorKind {self.tab.kind().expect("inspector data tab")}
    fn rows(&self)->&[InspectorRow] {self.snapshot.as_ref().map(|s|s.rows(self.kind())).unwrap_or_default()}
    fn reset_selection(&mut self) {self.selected=None;self.image=None;self.decoded_side=None;self.ready_observed=false;self.offset=0;}
    fn select_tab(&mut self,tab:Tab) {self.session=Uuid::new_v4();self.tab=tab;self.query=Default::default();self.search.replace_text("");self.filter_text.replace_text("");self.filter_column=0;self.filter_exact=false;self.filter_combo.close();self.operator_combo.close();self.search_combo.close();self.reset_selection();self.error=None;self.notice=None;}
    pub fn ready(&self)->bool {self.pending.is_none()}
    pub fn poll_preview_ready(&mut self) -> bool {
        let ready = self.image.as_ref().is_some_and(Image::is_ready);
        let before = std::mem::replace(&mut self.ready_observed, ready);
        ready && !before
    }
    #[cfg(test)]
    pub fn preview_ready(&self)->bool {self.image.as_ref().is_some_and(|image|image.is_ready())}
    #[cfg(test)]
    pub fn preview_size(&self)->Option<[u32;2]> {self.image.as_ref().and_then(Image::size)}
    #[cfg(test)]
    pub fn match_count(&self)->usize {self.query.indices(self.rows()).len()}

}
fn local(s:&State,ru:&str,en:&str)->String {if s.locale.as_str()=="ru"{ru.into()}else{en.into()}}
impl State {
    fn inspector_tab(&mut self,tab:Tab) {
        if !self.characters_live() || self.characters_ui.history.as_ref().is_some_and(|h|h.pending.is_some()||!h.actions.browse()) || self.characters_ui.memory.as_ref().is_some_and(|m|!m.browse()) || self.characters_ui.inspector.as_ref().is_some_and(|i|!i.ready()){return;}
        match tab {
            Tab::History=>{self.characters_ui.inspector=None;self.characters_ui.memory=None;self.character_history(0,true);}
            Tab::Memory=>self.memory_open(),
            _=>{self.characters_ui.history=None;self.characters_ui.memory=None;if let Some(i)=&mut self.characters_ui.inspector {if i.tab!=tab{i.select_tab(tab);}return;}self.characters_ui.inspector=Some(InspectorUi::new(tab,self.resource_handle()));self.inspector_request(InspectorAction::Read,Pending::Read);}
        }
    }
    fn inspector_request(&mut self,action:InspectorAction,kind:Pending) {
        if !self.characters_live()||!self.characters_ui.inspector.as_ref().is_some_and(InspectorUi::ready){return;}
        let ticket=Uuid::new_v4();let character=self.characters_ui.selected;let sent=self.dispatch(Command::CharacterInspector(ticket,character,action));let i=self.characters_ui.inspector.as_mut().unwrap();i.notice=None;
        if sent {i.pending=Some((ticket,kind));i.error=None;}else{i.error=self.error.clone();}
    }
    fn inspector_refresh(&mut self) {if let Some(i)=self.characters_ui.inspector.as_mut().filter(|i|i.ready()){i.reset_selection();i.snapshot=None;i.session=Uuid::new_v4();}self.inspector_request(InspectorAction::Read,Pending::Read);}
    pub(super) fn inspector_result(&mut self,ticket:Uuid,character:CharacterId,result:Result<InspectorOutcome,String>)->bool {
        if self.characters_ui.selected!=character{return false;}let Some(i)=self.characters_ui.inspector.as_mut() else{return false;};let Some((id,pending))=i.pending else{return false;};if ticket!=id{return false;}i.pending=None;
        match (pending,result) {
            (Pending::Read,Ok(InspectorOutcome::Snapshot(snapshot))) if snapshot.character==character=>{i.snapshot=Some(snapshot);i.reset_selection();}
            (Pending::Image,Ok(InspectorOutcome::Image(bytes)))=>{
                i.image = Some(i.cache.load_scaled_with_limits(bytes, i.preview_side as f32, 1.0, static_limits(PREVIEW_CAP, 16 * 1024 * 1024)));
                i.decoded_side = Some(i.preview_side);
                i.ready_observed = i.image.as_ref().is_some_and(Image::is_ready);
            },
            (Pending::Export,Ok(InspectorOutcome::Exported(publication)))=>match publication {neuromita::export_publication::ExportPublication::Durable=>i.notice=Some(if self.locale.as_str()=="ru"{"Экспорт сохранён".into()}else{"Export saved".into()}),neuromita::export_publication::ExportPublication::PublishedDurabilityUnconfirmed(warning)=>i.error=Some(warning)},
            (_,Err(e))=>i.error=Some(e),_=>i.error=Some("Inspector response identity mismatch".into()),
        }
        if pending == Pending::Export && i.error.is_none() { self.inspector_rescale(); }
        true
    }
    fn inspector_select(&mut self,index:usize) {let Some(i)=self.characters_ui.inspector.as_mut().filter(|i|i.ready())else{return;};let Some(snapshot)=&i.snapshot else{return;};let Some(r)=snapshot.rows(i.kind()).get(index)else{return;};let image=r.image;let fence=snapshot.fence;i.selected=Some(index);i.image=None;i.decoded_side=None;i.ready_observed=false;i.error=None;if let Some(image)=image{self.inspector_request(InspectorAction::Image(fence,image),Pending::Image);}}
    fn inspector_preview_scale(&mut self, scale: f32) -> bool {
        let Some(i) = self.characters_ui.inspector.as_mut().filter(|i| i.tab == Tab::Images) else { return false; };
        let side = physical_side(PREVIEW_PT, scale, PREVIEW_CAP);
        if i.preview_side == side { return false; }
        i.preview_side = side;
        self.inspector_rescale()
    }
    fn inspector_rescale(&mut self) -> bool {
        let Some(i) = self.characters_ui.inspector.as_ref().filter(|i| i.ready() && i.image.is_some() && i.decoded_side != Some(i.preview_side)) else { return false; };
        let Some(snapshot) = &i.snapshot else { return false; };
        let Some(image) = i.selected.and_then(|n| snapshot.rows(i.kind()).get(n)).and_then(|row| row.image) else { return false; };
        let fence = snapshot.fence;
        let notice = i.notice.clone();
        self.inspector_request(InspectorAction::Image(fence, image), Pending::Image);
        self.characters_ui.inspector.as_mut().unwrap().notice = notice;
        true
    }
    fn inspector_export(&mut self,tx:&mut rune::Tx) {
        let Some(i)=self.characters_ui.inspector.as_ref().filter(|i|i.ready())else{return;};let Some(snapshot)=&i.snapshot else{return;};let session=i.session;let kind=i.kind();let query=i.query.clone();let character=snapshot.character;
        let bytes=match snapshot.export(kind,&query){Ok(bytes)=>bytes,Err(e)=>{self.characters_ui.inspector.as_mut().unwrap().error=Some(e);return;}};
        tx.save_file(FileDialogOptions{title:local(self,"Экспорт отфильтрованных строк","Export filtered rows"),file_name:Some(format!("{}-{}.json",character.as_str(),kind.key())),..Default::default()}.filter("JSON",&["json"]),move|s:&mut State,result,_|{
            if s.characters_ui.selected!=character||!s.characters_ui.inspector.as_ref().is_some_and(|i|i.session==session&&i.ready()&&i.kind()==kind&&i.query==query){return;}
            match result{Ok(Some(path))=>s.inspector_request(InspectorAction::Export(path,bytes),Pending::Export),Ok(None)=>{},Err(e)=>s.characters_ui.inspector.as_mut().unwrap().error=Some(e.to_string())}
        });
    }
}
pub(super) fn entry(s:&State)->El {let title=local(s,"Просмотр данных персонажа","Character data viewer");row().w_full().items_center().gap(14.0).child(col().grow(1.0).min_w(0.0).gap(3.0).child(sk::ink(title.clone())).child(sk::hint(local(s,"Переменные, изображения и метаданные embedding-кеша.","Variables, images and embedding cache metadata.")))).child(sk::button_enabled("characters-data-open",title,Some('\u{f1c0}'),false,s.characters_live(), |visual| visual.w(180.0).h(34.0)).on_press(|s:&mut State|s.inspector_tab(Tab::Variables)).build())}
pub(super) fn tabs(s:&State,current:Tab,enabled:bool)->El {row().w_full().gap(3.0).items_center().children([Tab::History,Tab::Memory,Tab::Variables,Tab::Images,Tab::Embeddings].into_iter().map(|tab|sk::button_enabled(&format!("inspector-tab-{}",tab.key()),tab.title(s),None,tab==current,enabled&&tab!=current, |visual| visual.grow(1.0).min_w(0.0).h(34.0)).on_press(move|s:&mut State|s.inspector_tab(tab)).build()))}
fn headers(s:&State,kind:InspectorKind)->[String;4] {match kind{InspectorKind::Variables=>[local(s,"Имя","Name"),local(s,"Тип","Type"),local(s,"Значение","Value"),local(s,"Размер JSON","JSON size")],InspectorKind::Images=>[local(s,"Время","Time"),local(s,"Автор","Speaker"),local(s,"Файл","Attachment"),local(s,"Хеш · часть","Digest · part")],InspectorKind::Embeddings=>[local(s,"Бэкенд","Backend"),local(s,"Модель","Model"),local(s,"Записей","Entries"),local(s,"Протокол · размерность","Protocol · dimensions")]}}
fn update(s:&mut State,f:impl FnOnce(&mut InspectorUi)){if let Some(i)=s.characters_ui.inspector.as_mut().filter(|i|i.ready()){f(i);}}
fn check(key:&str,title:String,checked:bool,enabled:bool,action:impl Fn(&mut State)+'static)->El {
    let visual=row().key(key).items_center().gap(6.0).child(el().size(17.0,17.0).center().radius(4.0).border(1.0,c(if checked{ACCENT_HOVER}else{SETTINGS_FIELD})).fill(c(if checked{ACCENT}else{SETTINGS_FIELD})).children(checked.then(||sk::glyph('\u{f00c}',10.0,TEXT)))).child(label(title.clone(),11.0,450.0,TEXT).wrap());
    rune_kit::headless::Checkbox::new(checked,visual).label(title).disabled(!enabled).on_toggle(action).build()
}
#[derive(Clone,Copy)]
enum Combo { Filter, Operator, Search }
impl Combo {
    fn key(self)->&'static str{match self{Self::Filter=>"inspector-filter-column",Self::Operator=>"inspector-filter-operator",Self::Search=>"inspector-search-column"}}
    fn get(self,i:&InspectorUi)->&ComboboxState{match self{Self::Filter=>&i.filter_combo,Self::Operator=>&i.operator_combo,Self::Search=>&i.search_combo}}
    fn get_mut(self,i:&mut InspectorUi)->&mut ComboboxState{match self{Self::Filter=>&mut i.filter_combo,Self::Operator=>&mut i.operator_combo,Self::Search=>&mut i.search_combo}}
    fn current(self,i:&InspectorUi)->String{match self{Self::Filter=>i.filter_column.to_string(),Self::Operator=>if i.filter_exact{"exact".into()}else{"contains".into()},Self::Search=>i.query.column.map(|v|v.to_string()).unwrap_or_else(||"all".into())}}
    fn choose(self,i:&mut InspectorUi,id:&str){match self{Self::Filter=>{if let Ok(v)=id.parse::<usize>(){i.filter_column=v.min(3);}},Self::Operator=>i.filter_exact=id=="exact",Self::Search=>{i.query.column=id.parse::<usize>().ok().filter(|v|*v<4);i.reset_selection();}}}
}
fn combo(s:&State,i:&InspectorUi,kind:Combo,enabled:bool,layer:&mut Vec<El>)->El {
    let mut options=Vec::new();if matches!(kind,Combo::Operator){options.push(ComboboxOption::new("contains",local(s,"Содержит","Contains")));options.push(ComboboxOption::new("exact",local(s,"Равно","Equals")));}else{if matches!(kind,Combo::Search){options.push(ComboboxOption::new("all",local(s,"Все колонки","All columns")));}for (n,title) in headers(s,i.kind()).into_iter().enumerate(){options.push(ComboboxOption::new(n.to_string(),title));}}
    let current=kind.current(i);let shown=options.iter().find(|o|o.id==current).map(|o|o.label.clone()).unwrap_or_default();
    Combobox::new(kind.key(),kind.get(i),&options,move|s:&mut State|kind.get_mut(s.characters_ui.inspector.as_mut().unwrap())).current(Some(&current)).trigger(sk::field_trigger(s,&format!("{}-value",kind.key()),shown,None).w_full()).width(180.0).disabled(!enabled).max_height(240.0).on_choose(move|s:&mut State,id,_|update(s,|i|kind.choose(i,id))).build(&sk::form_kit(),layer)
}
fn toolbar(s:&State,i:&InspectorUi,enabled:bool,layer:&mut Vec<El>)->El {
    let filter=row().w_full().items_center().gap(6.0).child(label(local(s,"Колонка:","Column:"),11.0,500.0,MUTED)).child(combo(s,i,Combo::Filter,enabled,layer).w(148.0)).child(label(local(s,"Оператор:","Operator:"),11.0,500.0,MUTED)).child(combo(s,i,Combo::Operator,enabled,layer).w(122.0))
        .child(col().grow(1.0).min_w(0.0).child(sk::line_edit(&i.filter_text,"inspector-filter-value","Value",local(s,"Значение…","Value…"),enabled,|s:&mut State|&mut s.characters_ui.inspector.as_mut().unwrap().filter_text)))
        .child(sk::button_enabled("inspector-filter-apply",local(s,"Применить","Apply filter"),None,false,enabled, std::convert::identity).on_press(|s:&mut State|update(s,|i|{i.query.filter=Some(InspectorFilter{column:i.filter_column,text:i.filter_text.text.clone(),exact:i.filter_exact});i.reset_selection();})).build())
        .child(sk::button_enabled("inspector-filter-clear",local(s,"Сброс","Clear"),None,false,enabled&&i.query.filter.is_some(), std::convert::identity).on_press(|s:&mut State|update(s,|i|{i.query.filter=None;i.filter_text.replace_text("");i.reset_selection();})).build()).child(label(if i.query.filter.is_some(){"ON"}else{"OFF"},11.0,600.0,if i.query.filter.is_some(){SUCCESS}else{MUTED}));
    let search=row().w_full().items_center().gap(6.0).child(label(local(s,"Поиск:","Search:"),11.0,500.0,MUTED))
        .child(col().grow(1.0).min_w(0.0).child(sk::line_edit_changed(&i.search,"inspector-search","Search",local(s,"Поиск по строкам…","Search rows…"),enabled,|s:&mut State|&mut s.characters_ui.inspector.as_mut().unwrap().search,Some(|s,_|update(s,|i|{i.query.text=i.search.text.clone();i.reset_selection();})))))
        .child(label(local(s,"В:","In:"),11.0,500.0,MUTED)).child(combo(s,i,Combo::Search,enabled,layer).w(148.0)).child(check("inspector-case",local(s,"С учётом регистра","Case sensitive"),i.query.case_sensitive,enabled,|s|update(s,|i|{i.query.case_sensitive=!i.query.case_sensitive;i.reset_selection();}))).child(sk::button_enabled("inspector-search-clear",local(s,"Очистить поиск","Clear search"),None,false,enabled, std::convert::identity).on_press(|s:&mut State|update(s,|i|{i.search.replace_text("");i.query.text.clear();i.reset_selection();})).build());
    col().w_full().gap(5.0).child(filter).child(search)
}
fn cell(e:El,n:usize,kind:InspectorKind)->El {match n{0=>e.w(if kind==InspectorKind::Images{184.0}else{160.0}).min_w(0.0).shrink(),1=>e.w(122.0).min_w(0.0).shrink(),2=>e.grow(1.0).min_w(0.0),_=>e.w(200.0).min_w(0.0).shrink()}}
fn table(s:&State,i:&InspectorUi,indices:&[usize],enabled:bool)->El {
    let count=if i.extended{4}else{3};let kind=i.kind();let head=row().w_full().items_center().gap(6.0).px(8.0).fill(c(SETTINGS_HEADING_BG)).children(headers(s,kind).into_iter().take(count).enumerate().map(|(n,title)|{let title=if i.query.sort_column==Some(n){format!("{title} {}",if i.query.descending{"↓"}else{"↑"})}else{title};cell(sk::button_enabled(&format!("inspector-sort-{n}"),title,None,false,enabled, |visual| visual.h(30.0).justify_start()).on_press(move|s:&mut State|update(s,|i|{i.query.descending=i.query.sort_column==Some(n)&&!i.query.descending;i.query.sort_column=Some(n);i.reset_selection();})).build(),n,kind)}));
    let mut rows = col().w_full().gap(1.0);
    let session = i.session;
    let epoch = s.navigation_epoch();
    let character = s.characters_ui.selected;
    for (n, &index) in indices.iter().enumerate().skip(i.offset).take(PAGE) {
        let record = &i.rows()[index];
        let selected = i.selected == Some(index);
        let visual = row().key(format!("inspector-row-{index}")).w_full().min_h(32.0)
            .px(8.0).py(5.0).gap(6.0).items_start()
            .fill(c(if selected { ACCENT_SOFT } else if n % 2 == 0 { SETTINGS_FIELD } else { SETTINGS_PANEL }))
            .hover_fill(c(ACCENT_SOFT))
            .children(record.columns.iter().take(count).enumerate().map(|(n, value)| {
                let text = label(value.clone(), 12.0, 400.0, TEXT);
                cell(if i.wrap { text.wrap_anywhere() } else { text.truncate() }, n, kind)
            }));
        rows = rows.child(rune_kit::headless::Button::new(visual).label(record.columns.first().cloned().unwrap_or_default())
            .disabled(!enabled).on_press(move |s: &mut State| {
                if s.navigation_epoch() != epoch || s.characters_ui.selected != character || !s.characters_live() { return; }
                let Some(i) = s.characters_ui.inspector.as_ref().filter(|i| i.session == session && i.kind() == kind && i.ready()) else { return; };
                if i.query.indices(i.rows()).into_iter().skip(i.offset).take(PAGE).any(|row| row == index) {
                    s.inspector_select(index);
                }
            }).build());
    }
    if indices.is_empty(){rows=rows.child(col().padding(12.0).child(sk::hint(local(s,"Нет записей или совпадений.","No records or matches."))));}
    col().key("inspector-table").w_full().h(270.0).shrink().min_h(80.0).radius(7.0).border(1.0,c(SETTINGS_BORDER)).clip_rounded(7.0).child(head).child(col().key("inspector-table-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(rows))
}
fn detail(s:&State,i:&InspectorUi)->El {
    let selected=i.selected.and_then(|n|i.rows().get(n));let text=selected.map(|r|serde_json::to_string_pretty(&r.record).unwrap_or_default()).unwrap_or_else(||local(s,"Выберите строку для просмотра.","Select a row to inspect."));let mut content=col().w_full().gap(3.0).grow(1.0).min_w(0.0);
    if i.kind()==InspectorKind::Images{content=content.child(sk::hint(local(s,"Описание изображения отдельно не сохраняется в нативном Timeline.","Image descriptions are not separately persisted in native Timeline.")));}
    if let Some(r)=selected {let value=serde_json::to_string_pretty(&r.record).unwrap_or_default();content=content.child(row().key("inspector-detail-heading").w_full().items_center().child(label(local(s,"Детали записи","Record details"),12.0,600.0,TEXT).grow(1.0)).child(sk::button("inspector-copy",local(s,"Копировать","Copy"),None,false, |visual| visual.h(26.0)).on_press(move|_:&mut State,tx: &mut rune::Tx|tx.copy(value.clone())).build()));}
    content=content.child(col().key("inspector-details").w_full().grow(1.0).min_h(0.0).padding(7.0).radius(6.0).fill(c(SETTINGS_FIELD)).scroll(ScrollSpec::default()).child(label(text,11.0,400.0,TEXT).wrap_anywhere().selectable(true)));
    let mut body=row().w_full().h(130.0).shrink().min_h(85.0).gap(8.0).child(content);if i.kind()==InspectorKind::Images {let frame=el().key("inspector-image-preview").size(PREVIEW_PT,120.0).on_layout_tx(|s: &mut State, _, tx| {
        if !s.inspector_preview_scale(tx.scale()) { tx.live_only(); }
    }).radius(6.0).border(1.0,c(SETTINGS_BORDER)).fill(c(SETTINGS_FIELD)).clip_rounded(6.0);let preview=if let Some(image)=&i.image{if let Some(error)=image.error(){frame.center().child(sk::hint(error.to_string()))}else if image.is_ready(){frame.pixels_fit(image.pixels(),SurfaceFit::Fit)}else{frame.center().child(sk::hint(local(s,"Загрузка…","Loading…")))}}else{frame.center().child(sk::hint(if i.pending.is_some_and(|(_,p)|p==Pending::Image){local(s,"Загрузка…","Loading…")}else{local(s,"Нет превью","No preview")}))};body=body.child(preview);}body
}
pub(super) fn view(s:&State,layer:&mut Vec<El>) {
    let Some(i)=&s.characters_ui.inspector else{return;};let enabled=i.ready()&&s.characters_live();let mut menus=Vec::new();let indices=i.query.indices(i.rows());let count=indices.len();let next=i.offset+PAGE<count;let title=format!("{} — {}",local(s,"Просмотр данных персонажа","Character data viewer"),s.t(character_definition(s.characters_ui.selected).name));
    let mut body=col().w_full().gap(6.0).padding(12.0).shrink().min_h(0.0).child(row().w_full().items_center().gap(18.0).child(check("inspector-extended",local(s,"Расширенный вывод (все колонки)","Extended output (all columns)"),i.extended,enabled,|s|update(s,|i|i.extended=!i.extended))).child(check("inspector-wrap",local(s,"Перенос текста + авто высота строк","Wrap text + auto row height"),i.wrap,enabled,|s|update(s,|i|i.wrap=!i.wrap))).child(spacer())).child(tabs(s,i.tab,enabled)).child(toolbar(s,i,enabled&&i.snapshot.is_some(),&mut menus));
    if let Some(snapshot)=&i.snapshot {if i.kind()==InspectorKind::Images&&snapshot.image_total>i.rows().len(){body=body.child(sk::hint(format!("{} {} / {}",local(s,"Снимок последних вложений; поиск и экспорт только в пределах снимка:","Latest attachments snapshot; search and export are scoped to retained rows:"),i.rows().len(),snapshot.image_total)).key("inspector-image-snapshot-info"));}if i.kind()==InspectorKind::Embeddings {body=body.child(sk::hint(if let Some(e)=&snapshot.embedding_error{e.clone()}else{local(s,"Производный кеш текущей модели; только метаданные, без векторов.","Current model's derived cache; metadata only, no vectors.")}).key("inspector-embedding-info"));}}else if !i.ready(){body=body.child(sk::hint(local(s,"Чтение данных…","Reading data…")).key("inspector-loading"));}
    if let Some(e)=&i.error{body=body.child(label(e,12.0,400.0,DANGER).wrap().key("inspector-error"));}if let Some(n)=&i.notice{body=body.child(label(n,12.0,500.0,SUCCESS).wrap().key("inspector-notice"));}
    body=body.child(table(s,i,&indices,enabled)).child(row().w_full().items_center().gap(6.0).child(sk::button_enabled("inspector-prev","‹".into(),None,false,enabled&&i.offset>0, |visual| visual.h(28.0)).on_press(|s:&mut State|update(s,|i|{let offset=i.offset.saturating_sub(PAGE);i.reset_selection();i.offset=offset;})).build()).child(sk::hint(format!("{}–{} / {}",if count==0{0}else{i.offset+1},(i.offset+PAGE).min(count),count))).child(sk::button_enabled("inspector-next","›".into(),None,false,enabled&&next, |visual| visual.h(28.0)).on_press(|s:&mut State|update(s,|i|{let offset=i.offset+PAGE;i.reset_selection();i.offset=offset;})).build()).child(spacer()).child(sk::hint(local(s,"Только чтение · снимок","Read only · snapshot")))).child(detail(s,i));
    let footer=row().w_full().items_center().gap(8.0).padding(10.0).child(sk::button_enabled("inspector-refresh",local(s,"Обновить","Refresh"),None,false,enabled, std::convert::identity).on_press(State::inspector_refresh).build()).child(sk::button_enabled("inspector-export",local(s,"Экспорт строк","Export rows"),None,false,enabled&&i.snapshot.is_some()&&count>0, std::convert::identity).on_press(State::inspector_export).build()).child(spacer()).child(sk::button("inspector-close",local(s,"Закрыть","Close"),None,false, std::convert::identity).on_press(|s:&mut State|s.characters_ui.inspector=None).build());
    Dialog::new("characters-data",title).width(1080.0).fit().open(true).close_label(local(s,"Закрыть","Close")).on_close(|s:&mut State|s.characters_ui.inspector=None).child(col().w_full().shrink().min_h(0.0).scroll(ScrollSpec::default()).child(body)).child(footer).build(&sk::form_kit(),layer);layer.extend(menus);
}

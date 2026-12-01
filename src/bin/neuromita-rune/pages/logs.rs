use super::super::{components::{header,button},state::{Page,State},sandbox_state::InspectorTab,theme::*};
use rune::{El,ScrollSpec,col,row};
fn local(s:&State,ru:&str,en:&str)->String{if s.locale.as_str()=="ru"{ru.into()}else{en.into()}}
pub fn view(s:&State)->El{
    let u=&s.resources;let folder=u.log_file.as_ref().and_then(|path|path.parent()).map(|v|v.to_owned());let text=u.logs.as_ref().ok().cloned().unwrap_or_default();
    let top=row().w_full().items_center().gap(8.0).child(header(s,Page::Logs,local(s,"Живой журнал текущего сеанса · до 500 строк · каждые 2 с","Live session log · up to 500 lines · every 2 s")).grow(1.0).min_w(0.0))
        .child(button("logs-refresh",local(s,"Обновить","Refresh")).disabled(u.logs_loading||u.log_file.is_none()).on_press(|s:&mut State|s.refresh_resource(Page::Logs)))
        .child(button("logs-copy",local(s,"Копировать","Copy")).disabled(text.is_empty()).on_press_tx(move|_:&mut State,tx|tx.copy(text.clone())))
        .child(button("logs-sandbox-debug",local(s,"Диагностика","Diagnostics")).on_press(|s:&mut State|{s.navigate(Page::Sandbox);s.sandbox_ui.inspector=InspectorTab::Debug;s.sandbox_ui.inspector_open=true;}))
        .child(button("logs-folder",local(s,"Папка логов","Logs folder")).disabled(folder.is_none()).on_press_tx(move|s:&mut State,tx|if let Some(path)=&folder{if let Err(e)=tx.open_path(path){s.resources.logs=Err(e.to_string());}}));
    let message=match &u.logs{Err(e)=>label(e,13.0,400.0,DANGER).wrap(),Ok(text) if text.is_empty()=>body(if u.logs_loading{local(s,"Чтение журнала…","Reading log…")}else{local(s,"В журнале пока нет записей.","No log entries yet.")}),Ok(text)=>label(text,12.0,400.0,TEXT).wrap_anywhere().selectable(true)};
    col().key("page-logs").w_full().h_full().padding(PAGE_PAD).gap(16.0).fill(c(BACKGROUND)).child(top).children(u.log_file.as_ref().map(|p|label(p.display().to_string(),12.0,400.0,SUBTLE).wrap_anywhere()))
        .child(panel().key("logs-scroll").w_full().grow(1.0).min_h(0.0).padding(14.0).scroll(ScrollSpec::stick_bottom()).child(message))
}

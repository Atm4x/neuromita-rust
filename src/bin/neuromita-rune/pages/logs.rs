use super::super::{components::{header,button},state::{Page,State},sandbox_state::InspectorTab,theme::*,log_state};
use rune::{El,TextStyle,col,row};
fn local(s:&State,ru:&str,en:&str)->String{if s.locale.as_str()=="ru"{ru.into()}else{en.into()}}
pub fn view(s:&State)->El{
    let u=&s.log_ui;let source=u.path.clone();let epoch=s.navigation_epoch();
    let top=row().w_full().items_center().gap(8.0).child(header(s,Page::Logs,local(s,"Живой журнал текущего сеанса · до 500 строк · каждые 2 с","Live session log · up to 500 lines · every 2 s")).grow(1.0).min_w(0.0))
        .child(button("logs-refresh",local(s,"Обновить","Refresh"), std::convert::identity).disabled(u.loading||u.path.is_none()).on_press(|s:&mut State,tx:&mut rune::Tx|if !s.refresh_resource(Page::Logs){tx.live_only()}).build())
        .child(button("logs-copy",local(s,"Копировать","Copy"), std::convert::identity).disabled(u.error.is_some()||u.is_empty()).on_press(move|s:&mut State,tx: &mut rune::Tx|{if s.logs_visible(epoch)&&s.log_ui.error.is_none(){tx.copy(s.log_ui.copy_text());}tx.live_only();}).build())
        .child(button("logs-sandbox-debug",local(s,"Диагностика","Diagnostics"), std::convert::identity).on_press(|s:&mut State|{s.navigate(Page::Sandbox);s.sandbox_ui.inspector=InspectorTab::Debug;s.sandbox_ui.inspector_open=true;}).build())
        .child(button("logs-folder",local(s,"Папка логов","Logs folder"), std::convert::identity).disabled(source.as_ref().and_then(|p|p.parent()).is_none()).on_press(move|s:&mut State,tx: &mut rune::Tx|if let Some(path)=&source{s.open_log_folder(epoch,path,tx)}else{tx.live_only()}).build());
    let message=if let Some(error)=&u.error{label(error,13.0,400.0,DANGER).wrap()}else if u.is_empty(){body(if u.loading{local(s,"Чтение журнала…","Reading log…")}else{local(s,"В журнале пока нет записей.","No log entries yet.")})}else{
        let k=kit();
        rune_kit::LogView::new(|s:&State| &s.log_ui.document)
            .style(TextStyle::new(12.0,400.0)).palette(log_state::palette(&k))
            .plain().wrap(true).wrap_anywhere(true).stick_bottom(true).pad_x(0.0).pad_y(0.0)
            .build(s,&k).key(format!("logs-document-{}",u.epoch))
    };
    col().key("page-logs").w_full().h_full().padding(PAGE_PAD).gap(16.0).fill(c(BACKGROUND)).child(top).children(u.path.as_ref().map(|p|label(p.display().to_string(),12.0,400.0,SUBTLE).wrap_anywhere()))
        .child(panel().key("logs-scroll").w_full().grow(1.0).min_h(0.0).padding(14.0).child(message))
}

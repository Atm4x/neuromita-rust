use super::{button,local,note,sk,State,El,col,row};
use super::super::super::theme::*;
use crate::desktop_common::dataset::Action;
use neuromita::finetune::{ExportFormat,Rating};
use rune::FileDialogOptions;

pub(super) fn view(s:&State)->El{
    let u=&s.standard_ui;let ready=s.engine_live()&&!u.dataset_busy;
    let mut body=col().w_full().gap(10.0).child(button(s,"dataset-refresh",local(s,"Обновить","Refresh"),ready,|s|s.refresh_dataset()));
    let Some(result)=&u.dataset else{return body.child(note(s,"Ожидание конфигурации сборщика…","Waiting for collector configuration…"));};
    let view=match result{Ok(v)=>v,Err(e)=>return body.child(label(e,12.0,400.0,DANGER).wrap())};
    let draft=&u.dataset_draft;let edit=ready&&!draft.conflict;
    body=body.child(heading(local(s,"Конфигурация следующего запуска","Next-start configuration")))
        .child(note(s,"Запись выключена по умолчанию. Изменения конфигурации применяются после перезапуска Core.","Collection is off by default. Configuration changes take effect after Core restart."))
        .child(row().w_full().items_center().child(sk::ink(local(s,"Собирать запросы и ответы","Collect requests and responses")).grow(1.0).wrap()).child(sk::switch_control("dataset-enable",local(s,"Сбор данных","Collect data"),draft.enabled,edit,|s|s.standard_ui.dataset_draft.enabled=!s.standard_ui.dataset_draft.enabled)))
        .child(row().w_full().gap(8.0).items_center().child(sk::line_edit(&draft.directory,"dataset-directory","Dataset directory","".into(),edit,false,false,|s:&mut State|&mut s.standard_ui.dataset_draft.directory).grow(1.0).min_w(0.0))
            .child(sk::button_enabled("dataset-folder",local(s,"Выбрать папку","Choose folder"),None,false,edit).on_press_tx(|s:&mut State,tx|if !s.standard_ui.dataset_busy&&!s.standard_ui.dataset_draft.conflict{tx.open_folder(FileDialogOptions::default(),|s:&mut State,result,_|if let Ok(Some(path))=result{s.standard_ui.dataset_draft.directory.replace_text(path.to_string_lossy());});})))
        .child(row().w_full().items_center().gap(8.0).child(sk::ink(local(s,"Ограничить число записей","Limit stored records")).grow(1.0).wrap()).child(sk::switch_control("dataset-limit",local(s,"Лимит записей","Record limit"),draft.limited,edit,|s|s.standard_ui.dataset_draft.limited=!s.standard_ui.dataset_draft.limited)))
        .children(draft.limited.then(||sk::field_row(local(s,"Максимум записей","Maximum records"),sk::line_edit(&draft.max_records,"dataset-max-records","Max records","10000".into(),edit,false,false,|s:&mut State|&mut s.standard_ui.dataset_draft.max_records))))
        .children(draft.limited.then(||note(s,"При превышении лимита старые записи удаляются при сборе новых.","On exceeding the limit, older records are removed during collection.")))
        .children(draft.conflict.then(||label(local(s,"Конфигурация изменена извне. Сбросьте черновик.","Configuration changed externally. Reload the draft."),12.0,400.0,DANGER).wrap()))
        .children(draft.value().err().map(|e|label(e,12.0,400.0,DANGER).wrap()))
        .child(row().gap(8.0).child(button(s,"dataset-config-reset",local(s,"Сбросить","Reset"),ready&&(draft.dirty()||draft.conflict),|s|if let Some(Ok(v))=&s.standard_ui.dataset{s.standard_ui.dataset_draft.load(v);})).child(sk::button_enabled("dataset-config-save",local(s,"Сохранить для перезапуска","Save for restart"),None,true,edit&&draft.dirty()&&draft.value().is_ok()).on_press(|s:&mut State|s.save_dataset())));
    body=body.child(divider()).child(heading(local(s,"Текущий сборщик","Active collector")));
    let Some(v)=&view.active else{return body.child(note(s,"Сборщик ещё не запущен. Сохраните конфигурацию и перезапустите Core.","No collector is loaded. Save configuration and restart Core."));};
    body=body.child(sk::value_row(local(s,"Сбор данных","Collection"),local(s,if v.enabled{"Включён"}else{"Выключен"},if v.enabled{"Enabled"}else{"Disabled"})))
        .child(sk::value_row(local(s,"Папка","Folder"),v.directory.display().to_string())).child(sk::value_row(local(s,"Всего записей","Total records"),v.stats.total.to_string())).child(sk::value_row(local(s,"Оценено","Rated"),v.stats.rated.to_string())).child(sk::value_row(local(s,"В очереди","Queued"),v.delivery.pending.to_string()));
    if let Some(error)=&v.delivery.last_error{body=body.child(label(error,12.0,400.0,DANGER).wrap());}
    let mut exports=row().w_full().gap(8.0).flex_wrap();
    for (i,(format,name)) in [(ExportFormat::RawJsonl,"JSONL"),(ExportFormat::ShareGpt,"ShareGPT"),(ExportFormat::ChatMl,"ChatML")].into_iter().enumerate(){exports=exports.child(sk::button_enabled(&format!("dataset-export-{i}"),format!("{} {name}",local(s,"Экспорт","Export")),None,false,ready).on_press_tx(move|s:&mut State,tx|if ready&&!s.standard_ui.dataset_busy{tx.save_file(FileDialogOptions{title:local(s,"Экспорт набора данных","Export dataset"),file_name:Some(format!("dataset-{name}.jsonl")),..Default::default()},move|s:&mut State,result,_|match result{Ok(Some(path))=>s.export_dataset(format,path),Ok(None)=>{},Err(e)=>s.standard_ui.dataset_export=Some(Err(e.to_string()))});}));}
    body=body.child(exports);
    if let Some(r)=&u.dataset_export{body=body.child(sk::hint(match r{Ok(r)=>format!("{}: {} · {}",local(s,"Экспортировано","Exported"),r.written,r.output.display()),Err(e)=>e.clone()}));}
    body=body.child(divider()).child(heading(format!("{} · {} / {}",local(s,"Записи","Records"),v.samples.rows.len(),v.samples.matched)));
    for sample in &v.samples.rows{let id=sample.id;let directory=v.directory.clone();let model=sample.model.as_deref().unwrap_or("—");
        body=body.child(row().w_full().gap(8.0).items_center().child(col().grow(1.0).min_w(0.0).gap(3.0).child(label(format!("{} · {model}",sample.character_id),12.0,600.0,TEXT).wrap_anywhere()).child(label(sample.timestamp.to_rfc3339(),11.0,400.0,MUTED))).children([(Rating::Positive,'\u{f164}'),(Rating::Negative,'\u{f165}')].into_iter().map(move|(rating,icon)|{let directory=directory.clone();sk::button_enabled(&format!("dataset-rate-{id}-{}",rating.as_i8()),String::new(),Some(icon),sample.rating==Some(rating),ready).w(36.0).on_press(move|s:&mut State|s.dataset_action(Action::Rate{directory:directory.clone(),id,rating}))})));}
    let clear=ready&&!v.enabled&&v.delivery.pending==0&&v.stats.total>0;
    if u.dataset_clear{let directory=v.directory.clone();let total=v.stats.total;body=body.child(panel().padding(12.0).gap(8.0).child(label(format!("{}: {total}",local(s,"Удалить все записи и оценки","Delete all records and ratings")),13.0,650.0,DANGER)).child(row().gap(8.0).child(button(s,"dataset-clear-cancel",local(s,"Отмена","Cancel"),ready,|s|s.standard_ui.dataset_clear=false)).child(sk::button_enabled("dataset-clear-confirm",local(s,"Удалить","Delete"),None,true,clear).on_press(move|s:&mut State|s.dataset_action(Action::Clear{directory:directory.clone(),total})))));}else{body=body.child(button(s,"dataset-clear",local(s,"Очистить набор данных","Clear dataset"),clear,|s|s.standard_ui.dataset_clear=true));}
    body.children((v.enabled||v.delivery.pending>0).then(||note(s,"Для очистки остановите сбор данных и перезапустите Core.","Disable collection and restart Core before clearing.")))
}

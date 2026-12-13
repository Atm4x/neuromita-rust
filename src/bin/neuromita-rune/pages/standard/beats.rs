//! Presentation of the shared GameLink DSP cache and explicit music scope.
use super::{button,local,note,sk,toggle,Section,State,Page};
use neuromita::settings::BeatSettings;
use rune::{El,col,row};

pub(super) fn view(s:&State,v:&BeatSettings)->El {
    let ui=&s.beat_ui;
    let busy=ui.ticket().is_some();
    let editable=s.standard_editable();
    let live=s.engine_live();
    let mut next=v.clone(); next.enabled=!v.enabled;
    let expected=v.clone();
    let epoch=s.navigation_epoch();
    let current=v.media_root.as_ref().map(|p|p.display().to_string()).unwrap_or_else(||local(s,"Не выбрана","Not selected"));
    let mut body=col().w_full().gap(8.0)
        .child(toggle(s,"beats-enable",local(s,"Синхронизация покачивания от бита","Enable beat synchronization"),v.enabled,v.media_root.is_some(),Section::Beats(next)))
        .child(sk::value_row(local(s,"Режим обработки","Processing backend"),"DSP (WAV)".into()))
        .child(note(s,"Auto использует нативный DSP. Beat This и Librosa пока не подключены.","Auto uses native DSP. Beat This and Librosa are not connected."))
        .child(sk::value_row(local(s,"Музыкальная папка","Music directory"),current))
        .child(row().w_full().gap(8.0)
            .child(sk::button_enabled("beats-folder",local(s,"Выбрать папку","Choose folder"),None,false,editable, std::convert::identity).on_press(move|s:&mut State,tx: &mut rune::Tx|{
                s.choose_beat_folder(epoch,expected.clone(),tx);
            }).build())
            .child(button(s,"beats-clear",local(s,"Сбросить","Clear"),editable&&v.media_root.is_some(),|s|s.save_standard(Section::Beats(BeatSettings::default())))))
        .child(button(s,"game-open-hub","AI Hub".into(),true,|s|s.navigate(Page::AiHub)));
    let mut cache=col().w_full().gap(8.0);
    if let Some(Ok(view))=&ui.view {
        let status=if view.enabled!=v.enabled||view.media_root!=v.media_root {local(s,"Обновите статус","Refresh status")}else if view.ready{local(s,"Готов","Ready")}else if v.enabled{local(s,"Папка недоступна","Directory unavailable")}else{local(s,"Выключено","Disabled")};
        cache=cache.child(sk::value_row(local(s,"Статус","Status"),status))
            .child(sk::value_row(local(s,"Записей в кеше","Cache entries"),view.stats.entries.to_string()))
            .child(sk::value_row(local(s,"Размер кеша","Cache size"),format!("{:.1} KiB",view.stats.bytes as f64/1024.0)));
        cache=cache.child(sk::button_enabled("beats-cache-open",local(s,"Открыть папку кеша","Open cache folder"),None,false,live&&!busy&&!ui.folder.pending(), std::convert::identity).on_press(|s:&mut State,tx: &mut rune::Tx|s.open_beat_cache_folder(tx)).build());
    }else if let Some(Err(e))=&ui.view{cache=cache.child(sk::hint(e.clone()));}
    else{cache=cache.child(note(s,"Статистика ещё не получена.","Cache status has not been loaded."));}
    cache=cache.child(row().w_full().gap(8.0)
        .child(button(s,"beats-refresh",local(s,"Обновить","Refresh"),live&&!busy,|s|s.beat_cache(false)))
        .child(button(s,"beats-index",local(s,"Индексировать WAV","Index WAV files"),live&&editable&&v.enabled&&!busy,|s|s.beat_cache(true))));
    if ui.indexing() {
        cache=cache.child(button(s,"beats-cancel",if ui.cancelling(){local(s,"Отмена…","Cancelling…")}else{local(s,"Отменить","Cancel")},live&&!ui.cancelling(),|s|s.cancel_beat_index()));
    }
    if ui.summary().is_some() {
        cache=cache.child(row().min_h(26.0).gap(10.0).items_center()
            .child(sk::ink(local(s,"Обработано / из кеша / новых / ошибок","Processed / hits / generated / failed")).grow(1.0).wrap())
            .child(sk::ink(ui.text().get().to_string()).key("beats-progress").wrap().live_text_reflow(ui.text())));
    }
    if let Some(result)=&ui.result {
        cache=cache.child(sk::hint(match result{Ok(_)=>local(s,"Индексирование завершено","Indexing completed"),Err(e)=>e.clone()}));
    }
    cache=cache.child(note(s,"Индексируются только WAV внутри выбранной папки. Готовые записи переиспользуются; кеш не удаляется.","Only WAV files inside the selected directory are indexed. Existing entries are reused; the cache is not deleted."));
    body=body.child(super::section(s,"beats-cache",local(s,"Кеш","Cache"),local(s,"Статистика и индексирование","Statistics and indexing"),'\u{f07b}',true,cache));
    body
}

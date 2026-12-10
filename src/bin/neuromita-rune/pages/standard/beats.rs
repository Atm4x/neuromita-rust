//! Presentation of the shared GameLink DSP cache and explicit music scope.
use super::{button,local,note,sk,toggle,Section,State,Page};
use neuromita::settings::BeatSettings;
use rune::{El,FileDialogOptions,col,row};

pub(super) fn view(s:&State,v:&BeatSettings)->El {
    let ui=&s.standard_ui;
    let busy=ui.beat_ticket.is_some();
    let editable=s.standard_editable();
    let live=s.engine_live();
    let mut next=v.clone(); next.enabled=!v.enabled;
    let expected=v.clone();
    let current=v.media_root.as_ref().map(|p|p.display().to_string()).unwrap_or_else(||local(s,"Не выбрана","Not selected"));
    let mut body=col().w_full().gap(8.0)
        .child(toggle(s,"beats-enable",local(s,"Синхронизация покачивания от бита","Enable beat synchronization"),v.enabled,v.media_root.is_some(),Section::Beats(next)))
        .child(sk::value_row(local(s,"Режим обработки","Processing backend"),"DSP (WAV)".into()))
        .child(note(s,"Auto использует нативный DSP. Beat This и Librosa пока не подключены.","Auto uses native DSP. Beat This and Librosa are not connected."))
        .child(sk::value_row(local(s,"Музыкальная папка","Music directory"),current))
        .child(row().w_full().gap(8.0)
            .child(sk::button_enabled("beats-folder",local(s,"Выбрать папку","Choose folder"),None,false,editable).on_press(move|s:&mut State,tx: &mut rune::Tx|{
                if !s.standard_editable(){return;}
                let expected=expected.clone();
                tx.open_folder(FileDialogOptions::default(),move|s:&mut State,result,_|match result {
                    Ok(Some(path))=>{
                        if s.settings.as_ref().is_some_and(|v|v.values.beats==expected)&&s.standard_editable(){
                            let mut next=expected.clone();next.media_root=Some(path);s.save_standard(Section::Beats(next));
                        }
                    },Ok(None)=>{},Err(e)=>s.error=Some(e.to_string()),
                });
            }))
            .child(button(s,"beats-clear",local(s,"Сбросить","Clear"),editable&&v.media_root.is_some(),|s|s.save_standard(Section::Beats(BeatSettings::default())))))
        .child(button(s,"game-open-hub","AI Hub".into(),true,|s|s.navigate(Page::AiHub)));
    let mut cache=col().w_full().gap(8.0);
    if let Some(Ok(view))=&ui.beat_view {
        let status=if view.enabled!=v.enabled||view.media_root!=v.media_root {local(s,"Обновите статус","Refresh status")}else if view.ready{local(s,"Готов","Ready")}else if v.enabled{local(s,"Папка недоступна","Directory unavailable")}else{local(s,"Выключено","Disabled")};
        cache=cache.child(sk::value_row(local(s,"Статус","Status"),status))
            .child(sk::value_row(local(s,"Записей в кеше","Cache entries"),view.stats.entries.to_string()))
            .child(sk::value_row(local(s,"Размер кеша","Cache size"),format!("{:.1} KiB",view.stats.bytes as f64/1024.0)));
        let path=view.cache_root.clone();
        cache=cache.child(sk::button_enabled("beats-cache-open",local(s,"Открыть папку кеша","Open cache folder"),None,false,live&&!busy).on_press(move|s:&mut State,tx: &mut rune::Tx|{
            if !s.engine_live()||s.standard_ui.beat_ticket.is_some(){return;}
            if let Err(e)=std::fs::create_dir_all(&path){s.error=Some(e.to_string());return;}
            if let Err(e)=tx.open_path(&path){s.error=Some(e.to_string());}
        }));
    }else if let Some(Err(e))=&ui.beat_view{cache=cache.child(sk::hint(e.clone()));}
    else{cache=cache.child(note(s,"Статистика ещё не получена.","Cache status has not been loaded."));}
    cache=cache.child(row().w_full().gap(8.0)
        .child(button(s,"beats-refresh",local(s,"Обновить","Refresh"),live&&!busy,|s|s.beat_cache(false)))
        .child(button(s,"beats-index",local(s,"Индексировать WAV","Index WAV files"),live&&editable&&v.enabled&&!busy,|s|s.beat_cache(true))));
    if ui.beat_indexing {
        cache=cache.child(button(s,"beats-cancel",if ui.beat_cancelling{local(s,"Отмена…","Cancelling…")}else{local(s,"Отменить","Cancel")},live&&!ui.beat_cancelling,|s|s.cancel_beat_index()));
    }
    if let Some(summary)=ui.beat_progress {
        cache=cache.child(sk::value_row(local(s,"Обработано / из кеша / новых / ошибок","Processed / hits / generated / failed"),format!("{} / {} / {} / {}",summary.scanned,summary.cache_hits,summary.generated,summary.failed)));
    }
    if let Some(result)=&ui.beat_result {
        cache=cache.child(sk::hint(match result{Ok(_)=>local(s,"Индексирование завершено","Indexing completed"),Err(e)=>e.clone()}));
    }
    cache=cache.child(note(s,"Индексируются только WAV внутри выбранной папки. Готовые записи переиспользуются; кеш не удаляется.","Only WAV files inside the selected directory are indexed. Existing entries are reused; the cache is not deleted."));
    body=body.child(super::section(s,"beats-cache",local(s,"Кеш","Cache"),local(s,"Статистика и индексирование","Statistics and indexing"),'\u{f07b}',true,cache));
    body
}

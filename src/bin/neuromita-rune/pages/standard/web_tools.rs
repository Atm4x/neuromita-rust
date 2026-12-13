use super::{local, note, sk, State, El, col, row};
use neuromita::generation::ToolSettings;

pub(super) fn view(s:&State, tools:&ToolSettings)->El {
    let draft=&s.web_ui;
    let ready=s.standard_editable()&&!draft.conflict;
    let validation=draft.value(tools);
    col().gap(8.0)
        .child(sk::field_row(local(s,"HTTPS endpoint поиска","HTTPS search endpoint"),sk::line_edit(&draft.endpoint,"web-search-endpoint","HTTPS endpoint","https://search.example.org/search".into(),ready,|s:&mut State|&mut s.web_ui.endpoint)))
        .child(sk::field_row(local(s,"Разрешённые домены","Allowed domains"),sk::line_edit(&draft.hosts,"web-reader-hosts","Allowed domains","example.org, docs.example.org".into(),ready,|s:&mut State|&mut s.web_ui.hosts)))
        .child(note(s,"Домены указываются через запятую. Пустое поле отключает соответствующий инструмент. Сохранение не отправляет сетевой запрос.","Separate domains with commas. An empty field disables its tool. Saving does not issue a network request."))
        .children(validation.as_ref().err().map(|error|sk::hint(error)))
        .children(draft.conflict.then(||note(s,"Конфигурация изменена извне. Обновите черновик.","Configuration changed externally. Reload the draft.")))
        .child(row().gap(8.0)
            .child(sk::button_enabled("web-config-reset",local(s,"Сбросить","Reset"),None,false,s.standard_editable()&&(draft.dirty()||draft.conflict), std::convert::identity).on_press(|s:&mut State|if let Some(v)=&s.settings{s.web_ui.load(&v.values.tools.web)}).build())
            .child(sk::button_enabled("web-config-save",local(s,"Сохранить","Save"),None,true,ready&&draft.dirty()&&validation.is_ok(), std::convert::identity).on_press(|s:&mut State|s.save_web_draft()).build()))
}

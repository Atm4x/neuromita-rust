use super::{local, note, sk, toggle, State, El, col, row, Section};
use neuromita::{reminders::{AmbiguousPolicy, NonexistentPolicy, TimeZoneId}, settings::RemindersSettings};

pub(super) fn view(s: &State, values: &RemindersSettings) -> El {
    let ready=s.standard_editable();
    let mut enabled=values.clone(); enabled.enabled=!enabled.enabled;
    let draft=&s.reminders_ui.zone;
    let parsed=TimeZoneId::parse(&draft.text);
    let valid=parsed.as_ref().is_ok_and(|zone|zone!=&values.timezone);
    let zone_error=parsed.is_err();
    col().gap(8.0)
        .child(toggle(s,"reminders-enabled",local(s,"Включить напоминания","Enable reminders"),values.enabled,true,Section::Reminders(enabled)))
        .child(sk::field_row(local(s,"Часовой пояс (IANA)","Time zone (IANA)"),sk::line_edit(draft,"reminders-zone","IANA","Europe/Moscow".into(),ready,|s:&mut State|&mut s.reminders_ui.zone)))
        .child(row().gap(8.0).child(sk::button_enabled("reminders-zone-save",local(s,"Сохранить пояс","Save time zone"),None,false,ready&&valid, std::convert::identity).on_press(|s:&mut State|s.save_reminder_zone()).build())
            .child(sk::button_enabled("reminders-zone-host",local(s,"Системный пояс","System time zone"),None,false,ready, std::convert::identity).on_press(|s:&mut State|match neuromita::reminders::system_timezone(){Ok(zone)=>s.reminders_ui.zone.replace_text(zone.as_str()),Err(error)=>s.error=Some(error.to_string())}).build()))
        .children(zone_error.then(||note(s,"Введите действительное имя часового пояса IANA.","Enter a valid IANA time-zone name.")))
        .child(sk::ink(local(s,"Повторяющееся местное время","Ambiguous local time")))
        .child(row().gap(6.0).children([(AmbiguousPolicy::Earliest,"early","Первое","Earlier"),(AmbiguousPolicy::Latest,"late","Второе","Later")].into_iter().map(|(policy,key,ru,en)|{let mut next=values.clone();next.policy.ambiguous=policy;sk::button_enabled(&format!("reminders-ambiguous-{key}"),local(s,ru,en),None,values.policy.ambiguous==policy,ready, std::convert::identity).on_press(move|s:&mut State|s.save_standard(Section::Reminders(next.clone()))).build()})))
        .child(sk::ink(local(s,"Несуществующее местное время","Nonexistent local time")))
        .child(row().gap(6.0).children([(NonexistentPolicy::ShiftForward,"shift","Сдвинуть вперёд","Shift forward"),(NonexistentPolicy::Reject,"reject","Отклонить","Reject")].into_iter().map(|(policy,key,ru,en)|{let mut next=values.clone();next.policy.nonexistent=policy;sk::button_enabled(&format!("reminders-nonexistent-{key}"),local(s,ru,en),None,values.policy.nonexistent==policy,ready, std::convert::identity).on_press(move|s:&mut State|s.save_standard(Section::Reminders(next.clone()))).build()})))
        .child(note(s,"Политика применяется при расчёте местного времени напоминаний; сохранённые события Timeline не переписываются.","The policy applies when resolving local reminder times; existing Timeline events are not rewritten."))
}

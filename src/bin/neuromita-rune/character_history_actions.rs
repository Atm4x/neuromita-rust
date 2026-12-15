//! Explicit confirmation of changes to the viewed, character-scoped Timeline prefix.
use super::{characters_state::HistoryPending, settings_kit as sk, state::State, strings as tr, theme::*};
use crate::desktop_common::contracts::{
    CharacterHistoryAction as Action, CharacterHistoryOutcome as Outcome, Command,
};
use neuromita::{
    character::CharacterId,
    presentation::{ConversationChange, ConversationChangePreview, ConversationHistoryPage},
    request::TimelineFence,
    timeline::EventId,
};
use rune::{El, FileDialogOptions, ScrollSpec, TextEdit, TextStyle, col, row, text_input};

struct EditDraft {
    id: EventId,
    original: String,
    content: TextEdit,
    can_revise: bool,
}
#[derive(Default)]
pub(super) struct HistoryActions {
    draft: Option<EditDraft>,
    preview: Option<Box<ConversationChangePreview>>,
    exported: bool,
}
impl HistoryActions {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn dirty(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|d| d.original != d.content.text)
    }
    pub fn browse(&self) -> bool {
        self.preview.is_none() && !self.dirty()
    }
    pub fn selected(&self, id: EventId) -> bool {
        self.draft.as_ref().is_some_and(|d| d.id == id)
    }
}
fn fence(page: &ConversationHistoryPage) -> TimelineFence {
    TimelineFence {
        at: page.at,
        selection: page.selection,
    }
}
impl State {
    pub fn character_history_select(&mut self, id: EventId) {
        let Some(h) = self
            .characters_ui
            .history
            .as_mut()
            .filter(|h| h.pending.is_none() && h.actions.browse())
        else {
            return;
        };
        let Some(m) = h
            .page
            .as_ref()
            .and_then(|p| p.messages.iter().find(|m| m.event_id == id))
        else {
            return;
        };
        h.actions.draft = Some(EditDraft {
            id,
            original: m.content.clone(),
            content: TextEdit::new(&m.content),
            can_revise: m
                .fields
                .get("content")
                .is_some_and(serde_json::Value::is_string),
        });
        h.error = None;
    }
    fn character_history_request(&mut self, action: Action) {
        if !self.characters_live() {
            return;
        }
        let Some(h) = self
            .characters_ui
            .history
            .as_ref()
            .filter(|h| h.pending.is_none())
        else {
            return;
        };
        let Some(p) = &h.page else {
            return;
        };
        let character = p.character;
        self.characters_ui.history_ticket = self.characters_ui.history_ticket.wrapping_add(1);
        let ticket = self.characters_ui.history_ticket;
        let pending = match &action {
            Action::Preview(..) => HistoryPending::Preview(ticket),
            Action::Apply(..) => HistoryPending::Apply(ticket),
            Action::Export(..) => HistoryPending::Export(ticket),
        };
        let sent = self.dispatch(Command::CharacterHistoryAction(ticket, character, action));
        let h = self.characters_ui.history.as_mut().unwrap();
        h.pending = sent.then_some(pending);
        h.error = if sent { None } else { self.error.clone() };
        h.actions.exported = false;
    }
    fn history_preview(&mut self, operation: ConversationChange) {
        let Some(h) = self
            .characters_ui
            .history
            .as_ref()
            .filter(|h| h.pending.is_none() && h.actions.preview.is_none())
        else {
            return;
        };
        let Some(page) = &h.page else {
            return;
        };
        self.character_history_request(Action::Preview(fence(page), operation));
    }
    fn history_revise(&mut self) {
        let Some(d) = self
            .characters_ui
            .history
            .as_ref()
            .and_then(|h| h.actions.draft.as_ref())
        else {
            return;
        };
        if d.can_revise && d.original != d.content.text && !d.content.text.trim().is_empty() {
            self.history_preview(ConversationChange::ReviseMessage(
                d.id,
                d.content.text.clone(),
            ));
        }
    }
    fn history_hide(&mut self) {
        let Some(h) = self
            .characters_ui
            .history
            .as_ref()
            .filter(|h| h.actions.browse())
        else {
            return;
        };
        if let Some(d) = &h.actions.draft {
            self.history_preview(ConversationChange::HideMessage(d.id));
        }
    }
    fn history_confirm(&mut self) {
        let Some(h) = self
            .characters_ui
            .history
            .as_mut()
            .filter(|h| h.pending.is_none())
        else {
            return;
        };
        if let Some(plan) = h.actions.preview.take() {
            self.character_history_request(Action::Apply(plan));
        }
    }
    fn history_export(&mut self, tx: &mut rune::Tx) {
        let Some(h) = self
            .characters_ui
            .history
            .as_ref()
            .filter(|h| h.pending.is_none() && h.actions.browse())
        else {
            return;
        };
        let Some(p) = &h.page else {
            return;
        };
        let character = p.character;
        let expected = fence(p);
        let ticket = self.characters_ui.history_ticket;
        tx.save_file(
            FileDialogOptions {
                title: self.t(tr::history_export()),
                file_name: Some(format!("{}-visible-history.json", character.as_str())),
                ..Default::default()
            }
            .filter("JSON", &["json"]),
            move |s: &mut State, result, _| {
                if s.characters_ui.history_ticket != ticket
                    || !s.characters_ui.history.as_ref().is_some_and(|h| {
                        h.pending.is_none()
                            && h.actions.browse()
                            && h.page
                                .as_ref()
                                .is_some_and(|p| p.character == character && fence(p) == expected)
                    })
                {
                    return;
                }
                match result {
                    Ok(Some(path)) => s.character_history_request(Action::Export(expected, path)),
                    Ok(None) => {}
                    Err(e) => s.characters_ui.history.as_mut().unwrap().error = Some(e.to_string()),
                }
            },
        );
    }
    pub fn character_history_action_result(
        &mut self,
        ticket: u64,
        character: CharacterId,
        result: Result<Outcome, String>,
    ) -> bool {
        if self.characters_ui.selected != character {
            return false;
        }
        let Some(h) = self
            .characters_ui
            .history
            .as_mut()
            .filter(|h| h.pending.and_then(HistoryPending::action_ticket) == Some(ticket))
        else {
            return false;
        };
        let pending = h.pending.take().expect("admitted history action");
        match (pending, result) {
            (HistoryPending::Preview(_), Ok(Outcome::Preview(p)))
                if p.character() == character
                    && h.page
                        .as_ref()
                        .is_some_and(|page| p.timeline_fence() == fence(page)) =>
            {
                h.actions.preview = Some(p)
            }
            (HistoryPending::Apply(_), Ok(Outcome::Applied(refresh))) => {
                h.actions.reset();
                h.page = None;
                match refresh {
                    Ok(p) if p.character == character => h.page = Some(p),
                    Ok(_) => h.error = Some("History change committed; refresh identity mismatch".into()),
                    Err(e) => h.error = Some(format!("History change committed; refresh failed: {e}")),
                }
            }
            (HistoryPending::Export(_), Ok(Outcome::Exported(publication))) => {
                h.actions.exported = true;
                if let neuromita::export_publication::ExportPublication::PublishedDurabilityUnconfirmed(warning) = publication {
                    h.error = Some(format!("Export published; durability unconfirmed: {warning}"));
                }
            }
            (_, Ok(_)) => h.error = Some("History result identity mismatch".into()),
            (_, Err(e)) => h.error = Some(e),
        }
        true
    }
}

pub(super) fn view(s: &State) -> El {
    let h = s.characters_ui.history.as_ref().unwrap();
    let a = &h.actions;
    let idle = h.pending.is_none() && s.characters_live();
    let browse = idle && a.browse();
    let mut body = col().key("characters-history-actions").w_full().gap(8.0);
    if let Some(d) = &a.draft {
        body = body
            .child(sk::ink(s.t(tr::history_edit())).key("history-edit-label"))
            .child(
                col()
                    .key("history-edit-scroll")
                    .w_full()
                    .h(84.0)
                    .padding(8.0)
                    .fill(c(SETTINGS_FIELD))
                    .border(1.0, c(SETTINGS_BORDER))
                    .radius(8.0)
                    .scroll(ScrollSpec::default())
                    .child(
                        text_input(&d.content, TextStyle::new(12.0, 400.0).lh(18.0))
                            .key("history-edit-content")
                            .label(s.t(tr::history_edit()))
                            .w_full()
                            .min_h(24.0)
                            .wrap_anywhere()
                            .color(c(TEXT))
                            .focusable(idle && d.can_revise && a.preview.is_none())
                            .disabled(!idle || !d.can_revise || a.preview.is_some())
                            .on_edit(|s: &mut State| {
                                &mut s
                                    .characters_ui
                                    .history
                                    .as_mut()
                                    .unwrap()
                                    .actions
                                    .draft
                                    .as_mut()
                                    .unwrap()
                                    .content
                            }),
                    ),
            )
            .child(
                row()
                    .key("history-edit-actions")
                    .gap(8.0)
                    .child(
                        sk::button_enabled(
                            "history-edit-save",
                            s.t(tr::api_save()),
                            None,
                            true,
                            idle && d.can_revise
                                && a.dirty()
                                && a.preview.is_none()
                                && !d.content.text.trim().is_empty(), std::convert::identity)
                        .on_press(|s: &mut State| s.history_revise()).build(),
                    )
                    .child(
                        sk::button_enabled(
                            "history-hide",
                            s.t(tr::history_hide()),
                            None,
                            false,
                            browse, std::convert::identity)
                        .on_press(|s: &mut State| s.history_hide()).build(),
                    )
                    .child(
                        sk::button_enabled(
                            "history-edit-discard",
                            s.t(tr::api_cancel()),
                            None,
                            false,
                            idle && a.preview.is_none(), std::convert::identity)
                        .on_press(|s: &mut State| {
                            if let Some(h)=s.characters_ui.history.as_mut().filter(|h|h.pending.is_none()&&h.actions.preview.is_none()){h.actions.draft=None;}
                        }).build(),
                    ),
            );
    }
    if let Some(p) = &a.preview {
        let note=match p.operation(){ConversationChange::ClearMessages=>s.t(neuromita::localization::i18n("conversation.clear.body","Сообщения будут скрыты только для этого персонажа. Исходные события сохранятся.")),ConversationChange::HideMessage(_)=>s.t(tr::history_hide_note()),ConversationChange::ReviseMessage(_,_)=>s.t(tr::history_revise_note()),ConversationChange::ResetContext=>s.t(neuromita::localization::i18n("conversation.reset.body","Начнётся новый контекст персонажа. Прежние события сохранятся; запросы со старым контекстом потеряют актуальность."))};
        body = body.child(
            col()
                .key("history-confirmation")
                .w_full()
                .gap(6.0)
                .padding(10.0)
                .radius(8.0)
                .border(1.0, c(ACCENT))
                .child(sk::hint(format!("{} ({})", note, p.message_count())))
                .child(
                    row()
                        .gap(8.0)
                        .child(
                            sk::button_enabled(
                                "history-confirm",
                                s.t(neuromita::localization::i18n(
                                    "conversation.confirm",
                                    "Подтвердить",
                                )),
                                None,
                                true,
                                idle, std::convert::identity)
                            .on_press(|s: &mut State| s.history_confirm()).build(),
                        )
                        .child(
                            sk::button_enabled(
                                "history-cancel",
                                s.t(tr::api_cancel()),
                                None,
                                false,
                                idle, std::convert::identity)
                            .on_press(|s: &mut State| {
                                s.characters_ui.history.as_mut().unwrap().actions.preview = None
                            }).build(),
                        ),
                ),
        );
    }
    body = body.child(
        row()
            .key("history-page-actions")
            .gap(8.0)
            .child(
                sk::button_enabled(
                    "history-export",
                    s.t(tr::history_export()),
                    Some('\u{f56e}'),
                    false,
                    browse, std::convert::identity)
                .on_press(|s: &mut State, tx: &mut rune::Tx| s.history_export(tx)).build(),
            )
            .child(
                sk::button_enabled(
                    "history-clear",
                    s.t(tr::history_clear()),
                    None,
                    false,
                    browse && h.page.as_ref().is_some_and(|p| p.total > 0), std::convert::identity)
                .on_press(|s: &mut State| {
                    if s.characters_ui
                        .history
                        .as_ref()
                        .is_some_and(|h| h.actions.browse())
                    {
                        s.history_preview(ConversationChange::ClearMessages)
                    }
                }).build(),
            ),
    );
    if a.exported {
        body = body.child(sk::hint(s.t(tr::history_exported())).key("history-exported"));
    }
    body
}

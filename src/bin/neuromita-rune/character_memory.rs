//! Snapshot-fenced memory editor. Canonical mutation and transfer stay in Core.
use super::{settings_kit as sk, state::State, theme::*};
use crate::desktop_common::contracts::{
    CharacterMemoryAction as Action, CharacterMemoryOutcome as Outcome, Command,
    MemoryMaintenancePlan as Plan, MemoryMaintenanceRequest as Maintenance,
};
use neuromita::{
    character::{CharacterId, character_definition},
    knowledge::{maintenance::GraphMaintenanceMode, memory_transfer::MemoryImportPreview},
    localization::i18n,
    memory::{MemoryCommand, MemoryId, MemoryKind, MemoryPriority, MemoryRecord, MemoryState},
    presentation::{MemoryListPage, MemoryListQuery},
};
use rune::{El, FileDialogOptions, ScrollSpec, TextEdit, TextStyle, col, row, text_input};
use rune_kit::Dialog;
use uuid::Uuid;

fn tr(s: &State, key: &str, source: &str) -> String {
    s.t(i18n(key, source))
}

struct Draft {
    id: Option<MemoryId>,
    original: String,
    content: TextEdit,
    delete_confirm: bool,
    recall_query: TextEdit,
    recall_pending: Option<Uuid>,
    recall_result: Option<Result<Option<String>, String>>,
}
impl Draft {
    fn new(record: Option<&MemoryRecord>) -> Self {
        let original = record.map(|r| r.content.clone()).unwrap_or_default();
        Self {
            id: record.map(|r| r.id),
            content: TextEdit::new(&original),
            original,
            delete_confirm: false,
            recall_query: TextEdit::new(""),
            recall_pending: None,
            recall_result: None,
        }
    }
    fn dirty(&self) -> bool {
        self.content.text != self.original
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MemoryOutcomeKind {
    Page,
    ImportPreview,
    MaintenancePreview,
    Exported,
}

impl MemoryOutcomeKind {
    fn for_action(action: &Action) -> Self {
        match action {
            Action::Read | Action::Edit(..) | Action::ApplyImport(..) | Action::ApplyMaintenance(..) => Self::Page,
            Action::PreviewImport(..) => Self::ImportPreview,
            Action::PreviewMaintenance(..) => Self::MaintenancePreview,
            Action::Export(..) => Self::Exported,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct MemoryPending {
    ticket: Uuid,
    kind: MemoryOutcomeKind,
}

pub(super) struct MemoryDialog {
    session: Uuid,
    character: CharacterId,
    pub page: Option<Box<MemoryListPage>>,
    pub(super) graph: Option<super::character_memory_graph::GraphBrowser>,
    pub pending: Option<MemoryPending>,
    pub error: Option<String>,
    exported: bool,
    offset: usize,
    search: TextEdit,
    query: String,
    draft: Option<Draft>,
    import: Option<Box<MemoryImportPreview>>,
    maintenance: Option<Box<Plan>>,
    maintenance_open: bool,
    capacity: TextEdit,
}
impl MemoryDialog {
    fn new(character: CharacterId) -> Self {
        Self {
            session: Uuid::new_v4(),
            character,
            page: None,
            graph: None,
            pending: None,
            error: None,
            exported: false,
            offset: 0,
            search: TextEdit::new(""),
            query: String::new(),
            draft: None,
            import: None,
            maintenance: None,
            maintenance_open: false,
            capacity: TextEdit::new(neuromita::memory::MAX_ACTIVE_FACTS.to_string()),
        }
    }
    fn dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(Draft::dirty)
    }
    fn idle(&self) -> bool {
        self.pending.is_none() && self.import.is_none() && self.maintenance.is_none()
    }
    pub(super) fn browse(&self) -> bool {
        self.idle() && !self.dirty()
    }
    pub(super) fn observes_graph_capability(&self) -> bool {
        self.page.is_some() && self.graph.is_none() && self.maintenance_open
    }
    #[cfg(test)]
    pub(super) fn recall_ticket(&self) -> Option<Uuid> {
        self.draft.as_ref()?.recall_pending
    }
    #[cfg(test)]
    pub(super) fn recall_result(&self) -> Option<&Result<Option<String>, String>> {
        self.draft.as_ref()?.recall_result.as_ref()
    }
    fn record(&self) -> Option<&MemoryRecord> {
        let id = self.draft.as_ref()?.id?;
        self.page
            .as_ref()?
            .snapshot()
            .records()
            .iter()
            .find(|r| r.id == id)
    }
    fn select(&mut self, id: Option<MemoryId>) {
        if !self.browse() {
            return;
        }
        let record = id.and_then(|id| {
            self.page
                .as_ref()?
                .snapshot()
                .records()
                .iter()
                .find(|r| r.id == id)
        });
        if id.is_some() && record.is_none() {
            return;
        }
        self.draft = Some(Draft::new(record));
        self.error = None;
    }
    fn paginate(&mut self, offset: usize, search: bool) {
        if !self.browse() {
            return;
        }
        let Some(page) = &self.page else {
            return;
        };
        let query = if search {
            self.search.text.trim().to_owned()
        } else {
            self.query.clone()
        };
        match MemoryListPage::from_snapshot(
            page.snapshot().clone(),
            MemoryListQuery {
                text: Some(query.clone()),
                offset,
                ..Default::default()
            },
        ) {
            Ok(page) => {
                self.page = Some(Box::new(page));
                self.offset = offset;
                self.query = query;
                self.draft = None;
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    fn accept_page(&mut self, page: Box<MemoryListPage>) {
        if let Some(graph) = &mut self.graph { graph.refresh(page.snapshot()); }
        self.page = Some(page);
        self.offset = 0;
        self.query.clear();
        self.search.replace_text("");
        self.draft = None;
        self.import = None;
        self.maintenance = None;
    }
    fn request_delete(&mut self) {
        if self.browse()
            && self
                .record()
                .is_some_and(|r| !r.protected && r.state != MemoryState::Deleted)
        {
            self.draft.as_mut().unwrap().delete_confirm = true;
        }
    }
    fn command(&self, op: Operation) -> Option<MemoryCommand> {
        if !self.idle() {
            return None;
        }
        let draft = self.draft.as_ref()?;
        if op == Operation::Save {
            let content = draft.content.text.trim();
            if content.is_empty() || content.chars().count() > 2000 || !draft.dirty() {
                return None;
            }
            return if let Some(record) = self.record() {
                (record.kind == MemoryKind::Fact
                    && record.state == MemoryState::Active
                    && !record.protected)
                    .then(|| MemoryCommand::Update {
                        id: record.id,
                        priority: None,
                        content: content.into(),
                    })
            } else if draft.id.is_none() {
                Some(MemoryCommand::Add {
                    priority: MemoryPriority::Normal,
                    content: content.into(),
                })
            } else {
                None
            };
        }
        if draft.dirty() {
            return None;
        }
        let r = self.record()?;
        match op {
            Operation::Forget if r.state == MemoryState::Active && !r.protected => {
                Some(MemoryCommand::Forget { id: r.id })
            }
            Operation::Restore if r.state != MemoryState::Active => {
                Some(MemoryCommand::Restore { id: r.id })
            }
            Operation::Protect if r.state != MemoryState::Deleted => {
                Some(MemoryCommand::SetProtection {
                    id: r.id,
                    protected: !r.protected,
                })
            }
            Operation::Delete
                if r.state != MemoryState::Deleted && !r.protected && draft.delete_confirm =>
            {
                Some(MemoryCommand::SoftDelete { id: r.id })
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Save,
    Forget,
    Restore,
    Protect,
    Delete,
}

impl State {
    pub(super) fn memory_open(&mut self) {
        if !self.characters_live() {
            return;
        }
        self.characters_ui.history = None;
        self.characters_ui.inspector = None;
        self.characters_ui.memory = Some(MemoryDialog::new(self.characters_ui.selected));
        self.memory_request(Action::Read);
    }
    fn memory_request(&mut self, action: Action) {
        if !self.characters_live() {
            return;
        }
        let Some(d) = self
            .characters_ui
            .memory
            .as_ref()
            .filter(|d| d.pending.is_none())
        else {
            return;
        };
        let character = d.character;
        let ticket = Uuid::new_v4();
        let pending = MemoryPending { ticket, kind: MemoryOutcomeKind::for_action(&action) };
        let sent = self.dispatch(Command::CharacterMemory(ticket, character, action));
        let d = self.characters_ui.memory.as_mut().unwrap();
        d.pending = sent.then_some(pending);
        d.error = if sent { None } else { self.error.clone() };
        d.exported = false;
    }
    fn memory_maintenance_preview(&mut self, request: Maintenance) {
        let Some(d) = self.characters_ui.memory.as_ref().filter(|d| d.browse()) else {
            return;
        };
        let Some(page) = &d.page else {
            return;
        };
        self.memory_request(Action::PreviewMaintenance(
            Box::new(page.snapshot().clone()),
            request,
        ));
    }
    fn memory_capacity_preview(&mut self) {
        let Some(d) = self.characters_ui.memory.as_ref() else {
            return;
        };
        let Some(limit) = d
            .capacity
            .text
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=neuromita::memory::MAX_ACTIVE_FACTS).contains(n))
        else {
            return;
        };
        self.memory_maintenance_preview(Maintenance::Capacity(limit));
    }
    fn memory_graph_preview(&mut self, mode: GraphMaintenanceMode) {
        if mode == GraphMaintenanceMode::Reindex && !self.characters_ui.graph_reindex {
            return;
        }
        let Some(id) = self
            .characters_ui
            .memory
            .as_ref()
            .and_then(MemoryDialog::record)
            .filter(|r| {
                matches!(r.kind, MemoryKind::Fact | MemoryKind::RagOnly)
                    && r.state == MemoryState::Active
            })
            .map(|r| r.id)
        else {
            return;
        };
        self.memory_maintenance_preview(Maintenance::Graph(id, mode));
    }
    fn memory_maintenance_apply(&mut self) {
        if !self.characters_live() {
            return;
        }
        let Some(d) = self
            .characters_ui
            .memory
            .as_mut()
            .filter(|d| d.pending.is_none() && !d.dirty())
        else {
            return;
        };
        if matches!(d.maintenance.as_deref(), Some(Plan::Graph(p)) if p.mode()==GraphMaintenanceMode::Reindex)
            && !self.characters_ui.graph_reindex
        {
            return;
        }
        if let Some(plan) = d.maintenance.take() {
            self.memory_request(Action::ApplyMaintenance(plan));
        }
    }
    fn memory_apply(&mut self, op: Operation) {
        let Some(d) = self.characters_ui.memory.as_ref() else {
            return;
        };
        let Some(command) = d.command(op) else {
            return;
        };
        let Some(page) = &d.page else {
            return;
        };
        self.memory_request(Action::Edit(Box::new(page.snapshot().clone()), command));
    }
    pub fn character_memory_result(
        &mut self,
        ticket: Uuid,
        character: CharacterId,
        result: Result<Outcome, String>,
    ) -> bool {
        let Some(d) = self
            .characters_ui
            .memory
            .as_mut()
            .filter(|d| d.character == character && d.pending.is_some_and(|p| p.ticket == ticket))
        else {
            return false;
        };
        let pending = d.pending.take().expect("admitted memory result");
        match (pending.kind, result) {
            (MemoryOutcomeKind::Page, Ok(Outcome::Page(page))) if page.snapshot().character() == character => {
                d.accept_page(page)
            }
            (MemoryOutcomeKind::ImportPreview, Ok(Outcome::ImportPreview(plan))) if plan.target_character() == character => {
                d.import = Some(plan)
            }
            (MemoryOutcomeKind::MaintenancePreview, Ok(Outcome::MaintenancePreview(plan)))
                if match plan.as_ref() {
                    Plan::Capacity(p) => p.snapshot().character() == character,
                    Plan::Graph(p) => p.character() == character,
                } =>
            {
                d.maintenance = Some(plan)
            }
            (MemoryOutcomeKind::Exported, Ok(Outcome::Exported(publication))) => {
                d.exported = true;
                if let neuromita::export_publication::ExportPublication::PublishedDurabilityUnconfirmed(warning) = publication {
                    d.error = Some(format!("Export published; durability unconfirmed: {warning}"));
                }
            }
            (_, Ok(_)) => d.error = Some("Memory result identity mismatch".into()),
            (_, Err(e)) => d.error = Some(e),
        }
        true
    }
    fn memory_recall(&mut self) {
        if !self.characters_live() {
            return;
        }
        let Some(d) = self.characters_ui.memory.as_ref().filter(|d| d.browse()) else {
            return;
        };
        let Some(record) = d
            .record()
            .filter(|r| r.kind == MemoryKind::Fact && r.state == MemoryState::Forgotten)
        else {
            return;
        };
        let draft = d.draft.as_ref().unwrap();
        let query = draft.recall_query.text.trim().to_owned();
        if query.is_empty() || query.chars().count() > 4096 || draft.recall_pending.is_some() {
            return;
        }
        let ticket = Uuid::new_v4();
        let sent = self.dispatch(Command::MemoryRecall(ticket, d.character, record.id, query));
        let d = self.characters_ui.memory.as_mut().unwrap();
        let draft = d.draft.as_mut().unwrap();
        draft.recall_pending = sent.then_some(ticket);
        draft.recall_result = None;
        if !sent {
            d.error = self.error.clone();
        }
    }
    pub fn character_memory_recall_result(
        &mut self,
        ticket: Uuid,
        result: Result<Option<String>, String>,
    ) -> bool {
        let Some(draft) = self
            .characters_ui
            .memory
            .as_mut()
            .and_then(|d| d.draft.as_mut())
            .filter(|d| d.recall_pending == Some(ticket))
        else {
            return false;
        };
        draft.recall_pending = None;
        draft.recall_result = Some(result);
        true
    }
    fn memory_file(&mut self, tx: &mut rune::Tx, export: bool) {
        let Some(d) = self
            .characters_ui
            .memory
            .as_ref()
            .filter(|d| d.browse() && d.page.is_some())
        else {
            return;
        };
        let session = d.session;
        let title = if export {
            self.t(super::strings::memory_export())
        } else {
            self.t(super::strings::memory_import())
        };
        let options = FileDialogOptions {
            title,
            file_name: export.then(|| format!("{}-memory.json", d.character.as_str())),
            ..Default::default()
        }
        .filter("JSON", &["json"]);
        let answer = move |s: &mut State, result: rune::FileDialogResult, _: &mut rune::Tx| {
            if !s
                .characters_ui
                .memory
                .as_ref()
                .is_some_and(|d| d.session == session && d.browse())
            {
                return;
            }
            match result {
                Ok(Some(path)) => s.memory_request(if export {
                    Action::Export(path)
                } else {
                    Action::PreviewImport(path)
                }),
                Ok(None) => {}
                Err(e) => s.characters_ui.memory.as_mut().unwrap().error = Some(e.to_string()),
            }
        };
        if export {
            tx.save_file(options, answer)
        } else {
            tx.open_file(options, answer)
        };
    }
    fn memory_import_apply(&mut self) {
        let Some(d) = self
            .characters_ui
            .memory
            .as_mut()
            .filter(|d| d.pending.is_none() && !d.dirty())
        else {
            return;
        };
        if let Some(plan) = d.import.take() {
            self.memory_request(Action::ApplyImport(plan));
        }
    }
}

pub(super) fn maintenance_entry(s: &State) -> El {
    col()
        .w_full()
        .gap(8.0)
        .child(sk::hint(s.t(super::strings::memory_maintenance_note())))
        .child(
            sk::button_enabled(
                "characters-maintenance-open",
                s.t(super::strings::memory_maintenance_open()),
                Some('\u{f013}'),
                false,
                s.characters_live(), std::convert::identity)
            .on_press(|s: &mut State| {
                s.memory_open();
                if let Some(d) = &mut s.characters_ui.memory {
                    d.maintenance_open = true;
                }
            }).build(),
        )
}

pub(super) fn entry(s: &State) -> El {
    let title = tr(s, "sandbox.state.memory", "Контекст и память");
    row()
        .w_full()
        .items_center()
        .gap(14.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(sk::ink(title.clone()))
                .child(sk::hint(s.t(super::strings::memory_note()))),
        )
        .child(
            sk::button_enabled(
                "characters-memory-open",
                title,
                Some('\u{f5dc}'),
                false,
                s.characters_live(), |visual| visual
            .w(180.0)
            .h(34.0))
            .on_press(|s: &mut State| s.memory_open()).build(),
        )
}

fn state_title(s: &State, state: MemoryState) -> String {
    match state {
        MemoryState::Active => tr(s, "memory.active", "Активно"),
        MemoryState::Forgotten => tr(s, "memory.forgotten", "Забыто"),
        MemoryState::Deleted => tr(s, "memory.deleted", "Удалено"),
    }
}
fn priority_title(s: &State, p: MemoryPriority) -> String {
    match p {
        MemoryPriority::Low => tr(s, "memory.priority.low", "Низкий"),
        MemoryPriority::Normal => tr(s, "memory.priority.normal", "Обычный"),
        MemoryPriority::High => tr(s, "memory.priority.high", "Высокий"),
        MemoryPriority::Critical => tr(s, "memory.priority.critical", "Критический"),
    }
}
fn op_button(
    s: &State,
    d: &MemoryDialog,
    key: &str,
    title: String,
    op: Operation,
    accent: bool,
) -> El {
    sk::button_enabled(
        key,
        title,
        None,
        accent,
        s.characters_live() && d.command(op).is_some(), std::convert::identity)
    .on_press(move |s: &mut State| s.memory_apply(op)).build()
}
fn editor(s: &State, d: &MemoryDialog) -> El {
    let mut body = col().grow(1.0).min_w(0.0).gap(8.0).child(sk::ink(tr(
        s,
        "memory.content",
        "Содержимое воспоминания",
    )).key("memory-editor-heading"));
    let Some(draft) = &d.draft else {
        return body.child(sk::hint(s.t(super::strings::memory_select())).key("memory-editor-empty"));
    };
    let record = d.record();
    let idle = d.idle() && s.characters_live();
    let editable = idle
        && record.is_none_or(|r| {
            r.kind == MemoryKind::Fact && r.state == MemoryState::Active && !r.protected
        });
    body = body.child(
        col().key("memory-content-frame")
            .w_full()
            .h(130.0)
            .padding(10.0)
            .radius(8.0)
            .border(1.0, c(SETTINGS_BORDER))
            .fill(c(SETTINGS_FIELD))
            .scroll(ScrollSpec::default())
            .child(
                text_input(&draft.content, TextStyle::new(12.0, 400.0).lh(18.0))
                    .key("memory-content")
                    .label(tr(s, "memory.content", "Содержимое воспоминания"))
                    .w_full()
                    .min_h(24.0)
                    .wrap_anywhere()
                    .color(c(if editable { TEXT } else { MUTED }))
                    .focusable(editable)
                    .disabled(!editable)
                    .on_edit(|s: &mut State| {
                        &mut s
                            .characters_ui
                            .memory
                            .as_mut()
                            .unwrap()
                            .draft
                            .as_mut()
                            .unwrap()
                            .content
                    }),
            ),
    );
    body = body.child(
        row().key("memory-editor-save-actions")
            .gap(8.0)
            .child(op_button(
                s,
                d,
                "memory-save",
                tr(s, "settings.save", "Сохранить"),
                Operation::Save,
                true,
            ))
            .child(
                sk::button_enabled(
                    "memory-discard",
                    tr(s, "rune.api.pipeline-cancel", "Отмена"),
                    None,
                    false,
                    idle, std::convert::identity)
                .on_press(|s: &mut State| {
                    let d = s.characters_ui.memory.as_mut().unwrap();
                    if d.idle() {
                        d.draft = None;
                        d.error = None;
                    }
                }).build(),
            ),
    );
    if let Some(r) = record {
        body = body
            .child(
                row().key("memory-editor-state-actions")
                    .gap(8.0)
                    .child(op_button(
                        s,
                        d,
                        "memory-forget",
                        tr(s, "memory.forget", "Забыть"),
                        Operation::Forget,
                        false,
                    ))
                    .child(op_button(
                        s,
                        d,
                        "memory-restore",
                        tr(s, "memory.restore", "Восстановить"),
                        Operation::Restore,
                        false,
                    )),
            )
            .child(
                row().key("memory-editor-protection-actions")
                    .gap(8.0)
                    .child(op_button(
                        s,
                        d,
                        "memory-protect",
                        tr(s, "memory.protect", "Переключить защиту"),
                        Operation::Protect,
                        false,
                    ))
                    .child(
                        sk::button_enabled(
                            "memory-delete",
                            tr(s, "settings.delete", "Удалить"),
                            None,
                            false,
                            idle && !d.dirty() && !r.protected && r.state != MemoryState::Deleted, std::convert::identity)
                        .on_press(|s: &mut State| {
                            s.characters_ui.memory.as_mut().unwrap().request_delete()
                        }).build(),
                    ),
            );
        if draft.delete_confirm {
            body = body.child(
                row().key("memory-editor-delete-confirmation")
                    .gap(6.0)
                    .child(op_button(
                        s,
                        d,
                        "memory-delete-confirm",
                        tr(s, "memory.delete.confirm", "Подтвердить перенос в корзину"),
                        Operation::Delete,
                        true,
                    ))
                    .child(
                        sk::button(
                            "memory-delete-cancel",
                            tr(s, "rune.api.pipeline-cancel", "Отмена"),
                            None,
                            false, std::convert::identity)
                        .on_press(|s: &mut State| {
                            s.characters_ui
                                .memory
                                .as_mut()
                                .unwrap()
                                .draft
                                .as_mut()
                                .unwrap()
                                .delete_confirm = false
                        }).build(),
                    ),
            );
        }
        if r.kind == MemoryKind::Fact && r.state == MemoryState::Forgotten {
            let query = tr(s, "memory.recall.query", "Поисковый запрос");
            body = body
                .child(sk::hint(tr(
                    s,
                    "memory.recall.title",
                    "Просмотр забытого воспоминания (без восстановления)",
                )).key("memory-recall-heading"))
                .child(sk::line_edit(
                    &draft.recall_query,
                    "memory-recall-query",
                    &query,
                    query.clone(),
                    idle && draft.recall_pending.is_none(),
                    |s: &mut State| {
                        &mut s
                            .characters_ui
                            .memory
                            .as_mut()
                            .unwrap()
                            .draft
                            .as_mut()
                            .unwrap()
                            .recall_query
                    },
                ))
                .child(
                    sk::button_enabled(
                        "memory-recall",
                        tr(s, "memory.recall.inspect", "Просмотреть забытое"),
                        None,
                        false,
                        idle && draft.recall_pending.is_none()
                            && !draft.recall_query.text.trim().is_empty(), std::convert::identity)
                    .on_press(|s: &mut State| s.memory_recall()).build(),
                );
            if draft.recall_pending.is_some() {
                body = body.child(sk::hint(tr(
                    s,
                    "memory.recall.loading",
                    "Проверка Timeline и поиск…",
                )).key("memory-recall-loading"));
            }
            if let Some(result) = &draft.recall_result {
                body = body.child((match result {
                    Ok(Some(text)) => label(text.clone(), 12.0, 400.0, TEXT).wrap(),
                    Ok(None) => sk::hint(s.t(super::strings::memory_no_recall())),
                    Err(e) => label(e.clone(), 12.0, 400.0, DANGER).wrap(),
                }).key("memory-recall-result"));
            }
        }
    }
    body
}

fn maintenance_view(s: &State, d: &MemoryDialog) -> El {
    let browse = d.browse() && s.characters_live();
    let title = s.t(super::strings::memory_maintenance_open());
    let mut body = col().w_full().gap(8.0).child(
        sk::button_enabled(
            "memory-maintenance-toggle",
            title,
            Some('\u{f013}'),
            false,
            browse && d.page.is_some(), std::convert::identity)
        .on_press(|s: &mut State| {
            if let Some(d) = &mut s.characters_ui.memory {
                if d.browse() {
                    d.maintenance_open = !d.maintenance_open;
                }
            }
        }).build(),
    );
    if !d.maintenance_open {
        return body;
    }
    let limit = d
        .capacity
        .text
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|n| (1..=neuromita::memory::MAX_ACTIVE_FACTS).contains(n));
    let caption = s.t(super::strings::memory_capacity_target());
    let source = d.record().filter(|r| {
        matches!(r.kind, MemoryKind::Fact | MemoryKind::RagOnly) && r.state == MemoryState::Active
    });
    body = body
        .child(sk::hint(s.t(super::strings::memory_capacity_note())))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(sk::ink(caption.clone()).grow(1.0).wrap())
                .child(col().w(92.0).child(sk::line_edit(
                    &d.capacity,
                    "memory-capacity-limit",
                    &caption,
                    String::new(),
                    browse,
                    |s: &mut State| &mut s.characters_ui.memory.as_mut().unwrap().capacity,
                )))
                .child(
                    sk::button_enabled(
                        "memory-capacity-preview",
                        s.t(super::strings::memory_maintenance_preview()),
                        None,
                        false,
                        browse && limit.is_some(), std::convert::identity)
                    .on_press(|s: &mut State| s.memory_capacity_preview()).build(),
                ),
        )
        .child(sk::hint(s.t(super::strings::memory_graph_note())))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    sk::button_enabled(
                        "memory-graph-clear",
                        s.t(super::strings::memory_graph_clear()),
                        None,
                        false,
                        browse && source.is_some(), std::convert::identity)
                    .on_press(|s: &mut State| s.memory_graph_preview(GraphMaintenanceMode::Clear)).build(),
                )
                .child(
                    sk::button_enabled(
                        "memory-graph-reindex",
                        s.t(super::strings::memory_graph_reindex()),
                        None,
                        false,
                        browse && source.is_some() && s.characters_ui.graph_reindex, std::convert::identity)
                    .on_press(|s: &mut State| {
                        s.memory_graph_preview(GraphMaintenanceMode::Reindex)
                    }).build(),
                ),
        );
    if !s.characters_ui.graph_reindex {
        body = body.child(sk::hint(s.t(super::strings::memory_graph_unavailable())));
    }
    if let Some(plan) = &d.maintenance {
        let mut review = col().key("memory-maintenance-review")
            .w_full()
            .gap(8.0)
            .padding(10.0)
            .radius(8.0)
            .border(1.0, c(ACCENT));
        let can_apply = match plan.as_ref() {
            Plan::Capacity(p) => {
                let plan = p.plan();
                review = review.child(sk::ink(format!(
                    "{}: {} → {} · {}: {}",
                    s.t(super::strings::memory_capacity_active()),
                    plan.active_facts(),
                    plan.active_facts() - plan.victims().len(),
                    s.t(super::strings::memory_capacity_forget()),
                    plan.victims().len()
                )).key("memory-capacity-summary"));
                for id in plan.victims() {
                    if let Some(r) = p.snapshot().records().iter().find(|r| r.id == *id) {
                        review = review.child(sk::hint(format!(
                            "{} · {}",
                            priority_title(s, r.priority),
                            r.content
                        )).key(format!("memory-capacity-victim-{}", id.0)));
                    }
                }
                true
            }
            Plan::Graph(p) => {
                let title = if p.mode() == GraphMaintenanceMode::Clear {
                    s.t(super::strings::memory_graph_clear())
                } else {
                    s.t(super::strings::memory_graph_reindex())
                };
                review = review.child(sk::ink(title).key("memory-graph-review-title"));
                for entry in p.entries() {
                    let mut entry_view = col().key(format!("memory-graph-review-{}-{}",entry.source.record.id.0,entry.source.revision)).w_full().gap(8.0)
                        .child(sk::hint(entry.source.record.content.clone()).key("source"));
                    for (n, relation) in entry.existing_relations.iter().enumerate() {
                        entry_view = entry_view.child(sk::hint(format!(
                            "{} → {} → {}",
                            relation.subject, relation.predicate, relation.object
                        )).key(format!("relation-{n}")));
                    }
                    if entry.existing_relations.is_empty() {
                        entry_view = entry_view.child(sk::hint(s.t(super::strings::memory_graph_empty())).key("empty"));
                    }
                    review = review.child(entry_view);
                }
                p.mode() == GraphMaintenanceMode::Clear || s.characters_ui.graph_reindex
            }
        };
        body = body.child(
            review.child(
                row().key("memory-maintenance-actions")
                    .gap(8.0)
                    .child(
                        sk::button_enabled(
                            "memory-maintenance-confirm",
                            tr(s, "conversation.confirm", "Подтвердить"),
                            None,
                            true,
                            d.pending.is_none() && can_apply, std::convert::identity)
                        .on_press(|s: &mut State| s.memory_maintenance_apply()).build(),
                    )
                    .child(
                        sk::button_enabled(
                            "memory-maintenance-cancel",
                            tr(s, "rune.api.pipeline-cancel", "Отмена"),
                            None,
                            false,
                            d.pending.is_none(), std::convert::identity)
                        .on_press(|s: &mut State| {
                            if let Some(d) = &mut s.characters_ui.memory {
                                if d.pending.is_none() {
                                    d.maintenance = None;
                                }
                            }
                        }).build(),
                    ),
            ),
        );
    }
    body
}

pub(super) fn view(s: &State, layer: &mut Vec<El>) {
    let Some(d) = &s.characters_ui.memory else {
        return;
    };
    let browse = d.browse() && s.characters_live();
    let mut content = col().w_full().padding(16.0).gap(10.0).child(super::character_inspector::tabs(s, super::character_inspector::Tab::Memory, browse));
    let feedback = d.error.as_ref().map(|error| (error.clone(), DANGER))
        .or_else(|| d.pending.is_some().then(|| (s.t(super::strings::memory_pending()), MUTED)))
        .or_else(|| d.exported.then(|| (s.t(super::strings::memory_exported()), SUCCESS)));
    content = content.child(sk::operation_feedback("memory-operation-feedback", feedback));
    if let (Some(page), Some(graph)) = (&d.page, &d.graph) {
        content = content.child(super::character_memory_graph::view(s, graph, page.snapshot(), browse));
    } else if let Some(page) = &d.page {
        let session = d.session;
        let navigation = s.navigation_epoch();
        content = content.child(sk::button_enabled("memory-graph-open", if s.locale.as_str()=="ru" {"Граф связей".into()} else {"Relation graph".into()}, None, false, browse, std::convert::identity).on_press(move|s:&mut State| {
            if s.navigation_epoch() != navigation || !s.characters_live() { return; }
            if let Some(d) = s.characters_ui.memory.as_mut().filter(|d| d.session == session && d.browse() && d.graph.is_none()) {
                if let Some(page) = &d.page { d.graph = Some(super::character_memory_graph::GraphBrowser::new(page.snapshot())); }
            }
        }).build());
        let summary = page.summary();
        content = content.child(sk::hint(format!(
            "{}: {} / {} / {}",
            tr(s, "memory.summary", "Активных / забытых / удалённых"),
            summary.active,
            summary.forgotten,
            summary.deleted
        )));
        let mut cards = col().w_full().gap(6.0);
        for r in page.records() {
            let id = r.id;
            let record = r.clone();
            let anchor=page.snapshot().anchor();
            let selected = d.draft.as_ref().is_some_and(|d| d.id == Some(id));
            let mut subtitle = format!(
                "{} · {}",
                state_title(s, r.state),
                priority_title(s, r.priority)
            );
            if r.protected {
                subtitle.push_str(&format!(" · {}", tr(s, "memory.protected", "Защищено")));
            }
            cards = cards.child(
                rune_kit::headless::Button::new(col()
                    .key(format!("memory-record-{}", id.0))
                    .w_full()
                    .min_h(61.0)
                    .padding(9.0)
                    .gap(4.0)
                    .radius(8.0)
                    .border(1.0, c(if selected { ACCENT } else { SETTINGS_BORDER }))
                    .fill(c(if selected {
                        ACCENT_SOFT
                    } else {
                        SETTINGS_FIELD
                    }))
                    .child(sk::hint(subtitle))
                    .child(label(r.content.clone(), 12.0, 400.0, TEXT).wrap()))
                    .label(&r.content).disabled(!browse)
                    .on_press(move |s: &mut State| {
                        if s.navigation_epoch()!=navigation || !s.characters_live(){return;}
                        if let Some(d)=s.characters_ui.memory.as_mut().filter(|d| d.session==session && d.graph.is_none() && d.browse() && d.page.as_ref().is_some_and(|p|p.snapshot().anchor()==anchor && p.records().iter().any(|r|r==&record))) {d.select(Some(id));}
                    }).build(),
            );
        }
        let search = tr(s, "memory.search", "Найти");
        let next = page.next_offset();
        let prev = d.offset.saturating_sub(50);
        let sidebar = col()
            .w(290.0)
            .shrink()
            .gap(8.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(6.0)
                    .child(col().grow(1.0).min_w(0.0).child(sk::line_edit(
                        &d.search,
                        "memory-search",
                        &search,
                        search.clone(),
                        browse,
                        |s: &mut State| &mut s.characters_ui.memory.as_mut().unwrap().search,
                    )))
                    .child(
                        sk::button_enabled("memory-search-submit", search, None, false, browse, std::convert::identity)
                            .on_press(|s: &mut State| {
                                s.characters_ui.memory.as_mut().unwrap().paginate(0, true)
                            }).build(),
                    ),
            )
            .child(
                sk::button_enabled(
                    "memory-add",
                    tr(s, "memory.add", "Добавить воспоминание"),
                    Some('\u{f067}'),
                    false,
                    browse, std::convert::identity)
                .on_press(|s: &mut State| s.characters_ui.memory.as_mut().unwrap().select(None)).build(),
            )
            .child(
                col()
                    .key("memory-record-list")
                    .w_full()
                    .h(250.0)
                    .min_h(0.0)
                    .shrink()
                    .scroll(ScrollSpec::default())
                    .child(cards),
            )
            .child(
                row()
                    .gap(8.0)
                    .child(
                        sk::button_enabled(
                            "memory-prev",
                            tr(s, "memory.previous", "Назад"),
                            None,
                            false,
                            browse && d.offset > 0, std::convert::identity)
                        .on_press(move |s: &mut State| {
                            s.characters_ui
                                .memory
                                .as_mut()
                                .unwrap()
                                .paginate(prev, false)
                        }).build(),
                    )
                    .child(
                        sk::button_enabled(
                            "memory-next",
                            tr(s, "memory.next", "Далее"),
                            None,
                            false,
                            browse && next.is_some(), std::convert::identity)
                        .on_press(move |s: &mut State| {
                            if let Some(next) = next {
                                s.characters_ui
                                    .memory
                                    .as_mut()
                                    .unwrap()
                                    .paginate(next, false)
                            }
                        }).build(),
                    )
                    .child(sk::hint(format!(
                        "{} / {}",
                        d.offset + page.records().len(),
                        page.total_matches()
                    ))),
            );
        content = content.child(
            row()
                .w_full()
                .gap(14.0)
                .items_start()
                .child(sidebar)
                .child(editor(s, d)),
        );
    }
    if d.page.is_some() && d.graph.is_none() {
        content = content.child(maintenance_view(s, d));
    }
    if let Some(plan) = &d.import {
        let source = s.t(character_definition(plan.source_character()).name);
        let target = s.t(character_definition(plan.target_character()).name);
        content = content.child(
            col()
                .w_full()
                .gap(8.0)
                .padding(10.0)
                .radius(8.0)
                .border(1.0, c(ACCENT))
                .child(sk::ink(s.t(super::strings::memory_import_preview())))
                .child(sk::hint(format!(
                    "{source} → {target} · {}: {} · {}: {}",
                    s.t(super::strings::memory_new_records()),
                    plan.new_records(),
                    s.t(super::strings::memory_identical_records()),
                    plan.identical_records()
                )))
                .child(sk::hint(s.t(super::strings::memory_import_scope())))
                .child(
                    row()
                        .gap(8.0)
                        .child(
                            sk::button_enabled(
                                "memory-import-confirm",
                                tr(s, "conversation.confirm", "Подтвердить"),
                                None,
                                true,
                                d.pending.is_none(), std::convert::identity)
                            .on_press(|s: &mut State| s.memory_import_apply()).build(),
                        )
                        .child(
                            sk::button(
                                "memory-import-cancel",
                                tr(s, "rune.api.pipeline-cancel", "Отмена"),
                                None,
                                false, std::convert::identity)
                            .on_press(|s: &mut State| {
                                s.characters_ui.memory.as_mut().unwrap().import = None
                            }).build(),
                        ),
                ),
        );
    }
    let footer = row()
        .w_full()
        .padding(16.0)
        .gap(8.0)
        .items_center()
        .child(
            sk::button_enabled(
                "memory-refresh",
                s.t(super::strings::memory_refresh()),
                Some('\u{f021}'),
                false,
                browse, std::convert::identity)
            .on_press(|s: &mut State| {
                if s.characters_ui
                    .memory
                    .as_ref()
                    .is_some_and(MemoryDialog::browse)
                {
                    s.memory_request(Action::Read)
                }
            }).build(),
        )
        .child(
            sk::button_enabled(
                "memory-import",
                s.t(super::strings::memory_import()),
                None,
                false,
                browse && d.page.is_some() && d.graph.is_none(), std::convert::identity)
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.memory_file(tx, false)).build(),
        )
        .child(
            sk::button_enabled(
                "memory-export",
                s.t(super::strings::memory_export()),
                None,
                false,
                browse && d.page.is_some() && d.graph.is_none(), std::convert::identity)
            .on_press(|s: &mut State, tx: &mut rune::Tx| s.memory_file(tx, true)).build(),
        )
        .child(spacer())
        .child(
            sk::button_enabled(
                "memory-close",
                tr(s, "rune.api.close", "Закрыть"),
                None,
                false,
                d.pending.is_none() && !d.dirty(), std::convert::identity)
            .on_press(|s: &mut State| {
                if s.characters_ui
                    .memory
                    .as_ref()
                    .is_some_and(|d| d.pending.is_none() && !d.dirty())
                {
                    s.characters_ui.memory = None;
                }
            }).build(),
        );
    Dialog::new(
        "characters-memory-dialog",
        format!(
            "{} — {}",
            tr(s, "sandbox.state.memory", "Контекст и память"),
            s.t(character_definition(d.character).name)
        ),
    )
    .width(940.0)
    .fit()
    .open(true)
    .close_disabled(d.pending.is_some() || d.dirty())
    .close_label(tr(s, "rune.api.close", "Закрыть"))
    .on_close(|s: &mut State| {
        if s.characters_ui
            .memory
            .as_ref()
            .is_some_and(|d| d.pending.is_none() && !d.dirty())
        {
            s.characters_ui.memory = None;
        }
    })
    .child(
        col()
            .w_full()
            .min_h(0.0)
            .shrink()
            .scroll(ScrollSpec::default())
            .child(content),
    )
    .child(footer)
    .build(&sk::form_kit(), layer);
}

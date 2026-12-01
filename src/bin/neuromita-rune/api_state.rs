//! Local editor drafts; catalog ownership and persistence stay in PresetsPresenter.
use super::{state::State, strings as tr};
use crate::desktop_common::runtime::{Command, PresetEditorAction as Action, PresetEditorOutcome};
use neuromita::{
    generation::{CredentialReference, PresetConnectionEdit, PresetGenerationEdit, PresetId, SecretKey},
    presentation::{PresetView, PresetsPresenter, PresetsView, ProviderOption},
};
use rune::TextEdit;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field { Name, Endpoint, Model, Key, Temperature, Tokens, Timeout, Retries }
const FIELDS: [Field; 8] = [Field::Name, Field::Endpoint, Field::Model, Field::Key, Field::Temperature, Field::Tokens, Field::Timeout, Field::Retries];
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Flag { Temperature, Tokens, Stream }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target { Create, Select(PresetId) }
#[derive(Clone, Copy, PartialEq, Eq)]
enum PendingKind { Save, Create, Other }

pub struct ApiUi {
    pub catalog: Option<PresetsView>,
    pub selected: Option<PresetId>,
    pub search: TextEdit,
    fields: BTreeMap<Field, TextEdit>,
    baseline: Option<PresetView>,
    revision: u64,
    pub template: String,
    pub temperature: bool,
    pub tokens: bool,
    pub stream: bool,
    pub revealed: bool,
    pub generation: bool,
    pub provider_open: bool,
    pub workspace_width: f32,
    pub sidebar_ratio: f32,
    pub menu: Option<PresetId>,
    pub delete: Option<PresetId>,
    pub target: Option<Target>,
    pub error: Option<String>,
    ticket: u64,
    pending: Option<(u64, PendingKind)>,
}
impl Default for ApiUi {
    fn default() -> Self {
        Self {
            catalog: None, selected: None, search: TextEdit::new(""),
            fields: FIELDS.into_iter().map(|f| (f, if f == Field::Key { TextEdit::new("").secure() } else { TextEdit::new("") })).collect(),
            baseline: None, revision: 0, template: String::new(), temperature: false, tokens: false, stream: false,
            revealed: false, generation: false, provider_open: false, workspace_width: 1120.0, sidebar_ratio: 1.0 / 3.0, menu: None, delete: None, target: None,
            error: None, ticket: 0, pending: None,
        }
    }
}
impl ApiUi {
    pub fn field(&self, f: Field) -> &TextEdit { &self.fields[&f] }
    pub fn field_mut(&mut self, f: Field) -> &mut TextEdit { self.fields.get_mut(&f).expect("fixed API fields") }
    fn value(&self, f: Field) -> &str { &self.field(f).text }
    fn set(&mut self, f: Field, value: impl Into<String>) { self.field_mut(f).replace_text(value); }
    pub fn provider(&self) -> Option<&ProviderOption> { self.catalog.as_ref()?.providers.iter().find(|p| p.id == self.template) }
    pub fn record(&self) -> Option<&PresetView> { self.baseline.as_ref() }
    pub fn busy(&self) -> bool { self.pending.is_some() }
    pub fn close_popups(&mut self) { self.provider_open = false; self.menu = None; self.revealed = false; }
    pub fn flag(&self, f: Flag) -> bool { match f { Flag::Temperature => self.temperature, Flag::Tokens => self.tokens, Flag::Stream => self.stream } }
    pub fn toggle(&mut self, f: Flag) { if !self.busy() { match f { Flag::Temperature => self.temperature = !self.temperature, Flag::Tokens => self.tokens = !self.tokens, Flag::Stream => self.stream = !self.stream } } }
    fn baseline_value(record: &PresetView, f: Field) -> String {
        match f {
            Field::Name => record.name.clone(), Field::Endpoint => record.endpoint.clone(), Field::Model => record.model.clone(),
            Field::Key => record.api_key.as_ref().map(|k| k.expose().to_owned()).unwrap_or_default(),
            Field::Temperature if record.configured => record.temperature.to_string(),
            Field::Tokens if record.configured => record.max_output_tokens.to_string(),
            Field::Timeout if record.configured => record.timeout_ms.to_string(),
            Field::Retries => record.max_retries.to_string(), _ => String::new(),
        }
    }
    pub fn field_dirty(&self, f: Field) -> bool {
        self.baseline.as_ref().is_some_and(|r| if f == Field::Key {
            self.value(f) != r.api_key.as_ref().map(|k| k.expose()).unwrap_or_default()
        } else { self.value(f) != Self::baseline_value(r, f) })
    }
    pub fn conflict(&self) -> bool {
        self.dirty() && self.catalog.as_ref().is_some_and(|c| c.revision != self.revision)
    }
    pub fn dirty(&self) -> bool {
        self.baseline.as_ref().is_some_and(|r| self.template != r.template_id || self.temperature != r.send_temperature || self.tokens != r.send_max_output_tokens || self.stream != r.stream || FIELDS.into_iter().any(|f| self.field_dirty(f)))
    }
    fn load(&mut self, record: Option<PresetView>, revision: u64) {
        self.close_popups();
        self.delete = None;
        self.selected = record.as_ref().map(|r| r.id);
        self.revision = revision;
        for f in FIELDS { self.set(f, record.as_ref().map(|r| Self::baseline_value(r, f)).unwrap_or_default()); }
        self.template = record.as_ref().map(|r| r.template_id.to_string()).unwrap_or_default();
        self.temperature = record.as_ref().is_some_and(|r| r.send_temperature);
        self.tokens = record.as_ref().is_some_and(|r| r.send_max_output_tokens);
        self.stream = record.as_ref().is_some_and(|r| r.stream);
        self.baseline = record;
    }
    pub fn select(&mut self, id: PresetId) {
        if let Some(c) = &self.catalog && let Some(r) = c.records.iter().find(|r| r.id == id) { self.load(Some(r.clone()), c.revision); self.error = None; }
    }
    pub fn discard(&mut self) {
        self.target = None;
        if let Some(id) = self.selected {
            if self.catalog.as_ref().is_some_and(|c| c.records.iter().any(|r| r.id == id)) { self.select(id); return; }
        }
        if let Some(c) = &self.catalog { self.load(c.records.first().cloned(), c.revision); }
        self.error = None;
    }
    pub fn observe(&mut self, catalog: PresetsView, active: Option<PresetId>) -> bool {
        if self.catalog.as_ref().is_some_and(|c| c.revision >= catalog.revision) { return false; }
        let current = self.selected.and_then(|id| catalog.records.iter().find(|r| r.id == id));
        if !self.busy() {
            if !self.dirty() {
                let next = current.or_else(|| catalog.records.iter().find(|r| Some(r.id) == active)).or_else(|| catalog.records.first());
                if self.baseline.as_ref() != next { self.load(next.cloned(), catalog.revision); } else { self.revision = catalog.revision; }
            } else if current == self.baseline.as_ref() { self.revision = catalog.revision; }
        }
        self.catalog = Some(catalog);
        true
    }
    pub fn choose_template(&mut self, id: &str) {
        if self.busy() || id == self.template { return; }
        if id.is_empty() {
            self.template.clear();
            for f in FIELDS.into_iter().filter(|f| *f != Field::Name) { self.set(f, ""); }
            self.set(Field::Retries, "2"); self.temperature = false; self.tokens = false; self.stream = false;
            self.revealed = false;
            return;
        }
        let Ok(t) = PresetsPresenter::template(id) else { return; };
        let old_default = PresetsPresenter::template(&self.template).ok().map(|t| t.endpoint);
        if self.value(Field::Endpoint).is_empty() || old_default.as_deref() == Some(self.value(Field::Endpoint)) { self.set(Field::Endpoint, t.endpoint); }
        for (f, v) in [(Field::Temperature, t.temperature.to_string()), (Field::Tokens, t.max_output_tokens.to_string()), (Field::Timeout, t.timeout_ms.to_string()), (Field::Retries, "2".into())] {
            if self.value(f).is_empty() { self.set(f, v); }
        }
        self.template = id.to_owned();
        self.temperature = t.send_temperature; self.tokens = t.send_max_output_tokens;
    }
    pub fn edit(&self) -> Result<PresetConnectionEdit, &'static str> {
        let name = self.value(Field::Name).trim();
        if name.is_empty() { return Err("name"); }
        if self.template.is_empty() { return Ok(PresetConnectionEdit { name: name.into(), key: None, connection: None }); }
        let t = PresetsPresenter::template(&self.template).map_err(|_| "provider")?;
        let temperature = self.value(Field::Temperature).parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.0 && *v <= 2.0).ok_or("temperature")?;
        let max_output_tokens = self.value(Field::Tokens).parse::<u32>().ok().filter(|v| *v > 0).ok_or("tokens")?;
        let timeout_ms = self.value(Field::Timeout).parse::<u64>().ok().filter(|v| *v > 0).ok_or("timeout")?;
        let max_retries = self.value(Field::Retries).parse::<u8>().ok().filter(|v| *v <= 4).ok_or("retries")?;
        let endpoint = self.value(Field::Endpoint).trim();
        let model = self.value(Field::Model).trim();
        if endpoint.is_empty() || model.is_empty() { return Err("connection"); }
        let original = self.baseline.as_ref();
        let key = if self.field_dirty(Field::Key) || original.is_none_or(|r| !r.configured) { Some(SecretKey::new(self.value(Field::Key))) } else { None };
        let credential = if key.is_none() { original.and_then(|r| CredentialReference::parse(&r.credential).ok()) } else { None };
        Ok(PresetConnectionEdit { name: name.into(), key, connection: Some(PresetGenerationEdit {
            protocol: t.protocol, send_temperature: self.temperature, send_max_output_tokens: self.tokens, stream: self.stream,
            max_retries, endpoint: endpoint.into(), model: model.into(), credential, temperature, max_output_tokens, timeout_ms,
        }) })
    }
    fn begin(&mut self, kind: PendingKind) -> u64 { self.ticket = self.ticket.wrapping_add(1); self.pending = Some((self.ticket, kind)); self.error = None; self.close_popups(); self.ticket }
    pub fn interrupted(&mut self) { self.pending = None; self.target = None; self.close_popups(); }
    pub fn complete(&mut self, ticket: u64, result: Result<Box<PresetEditorOutcome>, String>) -> Option<Target> {
        let Some((expected, kind)) = self.pending else { return None; };
        if expected != ticket { return None; }
        self.pending = None;
        match result {
            Err(e) => { self.error = Some(e); None }
            Ok(out) => {
                let target = if kind == PendingKind::Save { self.target.take() } else { None };
                if self.catalog.as_ref().is_none_or(|c| c.revision <= out.catalog.revision) { self.catalog = Some(out.catalog); }
                if let Some(id) = out.selected { self.select(id); }
                else if !self.dirty() { self.discard(); }
                else if let Some(c) = &self.catalog && c.records.iter().find(|r| Some(r.id) == self.selected) == self.baseline.as_ref() { self.revision = c.revision; }
                self.delete = None; self.error = None;
                target
            }
        }
    }
}
impl State {
    pub fn api_mutate(&mut self, action: Action) {
        if self.preview || self.api_ui.busy() { return; }
        let kind = match &action { Action::Save(..) => PendingKind::Save, Action::Create => PendingKind::Create, _ => PendingKind::Other };
        let ticket = self.api_ui.begin(kind);
        if !self.dispatch(Command::PresetEditor(ticket, action)) { self.api_ui.pending = None; }
    }
    pub fn api_request_target(&mut self, target: Target) {
        if self.api_ui.busy() || matches!(target, Target::Select(id) if self.api_ui.selected == Some(id)) { return; }
        if self.api_ui.dirty() { self.api_ui.target = Some(target); return; }
        match target { Target::Select(id) => self.api_ui.select(id), Target::Create => self.api_mutate(Action::Create) }
    }
    pub fn api_discard_switch(&mut self) {
        let target = self.api_ui.target.take(); self.api_ui.discard();
        if let Some(target) = target { self.api_request_target(target); }
    }
    pub fn api_save(&mut self) {
        if !self.api_ui.dirty() || self.api_ui.busy() || self.api_ui.conflict() { return; }
        if let Some(id) = self.api_ui.selected {
            match self.api_ui.edit() {
                Ok(edit) => self.api_mutate(Action::Save(id, self.api_ui.revision, edit)),
                Err(_) => self.api_ui.error = Some(self.t(tr::api_invalid())),
            }
        }
    }
}

pub fn fixture() -> PresetsView {
    let records = [(1, "Google AI Studio", "gemini", "google", "gemini-2.5-flash"), (2, "OpenRouter", "openrouter", "openrouter", "openai/gpt-4o-mini"), (3, "Пользовательский API", "compatible", "openai", "local-model")].into_iter().map(|(id, name, template_id, provider, model)| {
        let t = PresetsPresenter::template(template_id).expect("preview provider");
        PresetView { id: PresetId(id), configured: true, name: name.into(), model: model.into(), provider, endpoint: t.endpoint, credential: "none".into(), api_key: None, credential_error: None, output_token_wire_key: match template_id { "gemini" => "maxOutputTokens", _ => "max_tokens" }, template_id, send_temperature: t.send_temperature, send_max_output_tokens: t.send_max_output_tokens, temperature: t.temperature, max_output_tokens: t.max_output_tokens, timeout_ms: t.timeout_ms, stream: false, max_retries: 2 }
    }).collect();
    PresetsView { revision: 1, records, providers: PresetsPresenter::providers(), parameters: PresetsPresenter::parameters() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> ApiUi {
        let mut ui = ApiUi::default();
        ui.observe(fixture(), None);
        ui
    }

    #[test]
    fn draft_survives_unrelated_catalog_revision() {
        let mut ui = editor();
        ui.set(Field::Name, "draft");
        let mut catalog = fixture();
        catalog.revision = 2;
        catalog.records[1].name = "other".into();
        assert!(ui.observe(catalog, None));
        assert_eq!(ui.value(Field::Name), "draft");
        assert_eq!(ui.revision, 2);
        assert!(!ui.conflict());
    }

    #[test]
    fn conflicting_revision_preserves_draft_until_discard() {
        let mut ui = editor();
        ui.set(Field::Name, "draft");
        let mut catalog = fixture();
        catalog.revision = 2;
        catalog.records[0].name = "external".into();
        ui.observe(catalog, None);
        assert!(ui.conflict());
        assert_eq!(ui.value(Field::Name), "draft");
        ui.discard();
        assert_eq!(ui.value(Field::Name), "external");
        assert!(!ui.conflict());
    }

    #[test]
    fn only_matching_acknowledgement_replaces_draft() {
        let mut ui = editor();
        ui.set(Field::Name, "draft");
        let ticket = ui.begin(PendingKind::Save);
        ui.complete(ticket + 1, Err("stale".into()));
        assert!(ui.busy());
        assert!(ui.error.is_none());
        ui.complete(ticket, Err("disk error".into()));
        assert!(!ui.busy());
        assert_eq!(ui.value(Field::Name), "draft");
        assert_eq!(ui.error.as_deref(), Some("disk error"));
    }

    #[test]
    fn unchanged_key_preserves_credential_reference() {
        let mut ui = editor();
        let mut c = fixture();
        c.revision = 2;
        c.records[0].credential = "env:TEST_API_KEY".into();
        ui.observe(c, None);
        ui.set(Field::Name, "rename");
        let edit = ui.edit().unwrap();
        assert!(edit.key.is_none());
        assert!(edit.connection.unwrap().credential.is_some());
        ui.set(Field::Key, "replacement");
        assert!(ui.edit().unwrap().key.is_some());
    }

    #[test]
    fn invalid_numeric_draft_is_not_submitted() {
        let mut ui = editor();
        ui.set(Field::Temperature, "NaN");
        assert!(ui.edit().is_err());
        ui.set(Field::Temperature, "0.7");
        assert!(ui.edit().is_ok());
    }
}

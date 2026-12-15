//! Local editor drafts; catalog ownership and persistence stay in PresetsPresenter.
use super::{state::State, strings as tr};
use crate::desktop_common::contracts::{Command, PresetEditorAction as Action, PresetEditorOutcome};
use neuromita::{
    generation::{CredentialReference, MessageTransform, MessageTransformKind, PresetConnectionEdit, PresetGenerationEdit, PresetId, SecretKey},
    presentation::{PresetView, PresetsPresenter, PresetsView, ProviderOption},
};
use neuromita::generation::preset_probe::{PresetProbe, ProbeModel, model_catalog_url};
use rune::{SecretInput, TextEdit};
use std::collections::BTreeMap;
use super::api_parameters::ParametersDraft;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field { Name, Endpoint, Scheme, Model, Key, Timeout, Retries }
const FIELDS: [Field; 7] = [Field::Name, Field::Endpoint, Field::Scheme, Field::Model, Field::Key, Field::Timeout, Field::Retries];
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Flag { Stream }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target { Create, Select(PresetId) }
#[derive(Clone, Copy, PartialEq, Eq)]
enum PendingKind { Save, Create, Other }

pub(super) struct PresetCompletion { pub follow_up: Option<Target> }

pub struct PipelineDialog {
    pub items: Vec<MessageTransform>,
    pub selected: Option<usize>,
    pub choice: Option<MessageTransformKind>,
    pub help: Option<MessageTransformKind>,
    pub choice_select: rune_kit::headless::SelectState,
}
impl PipelineDialog {
    pub fn available(&self) -> impl Iterator<Item = MessageTransformKind> + '_ {
        MessageTransformKind::EDITOR.into_iter().filter(|kind| !self.items.iter().any(|item| item.kind() == *kind))
    }
    fn reload(&mut self, index: usize) {
        self.selected = (!self.items.is_empty()).then(|| index.min(self.items.len() - 1));
        if self.choice.is_none_or(|choice| !self.available().any(|kind| kind == choice)) {
            let next = self.available().next();
            self.choice = next;
        }
        self.help = self.selected.map(|i| self.items[i].kind()).or(self.choice);
        self.choice_select.close();
    }
    pub fn select(&mut self, index: usize) {
        if let Some(item) = self.items.get(index) {
            self.selected = Some(index);
            self.help = Some(item.kind());
        }
    }
    pub fn choose(&mut self, kind: MessageTransformKind) {
        if self.available().any(|candidate| candidate == kind) {
            self.choice = Some(kind);
            self.help = Some(kind);
            self.choice_select.close();
        }
    }
    pub fn add(&mut self) {
        if let Some(kind) = self.choice && self.available().any(|candidate| candidate == kind) {
            self.items.push(kind.instantiate());
            self.reload(self.items.len() - 1);
        }
    }
    pub fn remove(&mut self) {
        if let Some(i) = self.selected.take().filter(|&i| i < self.items.len()) {
            self.items.remove(i);
            self.reload(i);
        }
    }
    pub fn move_selected(&mut self, step: isize) {
        if let Some(i) = self.selected && i < self.items.len()
            && let Some(next) = i.checked_add_signed(step).filter(|&n| n < self.items.len()) {
            self.items.swap(i, next);
            self.reload(next);
        }
    }
}

pub struct ApiUi {
    pub catalog: Option<PresetsView>,
    pub selected: Option<PresetId>,
    pub search: TextEdit,
    fields: BTreeMap<Field, TextEdit>,
    baseline: Option<PresetView>,
    pub parameters: ParametersDraft,
    pub transforms: Vec<MessageTransform>,
    pub resilience: super::api_resilience::ResilienceDraft,
    pub routing: super::api_routing::RoutingDraft,
    pub pipeline_dialog: Option<PipelineDialog>,
    revision: u64,
    pub template: String,
    pub stream: bool,
    pub key: SecretInput,
    pub generation: bool,
    pub provider_select: rune_kit::headless::SelectState,
    pub sidebar_ratio: f32,
    pub menu: Option<PresetId>,
    pub delete: Option<PresetId>,
    pub target: Option<Target>,
    pub error: Option<String>,
    ticket: u64,
    pub checking: Option<u64>,
    pub probe_result: Option<Result<Vec<ProbeModel>, String>>,
    pub models_ui: super::api_models::ModelsUi,
    pending: Option<(u64, PendingKind)>,
}
impl Default for ApiUi {
    fn default() -> Self {
        Self {
            catalog: None, selected: None, search: TextEdit::new(""),
            fields: FIELDS.into_iter().filter(|f| *f != Field::Key).map(|f| (f, TextEdit::new(""))).collect(),
            parameters: Default::default(),
            transforms: Vec::new(), pipeline_dialog: None, resilience: Default::default(), routing: Default::default(),
            baseline: None, revision: 0, template: String::new(), stream: false,
            key: SecretInput::empty(), generation: false, provider_select: Default::default(), sidebar_ratio: 1.0 / 3.0, menu: None, delete: None, target: None,
            error: None, ticket: 0, pending: None,
            checking: None, probe_result: None, models_ui: Default::default(),
        }
    }
}
impl ApiUi {
    pub fn field(&self, f: Field) -> &TextEdit { &self.fields[&f] }
    pub fn field_mut(&mut self, f: Field) -> &mut TextEdit { self.fields.get_mut(&f).expect("fixed API fields") }
    fn value(&self, f: Field) -> &str { &self.field(f).text }
    fn set(&mut self, f: Field, value: impl Into<String>) {
        if f == Field::Key { self.key.replace(value.into()); } else { self.field_mut(f).replace_text(value); }
    }
    pub fn endpoint(&self) -> Option<String> {
        if PresetsPresenter::local_request_path(&self.template).is_some() {
            let scheme = self.value(Field::Scheme);
            if !matches!(scheme, "" | "s") { return None; }
            PresetsPresenter::local_endpoint(&self.template, scheme == "s", self.value(Field::Endpoint))
        } else { Some(self.value(Field::Endpoint).trim().into()) }
    }
    pub fn display_url(&self) -> String {
        self.endpoint().and_then(|endpoint| PresetsPresenter::display_request_url(&self.template, &endpoint, self.value(Field::Model))).unwrap_or_default()
    }
    pub fn normalize_local_paste(&mut self) {
        if let Some((secure, address)) = PresetsPresenter::local_endpoint_parts(&self.template, self.value(Field::Endpoint)) {
            self.set(Field::Scheme, if secure { "s" } else { "" });
            self.set(Field::Endpoint, address);
        }
    }
    pub fn provider(&self) -> Option<&ProviderOption> { self.catalog.as_ref()?.providers.iter().find(|p| p.id == self.template) }
    pub fn record(&self) -> Option<&PresetView> { self.baseline.as_ref() }
    pub fn busy(&self) -> bool { self.pending.is_some() || self.checking.is_some() }
    pub fn can_check(&self) -> bool {
        !self.busy() && self.selected.is_some() && self.provider().is_some_and(|p| p.supported)
            && self.endpoint().is_some_and(|endpoint| PresetsPresenter::template(&self.template).is_ok_and(|t| model_catalog_url(t.protocol, &endpoint).is_ok()))
    }
    fn probe(&self) -> Option<PresetProbe> {
        if !self.can_check() { return None; }
        let t = PresetsPresenter::template(&self.template).ok()?;
        let key = if self.field_dirty(Field::Key) || self.baseline.as_ref().is_none_or(|r| r.template_id != self.template || !r.configured) {
            Some(self.key.expose_secret(|value| SecretKey::new(value)))
        } else { None };
        Some(PresetProbe { protocol: t.protocol, endpoint: self.endpoint()?, key })
    }
    pub fn close_probe(&mut self) {
        self.probe_result = None;
        self.models_ui = Default::default();
    }
    fn begin_check(&mut self) -> u64 {
        self.close_popups();
        self.close_probe();
        self.ticket = self.ticket.wrapping_add(1);
        self.checking = Some(self.ticket);
        self.error = None;
        self.ticket
    }
    pub fn finish_check(&mut self, ticket: u64, result: Result<Vec<ProbeModel>, String>) -> bool {
        if self.checking != Some(ticket) { return false; }
        self.checking = None;
        if let Some(c) = &self.catalog {
            let current = c.records.iter().find(|r| Some(r.id) == self.selected);
            if self.baseline.as_ref() == current { self.revision = c.revision; }
            else if !self.dirty() {
                self.load(current.cloned(), c.revision);
                return true;
            }
        }
        self.models_ui = Default::default();
        self.probe_result = Some(result);
        self.refresh_model_table();
        true
    }
    pub fn refresh_model_table(&mut self) {
        if let Some(Ok(models)) = &self.probe_result { self.models_ui.rebuild(models); }
    }
    pub fn choose_checked_model(&mut self) {
        if let Some(id) = self.probe_result.as_ref().and_then(|r|r.as_ref().ok()).and_then(|models|self.models_ui.selected(models)).map(str::to_owned) {
            self.set(Field::Model, id);
            self.model_changed();
            self.close_probe();
        }
    }
    pub fn close_popups(&mut self) { self.resilience.close_popups(); self.routing.close_popups(); self.pipeline_dialog = None; self.provider_select.close(); self.parameters.close_popups(); self.menu = None; self.key.set_revealed(false); }
    pub fn open_pipeline(&mut self) {
        if !self.busy() && self.selected.is_some() && PresetsPresenter::pipeline_editable(&self.template) {
            self.close_popups();
            let mut dialog = PipelineDialog { items: self.transforms.clone(), selected: None, choice: None, help: None, choice_select: Default::default() };
            dialog.reload(0);
            self.pipeline_dialog = Some(dialog);
        }
    }
    pub fn reset_pipeline(&mut self) {
        if let Some(dialog) = &mut self.pipeline_dialog && let Ok(template) = PresetsPresenter::template(&self.template) {
            dialog.items = template.protocol.base_transforms();
            dialog.reload(0);
        }
    }
    pub fn accept_pipeline(&mut self) {
        if let Some(dialog) = self.pipeline_dialog.take() { self.transforms = dialog.items; }
    }
    pub fn flag(&self, _: Flag) -> bool { self.stream }
    pub fn toggle(&mut self, _: Flag) { if !self.busy() { self.stream = !self.stream; } }
    fn baseline_value(record: &PresetView, f: Field) -> String {
        match f {
            Field::Name => record.name.clone(),
            Field::Endpoint => PresetsPresenter::local_endpoint_parts(record.template_id, &record.endpoint).map(|(_, address)| address).unwrap_or_else(|| record.endpoint.clone()),
            Field::Scheme => PresetsPresenter::local_endpoint_parts(record.template_id, &record.endpoint).filter(|(secure, _)| *secure).map(|_| "s".into()).unwrap_or_default(),
            Field::Model => record.model.clone(),
            Field::Key => unreachable!("secret values use SecretInput"),
            Field::Timeout if record.configured => record.timeout_ms.to_string(),
            Field::Retries => record.max_retries.to_string(), _ => String::new(),
        }
    }
    pub fn field_dirty(&self, f: Field) -> bool {
        self.baseline.as_ref().is_some_and(|r| if f == Field::Key {
            self.key.expose_secret(|value| value != r.api_key.as_ref().map(|k| k.expose()).unwrap_or_default())
        } else { self.value(f) != Self::baseline_value(r, f) })
    }
    pub fn conflict(&self) -> bool {
        self.dirty() && self.catalog.as_ref().is_some_and(|c| c.revision != self.revision)
    }
    pub fn dirty(&self) -> bool {
        self.baseline.as_ref().is_some_and(|r| self.template != r.template_id || self.stream != r.stream || self.parameters.dirty(r) || self.transforms != r.transforms || self.resilience.dirty(r) || (self.template == "openrouter" && self.routing.dirty(r.routing.as_ref())) || FIELDS.into_iter().any(|f| self.field_dirty(f)))
    }
    fn load(&mut self, record: Option<PresetView>, revision: u64) {
        self.close_popups();
        self.close_probe();
        self.delete = None;
        self.selected = record.as_ref().map(|r| r.id);
        self.revision = revision;
        for f in FIELDS.into_iter().filter(|f| *f != Field::Key) {
            self.set(f, record.as_ref().map(|r| Self::baseline_value(r, f)).unwrap_or_default());
        }
        self.key.replace_str(record.as_ref().and_then(|r| r.api_key.as_ref()).map(|k| k.expose()).unwrap_or_default());
        self.template = record.as_ref().map(|r| r.template_id.to_string()).unwrap_or_default();
        self.stream = record.as_ref().is_some_and(|r| r.stream);
        self.transforms = record.as_ref().map(|r| r.transforms.clone()).unwrap_or_default();
        self.parameters.load(record.as_ref().and_then(ParametersDraft::from_record));
        self.resilience.load(record.as_ref());
        self.routing.load(record.as_ref().and_then(|r| r.routing.as_ref()));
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
            if !self.dirty() && self.pipeline_dialog.is_none() && self.parameters.dialog.is_none() {
                let next = current.or_else(|| catalog.records.iter().find(|r| Some(r.id) == active)).or_else(|| catalog.records.first());
                if self.baseline.as_ref() != next { self.load(next.cloned(), catalog.revision); } else { self.revision = catalog.revision; }
            } else if current == self.baseline.as_ref() { self.revision = catalog.revision; }
        }
        self.catalog = Some(catalog);
        true
    }
    pub fn model_changed(&mut self) {
        let model=self.value(Field::Model).to_owned();
        self.parameters.model_changed(&self.template,&model);
    }
    pub fn choose_template(&mut self, id: &str) {
        if self.busy() || id == self.template { return; }
        if id.is_empty() {
            self.template.clear();
            self.transforms.clear();
            self.resilience.load(None);
            self.routing.load(None);
            self.parameters.load(None);
            for f in FIELDS.into_iter().filter(|f| *f != Field::Name) { self.set(f, ""); }
            self.set(Field::Retries, "2"); self.stream = false;
            self.key.set_revealed(false);
            return;
        }
        let Ok(t) = PresetsPresenter::template(id) else { return; };
        if let Some((secure, address)) = PresetsPresenter::local_endpoint_parts(id, &t.endpoint) {
            self.set(Field::Endpoint, address);
            self.set(Field::Scheme, if secure { "s" } else { "" });
        } else {
            self.set(Field::Endpoint, t.endpoint);
            self.set(Field::Scheme, "");
        }
        if self.value(Field::Model).is_empty() && let Some(model) = self.catalog.as_ref().and_then(|c| c.providers.iter().find(|p| p.id == id)).map(|p| p.default_model) {
            self.set(Field::Model, model);
        }
        for (f, v) in [(Field::Timeout, t.timeout_ms.to_string()), (Field::Retries, "2".into())] {
            if self.value(f).is_empty() { self.set(f, v); }
        }
        self.template = id.to_owned();
        self.routing.load(None);
        self.transforms = t.protocol.base_transforms();
        let model=self.value(Field::Model).to_owned();
        self.parameters.load_defaults(id,&model);
    }
    pub fn edit(&self) -> Result<PresetConnectionEdit, &'static str> {
        let name = self.value(Field::Name).trim();
        if name.is_empty() { return Err("name"); }
        if self.template.is_empty() { return Ok(PresetConnectionEdit { resilience: None, name: name.into(), key: None, connection: None }); }
        let t = PresetsPresenter::template(&self.template).map_err(|_| "provider")?;
        let parameters = self.parameters.edit()?;
        let temperature = parameters.values.get("temperature").and_then(|v|v.as_f64()).filter(|v|(0.0..=2.0).contains(v)).unwrap_or(t.temperature as f64) as f32;
        let max_output_tokens = parameters.values.get("max_tokens").and_then(|v|v.as_u64()).and_then(|v|u32::try_from(v).ok()).filter(|v|*v>0).unwrap_or(t.max_output_tokens);
        let send_temperature=parameters.enabled.contains("temperature");
        let send_max_output_tokens=parameters.enabled.contains("max_tokens");
        let timeout_ms = self.value(Field::Timeout).parse::<u64>().ok().filter(|v| *v > 0).ok_or("timeout")?;
        let max_retries = self.value(Field::Retries).parse::<u8>().ok().filter(|v| *v <= 4).ok_or("retries")?;
        let endpoint = self.endpoint().ok_or("connection")?;
        let model = self.value(Field::Model).trim();
        if endpoint.is_empty() || model.is_empty() { return Err("connection"); }
        let original = self.baseline.as_ref();
        let key = if self.field_dirty(Field::Key) || original.is_none_or(|r| !r.configured) { Some(self.key.expose_secret(|value| SecretKey::new(value))) } else { None };
        let credential = if key.is_none() { original.and_then(|r| CredentialReference::parse(&r.credential).ok()) } else { None };
        Ok(PresetConnectionEdit { resilience: Some(self.resilience.edit(self.selected, self.catalog.as_ref().map(|c| c.records.as_slice()))?), name: name.into(), key, connection: Some(PresetGenerationEdit {
            routing: if self.template == "openrouter" { Some(self.routing.edit()?) } else { None },
            transforms: Some(self.transforms.clone()),
            advanced: None, parameters: Some(parameters),
            protocol: t.protocol, send_temperature, send_max_output_tokens, stream: self.stream,
            max_retries, endpoint, model: model.into(), credential, temperature, max_output_tokens, timeout_ms,
        }) })
    }
    fn begin(&mut self, kind: PendingKind) -> u64 { self.ticket = self.ticket.wrapping_add(1); self.pending = Some((self.ticket, kind)); self.error = None; self.close_popups(); self.ticket }
    pub fn interrupted(&mut self) { self.pending = None; self.checking = None; self.target = None; self.close_popups(); self.close_probe(); }
    pub fn complete(&mut self, ticket: u64, result: Result<Box<PresetEditorOutcome>, String>) -> Option<PresetCompletion> {
        let Some((expected, kind)) = self.pending else { return None; };
        if expected != ticket { return None; }
        self.pending = None;
        let follow_up = match result {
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
        };
        Some(PresetCompletion { follow_up })
    }
}
impl State {
    pub(super) fn api_scope(&self, epoch: u64) -> bool {
        self.page == super::state::Page::Settings
            && self.settings_ui.tab == super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Api)
            && self.navigation_epoch() == epoch && !self.api_ui.busy()
    }
    pub(super) fn api_connection_scope(&self, epoch: u64, preset: Option<PresetId>) -> bool {
        self.api_scope(epoch) && preset.is_some() && self.api_ui.selected == preset
            && !self.api_ui.generation && !self.api_ui.template.is_empty()
    }
    pub fn api_check(&mut self) {
        if self.preview || !matches!(self.connection, super::state::Connection::Connected(_)) { return; }
        let (Some(id), Some(probe)) = (self.api_ui.selected, self.api_ui.probe()) else { return; };
        let ticket = self.api_ui.begin_check();
        if !self.dispatch(Command::CheckPreset(ticket, id, probe)) { self.api_ui.checking = None; }
    }
    pub fn api_cancel_check(&mut self) {
        if let Some(ticket) = self.api_ui.checking.take() { self.dispatch(Command::CancelPresetCheck(ticket)); }
        self.api_ui.close_probe();
    }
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
        if self.preview || !matches!(self.connection, super::state::Connection::Connected(_)) { return; }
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
    let records = [(1, "Google AI Studio", "gemini", "google", "gemini-2.5-flash"), (2, "OpenRouter", "openrouter", "openrouter", "openai/gpt-4o-mini"), (3, "Пользовательский API", "compatible", "openai", "local-model"), (4, "Ollama", "ollama", "ollama", "llama3.1"), (5, "LM Studio", "lmstudio", "lmstudio", "local-model")].into_iter().map(|(id, name, template_id, provider, model)| {
        let t = PresetsPresenter::template(template_id).expect("preview provider");
        PresetView { parameters: None, id: PresetId(id), configured: true, name: name.into(), model: model.into(), provider, endpoint: t.endpoint, credential: "none".into(), api_key: None, reserve_keys: Vec::new(), distribute_keys: false, fallbacks: Vec::new(), routing: (template_id == "openrouter").then(Default::default), credential_error: None, output_token_wire_key: match template_id { "gemini" => "maxOutputTokens", _ => "max_tokens" }, template_id, send_temperature: t.send_temperature, send_max_output_tokens: t.send_max_output_tokens, temperature: t.temperature, max_output_tokens: t.max_output_tokens, timeout_ms: t.timeout_ms, stream: false, max_retries: 2, transforms: t.protocol.base_transforms(), advanced_values: Default::default() }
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
    fn pipeline_edits_are_transactional_and_keep_imported_parameters() {
        let mut ui = editor();
        ui.select(PresetId(4));
        ui.transforms = vec![MessageTransform::EnsureLastMessageUser { fallback_user_text: "custom".into() }];
        ui.open_pipeline();
        let dialog = ui.pipeline_dialog.as_mut().unwrap();
        assert!(!dialog.available().any(|k| k == MessageTransformKind::EnsureLastMessageUser));
        dialog.choose(MessageTransformKind::EnsureAlternatingRoles);
        dialog.add();
        dialog.move_selected(-1);
        assert_eq!(dialog.items[0].kind(), MessageTransformKind::EnsureAlternatingRoles);
        ui.close_popups();
        assert_eq!(ui.transforms.len(), 1);
        ui.open_pipeline();
        let dialog = ui.pipeline_dialog.as_mut().unwrap();
        dialog.choose(MessageTransformKind::EnsureAlternatingRoles);
        dialog.add();
        dialog.move_selected(-1);
        ui.accept_pipeline();
        assert_eq!(ui.transforms[1], MessageTransform::EnsureLastMessageUser { fallback_user_text: "custom".into() });
        assert!(ui.dirty());
        assert_eq!(ui.edit().unwrap().connection.unwrap().transforms, Some(ui.transforms.clone()));
        ui.open_pipeline();
        ui.reset_pipeline();
        ui.accept_pipeline();
        assert!(ui.transforms.is_empty());
        assert!(!ui.dirty());
    }

    #[test]
    fn pipeline_draft_detects_conflicting_catalog_update() {
        let mut ui = editor();
        ui.select(PresetId(4));
        ui.open_pipeline();
        ui.pipeline_dialog.as_mut().unwrap().add();
        let mut changed = fixture();
        changed.revision = 2;
        changed.records[3].transforms = vec![MessageTransform::EnsureAlternatingRoles];
        ui.observe(changed,None);
        assert!(ui.pipeline_dialog.is_some());
        ui.accept_pipeline();
        assert!(ui.conflict());
        assert_eq!(ui.transforms[0].kind(),MessageTransformKind::NormalizeSystemMessages);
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
    fn url_editor_updates_model_and_roundtrips_local_address() {
        let mut ui = editor();
        ui.set(Field::Model, "changed-model");
        assert!(ui.display_url().ends_with("/models/changed-model:generateContent"));
        ui.set(Field::Model, "");
        ui.choose_template("ollama");
        assert_eq!(ui.value(Field::Model), "llama3.1");
        assert_eq!(ui.display_url(), "http://127.0.0.1:11434/v1/chat/completions");
        ui.set(Field::Endpoint, "https://localhost:9000/proxy/v1/chat/completions");
        ui.normalize_local_paste();
        assert_eq!(ui.value(Field::Scheme), "s");
        assert_eq!(ui.value(Field::Endpoint), "localhost:9000/proxy");
        assert_eq!(ui.edit().unwrap().connection.unwrap().endpoint, "https://localhost:9000/proxy/v1/chat/completions");
    }

    #[test]
    fn new_gemini_model_selects_profile_but_explicit_schema_is_not_replaced() {
        let mut ui=editor();ui.select(PresetId(4));ui.set(Field::Model,"gemini-2.5-pro");ui.choose_template("gemini");
        assert_eq!(ui.parameters.edit().unwrap().schema.id,"google-budget-pro");
        ui.set(Field::Model,"gemini-2.5-flash-lite");ui.model_changed();assert_eq!(ui.parameters.edit().unwrap().schema.id,"google-budget-lite");
        let mut schema=ui.parameters.edit().unwrap().schema;schema.revision+=1;ui.parameters.replace(schema.clone()).unwrap();
        ui.set(Field::Model,"gemini-3.1-flash-lite");ui.model_changed();assert_eq!(ui.parameters.edit().unwrap().schema,schema);
    }
    #[test]
    fn schema_draft_loads_without_marking_preset_dirty() {
        let ui = editor();
        let document = ui.parameters.edit().unwrap();
        assert_eq!(document.values["top_p"], serde_json::json!(1.0));
        assert!(!document.enabled.contains("top_p"));
        assert!(!ui.dirty());
    }
}

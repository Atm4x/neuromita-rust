//! PyQt OpenRouter routing section. The draft is saved with the preset revision.
use super::{settings_kit as sk, state::State, strings as tr, theme::*};
use neuromita::generation::openrouter_routing::{DataCollection, MaxPrice, OpenRouterRouting, ProviderSort};
use rune::{El, TextEdit, col, el, row};
use rune_kit::headless::{SelectOption, SelectState};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Field { Order, Only, Ignore, Quantizations, Prompt, Completion, Request, Image }
const FIELDS: [Field; 8] = [Field::Order, Field::Only, Field::Ignore, Field::Quantizations, Field::Prompt, Field::Completion, Field::Request, Field::Image];
impl Field {
    fn id(self) -> &'static str { match self { Self::Order => "order", Self::Only => "only", Self::Ignore => "ignore", Self::Quantizations => "quantizations", Self::Prompt => "prompt", Self::Completion => "completion", Self::Request => "request", Self::Image => "image" } }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice { Sort, DataCollection }
#[derive(Clone, Copy)]
enum Flag { Enabled, TailSystem, Fallbacks, RequireParameters, Zdr }

pub(super) struct RoutingDraft {
    policy: OpenRouterRouting,
    fields: BTreeMap<Field, TextEdit>,
    sort_select: SelectState,
    data_select: SelectState,
}
impl Default for RoutingDraft {
    fn default() -> Self {
        let mut draft = Self { policy: Default::default(), fields: FIELDS.into_iter().map(|f| (f, TextEdit::new(""))).collect(), sort_select: Default::default(), data_select: Default::default() };
        draft.load(None);
        draft
    }
}
impl RoutingDraft {
    pub fn load(&mut self, policy: Option<&OpenRouterRouting>) {
        self.policy = policy.cloned().unwrap_or_default();
        let p = &self.policy;
        let value = |n: Option<f64>| n.map(|v| v.to_string()).unwrap_or_default();
        for (f, v) in [(Field::Order,p.order.join(", ")),(Field::Only,p.only.join(", ")),(Field::Ignore,p.ignore.join(", ")),(Field::Quantizations,p.quantizations.join(", ")),
            (Field::Prompt,value(p.max_price.prompt)),(Field::Completion,value(p.max_price.completion)),(Field::Request,value(p.max_price.request)),(Field::Image,value(p.max_price.image))] {
            self.fields.get_mut(&f).unwrap().replace_text(v);
        }
        self.close_popups();
    }
    pub fn close_popups(&mut self) { self.sort_select.close(); self.data_select.close(); }
    fn picker(&self, choice: Choice) -> &SelectState { match choice { Choice::Sort => &self.sort_select, Choice::DataCollection => &self.data_select } }
    fn picker_mut(&mut self, choice: Choice) -> &mut SelectState { match choice { Choice::Sort => &mut self.sort_select, Choice::DataCollection => &mut self.data_select } }
    pub fn edit(&self) -> Result<OpenRouterRouting, &'static str> {
        let mut p = self.policy.clone();
        let list = |f| OpenRouterRouting::parse_list(&self.fields[&f].text);
        let price = |f| OpenRouterRouting::parse_price(&self.fields[&f].text).map_err(|_| "routing price");
        p.order = list(Field::Order); p.only = list(Field::Only); p.ignore = list(Field::Ignore); p.quantizations = list(Field::Quantizations);
        p.max_price = MaxPrice { prompt: price(Field::Prompt)?, completion: price(Field::Completion)?, request: price(Field::Request)?, image: price(Field::Image)?, ..p.max_price };
        p.validate().map_err(|_| "routing")?;
        Ok(p)
    }
    pub fn dirty(&self, baseline: Option<&OpenRouterRouting>) -> bool {
        self.edit().map_or(true, |draft| baseline != Some(&draft))
    }
    fn flag(&self, f: Flag) -> bool {
        match f { Flag::Enabled => self.policy.enabled, Flag::TailSystem => self.policy.tail_system_to_user, Flag::Fallbacks => self.policy.allow_fallbacks, Flag::RequireParameters => self.policy.require_parameters, Flag::Zdr => self.policy.zdr }
    }
    fn toggle(&mut self, f: Flag) {
        let value = match f { Flag::Enabled => &mut self.policy.enabled, Flag::TailSystem => &mut self.policy.tail_system_to_user, Flag::Fallbacks => &mut self.policy.allow_fallbacks, Flag::RequireParameters => &mut self.policy.require_parameters, Flag::Zdr => &mut self.policy.zdr };
        *value = !*value;
    }
    fn choice(&self, f: Choice) -> usize {
        match f {
            Choice::Sort => match self.policy.sort { None => 0, Some(ProviderSort::Price) => 1, Some(ProviderSort::Latency) => 2, Some(ProviderSort::Throughput) => 3 },
            Choice::DataCollection => match self.policy.data_collection { None => 0, Some(DataCollection::Allow) => 1, Some(DataCollection::Deny) => 2 },
        }
    }
    fn select(&mut self, f: Choice, index: usize) {
        match f {
            Choice::Sort => self.policy.sort = [None, Some(ProviderSort::Price), Some(ProviderSort::Latency), Some(ProviderSort::Throughput)][index],
            Choice::DataCollection => self.policy.data_collection = [None, Some(DataCollection::Allow), Some(DataCollection::Deny)][index],
        }
        self.close_popups();
    }
}

fn checkbox(s: &State, flag: Flag, key: &str, title: String, enabled: bool) -> El {
    let checked = s.api_ui.routing.flag(flag);
    let visual = row().key(key).min_h(26.0).gap(8.0).items_center()
        .child(el().size(18.0,18.0).radius(4.0).border(1.0,c(SETTINGS_FIELD_BORDER)).fill(c(if checked { ACCENT } else { SETTINGS_FIELD })).center().children(checked.then(|| sk::glyph('\u{f00c}',11.0,TEXT))))
        .child(label(title.clone(),12.0,400.0,if enabled { TEXT } else { MUTED }).wrap());
    rune_kit::headless::Checkbox::new(checked, visual).label(title)
        .disabled(!enabled).on_toggle(move |s: &mut State| s.api_ui.routing.toggle(flag)).build()
}
fn field(s: &State, f: Field, title: &str, hint: &str, enabled: bool) -> El {
    sk::line_edit(&s.api_ui.routing.fields[&f],&format!("api-routing-{}",f.id()),title,hint.into(),enabled,
        move |s: &mut State| s.api_ui.routing.fields.get_mut(&f).expect("fixed routing fields"))
}
fn labeled_row(title: String, value: El) -> El {
    row().w_full().min_w(0.0).gap(10.0).py(2.0).items_center()
        .child(label(title,12.0,400.0,TEXT).w(140.0).wrap())
        .child(col().grow(1.0).min_w(0.0).child(value))
}
fn choice(s: &State, f: Choice, title: String, key: &'static str, choices: Vec<String>, enabled: bool, layer: &mut Vec<El>) -> El {
    let index = s.api_ui.routing.choice(f);
    let trigger = sk::field_trigger(s,&format!("{key}-value"),choices[index].clone(),None);
    let len = choices.len();
    let options = choices.into_iter().enumerate().map(|(i, label)| SelectOption::new(i.to_string(), label));
    let selected = s.api_ui.selected;
    let select = sk::form_select(key, trigger, title.clone(), Some(&index.to_string()), options, enabled, 180.0)
        .open_state(s.api_ui.routing.picker(f), move |s: &mut State| s.api_ui.routing.picker_mut(f))
        .on_choose(move |s: &mut State, id, _| {
            if s.api_ui.selected == selected && !s.api_ui.busy() && let Ok(i) = id.parse::<usize>() && i < len {
                s.api_ui.routing.select(f,i);
            }
        });
    labeled_row(title,select.build(layer))
}

pub(super) fn view(s: &State, enabled: bool, layer: &mut Vec<El>) -> El {
    let mut body = col().w_full().gap(4.0)
        .child(sk::hint(s.t(tr::routing_note())))
        .child(checkbox(s,Flag::Enabled,"api-routing-enabled",s.t(tr::routing_enabled()),enabled))
        .child(checkbox(s,Flag::TailSystem,"api-routing-tail-system",s.t(tr::routing_tail_system()),enabled));
    for (f,title,hint) in [(Field::Order,s.t(tr::routing_order()),"together, fireworks, groq"),(Field::Only,s.t(tr::routing_only()),"together, groq"),(Field::Ignore,s.t(tr::routing_ignore()),"azure"),(Field::Quantizations,s.t(tr::routing_quantizations()),"fp8, int8")] {
        body = body.child(labeled_row(title.clone(),field(s,f,&title,hint,enabled)));
    }
    body = body.child(choice(s,Choice::Sort,s.t(tr::routing_sort()),"api-routing-sort",vec![s.t(tr::routing_default()),s.t(tr::routing_price()),s.t(tr::routing_latency()),s.t(tr::routing_throughput())],enabled,layer))
        .child(choice(s,Choice::DataCollection,s.t(tr::routing_data_collection()),"api-routing-data",vec![s.t(tr::routing_default()),s.t(tr::routing_allow()),s.t(tr::routing_deny())],enabled,layer));
    let flags = row().w_full().gap(12.0).items_center()
        .child(checkbox(s,Flag::Fallbacks,"api-routing-fallbacks",s.t(tr::routing_fallbacks()),enabled))
        .child(checkbox(s,Flag::RequireParameters,"api-routing-require-parameters",s.t(tr::routing_require_parameters()),enabled))
        .child(checkbox(s,Flag::Zdr,"api-routing-zdr",s.t(tr::routing_zdr()),enabled));
    body = body.child(flags).child(sk::hint("Max price ($)"));
    let prices = row().w_full().gap(8.0).items_center().children([Field::Prompt,Field::Completion,Field::Request,Field::Image].into_iter().map(|f| {
        col().grow(1.0).max_w(90.0).min_w(0.0).child(field(s,f,f.id(),f.id(),enabled))
    }));
    body = body.child(prices);
    sk::collapsible(s,"api-routing",s.t(tr::api_routing()),None,'\u{f1de}',false,body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_draft_retains_disabled_values_and_rejects_bad_price() {
        let policy = OpenRouterRouting { order: vec!["together".into()], max_price: MaxPrice { audio: Some(0.15), ..Default::default() }, ..Default::default() };
        let mut draft = RoutingDraft::default();
        draft.load(Some(&policy));
        assert!(!draft.dirty(Some(&policy)));
        draft.fields.get_mut(&Field::Order).unwrap().replace_text("groq, together, groq");
        draft.fields.get_mut(&Field::Prompt).unwrap().replace_text("0,05");
        let saved = draft.edit().unwrap();
        assert!(!saved.enabled);
        assert_eq!(saved.order,["groq","together"]);
        assert_eq!(saved.max_price.prompt,Some(0.05));
        assert_eq!(saved.max_price.audio,Some(0.15));
        draft.fields.get_mut(&Field::Prompt).unwrap().replace_text("-1");
        assert!(draft.dirty(Some(&policy)));
        assert!(draft.edit().is_err());
    }
}

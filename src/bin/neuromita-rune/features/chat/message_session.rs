//! Identity of one opened message surface, independent of Timeline and Rune.
use super::disclosure::{Disclosure, Publication};
use neuromita::timeline::EventId;
use std::collections::HashMap;

#[derive(Default)]
pub struct RowDisclosures {
    values: HashMap<EventId, Disclosure<bool>>,
}

impl RowDisclosures {
    pub fn publication(&self, id: EventId) -> Publication<bool> {
        self.values.get(&id).map(Disclosure::publication).unwrap_or_else(|| Disclosure::<bool>::default().publication())
    }
    pub fn toggle(&mut self, id: EventId, expected: Publication<bool>) -> bool {
        if self.publication(id) != expected { return false; }
        self.values.entry(id).or_default().set(!expected.value());
        true
    }
    pub fn retain(&mut self, mut visible: impl FnMut(EventId) -> bool) {
        self.values.retain(|id,_| visible(*id));
    }
}

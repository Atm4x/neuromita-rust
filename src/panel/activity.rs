//! Transient inspector data, scoped to one actor and this local service.
//! Never retain messages, model keys, prompts or image content here.
use super::{Hub, model::epoch_ms, roles::ConversationOptions};
use crate::{character::CharacterId, character::CharacterState};
use std::{sync::Arc, time::Instant};

pub(crate) struct Generation {
    hub: Arc<Hub>,
    who: CharacterId,
    start: Instant,
    usage: Option<(Option<u64>, Option<u64>)>,
}
impl Generation {
    pub fn success(&mut self, input: Option<u64>, output: Option<u64>) {
        self.usage = Some((input, output))
    }
}
impl Drop for Generation {
    fn drop(&mut self) {
        let mut desk = self.hub.lock();
        let a = desk.snapshot.activity.entry(self.who).or_default();
        a.requests_in_flight = a.requests_in_flight.saturating_sub(1);
        a.latency_ms = Some(self.start.elapsed().as_millis() as u64);
        a.last_ms = epoch_ms();
        if let Some((input, output)) = self.usage {
            a.answered += 1;
            a.input_tokens = input;
            a.output_tokens = output;
        } else {
            a.errors += 1;
            a.input_tokens = None;
            a.output_tokens = None;
        }
        desk.changed();
    }
}
impl Hub {
    pub(crate) fn begin_generation(
        self: &Arc<Self>,
        who: CharacterId,
        state: &CharacterState,
    ) -> (ConversationOptions, Generation) {
        let mut desk = self.lock();
        let a = desk.snapshot.activity.entry(who).or_default();
        a.calls += 1;
        a.requests_in_flight = a.requests_in_flight.saturating_add(1);
        a.state = Some([state.attitude, state.boredom, state.stress]);
        desk.changed();
        (
            desk.snapshot.options.conversation.clone(),
            Generation {
                hub: self.clone(),
                who,
                start: Instant::now(),
                usage: None,
            },
        )
    }
}

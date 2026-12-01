//! Bounded viewport projection of canonical image parts; never an asset store.
use neuromita::{request::TimelineFence, timeline::{EventId, domain::{ProjectedMessage, TimelineAssetRef}}};
use rune::Image;
use std::collections::VecDeque;
use uuid::Uuid;
use super::sandbox_messages::image_reference;

const MAX_CACHED: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ThumbnailKey {
    pub event: EventId,
    pub part: usize,
    pub asset: TimelineAssetRef,
}

impl ThumbnailKey {
    pub fn matches(&self, messages: &[ProjectedMessage]) -> bool {
        messages.iter().find(|m| m.event_id == self.event)
            .and_then(|m| image_reference(m,self.part)).as_ref() == Some(&self.asset)
    }
}

#[derive(Default)]
pub(super) struct Thumbnails {
    visible: Vec<ThumbnailKey>,
    cached: VecDeque<(ThumbnailKey, Result<Image, String>)>,
    pending: Option<(Uuid, TimelineFence, ThumbnailKey)>,
    fence: Option<TimelineFence>,
}

impl Thumbnails {
    pub fn selection_changed(&mut self) { self.pending=None; }

    pub fn get(&self, key: &ThumbnailKey) -> Option<&Result<Image,String>> {
        self.cached.iter().find(|(k,_)| k == key).map(|(_,image)| image)
    }

    pub fn visibility(&mut self, key: ThumbnailKey, visible: bool) {
        if visible {
            if !self.visible.contains(&key) { self.visible.push(key.clone()); }
            if let Some(i) = self.cached.iter().position(|(k,_)| k == &key) {
                let entry = self.cached.remove(i).expect("located entry");
                self.cached.push_back(entry);
            }
        } else {
            self.visible.retain(|k| k != &key);
            self.cached.retain(|(k,result)| k != &key || result.is_ok());
        }
    }

    pub fn hide_series(&mut self, event: EventId) {
        self.visible.retain(|k| k.event != event);
        self.cached.retain(|(key,result)| key.event != event || result.is_ok());
    }

    pub fn observe(&mut self, messages: &[ProjectedMessage], fence: TimelineFence) {
        self.advance_fence(fence);
        self.visible.retain(|k| k.matches(messages));
        self.cached.retain(|(k,_)| k.matches(messages));
    }

    fn advance_fence(&mut self, fence: TimelineFence) {
        if self.fence != Some(fence) {
            self.cached.retain(|(_,result)| result.is_ok());
            self.fence = Some(fence);
        }
    }

    pub fn next(&mut self) -> Option<ThumbnailKey> {
        if self.pending.is_some() { return None; }
        let key = self.visible.iter().find(|key| self.get(key).is_none())?.clone();
        if self.cached.len() == MAX_CACHED {
            let index = self.cached.iter().position(|(key,_)| !self.visible.contains(key))?;
            self.cached.remove(index);
        }
        Some(key)
    }

    pub fn begin(&mut self, ticket: Uuid, fence: TimelineFence, key: ThumbnailKey) {
        debug_assert!(self.pending.is_none());
        self.pending = Some((ticket,fence,key));
    }

    /// Consume the one outstanding receipt, but only admit pixels for the still-visible exact prefix.
    pub fn receive(&mut self, ticket: Uuid, fence: Option<TimelineFence>, decode: impl FnOnce() -> Result<Image,String>) -> bool {
        if !self.pending.as_ref().is_some_and(|(id,_,_)| *id == ticket) { return false; }
        let (_,expected,key) = self.pending.take().expect("matching receipt");
        if Some(expected) == fence && self.visible.contains(&key) {
            debug_assert!(self.cached.len() < MAX_CACHED);
            self.cached.push_back((key,decode()));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuromita::timeline::{ContextAnchor, selection::TimelineSelection, domain::BranchId};

    fn key() -> ThumbnailKey {
        ThumbnailKey { event:EventId::new(),part:0,asset:TimelineAssetRef{digest:"fixture".into(),size:1,media_type:"image/png".into()} }
    }
    fn fence(through:u64) -> TimelineFence {
        let id=Uuid::nil();
        TimelineFence { at:ContextAnchor{branch_id:id,through},selection:TimelineSelection{branch_id:BranchId(id),generation:1} }
    }
    #[test]
    fn queue_is_single_flight_and_rejects_stale_or_hidden_receipts() {
        let mut ui=Thumbnails::default();let key=key();let ticket=Uuid::new_v4();
        ui.visibility(key.clone(),true);assert_eq!(ui.next(),Some(key.clone()));
        ui.begin(ticket,fence(1),key.clone());assert_eq!(ui.next(),None);
        assert!(!ui.receive(Uuid::new_v4(),Some(fence(1)),||panic!("wrong ticket")));
        assert!(ui.receive(ticket,Some(fence(2)),||panic!("stale prefix")));
        assert_eq!(ui.next(),Some(key.clone()));
        ui.begin(ticket,fence(2),key.clone());ui.visibility(key.clone(),false);
        assert!(ui.receive(ticket,Some(fence(2)),||panic!("offscreen")));
        assert!(ui.get(&key).is_none());
    }
    #[test]
    fn failed_read_retries_on_new_anchor_without_spinning_on_same_anchor() {
        let mut ui=Thumbnails::default();let key=key();let ticket=Uuid::new_v4();
        ui.advance_fence(fence(1));
        ui.visibility(key.clone(),true);ui.begin(ticket,fence(1),key.clone());
        assert!(ui.receive(ticket,Some(fence(1)),||Err("stale read".into())));
        assert!(ui.get(&key).is_some());assert_eq!(ui.next(),None);
        ui.advance_fence(fence(1));assert_eq!(ui.next(),None);
        ui.advance_fence(fence(2));assert_eq!(ui.next(),Some(key.clone()));
        let ticket=Uuid::new_v4();ui.begin(ticket,fence(2),key.clone());
        ui.receive(ticket,Some(fence(2)),||Err("unavailable".into()));
        ui.hide_series(key.event);ui.visibility(key.clone(),true);
        assert_eq!(ui.next(),Some(key));
    }

    #[test]
    fn bounded_cache_evicts_only_offscreen_entries_and_clears_hidden_assets() {
        let mut ui=Thumbnails::default();let mut keys=Vec::new();
        for _ in 0..MAX_CACHED {
            let key=key();ui.visibility(key.clone(),true);let ticket=Uuid::new_v4();
            let next=ui.next().unwrap();ui.begin(ticket,fence(1),next);
            ui.receive(ticket,Some(fence(1)),||Err("fixture".into()));keys.push(key);
        }
        let extra=key();ui.visibility(extra.clone(),true);assert_eq!(ui.next(),None);
        // A failed tile can be retried after leaving and returning to the viewport.
        ui.visibility(keys[0].clone(),false);assert_eq!(ui.next(),Some(extra));
        ui.observe(&[],fence(1));assert!(ui.cached.is_empty()&&ui.visible.is_empty());
    }
}

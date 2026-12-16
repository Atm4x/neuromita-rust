//! A local generation fence for callbacks that outlive a mounted control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) struct SlotEpoch(u64);

#[derive(Default)]
pub(in crate::desktop) struct ScopedSlot<T> {
    epoch: u64,
    value: T,
}

impl<T> ScopedSlot<T> {
    pub fn epoch(&self) -> SlotEpoch {
        SlotEpoch(self.epoch)
    }

    pub fn get(&self) -> &T {
        &self.value
    }

    pub fn get_at(&mut self, epoch: SlotEpoch) -> Option<&mut T> {
        (self.epoch == epoch.0).then_some(&mut self.value)
    }

    pub fn retire(&mut self, f: impl FnOnce(&mut T)) {
        self.epoch = self.epoch.checked_add(1).expect("control epoch exhausted");
        f(&mut self.value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_callbacks_cannot_mutate_reopened_slot() {
        let mut slot = ScopedSlot::<String>::default();
        let first = slot.epoch();
        slot.get_at(first).unwrap().push_str("first");
        slot.retire(String::clear);
        let second = slot.epoch();
        slot.get_at(second).unwrap().push_str("second");
        assert!(slot.get_at(first).is_none());
        assert_eq!(slot.get(), "second");
        slot.retire(String::clear);
        assert!(slot.get_at(second).is_none());
        assert_ne!(first, slot.epoch());
    }

    #[test]
    fn unrelated_slots_keep_independent_generations() {
        let mut first = ScopedSlot::<u32>::default();
        let mut second = ScopedSlot::<u32>::default();
        let token = second.epoch();
        first.retire(|v| *v = 1);
        *second.get_at(token).unwrap() = 2;
        assert_eq!((*first.get(), *second.get()), (1, 2));
    }
}

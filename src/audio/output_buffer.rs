//! Bounded single-producer/single-consumer PCM queue and streaming rate conversion.
use std::sync::{
    Arc,
    atomic::{
        AtomicI16, AtomicUsize,
        Ordering::{Acquire, Relaxed, Release},
    },
};

struct Ring {
    samples: Box<[AtomicI16]>,
    read: AtomicUsize,
    write: AtomicUsize,
}

pub(super) struct Producer(Arc<Ring>);
pub(super) struct Consumer(Arc<Ring>);

pub(super) fn ring(capacity: usize) -> (Producer, Consumer) {
    let ring = Arc::new(Ring {
        samples: (0..=capacity).map(|_| AtomicI16::new(0)).collect(),
        read: AtomicUsize::new(0),
        write: AtomicUsize::new(0),
    });
    (Producer(ring.clone()), Consumer(ring))
}

impl Producer {
    pub(super) fn free(&self) -> usize {
        let size = self.0.samples.len();
        let read = self.0.read.load(Acquire);
        let write = self.0.write.load(Relaxed);
        (read + size - write - 1) % size
    }

    pub(super) fn push(&mut self, sample: i16) -> bool {
        let write = self.0.write.load(Relaxed);
        let next = (write + 1) % self.0.samples.len();
        if next == self.0.read.load(Acquire) {
            return false;
        }
        self.0.samples[write].store(sample, Relaxed);
        self.0.write.store(next, Release);
        true
    }
}

impl Consumer {
    pub(super) fn available(&self) -> usize {
        let size = self.0.samples.len();
        let write = self.0.write.load(Acquire);
        let read = self.0.read.load(Relaxed);
        (write + size - read) % size
    }

    pub(super) fn pop(&mut self) -> Option<i16> {
        let read = self.0.read.load(Relaxed);
        if read == self.0.write.load(Acquire) {
            return None;
        }
        let sample = self.0.samples[read].load(Relaxed);
        self.0
            .read
            .store((read + 1) % self.0.samples.len(), Release);
        Some(sample)
    }
}

pub(super) struct Resampler {
    source: u64,
    target: u64,
    phase: u64,
    previous: Option<i16>,
    sum: f64,
}

impl Resampler {
    pub(super) fn new(source: u32, target: u32) -> Self {
        Self {
            source: source.into(),
            target: target.into(),
            phase: 0,
            previous: None,
            sum: 0.0,
        }
    }

    pub(super) fn capacity_for(&self, count: usize) -> usize {
        (count as u64 * self.target).div_ceil(self.source) as usize + 1
    }

    pub(super) fn push(&mut self, sample: i16, mut emit: impl FnMut(i16)) {
        if self.source == self.target {
            emit(sample);
            return;
        }
        if self.source > self.target {
            let mut remaining = self.target;
            while remaining > 0 {
                let part = remaining.min(self.source - self.phase);
                self.sum += f64::from(sample) * part as f64;
                self.phase += part;
                remaining -= part;
                if self.phase == self.source {
                    emit((self.sum / self.source as f64).round() as i16);
                    self.phase = 0;
                    self.sum = 0.0;
                }
            }
            return;
        }
        if let Some(previous) = self.previous.replace(sample) {
            while self.phase < self.target {
                let t = self.phase as f64 / self.target as f64;
                let value = f64::from(previous) * (1.0 - t) + f64::from(sample) * t;
                emit(value.round() as i16);
                self.phase += self.source;
            }
            self.phase -= self.target;
        }
    }

    pub(super) fn finish(&mut self, mut emit: impl FnMut(i16)) {
        if self.source > self.target && self.phase > 0 {
            emit((self.sum / self.phase as f64).round() as i16);
        }
        if let Some(last) = self.previous {
            self.push(last, emit);
        }
        self.previous = None;
        self.phase = 0;
        self.sum = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_ring_preserves_order_across_wrap() {
        let (mut tx, mut rx) = ring(2);
        assert_eq!(rx.pop(), None);
        assert_eq!(rx.available(), 0);
        assert!(tx.push(1));
        assert!(tx.push(2));
        assert!(!tx.push(3));
        assert_eq!(tx.free(), 0);
        assert_eq!(rx.available(), 2);
        assert_eq!(rx.pop(), Some(1));
        assert!(tx.push(3));
        assert_eq!(rx.pop(), Some(2));
        assert_eq!(rx.pop(), Some(3));
        assert_eq!(tx.free(), 2);
    }

    #[test]
    fn conversion_preserves_duration_and_dc() {
        for (source, target) in [
            (16000, 48000),
            (44100, 48000),
            (48000, 44100),
            (48000, 16000),
            (48000, 48000),
        ] {
            let mut converter = Resampler::new(source, target);
            let mut samples = Vec::new();
            for _ in 0..source {
                converter.push(1234, |sample| samples.push(sample));
            }
            converter.finish(|sample| samples.push(sample));
            assert_eq!(samples.len(), target as usize);
            assert!(samples.iter().all(|&sample| sample == 1234));
        }
    }

    #[test]
    fn downsampling_averages_input_intervals() {
        let mut converter = Resampler::new(48000, 16000);
        let mut samples = Vec::new();
        for sample in [900, -900, 0, 300, 600] {
            converter.push(sample, |sample| samples.push(sample));
        }
        converter.finish(|sample| samples.push(sample));
        assert_eq!(samples, [0, 450]);
    }

    #[test]
    fn upsampling_interpolates_instead_of_repeating() {
        let mut converter = Resampler::new(16000, 32000);
        let mut samples = Vec::new();
        converter.push(0, |sample| samples.push(sample));
        converter.push(1000, |sample| samples.push(sample));
        converter.finish(|sample| samples.push(sample));
        assert_eq!(samples, [0, 500, 1000, 1000]);
    }
}

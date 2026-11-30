//! Signal processing shared by microphone capture and monitoring.

pub(super) struct MicrophoneMixer {
    energy: Vec<f64>,
    selected: usize,
}

impl MicrophoneMixer {
    pub(super) fn new(channels: usize) -> Self {
        Self {
            energy: vec![0.0; channels],
            selected: 0,
        }
    }

    /// Pick one active microphone channel for the entire block. Averaging inactive
    /// or opposing-phase channels can destroy a perfectly valid speech signal.
    pub(super) fn mix<T>(&mut self, data: &[T], mut emit: impl FnMut(f32))
    where
        T: cpal::SizedSample,
        f32: cpal::FromSample<T>,
    {
        let channels = self.energy.len();
        if channels == 0 {
            return;
        }
        self.energy.fill(0.0);
        for frame in data.chunks_exact(channels) {
            for (energy, sample) in self.energy.iter_mut().zip(frame) {
                let sample = sample.to_sample::<f32>();
                if sample.is_finite() {
                    *energy += f64::from(sample).powi(2);
                }
            }
        }
        let strongest = self
            .energy
            .iter()
            .enumerate()
            .fold(self.selected, |best, (i, energy)| {
                if *energy > self.energy[best] { i } else { best }
            });
        if self.energy[strongest] > self.energy[self.selected] * 2.0 {
            self.selected = strongest;
        }
        for frame in data.chunks_exact(channels) {
            let sample = frame[self.selected].to_sample::<f32>();
            emit(if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            });
        }
    }
}

pub(super) fn pcm16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16
}

fn amplitude(sample: i16) -> f32 {
    f32::from(sample) / 32768.0
}

fn db_level(amplitude: f32) -> u8 {
    if amplitude <= 0.001 {
        0
    } else {
        ((20.0 * amplitude.log10() + 60.0) / 60.0 * 100.0)
            .round()
            .clamp(0.0, 100.0) as u8
    }
}

pub(super) struct Meter {
    window: usize,
    count: usize,
    energy: f32,
    peak: f32,
    envelope: f32,
    held: f32,
    hold: usize,
}

impl Meter {
    pub(super) fn new(rate: u32) -> Self {
        Self {
            window: (rate as usize / 25).max(1),
            count: 0,
            energy: 0.0,
            peak: 0.0,
            envelope: 0.0,
            held: 0.0,
            hold: 0,
        }
    }

    pub(super) fn observe(&mut self, samples: &[i16]) -> Option<(u8, u8)> {
        let mut level = None;
        for &sample in samples {
            let x = amplitude(sample);
            self.count += 1;
            self.energy += x * x;
            self.peak = self.peak.max(x.abs());
            if self.count == self.window {
                let rms = (self.energy / self.count as f32).sqrt();
                let coefficient = if rms > self.envelope { 0.75 } else { 0.12 };
                self.envelope += coefficient * (rms - self.envelope);
                if self.peak >= self.held {
                    self.held = self.peak;
                    self.hold = 12;
                } else if self.hold > 0 {
                    self.hold -= 1;
                } else {
                    self.held = (self.held * 0.85).max(self.peak);
                }
                level = Some((db_level(self.envelope), db_level(self.held)));
                self.count = 0;
                self.energy = 0.0;
                self.peak = 0.0;
            }
        }
        level
    }
}

/// Monitor-only gain; never used by ASR or the input meter.
pub(super) struct MonitorGain {
    gain: f32,
}

impl Default for MonitorGain {
    fn default() -> Self {
        Self { gain: 1.0 }
    }
}

impl MonitorGain {
    pub(super) fn apply(&mut self, samples: &mut [i16], rate: u32) {
        if samples.is_empty() {
            return;
        }
        let (energy, peak) = samples
            .iter()
            .fold((0.0f32, 0.0f32), |(energy, peak), &sample| {
                let x = amplitude(sample);
                (energy + x * x, peak.max(x.abs()))
            });
        let rms = (energy / samples.len() as f32).sqrt();
        let desired = if rms < 0.001 {
            1.0
        } else {
            (0.18 / rms).clamp(1.0, 8.0)
        };
        let limit = 0.95 / peak.max(0.0001);
        let smoothing = 1.0 - (-(samples.len() as f32 / rate as f32) / 0.15).exp();
        let target = (self.gain + smoothing * (desired - self.gain)).min(limit);
        let start = self.gain.min(limit);
        let len = samples.len() as f32;
        for (index, sample) in samples.iter_mut().enumerate() {
            let gain = start + (target - start) * ((index + 1) as f32 / len);
            *sample = pcm16(amplitude(*sample) * gain);
        }
        self.gain = target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_channel_survives_silent_and_opposite_channels() {
        let mut mixer = MicrophoneMixer::new(4);
        let mut result = Vec::new();
        mixer.mix(&[0.0f32, 0.25, 0.0, 0.0, 0.0, -0.25, 0.0, 0.0], |x| {
            result.push(x)
        });
        assert_eq!(result, [0.25, -0.25]);
        result.clear();
        mixer.mix(&[0.25f32, -0.25, 0.0, 0.0], |x| result.push(x));
        assert_eq!(result, [-0.25]);
    }

    #[test]
    fn meter_is_logarithmic_and_independent_of_callback_size() {
        assert_eq!(db_level(10f32.powf(-30.0 / 20.0)), 50);
        assert_eq!(db_level(0.0), 0);
        let samples = vec![1036; 1600];
        let mut whole = Meter::new(40_000);
        let mut fragmented = Meter::new(40_000);
        let expected = whole.observe(&samples).unwrap();
        assert_eq!(fragmented.observe(&samples[..600]), None);
        assert_eq!(fragmented.observe(&samples[600..]), Some(expected));
        assert!(expected.0 >= 45 && expected.1 == 50);
        assert!(whole.observe(&vec![0; 1600]).unwrap().1 == expected.1);
    }

    #[test]
    fn monitor_gain_boosts_quiet_speech_and_limits_loud_input() {
        let mut gain = MonitorGain::default();
        let mut quiet = vec![0; 1600];
        for _ in 0..25 {
            quiet.fill(500);
            gain.apply(&mut quiet, 40_000);
        }
        assert!(quiet[1599] > 3500);
        let mut loud = vec![i16::MAX; 1600];
        gain.apply(&mut loud, 40_000);
        assert!(loud.iter().all(|&sample| sample < 31200));
    }
}

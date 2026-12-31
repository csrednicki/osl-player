//! BRR prediction and envelopes advance at the native 32 kHz DSP rate.
use crate::SnesSample;
use std::sync::Arc;

const PITCH_UNIT: u32 = 4096;
const MAX_PITCH: u32 = 0x3fff;
const MIDDLE_C: f32 = 60.;
const PERIOD: [u16; 32] = [
    0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40, 32,
    24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1,
];

#[derive(Default)]
struct Decoder {
    block: usize,
    nibble: usize,
    // Previous decoded samples also form the four-point interpolation window.
    history: [i16; 4],
}

impl Decoder {
    fn advance(&mut self, patch: &SnesSample) -> bool {
        if self.nibble == 16 {
            self.nibble = 0;
            self.block += 1;
            if self.block == patch.blocks.len() {
                let Some(restart) = patch.loop_block else {
                    return false;
                };
                self.block = restart;
            }
        }
        let block = patch.blocks[self.block];
        let packed = block[1 + self.nibble / 2];
        let signed = if self.nibble.is_multiple_of(2) {
            (packed as i8) >> 4
        } else {
            ((packed << 4) as i8) >> 4
        };
        let shift = block[0] >> 4;
        let delta = if shift <= 12 {
            (i32::from(signed) << shift) >> 1
        } else {
            (i32::from(signed) >> 3) << 11
        };
        let a = i32::from(self.history[3]);
        let b = i32::from(self.history[2]);
        // Keep the separate arithmetic shifts. Combining terms into a
        // floating point predictor changes the feedback on each loop.
        let prediction = match (block[0] >> 2) & 3 {
            0 => 0,
            1 => a + (-a >> 4),
            2 => 2 * a + ((-3 * a) >> 5) - b + (b >> 4),
            _ => 2 * a + ((-13 * a) >> 6) - b + ((3 * b) >> 4),
        };
        let sample = (delta + prediction).clamp(-32768, 32767) as i16;
        self.history.rotate_left(1);
        // The predictor saturates to 16 bits, then stores only 15.
        self.history[3] = (sample << 1) >> 1;
        self.nibble += 1;
        true
    }

    fn interpolate(&self, phase: u32) -> f32 {
        // Cubic B-spline, a smooth four-point approximation to the DSP filter.
        let t = phase as f32 / PITCH_UNIT as f32;
        let u = 1. - t;
        let [a, b, c, d] = self.history.map(f32::from);
        (a * u * u * u
            + b * (4. - 6. * t * t + 3. * t * t * t)
            + c * (4. - 6. * u * u + 3. * u * u * u)
            + d * t * t * t)
            / (6. * 16384.)
    }
}

#[derive(Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Default)]
struct Envelope {
    stage: Stage,
    level: u16,
    elapsed: u16,
}

impl Envelope {
    fn advance(&mut self, patch: &SnesSample) {
        if self.stage == Stage::Release {
            self.level = self.level.saturating_sub(8);
            return;
        }
        let [ad, sr] = patch.adsr;
        let gain = patch.gain;
        let automatic = ad & 0x80 != 0;
        let rate = if automatic {
            match self.stage {
                Stage::Attack => 2 * (ad & 15) + 1,
                Stage::Decay => 2 * ((ad >> 4) & 7) + 16,
                _ => sr & 31,
            }
        } else if gain & 0x80 == 0 {
            self.level = u16::from(gain) * 16;
            return;
        } else {
            gain & 31
        };
        if rate == 0 {
            return;
        }
        self.elapsed += 1;
        if self.elapsed < PERIOD[usize::from(rate)] {
            return;
        }
        self.elapsed = 0;
        let level = self.level;
        let decay = level - level.div_ceil(256);
        self.level = if !automatic {
            match (gain >> 5) & 3 {
                0 => level.saturating_sub(32),
                1 => decay,
                3 if level >= 0x600 => level + 8,
                _ => level + 32,
            }
        } else if self.stage == Stage::Attack {
            let next = level + if rate == 31 { 1024 } else { 32 };
            if next >= 0x7e0 {
                self.stage = Stage::Decay;
            }
            next
        } else {
            if decay < (u16::from(sr >> 5) + 1) * 256 {
                self.stage = Stage::Sustain;
            }
            decay
        }
        .min(0x7ff);
    }
}

pub(super) struct Voice {
    pub channel: usize,
    pub patch: Arc<SnesSample>,
    note: u8,
    pitch: u32,
    phase: u32,
    decoder: Decoder,
    envelope: Envelope,
}

impl Voice {
    pub fn new(channel: usize, patch: Arc<SnesSample>, note: u8, bend: u16) -> Self {
        let mut voice = Self {
            channel,
            patch,
            note,
            pitch: 0,
            phase: PITCH_UNIT,
            decoder: Decoder::default(),
            envelope: Envelope::default(),
        };
        voice.bend(bend);
        voice
    }

    pub fn bend(&mut self, value: u16) {
        let offset = (f32::from(value & 0x3fff) - 8192.) / 8192. * 24.;
        let octaves = (f32::from(self.note) - MIDDLE_C + offset) / 12.;
        self.pitch =
            ((f32::from(self.patch.pitch) * octaves.exp2()).round() as u32).clamp(1, MAX_PITCH);
    }

    pub fn release(&mut self) {
        self.envelope.stage = Stage::Release;
    }

    pub fn released(&self) -> bool {
        self.envelope.stage == Stage::Release
    }

    pub fn next(&mut self) -> Option<f32> {
        while self.phase >= PITCH_UNIT {
            self.phase -= PITCH_UNIT;
            if !self.decoder.advance(&self.patch) {
                return None;
            }
        }
        self.envelope.advance(&self.patch);
        if self.released() && self.envelope.level == 0 {
            return None;
        }
        let sample = self.decoder.interpolate(self.phase);
        self.phase += self.pitch;
        Some(sample * (f32::from(self.envelope.level) / 2048.))
    }
}

#[cfg(test)]
mod tests;

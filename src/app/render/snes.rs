//! Native sample playback for device 0x81. The DSP clock is independent
//! of the song timer and the sound card. All buffers are allocated up front.
mod voice;

use super::{Frame, RATE};
use crate::{SampleCommand, SnesSample};
use std::sync::Arc;
use voice::Voice;

const DSP_RATE: u32 = 32_000;
const VOICES: usize = 8;
const DELAY_STEP: usize = 512; // 16 ms at 32 kHz
const DIRECT: [i8; 8] = [0, 0, 0, 0, 0, 0, 0, 127];
const SILENCE: Frame = [0.; 2];

struct Echo {
    taps: [i8; 8],
    history: [Frame; 8],
    ring: Box<[Frame]>,
    cursor: usize,
    size: usize,
    volume: f32,
    feedback: f32,
}

impl Default for Echo {
    fn default() -> Self {
        Self {
            taps: DIRECT,
            history: [SILENCE; 8],
            ring: vec![SILENCE; 15 * DELAY_STEP].into_boxed_slice(),
            cursor: 0,
            size: 1,
            volume: 0.,
            feedback: 0.,
        }
    }
}

impl Echo {
    fn effect(&mut self, command: u8, value: u8) {
        let signed = value as i8;
        match command {
            0x80..=0x87 => self.taps[usize::from(command - 0x80)] = signed,
            0x88 => self.taps = DIRECT,
            0x89 => self.volume = f32::from(signed) / 128.,
            0x8a => self.feedback = f32::from(signed) / 128.,
            0x8b => {
                self.size = (usize::from(value & 15) * DELAY_STEP).max(1);
                self.cursor %= self.size;
            }
            _ => {}
        }
    }

    fn mix(&mut self, mut dry: Frame, send: Frame) -> Frame {
        self.history.rotate_left(1);
        self.history[7] = self.ring[self.cursor];
        for side in 0..2 {
            let mut wet = 0.;
            for (frame, tap) in self.history.iter().zip(self.taps) {
                wet += frame[side] * f32::from(tap);
            }
            wet = (wet / 128.).clamp(-1., 1.);
            self.ring[self.cursor][side] = (send[side] + wet * self.feedback).clamp(-1., 1.);
            dry[side] = (dry[side] + wet * self.volume).clamp(-1., 1.);
        }
        self.cursor = (self.cursor + 1) % self.size;
        dry
    }
}

struct Channel {
    slot: Option<u8>,
    volume: f32,
    pan: Frame,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            slot: None,
            volume: 0.,
            pan: [std::f32::consts::FRAC_1_SQRT_2; 2],
        }
    }
}

pub(super) struct Sampler {
    bank: [Option<Arc<SnesSample>>; 256],
    channels: [Channel; 32],
    voices: [Option<Voice>; VOICES],
    echo: Echo,
    phase: u32,
    last: Frame,
    current: Frame,
}

impl Default for Sampler {
    fn default() -> Self {
        Self {
            bank: std::array::from_fn(|_| None),
            channels: std::array::from_fn(|_| Channel::default()),
            voices: std::array::from_fn(|_| None),
            echo: Echo::default(),
            phase: 0,
            last: SILENCE,
            current: SILENCE,
        }
    }
}

impl Sampler {
    pub fn load(&mut self, index: u8, sample: &Arc<SnesSample>) {
        self.bank[usize::from(index)] = Some(sample.clone());
    }

    pub fn command(&mut self, number: u8, command: SampleCommand) {
        let id = usize::from(number);
        let channel = &mut self.channels[id];
        match command {
            SampleCommand::Select(slot) => channel.slot = Some(slot),
            SampleCommand::Volume(value) => channel.volume = f32::from(value.min(127)) / 127.,
            SampleCommand::Pan(value) => {
                let t = f32::from(value.min(127)) / 128.;
                channel.pan = [(1. - t).sqrt(), t.sqrt()];
            }
            SampleCommand::Effect(code, value) => self.echo.effect(code, value),
            SampleCommand::Cut | SampleCommand::Bend(_) => {
                for voice in self.voices.iter_mut().flatten().filter(|v| v.channel == id) {
                    if let SampleCommand::Bend(value) = command {
                        voice.bend(value);
                    } else {
                        voice.release();
                    }
                }
            }
            SampleCommand::Note(note, bend) => {
                let Some(sample) = channel
                    .slot
                    .and_then(|i| self.bank[usize::from(i)].as_ref())
                else {
                    return;
                };
                // A normal strike cuts its old voice first. Chord notes
                // share a track but can occupy independent hardware voices.
                let free = self
                    .voices
                    .iter()
                    .position(|v| v.as_ref().is_some_and(|v| v.channel == id && v.released()))
                    .or_else(|| self.voices.iter().position(Option::is_none))
                    .or_else(|| {
                        self.voices
                            .iter()
                            .position(|v| v.as_ref().is_some_and(Voice::released))
                    });
                if let Some(index) = free {
                    self.voices[index] = Some(Voice::new(id, sample.clone(), note, bend));
                }
            }
        }
    }

    fn step(&mut self) -> Frame {
        let mut dry = SILENCE;
        let mut send = SILENCE;
        for slot in &mut self.voices {
            let Some(voice) = slot else { continue };
            let Some(sample) = voice.next() else {
                *slot = None;
                continue;
            };
            let channel = &self.channels[voice.channel];
            // Leave headroom for several simultaneous tracks and the echo return.
            let value = sample * channel.volume * 0.35;
            for side in 0..2 {
                let volume = value * channel.pan[side];
                dry[side] += volume;
                if voice.patch.echo {
                    send[side] += volume;
                }
            }
        }
        self.echo.mix(dry, send)
    }

    pub fn render(&mut self, frames: &mut [Frame]) {
        for frame in frames {
            self.phase += DSP_RATE;
            if self.phase >= RATE {
                self.phase -= RATE;
                self.last = self.current;
                self.current = self.step();
            }
            let t = self.phase as f32 / RATE as f32;
            *frame = std::array::from_fn(|i| self.last[i] + (self.current[i] - self.last[i]) * t);
        }
    }
}

#[cfg(test)]
mod tests;

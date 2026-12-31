//! Roland MT-32/LAPC-I and Sound Canvas/SCC-1 MIDI transports.
//! The sink always receives complete messages, including a status byte.
use crate::{Device, Output};

pub(crate) fn can_upload(index: usize, data: &[u8]) -> bool {
    index < 64 && data.len() >= 244
}

pub(crate) struct Midi<'a, O> {
    pub device: Device,
    pub out: &'a mut O,
}

impl<O: Output> Midi<'_, O> {
    fn send(&mut self, message: &[u8]) {
        self.out.midi(self.device, message);
    }

    fn set(&mut self, address: [u8; 3], payload: &[u8]) {
        // Roland DT1. All emitted data is seven-bit and the address and
        // payload sum to zero modulo 128 with the checksum included.
        let mut bytes = [0; 68];
        let model = if self.device == Device::Mt32 {
            0x16
        } else {
            0x42
        };
        bytes[..5].copy_from_slice(&[0xf0, 0x41, 0x10, model, 0x12]);
        bytes[5..8].copy_from_slice(&address);
        let end = 8 + payload.len();
        bytes[8..end].copy_from_slice(payload);
        let mut checksum = 0u8;
        for value in &mut bytes[5..end] {
            *value &= 0x7f;
            checksum = checksum.wrapping_sub(*value);
        }
        bytes[end] = checksum & 0x7f;
        bytes[end + 1] = 0xf7;
        self.send(&bytes[..end + 2]);
    }

    pub fn reset(&mut self) {
        if self.device == Device::Mt32 {
            self.set([0x7f, 0, 0], &[0]);
            for ch in 1..=9 {
                self.cc(ch, 123, 0);
                self.cc(ch, 64, 0);
                self.bend(ch, 8192);
            }
            // Reverb, partial reserves and MIDI assignments for eight parts.
            self.set(
                [0x10, 0, 1],
                &[
                    0, 0, 0, 4, 4, 4, 4, 4, 4, 4, 4, 0, 0, 1, 2, 3, 4, 5, 6, 7, 16,
                ],
            );
        } else {
            self.set([0x40, 0, 0x7f], &[0]);
            self.set([0x40, 0, 4], &[127, 64, 64]);
            self.set(
                [0x40, 1, 0x10],
                &[3, 3, 3, 3, 3, 3, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0],
            );
            for ch in 0..16 {
                let mut part = [1; 20];
                part[0] = ch;
                part[19] = 0;
                self.set([0x40, 0x10 | ch, 2], &part);
            }
            for ch in 0..16 {
                for (id, value) in [(121, 0), (10, 64), (100, 0), (101, 0), (6, 24)] {
                    self.cc(ch, id, value);
                }
            }
            self.set([0x40, 1, 0x30], &[7, 2, 5, 127, 127, 127, 0]);
            self.set([0x40, 1, 0x38], &[4, 4, 47, 0, 0, 100, 127, 0]);
        }
    }

    pub fn timbre(&mut self, id: u8, data: &[u8]) {
        // MT-32 patch memory maps each program to an internal or user
        // timbre. The ten-byte name is deliberately left alone.
        if !can_upload(usize::from(id), data) {
            return;
        }
        let mut patch = [0; 8];
        patch.copy_from_slice(&data[..8]);
        if patch[0] != 3 {
            patch[1] = id;
        }
        patch[4] = 24;
        self.set([5, id >> 4, (id & 15) * 8], &patch);
        let mut offset = usize::from(id) * 256 + 10;
        let mut write = |bytes: &[u8]| {
            self.set([8, (offset >> 7) as u8, (offset & 127) as u8], bytes);
            offset += bytes.len();
        };
        write(&data[8..12]);
        for partial in data[12..244].as_chunks::<58>().0 {
            write(partial);
        }
    }

    pub fn select(&mut self, ch: u8, index: u8, gs: [u8; 3]) {
        let program = if self.device == Device::SoundCanvas {
            let [rhythm, bank, program] = gs;
            self.set([0x40, 0x10 | ch, 0x15], &[u8::from(rhythm == 1)]);
            if rhythm != 1 {
                self.cc(ch, 0, bank);
            }
            program
        } else {
            index
        };
        self.send(&[0xc0 | ch, program & 127]);
    }

    pub fn note(&mut self, ch: u8, key: u8) {
        self.send(&[0x90 | ch, key & 127, 127]);
    }

    pub fn cc(&mut self, ch: u8, id: u8, value: u8) {
        self.send(&[0xb0 | ch, id, value & 127]);
    }

    pub fn bend(&mut self, ch: u8, bend: u16) {
        self.send(&[0xe0 | ch, (bend & 127) as u8, ((bend >> 7) & 127) as u8]);
    }

    pub fn reverb(&mut self, settings: [u8; 3]) {
        if self.device == Device::Mt32 {
            self.set([0x10, 0, 1], &settings);
        }
    }

    fn parameter(&mut self, ch: u8, id: u8, value: u8) {
        for (controller, data) in [(99, 1), (98, id), (6, value), (38, 17)] {
            self.cc(ch, controller, data);
        }
    }

    pub fn extension(&mut self, ch: u8, effect: u8, value: u8) {
        if self.device != Device::SoundCanvas {
            return;
        }
        const PARAMS: [u8; 8] = [8, 9, 10, 32, 33, 99, 100, 102];
        match effect {
            0 | 1 => self.cc(ch, 91 + effect * 2, value),
            2..=16 => {
                let address = match effect {
                    2..=8 => 0x30 + effect - 2,
                    9..=15 => 0x38 + effect - 9,
                    _ => 0x38,
                };
                let filter = if matches!(effect, 2..=4 | 9..=10) {
                    7
                } else {
                    127
                };
                self.set([0x40, 1, address], &[value & filter]);
            }
            17..=24 => self.parameter(ch, PARAMS[usize::from(effect - 17)], value),
            25 | 28 => {
                for part in 0..8 {
                    self.extension(part, if effect == 25 { 26 } else { 27 }, 0);
                }
            }
            26 => {
                self.cc(ch, 91, 0);
                self.cc(ch, 93, 0);
                for field in 0x30..=0x36 {
                    self.set([0x40, 1, field], &[64]);
                }
            }
            27 => {
                for id in PARAMS {
                    self.parameter(ch, id, 64);
                }
            }
            // Only extensions 0 through 28 have defined MIDI messages.
            _ => {}
        }
    }
}

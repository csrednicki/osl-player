//! AdLib register transport. An OSL channel can hold a chord, so each
//! note occupies its own oscillator until a cut or a new main note.
use crate::Output;

const OPERATORS: [u8; 9] = [0, 1, 2, 8, 9, 10, 16, 17, 18];
const FREQUENCIES: [u16; 12] = [343, 364, 385, 408, 433, 459, 486, 515, 546, 579, 614, 650];

#[derive(Default, Clone, Copy)]
struct Oscillator {
    owner: Option<u8>,
    note: u8,
    control: u8,
}

pub(crate) struct Fm {
    oscillators: [Oscillator; 9],
    patches: [[u8; 11]; 100],
    selection: [usize; 32],
    volume: [u8; 32],
}

impl Default for Fm {
    fn default() -> Self {
        Self {
            oscillators: Default::default(),
            // Factory instrument used for unprogrammed slots.
            patches: [[0x64, 0x4f, 0xf2, 0x0b, 0, 0x71, 0x3f, 0x52, 0x0b, 0, 0x0e]; 100],
            selection: [0; 32],
            volume: [127; 32],
        }
    }
}

impl Fm {
    pub fn reset(out: &mut impl Output) {
        let mut registers = [0; 256];
        registers[1] = 0x20;
        for offset in OPERATORS {
            for op in [offset, offset + 3] {
                for (base, value) in [(0x20, 1), (0x40, 63), (0x60, 240), (0x80, 240)] {
                    registers[base + usize::from(op)] = value;
                }
            }
        }
        for (reg, value) in registers.into_iter().enumerate() {
            out.opl(reg as u8, value);
        }
    }

    pub fn upload(&mut self, index: usize, data: &[u8]) {
        if let (Some(slot), Some(raw)) = (self.patches.get_mut(index), data.get(..11)) {
            slot.copy_from_slice(raw);
        }
    }

    pub fn select(&mut self, channel: u8, patch: u8) {
        if usize::from(patch) < self.patches.len() {
            self.selection[usize::from(channel)] = usize::from(patch);
        }
    }

    pub fn cut(&mut self, channel: u8, out: &mut impl Output) {
        for (slot, osc) in self.oscillators.iter_mut().enumerate() {
            if osc.owner == Some(channel) {
                osc.owner = None;
                osc.control &= !0x20;
                out.opl(0xb0 + slot as u8, osc.control);
            }
        }
    }

    pub fn note(&mut self, channel: u8, note: u8, bend: u16, out: &mut impl Output) {
        let Some(slot) = self.oscillators.iter().position(|osc| osc.owner.is_none()) else {
            return; // Keep active voices sounding when the pool is full.
        };
        let osc = &mut self.oscillators[slot];
        osc.owner = Some(channel);
        osc.note = note;
        let patch = self.patches[self.selection[usize::from(channel)]];
        let op = OPERATORS[slot];
        // Mute the carrier before changing its envelopes and waveform.
        out.opl(0x43 + op, patch[6] | 63);
        for (index, base) in [0x20, 0x40, 0x60, 0x80, 0xe0].into_iter().enumerate() {
            out.opl(base + op, patch[index]);
            if base != 0x40 {
                out.opl(base + op + 3, patch[index + 5]);
            }
        }
        out.opl(0xc0 + slot as u8, patch[10]);
        osc.tune(slot, bend, out);
        osc.control |= 0x20;
        out.opl(0xb0 + slot as u8, osc.control);
        self.write_level(slot, channel, out);
    }

    fn write_level(&self, slot: usize, channel: u8, out: &mut impl Output) {
        let i = usize::from(channel);
        let scaling = self.patches[self.selection[i]][6] & 0xc0;
        let attenuation = 63u8.wrapping_sub(self.volume[i] >> 1) & 63;
        out.opl(0x43 + OPERATORS[slot], scaling | attenuation);
    }

    pub fn volume(&mut self, channel: u8, value: u8, out: &mut impl Output) {
        self.volume[usize::from(channel)] = value;
        for (slot, osc) in self.oscillators.iter().enumerate() {
            if osc.owner == Some(channel) {
                self.write_level(slot, channel, out);
            }
        }
    }

    pub fn bend(&mut self, channel: u8, bend: u16, out: &mut impl Output) {
        for (slot, osc) in self.oscillators.iter_mut().enumerate() {
            if osc.owner == Some(channel) {
                osc.tune(slot, bend, out);
            }
        }
    }
}

impl Oscillator {
    fn tune(&mut self, slot: usize, bend: u16, out: &mut impl Output) {
        let (f, block) = pitch(self.note, bend);
        out.opl(0xa0 + slot as u8, f as u8);
        self.control = (self.control & 0x20) | (block << 2) | ((f >> 8) as u8 & 3);
        out.opl(0xb0 + slot as u8, self.control);
    }
}

fn frequency(key: i32) -> u16 {
    let base = FREQUENCIES[key.rem_euclid(12) as usize];
    let octave = key.div_euclid(12);
    if octave < 0 {
        base >> -octave
    } else {
        base << octave
    }
}

fn pitch(note: u8, bend: u16) -> (u16, u8) {
    // Keys outside the eight-octave range use fixed OPL frequency and
    // block pairs. Pitch slides apply only to keys 12 through 107.
    const BELOW: [(u16, u8); 11] = [
        (323, 0),
        (885, 0),
        (1000, 0),
        (768, 4),
        (387, 12),
        (520, 14),
        (496, 5),
        (857, 5),
        (856, 12),
        (848, 5),
        (593, 5),
    ];
    const ABOVE: [(u16, u8); 20] = [
        (778, 15),
        (629, 0),
        (1016, 12),
        (385, 7),
        (9, 0),
        (32, 7),
        (773, 12),
        (325, 0),
        (0, 2),
        (488, 0),
        (513, 8),
        (199, 8),
        (325, 1),
        (488, 0),
        (0, 15),
        (715, 8),
        (199, 14),
        (2, 0),
        (1016, 12),
        (744, 6),
    ];
    let key = match note {
        1..=11 => return BELOW[usize::from(note - 1)],
        108..=127 => return ABOVE[usize::from(note - 108)],
        12..=107 => i32::from(note - 12),
        _ => return (0, 0),
    };
    let mut block = (key / 12) as u8;
    let semitone = key % 12;
    let base = frequency(semitone);
    let offset = (bend as i16).clamp(0, 0x3fff) - 0x2000;
    if offset == 0 {
        return (base, block);
    }
    // The device interpolates between adjacent entries in its F-number
    // table in sixteenths of a semitone. It rounds before octave folding.
    let units = offset.unsigned_abs() * 4 / 85;
    let sign = i32::from(offset.signum());
    let target = frequency(semitone + sign * i32::from(units >> 4));
    let fraction = base.abs_diff(frequency(semitone + sign)) * (units & 15) / 16;
    let f = if offset > 0 {
        let f = target + fraction;
        let octaves = match f {
            0..686 => 0,
            686..1372 => 1,
            1372..2744 => 2,
            _ => 3,
        };
        block += octaves;
        f >> octaves
    } else {
        let f = target.saturating_sub(fraction);
        let octaves = match f {
            0..=85 => 3,
            86..=171 => 2,
            172..=343 => 1,
            _ => 0,
        };
        block = block.wrapping_sub(octaves);
        ((f - (343 >> octaves)) << octaves) + 343
    };
    (f, block)
}

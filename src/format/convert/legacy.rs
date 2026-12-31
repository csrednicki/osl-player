//! Import the fixed-directory RLD work files and compact ALB songs.
//! Decode once into ordinary OSL1 records so timing, seek, synthesis and
//! conversion all see the same song. No file on disk is changed by loading.
mod patterns;

use super::{Conversion, Definition, Device, Reader, Result, Writer, invalid, write_pointer};

const ORDER: usize = 0x18;
const SLOTS: usize = 0x98;
const ROWS: usize = 64;
const REGISTER_BYTES: usize = 256;
const EDITOR_BYTES: usize = 64;
const TABLE: usize = 78; // one OSL1 song
const CUES: usize = 128 * 16;
const TRACKS_32: usize = 0xd8;
const TRACKS_64: usize = 0x118;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    B3,
    B4,
    B5,
    B6,
    Album,
}

impl Layout {
    pub(crate) fn detect(bytes: &[u8]) -> Option<Self> {
        match bytes.get(..3)? {
            [0xb3, 0x9a, 1] => Some(Self::B3),
            [0xb4, 0x9a, 1] => Some(Self::B4),
            [0xb5, 0x9a, 1] => Some(Self::B5),
            [0xb6, 0x9a, 1] => Some(Self::B6),
            [0x20, 0xad, 1] => Some(Self::Album),
            _ => None,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::B3 => "RLD B3",
            Self::B4 => "RLD B4",
            Self::B5 => "RLD B5",
            Self::B6 => "RLD B6",
            Self::Album => "ALB",
        }
    }

    pub(crate) fn import(self, bytes: &[u8], target: Option<Device>) -> Result<Conversion> {
        let file = Reader(bytes);
        let title = file.span(3, 20)?;
        let order = file.span(ORDER, 128)?;
        let orders = order.iter().rposition(|&id| id != 0).map_or(1, |i| i + 1);
        let patterns = usize::from(*order.iter().max().unwrap()) + 1;
        let tracks_at = match self {
            Self::B3 | Self::B4 | Self::B5 => TRACKS_32,
            Self::B6 | Self::Album => TRACKS_64,
        };
        let melodic = usize::from(file.byte(tracks_at)?);
        if !(1..=8).contains(&melodic) {
            return Err(invalid(tracks_at, "invalid legacy channel count"));
        }
        let channels = melodic + if self == Self::Album { 5 } else { 0 };
        let restart = file.byte(tracks_at + 1)?;
        let slots = match self {
            Self::B6 => 64,
            Self::Album => {
                let count = usize::from(file.byte(tracks_at + 2)?);
                if count > 32 {
                    return Err(invalid(tracks_at + 2, "invalid ALB instrument count"));
                }
                count
            }
            _ => 32,
        };
        let bounds = self.pattern_bounds(&file, channels, patterns)?;
        let instruments = self.instruments(&file, slots, bounds[patterns])?;
        let native = if instruments.iter().any(|slot| slot.editor.is_some())
            || !instruments.iter().any(Slot::roland)
        {
            Device::AdLib
        } else {
            Device::Mt32
        };

        let mut header = vec![0; TABLE + slots * 4];
        header[..6].copy_from_slice(b"OSL1\x00\x01");
        header[38] = 1;
        header[40..60].copy_from_slice(title);
        header[76] = slots as u8;
        let mut writer = Writer::new(header, TABLE, target.unwrap_or(native))?;
        for (index, slot) in instruments.iter().enumerate() {
            if slot.present {
                slot.write(&mut writer, index)?;
            }
        }
        let out = &mut writer.result.bytes;
        let song = out.len();
        write_pointer(out, 72, song)?;
        out.resize(song + 336 + 4 * patterns, 0);
        out[song..song + 16].copy_from_slice(&title[..16]);
        // A handful of early files retain a restart from a longer edit.
        if usize::from(restart) < orders {
            out[song + 16] = restart;
        }
        out[song + 18] = channels as u8;
        out[song + 20] = orders as u8;
        out[song + 22..song + 38].fill(127);
        out[song + 42] = 50;
        out[song + 44] = 6;
        out[song + 78..song + 80].copy_from_slice(&(patterns as u16).to_le_bytes());
        out[song + 80..song + 80 + orders].copy_from_slice(&order[..orders]);
        for (index, span) in bounds.windows(2).enumerate() {
            let at = out.len();
            write_pointer(out, song + 336 + 4 * index, at)?;
            let raw = file.span(span[0], span[1] - span[0])?;
            self.pattern(raw, span[1], channels, &instruments, out)?;
        }
        Ok(writer.result)
    }

    fn pattern_bounds(
        self,
        file: &Reader<'_>,
        channels: usize,
        count: usize,
    ) -> Result<Vec<usize>> {
        // B3 has fixed, unpacked seven-byte cells and no pointer table.
        if self == Self::B3 {
            let size = ROWS * channels * 7;
            file.span(0x118, count * size)?;
            return Ok((0..=count).map(|i| 0x118 + i * size).collect());
        }
        let table = match self {
            Self::B3 => unreachable!(),
            Self::B4 => 0x118,
            Self::B5 => 0x118 + CUES,
            Self::B6 => 0x158 + CUES,
            Self::Album => 0x158 + usize::from(file.byte(0x11b)?) * 16,
        };
        let table_size = if self == Self::Album {
            (count + 1) * 2
        } else {
            512
        };
        if (count + 1) * 2 > table_size {
            return Err(invalid(ORDER, "too many legacy patterns"));
        }
        file.span(table, table_size)?;
        let mut offsets = Vec::with_capacity(count + 1);
        let mut minimum = table + table_size;
        for i in 0..=count {
            let at = table + i * 2;
            let position = table + usize::from(file.word(at)?) * 16;
            if position < minimum || position > file.0.len() {
                return Err(invalid(at, "invalid legacy pattern boundary"));
            }
            offsets.push(position);
            minimum = position + 2 * ROWS;
        }
        Ok(offsets)
    }

    fn instruments<'a>(
        self,
        file: &Reader<'a>,
        slots: usize,
        mut base: usize,
    ) -> Result<Vec<Slot<'a>>> {
        let mut result = Vec::with_capacity(slots);
        for i in 0..slots {
            let at = SLOTS + 2 * i;
            let present = match file.byte(at)? {
                0 => false,
                1 => true,
                _ => return Err(invalid(at, "invalid legacy instrument flag")),
            };
            let block = if present && self != Self::Album {
                let block = file.span(base, REGISTER_BYTES)?;
                base += REGISTER_BYTES;
                Some(block)
            } else {
                None
            };
            result.push(Slot {
                present,
                level: patterns::level(file.byte(at + 1)?),
                block,
                editor: None,
            });
        }
        let records = if self == Self::Album {
            slots
        } else if base == file.0.len() {
            0
        } else {
            32
        };
        if file.0.len() - base != records * EDITOR_BYTES {
            return Err(invalid(base, "invalid legacy instrument bank size"));
        }
        for (index, slot) in result.iter_mut().take(records).enumerate() {
            let editor = file.span(base + EDITOR_BYTES * index, EDITOR_BYTES)?;
            if slot.present
                && (self == Self::Album || editor[..10].iter().any(|&b| b != 0 && b != b' '))
            {
                slot.editor = Some(editor);
            }
        }
        Ok(result)
    }
}

struct Slot<'a> {
    present: bool,
    level: u8,
    block: Option<&'a [u8]>,
    editor: Option<&'a [u8]>,
}

impl Slot<'_> {
    fn roland(&self) -> bool {
        self.block.is_some_and(|p| {
            // Patch group, key shift, fine tune, bend range, assign and reverb.
            (p[0] <= 3 && p[2] <= 48 && p[3] <= 100 && p[4] <= 24 && p[5] <= 3 && p[6] <= 1)
                || (p[0] == 3 && p[1] < 64 && p[2..8] == [b' '; 6])
        })
    }

    fn write(&self, writer: &mut Writer, index: usize) -> Result<()> {
        let mut header = [0; 32];
        header[20..22].fill(0xff);
        header[25] = 127;
        let mt = self.roland();
        let data = if let Some(editor) = self.editor
            && !(mt && writer.target == Device::Mt32)
        {
            header[..10].copy_from_slice(&editor[..10]);
            header[26] = 2;
            fm_program(editor).to_vec()
        } else {
            let block = self
                .block
                .ok_or(invalid(SLOTS + index * 2, "missing legacy instrument"))?;
            header[..10].copy_from_slice(&block[8..18]);
            header[26] = if mt { 4 } else { 2 };
            // The name interrupts both kinds of payload after eight bytes.
            let mut data = block[..8].to_vec();
            data.extend(&block[18..if mt { 254 } else { 26 }]);
            if mt && block[0] == 3 && block[2..8] == [b' '; 6] {
                data[2..8].copy_from_slice(&[24, 50, 24, 0, 1, 0]);
            }
            data
        };
        writer.instrument(
            index,
            &Definition {
                header: &header,
                data: &data,
                offset: SLOTS + 2 * index,
            },
        )
    }
}

// Editor values for sustain and level run in the opposite direction to
// OPL attenuation. The old FM path always used serial operator connection.
fn fm_program(record: &[u8]) -> [u8; 16] {
    let mut patch = [0; 16];
    for op in 0..2 {
        let f = &record[10 + 13 * op..];
        let o = &mut patch[5 * op..];
        o[0] = ((f[9] & 1) << 7)
            | ((f[10] & 1) << 6)
            | ((f[5] & 1) << 5)
            | ((f[11] & 1) << 4)
            | (f[1] & 15);
        o[1] = ((f[0] & 3) << 6) | (63 - (f[8] & 63));
        o[2] = ((f[3] & 15) << 4) | (f[6] & 15);
        o[3] = ((15 - (f[4] & 15)) << 4) | (f[7] & 15);
        o[4] = record[36 + op] & 3;
    }
    patch[10] = (record[12] & 7) << 1;
    patch
}

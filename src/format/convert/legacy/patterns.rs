use super::{Layout, ROWS, Result, Slot};
use crate::format::{Cursor, Event};

pub(super) fn level(value: u8) -> u8 {
    value.min(64).saturating_mul(2).min(127)
}

impl Layout {
    pub(super) fn pattern(
        self,
        raw: &[u8],
        end: usize,
        channels: usize,
        instruments: &[Slot<'_>],
        out: &mut Vec<u8>,
    ) -> Result<()> {
        let start = out.len();
        // Short masks, four notes per full cell, no spare byte.
        out.extend([0, 0, 0, 0, channels as u8, 0]);
        let mut cursor = Cursor { rest: raw, end };
        let mut rows = ROWS;
        for row in 0..ROWS {
            let mask = if self == Self::B3 { 0 } else { cursor.word()? };
            let mut events = [Event::default(); 16];
            for (ch, event) in events[..channels].iter_mut().enumerate() {
                *event = self.cell(&mut cursor, mask, ch)?;
                if event.effect == 13 {
                    // Old pattern break has no direct OSL1 command. Its row
                    // still plays in full, then playback advances one order.
                    rows = rows.min(row + 1);
                }
                translate(event, instruments);
            }
            if row < rows {
                pack(&events[..channels], out);
            }
        }
        let length = (out.len() - start - 2) as u16;
        out[start..start + 2].copy_from_slice(&length.to_le_bytes());
        out[start + 2..start + 4].copy_from_slice(&(0xe000 | rows as u16).to_le_bytes());
        Ok(())
    }

    fn cell(self, cursor: &mut Cursor<'_>, mask: u16, channel: usize) -> Result<Event> {
        let mut event = Event::default();
        if self == Self::Album {
            if mask & (0x8000 >> channel) != 0 {
                let b = cursor.take(4)?;
                event.notes[0] = b[0];
                event.instrument = b[1];
                event.effect = b[2];
                event.parameter = b[3];
            }
            return Ok(event);
        }

        let code = if self == Self::B3 {
            3
        } else {
            (mask >> (14 - channel * 2)) & 3
        };
        match code {
            1 => {
                let b = cursor.take(2)?;
                event.effect = b[0];
                event.parameter = b[1];
            }
            2 => {
                let b = cursor.take(2)?;
                event.notes[0] = b[0];
                event.instrument = b[1];
            }
            3 => {
                let b = cursor.take(7)?;
                event.notes.copy_from_slice(&b[..4]);
                event.instrument = b[4];
                event.effect = b[5];
                event.parameter = b[6];
            }
            _ => {}
        }
        Ok(event)
    }
}

fn translate(event: &mut Event, instruments: &[Slot<'_>]) {
    match event.effect {
        1..=8 | 10 | 11 => {}
        12 => event.parameter = level(event.parameter),
        // The old clock stays at 50 Hz. Fxx changes ticks per row.
        15 => event.effect = 9,
        _ => {
            event.effect = 0;
            event.parameter = 0;
        }
    }
    if event.effect == 0
        && event.notes != [0; 4]
        && let Some(id) = event.instrument.checked_sub(1)
        && let Some(slot) = instruments.get(usize::from(id))
        && slot.present
        && slot.level != 127
    {
        event.effect = 12;
        event.parameter = slot.level;
    }
}

fn pack(events: &[Event], out: &mut Vec<u8>) {
    let at = out.len();
    let size = events.len().div_ceil(4);
    out.resize(at + size, 0);
    let mut mask = 0u32;
    for (ch, event) in events.iter().enumerate() {
        let code = if event.notes == [0; 4] && event.instrument == 0 {
            if event.effect == 0 {
                0
            } else {
                out.extend([event.effect, event.parameter]);
                1
            }
        } else if event.notes[1..] == [0; 3] && event.effect == 0 {
            out.extend([event.notes[0], event.instrument]);
            2
        } else {
            out.extend(event.notes);
            out.extend([event.instrument, event.effect, event.parameter]);
            3
        };
        mask |= code << (30 - 2 * ch);
    }
    out[at..at + size].copy_from_slice(&mask.to_le_bytes()[4 - size..]);
}

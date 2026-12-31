#[cfg(feature = "convert")]
pub(crate) mod convert;

use std::{error::Error, fmt, sync::Arc};

/// Target hardware encoded in the instrument, independent of file extension.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Device {
    AdLib,
    Mt32,
    SoundCanvas,
    Snes,
    Other(u8),
}

impl From<u8> for Device {
    fn from(id: u8) -> Self {
        match id {
            2 => Self::AdLib,
            4 => Self::Mt32,
            8 => Self::SoundCanvas,
            0x81 => Self::Snes,
            n => Self::Other(n),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParseError {
    pub offset: usize,
    pub message: &'static str,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at file offset {:#x}", self.message, self.offset)
    }
}
impl Error for ParseError {}

type Result<T> = std::result::Result<T, ParseError>;

fn invalid(offset: usize, message: &'static str) -> ParseError {
    ParseError { offset, message }
}

/// Non-fatal issues in the stored patterns, counted once per record.
/// Order repeats and playback start positions do not affect these counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Diagnostics {
    /// Events that explicitly select an absent instrument.
    pub missing_instruments: usize,
    /// MT-32 program numbers outside the seven-bit MIDI data range.
    pub invalid_programs: usize,
    /// MT-32 instrument definitions which cannot fit in timbre memory.
    pub skipped_timbres: usize,
}

#[derive(Debug)]
pub struct Module {
    title: String,
    hint: Device,
    pub(crate) output_device: Option<Device>,
    short_rows: usize,
    pub(crate) instruments: Vec<Option<Instrument>>,
    pub(crate) songs: Vec<Song>,
}

#[derive(Debug)]
pub(crate) struct Instrument {
    pub transpose: u8,
    pub ceiling: u8,
    pub data: Payload,
}

#[derive(Debug)]
pub(crate) enum Payload {
    AdLib(Box<[u8]>),
    Mt32(Box<[u8]>),
    SoundCanvas(Box<[u8]>),
    Snes(Arc<SnesSample>),
    Unknown,
}

/// One OSL1 sample. Only the terminal BRR block decides whether the loop
/// offset is meaningful. One-shots often contain an unaligned length there.
#[derive(Debug)]
pub struct SnesSample {
    pub loop_block: Option<usize>,
    pub pitch: u16,
    pub adsr: [u8; 2],
    pub gain: u8,
    pub echo: bool,
    pub blocks: Box<[[u8; 9]]>,
}

impl SnesSample {
    fn parse(data: &[u8], offset: usize) -> Result<Self> {
        let header = Reader(data);
        if data.len() < 17 || !(data.len() - 8).is_multiple_of(9) {
            return Err(invalid(
                offset,
                "expected SNES header and complete BRR blocks",
            ));
        }
        let pitch = header.word(2)?;
        if !(1..=0x3fff).contains(&pitch) {
            return Err(invalid(offset + 2, "invalid SNES pitch"));
        }
        let blocks = data[8..].as_chunks::<9>().0;
        let (last, body) = blocks.split_last().unwrap();
        if last[0] & 1 == 0 || body.iter().any(|b| b[0] & 1 != 0) {
            return Err(invalid(offset + 8, "invalid BRR end marker"));
        }
        let loop_block = if last[0] & 2 == 0 {
            None
        } else {
            let start = usize::from(header.word(0)?);
            if !start.is_multiple_of(9) || start / 9 >= blocks.len() {
                return Err(invalid(offset, "invalid BRR loop offset"));
            }
            Some(start / 9)
        };
        Ok(Self {
            loop_block,
            pitch,
            adsr: [data[4], data[5]],
            gain: data[6],
            echo: data[7] != 0,
            blocks: blocks.into(),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Song {
    title: String,
    pub(crate) restart: Option<u8>,
    channels: usize,
    pub(crate) levels: [u8; 16],
    pub(crate) rate: u16,
    pub(crate) speed: u8,
    pub(crate) transpose: u8,
    pub(crate) order: Box<[u8]>,
    pub(crate) patterns: Vec<Pattern>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Pattern {
    pub rows: u16,
    width: usize,
    events: Box<[Event]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Event {
    pub notes: [u8; 4],
    pub instrument: u8,
    pub effect: u8,
    pub parameter: u8,
}

impl Pattern {
    pub fn row(&self, index: u16) -> &[Event] {
        let start = usize::from(index) * self.width;
        &self.events[start..start + self.width]
    }
}

impl Song {
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn channels(&self) -> usize {
        self.channels
    }
    pub fn initial_rate(&self) -> u16 {
        self.rate
    }
    pub fn ticks_per_row(&self) -> u8 {
        self.speed
    }
    pub fn orders(&self) -> usize {
        self.order.len()
    }
    pub fn patterns(&self) -> usize {
        self.patterns.len()
    }
    pub fn rows(&self) -> usize {
        self.order
            .iter()
            .map(|&id| usize::from(self.patterns[id as usize].rows))
            .sum()
    }
}

impl Module {
    pub fn title(&self) -> &str {
        &self.title
    }
    /// Device of the first instrument, or the file's hint for a silent bank.
    pub fn device(&self) -> Device {
        self.output_device.unwrap_or(self.hint)
    }
    /// Some early files omit the last word of a packed block. Only
    /// complete events from these rows are retained.
    pub fn incomplete_rows(&self) -> usize {
        self.short_rows
    }
    pub fn songs(&self) -> &[Song] {
        &self.songs
    }
    pub fn instruments(&self) -> usize {
        self.instruments.iter().flatten().count()
    }

    /// Scan the pattern data without initializing a sound device.
    pub fn diagnostics(&self) -> Diagnostics {
        let mut result = Diagnostics::default();
        let mt32 = self.output_device == Some(Device::Mt32);
        if mt32 {
            result.skipped_timbres = self
                .instruments
                .iter()
                .enumerate()
                .filter(|(index, slot)| {
                    slot.as_ref().is_some_and(|i| {
                        matches!(&i.data, Payload::Mt32(data) if !crate::midi::can_upload(*index, data))
                    })
                })
                .count();
        }
        for song in &self.songs {
            for event in song.patterns.iter().flat_map(|p| &p.events) {
                if event.instrument == 0 || event.notes == [0; 4] {
                    continue;
                }
                let index = usize::from(event.instrument - 1);
                if self.instruments.get(index).is_none_or(Option::is_none) {
                    result.missing_instruments += 1;
                }
                if mt32 && index > 127 {
                    result.invalid_programs += 1;
                }
            }
        }
        result
    }

    /// Parse an unrelocated OSL1 file. The convert feature also imports
    /// older RLD and ALB banks. All decoded data is owned.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        #[cfg(feature = "convert")]
        if let Some(layout) = convert::legacy::Layout::detect(bytes) {
            let imported = layout.import(bytes, None)?;
            return Self::parse(&imported.bytes);
        }
        let file = Reader(bytes);
        if file.span(0, 4)? != b"OSL1" || file.word(4)? != 0x100 {
            return Err(invalid(0, "expected OSL1 version 1.00"));
        }
        if file.byte(6)? != 0 {
            return Err(invalid(6, "relocated OSL1 bank"));
        }
        let count = usize::from(file.word(38)?);
        if !(1..=256).contains(&count) {
            return Err(invalid(38, "invalid song count"));
        }
        let directory = 72 + count * 4;
        let slots = usize::from(file.word(directory)?);
        if slots > 256 {
            return Err(invalid(directory, "instrument directory too large"));
        }
        let hint = Device::from(bytes[7]);
        let mut output_device = None;
        let mut instruments = Vec::with_capacity(slots);
        let mut budget = Budget::default();
        for index in 0..slots {
            let ptr = file.pointer(directory + 2 + 4 * index)?;
            let entry = if ptr == 0 {
                None
            } else {
                let definition = file.definition(ptr, output_device.unwrap_or(hint))?;
                let instrument = definition.decode(&mut budget)?;
                output_device.get_or_insert(definition.device());
                Some(instrument)
            };
            instruments.push(entry);
        }
        let mut songs = Vec::with_capacity(count);
        for index in 0..count {
            let ptr = file.pointer(72 + 4 * index)?;
            songs.push(file.song(ptr, &mut budget)?);
        }
        Ok(Self {
            title: file.text(40, 32)?,
            hint,
            output_device,
            instruments,
            songs,
            short_rows: budget.short_rows,
        })
    }
}

// Limit expansion even when many pointers alias a single valid record.
#[derive(Default)]
struct Budget {
    events: usize,
    instrument_bytes: usize,
    short_rows: usize,
}

struct Definition<'a> {
    header: &'a [u8],
    data: &'a [u8],
    offset: usize,
}

impl Definition<'_> {
    fn device(&self) -> Device {
        self.header[26].into()
    }

    fn decode(&self, budget: &mut Budget) -> Result<Instrument> {
        budget.instrument_bytes += self.data.len();
        if budget.instrument_bytes > 16 * 1024 * 1024 {
            return Err(invalid(self.offset + 32, "invalid instrument size"));
        }
        Ok(Instrument {
            transpose: self.header[24],
            ceiling: self.header[25],
            data: match self.device() {
                Device::AdLib => Payload::AdLib(self.data.into()),
                Device::Mt32 => Payload::Mt32(self.data.into()),
                Device::SoundCanvas => Payload::SoundCanvas(self.data.into()),
                Device::Snes => {
                    Payload::Snes(Arc::new(SnesSample::parse(self.data, self.offset + 36)?))
                }
                Device::Other(_) => Payload::Unknown,
            },
        })
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn span(&self, offset: usize, size: usize) -> Result<&'a [u8]> {
        self.0
            .get(offset..)
            .and_then(|b| b.get(..size))
            .ok_or(invalid(offset, "truncated record"))
    }

    fn byte(&self, offset: usize) -> Result<u8> {
        Ok(self.span(offset, 1)?[0])
    }

    fn word(&self, offset: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(
            self.span(offset, 2)?.try_into().unwrap(),
        ))
    }

    fn dword(&self, offset: usize) -> Result<usize> {
        Ok(u32::from_le_bytes(self.span(offset, 4)?.try_into().unwrap()) as usize)
    }

    fn pointer(&self, offset: usize) -> Result<usize> {
        let ptr = self.dword(offset)?;
        if ptr >= self.0.len() {
            return Err(invalid(offset, "offset outside file"));
        }
        Ok(ptr)
    }

    fn text(&self, offset: usize, size: usize) -> Result<String> {
        let field = self.span(offset, size)?;
        let end = field.iter().position(|&b| b == 0).unwrap_or(size);
        Ok(String::from_utf8_lossy(&field[..end]).trim_end().to_owned())
    }

    // A slot can contain one definition for each of several devices.
    fn definition(&self, p: usize, preferred: Device) -> Result<Definition<'a>> {
        let size = self.dword(p)?;
        let body = Reader(self.span(p + 4, size)?);
        if size < 42 {
            return Err(invalid(p, "short instrument header"));
        }
        let count = usize::from(body.word(0)?);
        if count == 0 || count > 256 || 2 + count * 4 > size {
            return Err(invalid(p + 4, "invalid instrument directory"));
        }
        let mut selected = None;
        for i in 0..count {
            let at = 2 + i * 4;
            // Each descriptor is an offset:segment pair relative to the body.
            let start = usize::from(body.word(at)?) + 16 * usize::from(body.word(at + 2)?);
            if start < 2 + count * 4 || start + 36 > size {
                return Err(invalid(p + 4 + at, "invalid instrument offset"));
            }
            let offset = p + 4 + start;
            let len = body.dword(start + 32)?;
            if len > size - start - 36 {
                return Err(invalid(offset + 32, "invalid instrument size"));
            }
            let definition = Definition {
                header: body.span(start, 32)?,
                data: body.span(start + 36, len)?,
                offset,
            };
            if selected.is_none() || definition.device() == preferred {
                selected = Some(definition);
            }
        }
        selected.ok_or(invalid(p + 4, "empty instrument directory"))
    }

    fn song(&self, p: usize, budget: &mut Budget) -> Result<Song> {
        self.span(p, 336)?;
        let channels = usize::from(self.word(p + 18)?);
        let orders = usize::from(self.word(p + 20)?);
        let count = usize::from(self.word(p + 78)?);
        if !(1..=16).contains(&channels) {
            return Err(invalid(p + 18, "expected 1 to 16 channels"));
        }
        if !(1..=256).contains(&orders) || !(1..=256).contains(&count) {
            return Err(invalid(p + 20, "invalid order or pattern count"));
        }
        let order = self.span(p + 80, orders)?;
        if let Some(i) = order.iter().position(|&block| usize::from(block) >= count) {
            return Err(invalid(p + 80 + i, "order references missing pattern"));
        }
        let restart = match self.word(p + 16)? {
            u16::MAX => None,
            n if usize::from(n) < orders => Some(n as u8),
            _ => return Err(invalid(p + 16, "invalid restart position")),
        };
        let mut patterns = Vec::with_capacity(count);
        for index in 0..count {
            let ptr = self.pointer(p + 336 + 4 * index)?;
            patterns.push(self.pattern(ptr, channels, budget)?);
        }
        Ok(Song {
            title: self.text(p, 16)?,
            restart,
            channels,
            levels: self.span(p + 22, 16)?.try_into().unwrap(),
            rate: self.word(p + 42)?,
            speed: self.byte(p + 44)?,
            transpose: self.byte(p + 46)?,
            order: order.into(),
            patterns,
        })
    }

    fn pattern(&self, p: usize, channels: usize, budget: &mut Budget) -> Result<Pattern> {
        let size = usize::from(self.word(p)?);
        let body = self.span(p + 2, size)?;
        let mut cursor = Cursor {
            rest: body,
            end: p + 2 + size,
        };
        let flags = cursor.word()?;
        let packed = flags & 0x8000 != 0;
        let rows = flags & if packed { 0x0fff } else { 0x7fff };
        let width = if packed {
            usize::from(cursor.word()?)
        } else {
            channels
        };
        if rows == 0 || !(1..=16).contains(&width) {
            return Err(invalid(p + 2, "invalid pattern dimensions"));
        }
        let count = usize::from(rows) * width;
        budget.events += count;
        if budget.events > 4 * 1024 * 1024 {
            return Err(invalid(p, "expanded pattern limit exceeded"));
        }
        let mut events = Vec::with_capacity(count);
        for index in 0..rows {
            if packed {
                // Some early 64-row blocks end exactly one word early.
                // Keep complete events and never consume the next header.
                let legacy_tail = flags == 0x8040 && index == 63 && size.is_multiple_of(16);
                if !cursor.packed_row(flags, width, &mut events, legacy_tail)? {
                    budget.short_rows += 1;
                    events.resize(count, Event::default());
                }
            } else {
                // Unpacked edit buffers reserve all sixteen voices.
                for cell in cursor.take(128)?.as_chunks::<8>().0.iter().take(width) {
                    events.push(Event {
                        notes: cell[..4].try_into().unwrap(),
                        instrument: cell[4],
                        effect: cell[5],
                        parameter: cell[6],
                    });
                }
            }
        }
        Ok(Pattern {
            rows,
            width,
            events: events.into_boxed_slice(),
        })
    }
}

struct Cursor<'a> {
    rest: &'a [u8],
    end: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let Some((data, rest)) = self.rest.split_at_checked(len) else {
            return Err(invalid(self.end - self.rest.len(), "short pattern data"));
        };
        self.rest = rest;
        Ok(data)
    }

    fn word(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn packed_row(
        &mut self,
        flags: u16,
        width: usize,
        out: &mut Vec<Event>,
        legacy_tail: bool,
    ) -> Result<bool> {
        // A little-endian bit field consumed from the most significant
        // pair. Early files reserve four bytes even on narrow patterns.
        let len = if flags & 0x4000 != 0 {
            width.div_ceil(4)
        } else {
            4
        };
        if legacy_tail && self.rest.len() + 2 == len {
            return Ok(false);
        }
        let mut mask = [0u8; 4];
        mask[4 - len..].copy_from_slice(self.take(len)?);
        let bits = u32::from_le_bytes(mask);
        let notes = if flags & 0x1000 == 0 { 4 } else { 1 };
        let spare = usize::from(flags & 0x2000 == 0);
        let sizes = [0, 2, 2, notes + 3 + spare];
        let codes = (0..width).map(|i| ((bits >> (30 - 2 * i)) & 3) as usize);
        let short = legacy_tail
            && codes.clone().map(|tag| sizes[tag]).sum::<usize>() == self.rest.len() + 2;
        for code in codes {
            if short && self.rest.len() < sizes[code] {
                return Ok(false);
            }
            let bytes = self.take(sizes[code])?;
            let mut cell = Event::default();
            match code {
                1 => [cell.effect, cell.parameter] = [bytes[0], bytes[1]],
                2 => [cell.notes[0], cell.instrument] = [bytes[0], bytes[1]],
                3 => {
                    cell.notes[..notes].copy_from_slice(&bytes[..notes]);
                    cell.instrument = bytes[notes];
                    cell.effect = bytes[notes + 1];
                    cell.parameter = bytes[notes + 2];
                }
                _ => {}
            }
            out.push(cell);
        }
        Ok(true)
    }
}

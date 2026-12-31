use crate::{
    Module, Output, Song,
    format::{Event, Instrument},
    output::{Rack, Route},
};
use std::sync::Arc;

/// Registered module. Cloning a bank shares its decoded patterns.
#[derive(Clone, Debug)]
pub struct Bank(Arc<Module>);

/// Playback handle. Stopping a song frees its slot for reuse.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Handle(u8);

impl Handle {
    /// Convert a numeric handle from an external API, rejecting invalid slots.
    pub fn from_index(index: u16) -> Option<Self> {
        (index < 16).then_some(Self(index as u8))
    }

    pub fn index(self) -> u8 {
        self.0
    }
}

/// Cursor of the next row to be read. The cursor advances on the first
/// tick of each row, before its remaining ticks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Position {
    pub order: u8,
    pub row: u16,
    pub tick: u8,
    pub speed: u8,
    pub wraps: u64,
}

/// Sixteen playback slots share a timer, 32 logical channels and the same
/// device patch memories. No allocation is needed in the tick loop.
pub struct Player<O> {
    rack: Rack<O>,
    slots: [Option<Playback>; 16],
    occupied: u32,
    rate: u16,
}

struct Playback {
    module: Arc<Module>,
    song: usize,
    tracks: Box<[Track]>,
    cursor: Position,
    level: u8,
    reverb: [u8; 3],
}

#[derive(Default)]
struct Track {
    number: u8,
    event: Event,
    patch: Option<u8>,
    volume: u8,
    sent: Option<u8>,
    transpose: u8,
    key: u8,
    bend: u16,
    target: u16,
    rising: bool,
    glide: u8,
    countdown: u8,
    repeat: u8,
}

#[derive(Default)]
struct Changes {
    jump: Option<u8>,
    stop: bool,
    speed: Option<u8>,
    rate: Option<u16>,
}

impl<O: Output> Player<O> {
    /// Enable only the requested devices. An empty list advances the
    /// playback clock and row position silently.
    pub fn new(output: O, devices: &[crate::Device]) -> Self {
        Self {
            rack: Rack::new(output, devices),
            slots: std::array::from_fn(|_| None),
            occupied: 0,
            rate: 50,
        }
    }

    pub fn output(&self) -> &O {
        &self.rack.output
    }
    pub fn output_mut(&mut self) -> &mut O {
        &mut self.rack.output
    }
    pub fn rate(&self) -> u16 {
        self.rate
    }

    /// Registering a second bank may reprogram instrument slots used by
    /// the first. Starting a song never implicitly re-uploads the bank.
    pub fn register(&mut self, module: Module) -> Bank {
        self.register_shared(Arc::new(module))
    }

    /// Register an already decoded module for reuse across playback sessions.
    pub fn register_shared(&mut self, module: Arc<Module>) -> Bank {
        self.rack.upload(&module);
        Bank(module)
    }

    /// Start a song at an order position. Returns None for an invalid
    /// selection or if either the handle or channel pool is exhausted.
    pub fn start(&mut self, bank: &Bank, song: usize, order: u8, level: u8) -> Option<Handle> {
        let score = bank.0.songs.get(song)?;
        let slot = self.slots.iter().position(Option::is_none)?;
        if usize::from(order) >= score.orders()
            || score.channels() > self.occupied.count_zeros() as usize
        {
            return None;
        }
        let tracks = (0..score.channels())
            .map(|_| {
                let number = self.occupied.trailing_ones() as u8;
                self.occupied |= 1u32 << number;
                Track {
                    number,
                    ..Track::default()
                }
            })
            .collect();
        self.rate = score.rate;
        self.slots[slot] = Some(Playback {
            module: Arc::clone(&bank.0),
            song,
            tracks,
            cursor: Position {
                order,
                row: 0,
                tick: score.speed.saturating_sub(1),
                speed: score.speed,
                wraps: 0,
            },
            level,
            reverb: [0; 3],
        });
        Some(Handle(slot as u8))
    }

    pub fn position(&self, handle: Handle) -> Option<Position> {
        self.slots[usize::from(handle.0)].as_ref().map(|p| p.cursor)
    }

    pub fn level(&self, handle: Handle) -> Option<u8> {
        self.slots[usize::from(handle.0)].as_ref().map(|p| p.level)
    }

    pub fn stop(&mut self, handle: Handle) {
        if let Some(playback) = self.slots[usize::from(handle.0)].take() {
            for track in playback.tracks.iter() {
                self.occupied &= !(1u32 << track.number);
                if let Some(mut route) = self.rack.route(&playback.module, track.number) {
                    route.cut();
                }
            }
        }
    }

    /// Advance the shared interrupt clock and return the requested tick
    /// rate in Hz. Hosts with a fixed interrupt schedule may ignore it.
    pub fn tick(&mut self) -> u16 {
        for i in 0..self.slots.len() {
            if let Some(p) = &mut self.slots[i]
                && !p.advance(&mut self.rack, &mut self.rate)
            {
                self.stop(Handle(i as u8));
            }
        }
        self.rate
    }
}

impl Playback {
    fn advance<O: Output>(&mut self, rack: &mut Rack<O>, rate: &mut u16) -> bool {
        let song = &self.module.songs[self.song];
        let pos = &mut self.cursor;
        pos.tick = pos.tick.wrapping_add(1);
        let first = pos.tick == pos.speed;
        let mut changes = Changes::default();
        let pattern = &song.patterns[usize::from(song.order[usize::from(pos.order)])];
        if first {
            pos.tick = 0;
            let events = pattern.row(pos.row);
            pos.row += 1;
            for (index, track) in self.tracks.iter_mut().enumerate() {
                track.event = events.get(index).copied().unwrap_or_default();
            }
        }
        for track in self.tracks.iter_mut() {
            let Some(mut route) = rack.route(&self.module, track.number) else {
                continue;
            };
            let mix = Mix {
                module: &self.module,
                song,
                level: self.level,
            };
            if first {
                track.new_row(&mix, &mut route, &mut changes, &mut self.reverb);
            } else {
                track.continue_row(&mut route);
            }
            track.update_level(&mix, &mut route);
        }
        if let Some(hz) = changes.rate {
            *rate = hz;
        }
        if let Some(speed) = changes.speed {
            pos.speed = speed;
        }
        if changes.stop {
            return false;
        }
        if changes.jump.is_some() || pos.row == pattern.rows {
            // A jump to the end marker follows the same restart rule as
            // advancing from the final pattern. Reject jumps past it.
            let next = changes.jump.map_or(usize::from(pos.order) + 1, usize::from);
            if next > song.orders() {
                return false;
            }
            pos.row = 0;
            if next == song.orders() {
                let Some(restart) = song.restart else {
                    return false;
                };
                pos.order = restart;
                pos.wraps += 1;
            } else {
                if next <= usize::from(pos.order) {
                    pos.wraps += 1;
                }
                pos.order = next as u8;
            }
        }
        true
    }
}

struct Mix<'a> {
    module: &'a Module,
    song: &'a Song,
    level: u8,
}

impl Mix<'_> {
    fn instrument(&self, patch: Option<u8>) -> Option<&Instrument> {
        self.module.instruments.get(usize::from(patch?))?.as_ref()
    }
}

// Bit 7 routes a command to the device. Otherwise the tracker uses
// the low five bits as an index into either of its two effect tables.
fn dispatch(code: u8) -> u8 {
    if code & 0x80 == 0 { code & 31 } else { code }
}

impl Track {
    fn update_level(&mut self, mix: &Mix<'_>, route: &mut Route<'_, impl Output>) {
        // Both products are truncated separately, including at full level.
        let ceiling = mix.instrument(self.patch).map_or(0, |i| i.ceiling);
        // The mixer indexes the whole 16-entry table by assigned channel.
        // Channel numbers outside its enable mask are muted.
        let channel = mix
            .song
            .levels
            .get(usize::from(self.number))
            .copied()
            .unwrap_or(0);
        let scaled = (u16::from(self.volume.min(ceiling)) * u16::from(channel)) >> 7;
        let value = ((u16::from(scaled as u8) * u16::from(mix.level)) >> 7) as u8;
        if self.sent != Some(value) {
            route.volume(value);
            self.sent = Some(value);
        }
    }

    fn strike(&mut self, key: u8, main: bool, route: &mut Route<'_, impl Output>) {
        if key == 0 {
            return;
        }
        let note = key.wrapping_add(self.transpose);
        if main {
            if note == 0 {
                return;
            }
            if self.bend != 0x2000 {
                self.bend = 0x2000;
                route.center();
            }
            route.cut();
            self.key = note;
        }
        route.note(note, self.bend);
    }

    fn new_row(
        &mut self,
        mix: &Mix<'_>,
        route: &mut Route<'_, impl Output>,
        changes: &mut Changes,
        reverb: &mut [u8; 3],
    ) {
        let notes = self.event.notes;
        let has_notes = notes != [0; 4];
        if has_notes && let Some(patch) = self.event.instrument.checked_sub(1) {
            if self.patch != Some(patch) {
                self.patch = Some(patch);
                route.select(patch);
            }
            self.volume = if self.event.effect == 12 {
                self.event.effect = 0;
                self.event.parameter
            } else {
                127
            };
            self.update_level(mix, route);
        }
        let fx = self.event.effect;
        let param = self.event.parameter;
        if has_notes || matches!(fx, 30 | 31) {
            self.transpose = mix
                .song
                .transpose
                .wrapping_add(mix.instrument(self.patch).map_or(0, |i| i.transpose));
        }
        if has_notes && fx == 3 {
            let delta = notes[0].wrapping_add(self.transpose).wrapping_sub(self.key) as i8;
            self.target = ((8192 + i32::from(delta) * 341) & 0x3fff) as u16;
            self.rising = self.target > self.bend;
            if self.target == self.bend {
                self.target = 0;
            }
            return;
        }
        let fx = dispatch(fx);
        match fx {
            4 => route.controller(1, (param & 1) << 6),
            5 => {
                let pan = if param >= 16 {
                    64 + (param >> 4) * 4
                } else {
                    64 - param * 4
                };
                route.controller(10, pan);
            }
            6 => route.cut(),
            7 | 8 => {
                if fx == 7 {
                    reverb[0] = param;
                } else {
                    reverb[1] = param & 15;
                    reverb[2] = param >> 4;
                }
                route.reverb(*reverb);
            }
            9 if param & 31 != 0 => changes.speed = Some(param & 31),
            11 => changes.jump = Some(param),
            12 => {
                self.volume = param;
                self.update_level(mix, route);
            }
            14 => changes.stop = true,
            15 => changes.rate = Some(u16::from(param)),
            30 => {
                self.arpeggiate(route);
                return;
            }
            31 => {
                if notes[0] != 0 {
                    self.repeat = notes[0];
                    self.countdown = param.rotate_left(4);
                }
                self.retrigger(route);
                for &key in &notes[1..] {
                    self.strike(key, false, route);
                }
                return;
            }
            128.. => route.extension(fx, param),
            _ => {}
        }
        for (i, key) in notes.into_iter().enumerate() {
            self.strike(key, i == 0, route);
        }
    }

    fn continue_row(&mut self, route: &mut Route<'_, impl Output>) {
        let param = self.event.parameter;
        let fx = dispatch(self.event.effect);
        match fx {
            1 | 2 => {
                let step = u16::from(param) * 20;
                self.bend = if fx == 1 {
                    self.bend.wrapping_add(step)
                } else {
                    self.bend.wrapping_sub(step)
                };
                route.bend(self.bend);
            }
            3 => {
                if param != 0 {
                    self.glide = param;
                }
                if self.target == 0 {
                    return;
                }
                let step = u16::from(self.glide) * 20;
                self.bend = if self.rising {
                    self.bend.wrapping_add(step).min(self.target)
                } else {
                    self.bend.wrapping_sub(step).max(self.target)
                };
                if self.bend == self.target {
                    self.target = 0;
                }
                route.bend(self.bend);
            }
            10 => {
                self.volume = if param >= 16 {
                    self.volume.wrapping_add((param >> 4) * 2).min(127)
                } else {
                    self.volume.saturating_sub(param * 2)
                };
            }
            30 => self.arpeggiate(route),
            31 => self.retrigger(route),
            128.. => route.extension(self.event.effect, param),
            _ => {}
        }
    }

    fn arpeggiate(&mut self, route: &mut Route<'_, impl Output>) {
        let first = self.event.notes[0] != 0;
        if !first {
            self.countdown = self.countdown.wrapping_sub(1);
            if self.countdown < 128 {
                return;
            }
        }
        self.countdown = self.event.parameter & 15;
        if let Some(note) = self.event.notes.iter_mut().find(|n| **n != 0) {
            let key = std::mem::take(note);
            self.strike(key, first || self.event.parameter & 16 != 0, route);
        }
    }

    fn retrigger(&mut self, route: &mut Route<'_, impl Output>) {
        if self.countdown & 15 > 1 {
            self.countdown -= 1;
        } else {
            self.countdown |= self.countdown >> 4;
            self.strike(self.repeat, true, route);
        }
    }
}

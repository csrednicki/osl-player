//! The same stereo blocks feed the sound card and the offline encoder.
use super::{Clock, Engine, Options, Result, Session, Transport};
use crate::{Device, Module, Output, SampleCommand, SnesSample};
use mt32_rs::{
    analog::AnalogMode,
    engine::Engine as Mt32,
    rom::{self, Kind},
};
use oplon::Opl2;
use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use std::{
    fs,
    io::BufReader,
    path::{Path, PathBuf},
    sync::Arc,
};

mod snes;

pub(super) const RATE: u32 = 48_000;
pub(super) const BLOCK: usize = 512;
pub(super) type Frame = [f32; 2];

pub(super) fn find_roms(directory: &Path) -> Result<(PathBuf, PathBuf)> {
    let entries = fs::read_dir(directory).map_err(|e| {
        format!(
            "Cannot open the MT-32 ROM folder {}: {e}",
            directory.display()
        )
    })?;
    let mut candidates = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rom"))
        {
            continue;
        }
        let info = path.metadata()?;
        if !info.is_file() || !rom::KNOWN_ROMS.iter().any(|r| r.size as u64 == info.len()) {
            continue;
        }
        let bytes = fs::read(&path)?;
        let Some(image) = rom::identify(&bytes) else {
            continue;
        };
        candidates.push((image.kind, path));
    }
    rom_pair(directory, candidates)
}

// Reject ambiguity instead of selecting whichever image happens to be
// returned first by the filesystem.
fn rom_pair(directory: &Path, candidates: Vec<(Kind, PathBuf)>) -> Result<(PathBuf, PathBuf)> {
    let mut control = None;
    let mut pcm = None;
    for (kind, path) in candidates {
        let slot = match kind {
            Kind::Control => &mut control,
            Kind::Pcm => &mut pcm,
        };
        if let Some(existing) = slot
            && *existing != path
        {
            return Err(format!(
                "Multiple {:?} ROM images in {}. Select a folder with one pair.",
                kind,
                directory.display()
            )
            .into());
        }
        *slot = Some(path);
    }
    let control = control.ok_or("No recognized MT-32 control ROM. Select a folder containing a control and a PCM .ROM file.")?;
    let pcm = pcm.ok_or("No recognized MT-32 PCM ROM in the selected folder.")?;
    Ok((control, pcm))
}

fn read_rom(path: Option<&Path>, kind: Kind, label: &str) -> Result<Vec<u8>> {
    let path = path.ok_or_else(|| format!("Select the MT-32 {label} ROM"))?;
    let error = |e| format!("Cannot read MT-32 {label} ROM {}: {e}", path.display());
    let size = fs::metadata(path).map_err(error)?.len();
    if rom::KNOWN_ROMS
        .iter()
        .any(|r| r.kind == kind && r.size as u64 == size)
    {
        let bytes = fs::read(path).map_err(error)?;
        if rom::identify(&bytes).is_some_and(|r| r.kind == kind) {
            return Ok(bytes);
        }
    }
    Err(format!("Unrecognized MT-32 {label} ROM: {}", path.display()).into())
}

fn open_mt32(options: &Options) -> Result<Mt32> {
    let control = read_rom(options.control_rom.as_deref(), Kind::Control, "control")?;
    let pcm = read_rom(options.pcm_rom.as_deref(), Kind::Pcm, "PCM")?;
    let synth = Mt32::open_with_analog(&control, &pcm, AnalogMode::Accurate)?;
    debug_assert_eq!(synth.output_sample_rate(), RATE);
    Ok(synth)
}

fn open_soundfont(path: &Path) -> Result<Synthesizer> {
    let file = fs::File::open(path)
        .map_err(|e| format!("Cannot open SoundFont {}: {e}", path.display()))?;
    let font = SoundFont::new(&mut BufReader::new(file))
        .map_err(|e| format!("Invalid SoundFont {}: {e}", path.display()))?;
    let settings = SynthesizerSettings::new(RATE as i32);
    Ok(Synthesizer::new(&Arc::new(font), &settings)?)
}

enum Synth {
    AdLib(Box<Opl2>),
    Snes(Box<snes::Sampler>),
    Mt32(Box<Mt32>),
    SoundFont(Box<Synthesizer>),
}

impl Output for Synth {
    fn load_sample(&mut self, index: u8, sample: &Arc<SnesSample>) {
        if let Self::Snes(sampler) = self {
            sampler.load(index, sample);
        }
    }

    fn sample(&mut self, channel: u8, command: SampleCommand) {
        if let Self::Snes(sampler) = self {
            sampler.command(channel, command);
        }
    }

    fn opl(&mut self, register: u8, value: u8) {
        if let Self::AdLib(chip) = self {
            chip.write_reg(register, value);
        }
    }

    fn midi(&mut self, _: Device, message: &[u8]) {
        match self {
            Self::AdLib(_) | Self::Snes(_) => {}
            Self::Mt32(synth) => {
                if message.starts_with(&[0xf0]) {
                    synth.play_sysex(message);
                } else if let Some(short) = mt32_short(message) {
                    synth.play_msg(short);
                }
            }
            Self::SoundFont(synth) => {
                if let Some((ch, command, a, b)) = soundfont_message(message) {
                    synth.process_midi_message(ch, command, a, b);
                }
            }
        }
    }
}

// The MT-32 API accepts one little-endian word for a short MIDI message.
// Program and channel pressure have only one data byte.
fn mt32_short(message: &[u8]) -> Option<u32> {
    match *message {
        [status @ 0xc0..=0xdf, value] => Some(u32::from_le_bytes([status, value, 0, 0])),
        [status @ (0x80..=0xbf | 0xe0..=0xef), a, b] => Some(u32::from_le_bytes([status, a, b, 0])),
        _ => None,
    }
}

// Sound Canvas can switch any part to a rhythm kit. RustySynth adds 128
// to the bank on channel 10, so compensate in the synth call only.
fn soundfont_message(message: &[u8]) -> Option<(i32, i32, i32, i32)> {
    let bank = |channel, number| {
        let base = if channel == Synthesizer::PERCUSSION_CHANNEL as i32 {
            128
        } else {
            0
        };
        (channel, 0xb0, 0, number - base)
    };
    match *message {
        [
            0xf0,
            0x41,
            0x10,
            0x42,
            0x12,
            0x40,
            part,
            0x15,
            rhythm,
            _,
            0xf7,
        ] if (0x10..=0x1f).contains(&part) => Some(bank(
            i32::from(part & 15),
            if rhythm != 0 { 128 } else { 0 },
        )),
        [status, a, ..] if status < 0xf0 => {
            let channel = i32::from(status & 15);
            let command = i32::from(status & 0xf0);
            let b = i32::from(message.get(2).copied().unwrap_or_default());
            if command == 0xb0 && a == 0 {
                Some(bank(channel, b))
            } else {
                Some((channel, command, i32::from(a), b))
            }
        }
        _ => None,
    }
}

fn render_stereo_i16(frames: &mut [Frame], render: impl FnOnce(&mut [(i16, i16)])) {
    let mut pcm = [(0, 0); BLOCK];
    let pcm = &mut pcm[..frames.len()];
    render(pcm);
    for (frame, &(l, r)) in frames.iter_mut().zip(pcm.iter()) {
        *frame = [f32::from(l) / 32768., f32::from(r) / 32768.];
    }
}

impl Synth {
    fn render(&mut self, frames: &mut [Frame]) {
        let scale = |v: i32| (v as f32 / 32768.0).clamp(-1.0, 1.0);
        match self {
            Self::Snes(sampler) => sampler.render(frames),
            Self::AdLib(chip) => {
                for frame in frames {
                    let (l, r) = chip.render_frame();
                    *frame = [scale(l), scale(r)];
                }
            }
            Self::Mt32(synth) => render_stereo_i16(frames, |pcm| synth.render(pcm)),
            Self::SoundFont(synth) => {
                let n = frames.len();
                let mut left = [0.0; BLOCK];
                let mut right = [0.0; BLOCK];
                synth.render(&mut left[..n], &mut right[..n]);
                for (i, frame) in frames.iter_mut().enumerate() {
                    *frame = [left[i].clamp(-1.0, 1.0), right[i].clamp(-1.0, 1.0)];
                }
            }
        }
    }
}

pub(super) struct Renderer {
    music: Session<Synth>,
    pub rendered: u64,
}

impl Renderer {
    pub fn new(module: Arc<Module>, options: &Options, engine: Engine) -> Result<Self> {
        let synth = match engine {
            Engine::AdLib => Synth::AdLib(Box::new(Opl2::new(RATE))),
            Engine::Snes => Synth::Snes(Box::default()),
            Engine::Mt32 => Synth::Mt32(Box::new(open_mt32(options)?)),
            Engine::SoundFont => Synth::SoundFont(Box::new(open_soundfont(
                options
                    .soundfont
                    .as_deref()
                    .ok_or("Select a SoundFont file")?,
            )?)),
            _ => return Err("Select a software synthesizer to render audio".into()),
        };
        Ok(Self {
            music: Session::new(synth, module, options)?,
            rendered: 0,
        })
    }

    /// Restore the exact oscillator, envelope, effect and sample states. This
    /// runs on the playback worker before opening a device, never in a CPAL
    /// callback. Only one block of scratch space is needed even for long songs.
    pub fn seek(&mut self, target: u64, control: &Transport) -> Result<()> {
        let mut scratch = [[0.0; 2]; BLOCK];
        while self.rendered < target && !control.stopped() {
            let count = (target - self.rendered).min(BLOCK as u64) as usize;
            if self.read(&mut scratch[..count]) != count {
                return Err("Seek time is past the end of the song".into());
            }
            control.restoring(self.rendered, target);
        }
        Ok(())
    }

    pub fn set_clock(&mut self, clock: Clock) {
        self.rendered = self.music.retime(clock, self.rendered);
    }

    /// Stop at each sequencer tick before dispatching further messages.
    /// The final buffer can be short and contains no trailing padding.
    pub fn read(&mut self, frames: &mut [Frame]) -> usize {
        let mut written = 0;
        while written < frames.len() {
            while self.rendered >= self.music.frames(RATE) {
                if !self.music.advance() {
                    return written;
                }
            }
            let until_tick = self.music.frames(RATE) - self.rendered;
            let n = (frames.len() - written).min(BLOCK).min(until_tick as usize);
            self.music
                .player
                .output_mut()
                .render(&mut frames[written..written + n]);
            self.rendered += n as u64;
            written += n;
        }
        written
    }
}

#[cfg(test)]
mod tests;

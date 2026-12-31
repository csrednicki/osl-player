//! Front ends share the sequencer, timing and audio paths.
mod audio;
mod clock;
mod config;
mod export;
#[cfg(feature = "gui")]
mod gui;
mod render;
mod transport;

use crate::{Device, Module, Output, SampleCommand};
use clock::{Clock, Session};
use std::{
    error::Error,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use transport::Transport;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const HELP: &str = "\
OSL Player
  osl-player [play | check | info] FILE [options]
  osl-player export FILE --output FILE.ogg|FILE.mp3 [options]
  osl-player convert FILE --output FILE.adl|FILE.rld|FILE.sc1 [--overwrite]
  osl-player ports

  --song N       Song index (default 0)
  --order N      Start at this order position (default 0)
  --level N      Playback level from 0 to 127 (default 127)
  --loops N      Total passes for looping songs (default 1)
  --seconds N    Limit the timeline to N seconds, including skipped time
  --clock jp     Use the 70 Hz outdoor clock instead of the module timer
  --hz N         Use a fixed tick rate, e.g. 50, 60 or 42.5 Hz
  --seek N       Start playback N seconds into the selected song
  --engine NAME  auto, adlib, mt32, soundfont, snes or midi
  --mt32-control FILE  MT-32 control ROM file
  --mt32-pcm FILE      MT-32 PCM ROM file
  --mt32-roms DIR      Find both ROMs in one folder
  --soundfont SF2  Render Sound Canvas modules with a SoundFont file
  --port N       Live MIDI output from 'osl-player ports'
  --output PATH  Save an OSL1 module or use FFmpeg for .ogg and .mp3
  --overwrite    Allow replacing an existing export
  --help         Print this help

Conversion keeps all songs and their original timing. Missing instrument
definitions are approximated and counted. Playback and audio export use --hz.
Saved ROM and SoundFont paths come from config.txt beside the executable.
Use Enter to stop live playback. MIDI sends setup and instrument messages.
Only Microsoft GS Wavetable Synth is selected automatically for live MIDI.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Play,
    Check,
    Info,
    Export,
    Convert,
    Gui,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Engine {
    #[default]
    Auto,
    AdLib,
    Snes,
    Mt32,
    SoundFont,
    Midi,
}

#[derive(Clone, Debug)]
struct Options {
    action: Action,
    file: PathBuf,
    song: usize,
    order: u8,
    level: u8,
    passes: u32,
    seconds: Option<u32>,
    clock: Clock,
    start_frame: u64,
    engine: Engine,
    port: Option<usize>,
    roms: Option<PathBuf>,
    control_rom: Option<PathBuf>,
    pcm_rom: Option<PathBuf>,
    soundfont: Option<PathBuf>,
    output: Option<PathBuf>,
    overwrite: bool,
    #[cfg(feature = "gui")]
    show_instruments: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            action: Action::Play,
            file: PathBuf::new(),
            song: 0,
            order: 0,
            level: 127,
            passes: 1,
            seconds: None,
            clock: Clock::Timer,
            start_frame: 0,
            engine: Engine::Auto,
            port: None,
            roms: None,
            control_rom: None,
            pcm_rom: None,
            soundfont: None,
            output: None,
            overwrite: false,
            #[cfg(feature = "gui")]
            show_instruments: true,
        }
    }
}

impl Options {
    fn parse(args: impl Iterator<Item = OsString>) -> Result<Self> {
        let mut args = args.peekable();
        let first = args.next().ok_or("missing file name")?;
        let (action, path) = match first.to_str() {
            Some("play") => (Action::Play, args.next()),
            Some("check") => (Action::Check, args.next()),
            Some("info") => (Action::Info, args.next()),
            Some("export") => (Action::Export, args.next()),
            Some("convert") => (Action::Convert, args.next()),
            Some("gui" | "--gui") => (
                Action::Gui,
                args.next_if(|p| !p.to_string_lossy().starts_with('-')),
            ),
            Some(arg) if arg.starts_with('-') => return Err(format!("unknown option {arg}").into()),
            _ => (Action::Play, Some(first)),
        };
        let mut options = Self {
            action,
            file: path.unwrap_or_default().into(),
            ..Self::default()
        };
        if action != Action::Gui
            && (options.file.as_os_str().is_empty()
                || options.file.to_string_lossy().starts_with('-'))
        {
            return Err("missing file name".into());
        }
        while let Some(flag) = args.next() {
            let name = flag.to_str().ok_or("invalid option")?;
            if name == "--overwrite" {
                options.overwrite = true;
                continue;
            }
            let raw = args
                .next()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("expected a value for {name}"))?;
            match name {
                "--mt32-roms" | "--rom-dir" => options.roms = Some(raw.into()),
                "--mt32-control" => options.control_rom = Some(raw.into()),
                "--mt32-pcm" => options.pcm_rom = Some(raw.into()),
                "--soundfont" | "--sf2" => options.soundfont = Some(raw.into()),
                "--output" | "-o" => options.output = Some(raw.into()),
                _ => {
                    let value = raw.to_str().ok_or("invalid option value")?;
                    match name {
                        "--song" => options.song = value.parse()?,
                        "--order" => options.order = value.parse()?,
                        "--level" => options.level = value.parse()?,
                        "--loops" => options.passes = value.parse()?,
                        "--seconds" => options.seconds = Some(value.parse()?),
                        "--port" => options.port = Some(value.parse()?),
                        "--hz" => options.clock = Clock::fixed(value.replace(',', ".").parse()?)?,
                        "--seek" => {
                            let seconds: f64 = value.replace(',', ".").parse()?;
                            if !(0.0..=f64::from(u32::MAX)).contains(&seconds) {
                                return Err("expected a non-negative seek time in seconds".into());
                            }
                            options.start_frame =
                                (seconds * f64::from(render::RATE)).round() as u64;
                        }
                        "--clock" if value == "jp" => options.clock = Clock::Outdoor,
                        "--clock" if value == "timer" => options.clock = Clock::Timer,
                        "--clock" => return Err("expected --clock timer or --clock jp".into()),
                        "--engine" => {
                            options.engine = match value {
                                "auto" => Engine::Auto,
                                "adlib" => Engine::AdLib,
                                "snes" => Engine::Snes,
                                "mt32" => Engine::Mt32,
                                "soundfont" => Engine::SoundFont,
                                "midi" => Engine::Midi,
                                _ => return Err(
                                    "expected --engine auto, adlib, mt32, soundfont, snes or midi"
                                        .into(),
                                ),
                            }
                        }
                        _ => return Err(format!("unknown option {name}").into()),
                    }
                }
            }
        }
        if options.level > 127 || options.passes == 0 || options.seconds == Some(0) {
            return Err("expected level 0..127 and positive loops/seconds".into());
        }
        if options.roms.is_some() && (options.control_rom.is_some() || options.pcm_rom.is_some()) {
            return Err("choose --mt32-roms or individual MT-32 files".into());
        }
        if options.output.is_some() && options.action == Action::Play {
            options.action = Action::Export;
        }
        let target = options.output.as_deref().and_then(export::target);
        match options.action {
            Action::Export if target.is_some() => options.action = Action::Convert,
            Action::Export if options.output.is_none() => {
                return Err("export requires --output PATH.ogg or PATH.mp3".into());
            }
            Action::Convert if target.is_none() => {
                return Err("convert requires --output PATH.adl, PATH.rld or PATH.sc1".into());
            }
            Action::Export | Action::Convert => {}
            _ if options.output.is_some() || options.overwrite => {
                return Err("--output and --overwrite only apply to export or convert".into());
            }
            _ => {}
        }
        if options.start_frame > 0 && !matches!(options.action, Action::Play | Action::Gui) {
            return Err("--seek only applies to playback".into());
        }
        if options.port.is_some() && !matches!(options.action, Action::Play | Action::Gui) {
            return Err("--port only applies to live playback".into());
        }
        Ok(options)
    }

    fn validate(&self, module: &Module) -> Result<()> {
        let song = module
            .songs()
            .get(self.song)
            .ok_or("song index outside module")?;
        if usize::from(self.order) >= song.orders() {
            return Err("order position outside song".into());
        }
        if module.instruments() == 0 {
            if self.action != Action::Check {
                return Err("cannot play an empty instrument bank".into());
            }
        } else if let Device::Other(id) = module.device() {
            return Err(format!("unsupported instrument device {id}").into());
        }
        Ok(())
    }

    fn resolve(&self, module: &Module) -> Result<Engine> {
        self.validate(module)?;
        let device = module.device();
        let engine = match self.engine {
            Engine::Auto => match device {
                Device::AdLib => Engine::AdLib,
                Device::Snes => Engine::Snes,
                Device::Mt32
                    if (self.control_rom.is_some() || self.pcm_rom.is_some())
                        && self.port.is_none() =>
                {
                    Engine::Mt32
                }
                Device::SoundCanvas if self.soundfont.is_some() && self.port.is_none() => {
                    Engine::SoundFont
                }
                _ => Engine::Midi,
            },
            other => other,
        };
        match (device, engine) {
            (Device::AdLib, Engine::AdLib) if self.port.is_some() => {
                Err("AdLib uses audio, omit --port".into())
            }
            (Device::Snes, Engine::Snes) if self.port.is_some() => {
                Err("SNES playback uses embedded samples, omit --port".into())
            }
            (Device::AdLib, Engine::AdLib) | (Device::Snes, Engine::Snes) => Ok(engine),
            (Device::Mt32, Engine::Mt32) if self.control_rom.is_none() => {
                Err("select the MT-32 control ROM with --mt32-control FILE".into())
            }
            (Device::Mt32, Engine::Mt32) if self.pcm_rom.is_none() => {
                Err("select the MT-32 PCM ROM with --mt32-pcm FILE".into())
            }
            (Device::Mt32, Engine::Mt32) if self.port.is_some() => {
                Err("MT-32 synthesis uses audio, omit --port".into())
            }
            (Device::Mt32, Engine::Mt32) => Ok(engine),
            (Device::Mt32, Engine::Midi) if self.action == Action::Export => Err(
                "MT-32 export requires --mt32-control FILE and --mt32-pcm FILE or --mt32-roms DIR"
                    .into(),
            ),
            (Device::SoundCanvas, Engine::SoundFont) if self.soundfont.is_none() => {
                Err("select a SoundFont with --soundfont FILE.sf2".into())
            }
            (Device::SoundCanvas, Engine::SoundFont) if self.port.is_some() => {
                Err("SoundFont synthesis uses audio, omit --port".into())
            }
            (Device::SoundCanvas, Engine::SoundFont) => Ok(engine),
            (Device::SoundCanvas, Engine::Midi) if self.action == Action::Export => Err(
                "Sound Canvas export requires --soundfont FILE.sf2 and the SoundFont engine".into(),
            ),
            (Device::Mt32 | Device::SoundCanvas, Engine::Midi) => Ok(engine),
            _ => {
                Err(format!("{engine:?} cannot play the instruments in a {device:?} module").into())
            }
        }
    }
}

fn instrument_directory(bytes: &[u8]) -> bool {
    // The slot field may be reused or negative on records appended later.
    // The device is repeated at the same offset in each instrument header.
    let (records, tail) = bytes.as_chunks::<32>();
    records.len() >= 2
        && tail.is_empty()
        && matches!(records[0][26], 2 | 4 | 5 | 8 | 0x81)
        && records.iter().all(|record| record[26] == records[0][26])
}

fn read_file(file: &Path) -> Result<Vec<u8>> {
    let raw = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    if !raw.starts_with(b"OSL1") && Module::legacy_format(&raw).is_none() {
        let extension = file
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let kind = match (extension.to_ascii_lowercase().as_str(), raw.len()) {
            ("scc", 128) | ("adl", 16) | ("lap", 244) => {
                Some("This is an individual instrument with no OSL1 header. Choose a song module.")
            }
            _ if instrument_directory(&raw) => {
                Some("This is an instrument directory. Choose a song module.")
            }
            _ if !raw.is_empty()
                && raw
                    .iter()
                    .all(|b| b.is_ascii_graphic() || b.is_ascii_whitespace() || *b == 26) =>
            {
                Some("This file contains plain text. Choose a song module.")
            }
            ("scc", _) => Some("This .SCC file has no OSL1 header. Choose a song module."),
            ("rld", _) => {
                Some("Unrecognized RLD header. Supported versions are B3, B4, B5, B6 and OSL1.")
            }
            _ => None,
        };
        if let Some(reason) = kind {
            return Err(format!("{reason} ({})", file.display()).into());
        }
    }
    Ok(raw)
}

fn parse_file(file: &Path, raw: &[u8]) -> Result<Module> {
    Module::parse(raw).map_err(|error| format!("{error} ({})", file.display()).into())
}

fn describe(module: &Module, file: &Path, raw: &[u8]) {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let title = if module.title().is_empty() {
        &*name
    } else {
        module.title()
    };
    println!(
        "{}  {}  {:?}  {} instruments",
        title.escape_default(),
        Module::legacy_format(raw).unwrap_or("OSL1"),
        module.device(),
        module.instruments()
    );
    for (i, song) in module.songs().iter().enumerate() {
        println!(
            "{}  {}  {} channels, {} orders, {} patterns, {} rows, {} Hz, {} ticks/row",
            i,
            song.title().escape_default(),
            song.channels(),
            song.orders(),
            song.patterns(),
            song.rows(),
            song.initial_rate(),
            song.ticks_per_row()
        );
    }
    if module.instruments() == 0 {
        eprintln!("No instruments assigned. Only the song clock can run.");
    } else {
        let issues = module.diagnostics();
        if issues.missing_instruments != 0 {
            eprintln!(
                "References to empty or missing instrument slots  {}",
                issues.missing_instruments
            );
        }
        if issues.invalid_programs != 0 {
            eprintln!(
                "MT-32 program numbers above 127  {} (limited to seven data bits)",
                issues.invalid_programs
            );
        }
        if issues.skipped_timbres != 0 {
            eprintln!(
                "MT-32 uploads skipped due to size or slot limits  {}",
                issues.skipped_timbres
            );
        }
    }
    if module.incomplete_rows() != 0 {
        eprintln!(
            "Incomplete legacy rows  {} (only complete events will play)",
            module.incomplete_rows()
        );
    }
}

#[derive(Default)]
struct Counts {
    samples: u64,
    opl: u64,
    midi: u64,
    bytes: u64,
}
impl Output for Counts {
    fn sample(&mut self, _: u8, command: SampleCommand) {
        if matches!(command, SampleCommand::Note(..)) {
            self.samples += 1;
        }
    }
    fn opl(&mut self, _: u8, _: u8) {
        self.opl += 1;
    }
    fn midi(&mut self, _: Device, message: &[u8]) {
        self.midi += 1;
        self.bytes += message.len() as u64;
    }
}

fn check(module: Module, options: &Options) -> Result<()> {
    let device = module.device();
    let mut session = Session::new(Counts::default(), module, options)?;
    *session.player.output_mut() = Counts::default(); // exclude device setup
    while session.advance() {}
    let counts = session.player.output();
    let events = if device == Device::Snes {
        format!("{} SNES sample triggers", counts.samples)
    } else {
        format!(
            "{} OPL writes, {} MIDI messages ({} bytes)",
            counts.opl, counts.midi, counts.bytes
        )
    };
    println!(
        "{} ticks, {:.3} s, {events}",
        session.ticks(),
        session.elapsed().as_secs_f64()
    );
    Ok(())
}

fn process(module: Arc<Module>, options: &Options, control: &Transport) -> Result<()> {
    let engine = options.resolve(&module)?;
    if options.action == Action::Export {
        export::encode(module, options, engine, control)
    } else {
        control.update(options.start_frame);
        if engine == Engine::Midi {
            audio::play_midi(module, options, control)
        } else {
            audio::play(module, options, engine, control)
        }
    }
}

/// Run the player with arguments excluding the executable name.
pub fn run(args: impl Iterator<Item = OsString>) -> Result<()> {
    let mut args = args.peekable();
    if args.peek().is_none()
        || matches!(
            args.peek().and_then(|a| a.to_str()),
            Some("--help" | "-h" | "help")
        )
    {
        println!("{HELP}");
        #[cfg(feature = "gui")]
        println!("\nOpen the window with 'osl-player gui [FILE]' or 'osl-player-gui'.");
        return Ok(());
    }
    if args.peek().is_some_and(|arg| arg == "ports") {
        return audio::list_ports();
    }
    let mut options = Options::parse(args)?;
    if options.action == Action::Gui {
        #[cfg(feature = "gui")]
        return gui::run(options);
        #[cfg(not(feature = "gui"))]
        return Err("build with the gui feature to open the window".into());
    }
    let raw = read_file(&options.file)?;
    if options.action == Action::Convert {
        let message = export::save_module(&raw, &options, &Transport::default())?;
        println!("{message}");
        return Ok(());
    }
    let module = parse_file(&options.file, &raw)?;
    describe(&module, &options.file, &raw);
    match options.action {
        Action::Info => Ok(()),
        Action::Check => {
            options.validate(&module)?;
            check(module, &options)
        }
        _ => {
            config::load(&mut options, &config::location()?)?;
            let control = Transport::default();
            if options.action == Action::Play {
                audio::on_enter(control.clone());
            }
            process(Arc::new(module), &options, &control)?;
            if let Some(output) = &options.output {
                println!("Saved {}", output.display());
            }
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "../../tests/common/mod.rs"]
mod common;

#[cfg(test)]
mod tests {
    use super::*;
    use common::fixture;

    #[test]
    fn cli_checks_bounds_before_opening_devices() {
        for args in [
            ["play", "bank", "--loops", "0"],
            ["play", "bank", "--level", "128"],
            ["check", "bank", "--port", "1"],
            ["check", "bank", "--seconds", "0"],
            ["play", "bank", "--order", "256"],
            ["info", "bank", "--clock", "other"],
        ] {
            assert!(Options::parse(args.map(Into::into).into_iter()).is_err());
        }
    }

    #[test]
    fn timing_respects_full_last_rows_and_time_limit() {
        for (clock, passes, ticks) in [("timer", "1", 3), ("timer", "2", 6), ("jp", "2", 6)] {
            let args = ["check", "bank", "--clock", clock, "--loops", passes];
            let options = Options::parse(args.map(Into::into).into_iter()).unwrap();
            let module = Module::parse(&fixture(2, 1, 0xf001, &[0])).unwrap();
            let mut s = Session::new((), module, &options).unwrap();
            while s.advance() {}
            assert_eq!(s.ticks(), ticks);
        }
        let args = ["check", "bank", "--loops", "1000", "--seconds", "1"];
        let options = Options::parse(args.map(Into::into).into_iter()).unwrap();
        let module = Module::parse(&fixture(2, 1, 0xf001, &[0x40, 15, 71])).unwrap();
        let mut s = Session::new((), module, &options).unwrap();
        while s.advance() {}
        assert_eq!(s.frames(44100), 44100);
        assert_eq!(s.elapsed(), std::time::Duration::from_secs(1));
    }
}

#[cfg(test)]
mod arguments {
    use super::*;
    use common::fixture;

    #[test]
    fn engines_and_incompatible_arguments_are_checked_before_playback() {
        let parse = |values: &[&str]| Options::parse(values.iter().map(Into::into));
        for values in [
            &["play"][..],
            &["play", "a", "--hz"],
            &["check", "a", "-o", "test.ogg"],
            &["play", "a", "--engine", "invalid"],
        ] {
            assert!(parse(values).is_err());
        }
        let opt = parse(&["a", "--output", "mix.ogg", "--engine", "auto"]).unwrap();
        assert_eq!(opt.action, Action::Export);
        for (engine, device, args, expected) in [
            ("mt32", 4, &["--mt32-control", "x"][..], "PCM ROM"),
            (
                "mt32",
                4,
                &["--mt32-control", "x", "--mt32-pcm", "y", "--port", "1"],
                "omit --port",
            ),
            (
                "soundfont",
                8,
                &["--sf2", "z", "--port", "1"],
                "omit --port",
            ),
            ("snes", 0x81, &["--port", "1"], "embedded samples"),
        ] {
            let options = parse(&[&["play", "a", "--engine", engine][..], args].concat()).unwrap();
            let module = Module::parse(&fixture(device, 1, 0xf001, &[0])).unwrap();
            assert!(
                options
                    .resolve(&module)
                    .unwrap_err()
                    .to_string()
                    .contains(expected)
            );
        }
    }

    #[test]
    fn malformed_instrument_files_and_unknown_binary_data_are_distinguished() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("test.SCC");
        fs::write(&file, [0; 31]).unwrap();
        assert!(
            read_file(&file)
                .unwrap_err()
                .to_string()
                .contains("no OSL1 header")
        );
        let file = dir.path().join("test.osl");
        fs::write(&file, [0; 31]).unwrap();
        let bytes = read_file(&file).unwrap();
        assert!(
            parse_file(&file, &bytes)
                .unwrap_err()
                .to_string()
                .contains("version")
        );
    }
}

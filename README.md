# OSL Player

OSL Player plays [OSL1 modules and older RLD and ALB songs](FORMAT.md),
converts between ADL, RLD and SC1, and exports stereo audio. The player
identifies the format by its header and selects a device from the instruments.

## Desktop

Start `osl-player-gui.exe` on Windows. Use **Open file** or drop a module onto
the window. The **Song** selector in the header shows the song number and
title. The panel below it shows the channels, instruments, orders and
initial timing above an overview of the notes.

The row below the overview contains **Open file**, **Speed** and
**Playback device**. The module path appears under these controls, just
above **Settings**. Hover to see the full path or click to copy it.

The progress bar and clock follow actual playback,
including tempo changes, jumps and repeats. Opening or dropping a new module
during playback stops the previous song and starts the new one if its
instrument files or MIDI port are available. An unreadable file leaves the
current song playing.

| Instruments | Software playback and export | Live MIDI |
|---|---|---|
| AdLib | Built-in OPL2 synthesis with [Oplon](https://crates.io/crates/oplon) | — |
| MT-32 / LAPC-I | Choose **MT-32** and select both **MT-32 Control** and **MT-32 PCM** files | MT-32 compatible port |
| Sound Canvas / SCC-1 | Choose **Sound Canvas** and set **SoundFont SF2** | Sound Canvas compatible port |
| SNES | **SNES · BRR** plays the samples embedded in the module | — |

### Speed and position

- **Auto** follows the file timer and its frequency changes. **50 Hz** and
  **60 Hz** set a fixed tick rate. Click the numeric field to type a value
  such as `47.5` or `47,5`, or drag it to adjust the speed. The range is
  0.001 to 48,000 Hz with three decimal places. Changing the rate while
  playing keeps the current tick and pitch. Commands that change the
  number of ticks per row still work.
- Click the overview or progress bar to seek. Drag to preview the time
  and release to jump. Seeking while paused leaves the player paused.
  When stopped, choose a position before pressing **Play**.
- The left and right arrows move five seconds. Home goes to the start.
  Space plays, pauses or resumes. Esc stops and rewinds. Ctrl+O opens a
  module. Ctrl+S opens **Save as…** for the selected output format.
- Software playback advances the synth silently on a worker thread to
  restore active notes and effects. Long jumps show their progress
  as a percentage. Live MIDI restores the latest settings and triggers held keys again.

### Instrument files

Expand **Settings** to show the three paths. You can
set the instrument files before loading a song. Use **Browse** for each
file or paste its path into the corresponding field.

- [mt32-rs](https://docs.rs/mt32-rs/0.1.0/mt32_rs/) needs one complete
  control ROM and one PCM ROM. They can be in separate folders. The player
  checks the contents of both files to identify them.
  The player sends patch and timbre data to the synth and uses its
  48 kHz analogue model.
- [RustySynth](https://crates.io/crates/rustysynth) uses the presets in the
  chosen SoundFont. It handles note and controller messages and the player
  maps rhythm parts to the drum bank. Timbres and effects depend on the
  SoundFont. Device-specific GS effect settings are not emulated.
- MIDI output sends setup, reset and instrument messages to the selected
  port. Only Microsoft GS Wavetable Synth is selected automatically.
  That port cannot load custom MT-32 timbres. When resuming live MIDI,
  held notes are triggered again. Software playback preserves the synth state.

### Choosing a playback method

Open a song first. The **Playback device** list offers the software synth for the
module and, when supported, **MIDI output**. The **MIDI port** list shows
system ports only. Select **MT-32 · ROM** in **Playback device** to use the ROMs or
**Sound Canvas · SF2** to use the SoundFont.

The file picker includes `.scc`, `.lap`, `.alb`, `.sav`, `.sns` and `.med` songs. Some files
with these extensions contain a single patch or an instrument directory.
Choose a song file for playback. In a mixed OSL1 bank the first occupied
slot determines the active device.

### Embedded SNES samples

When a module uses device 129 (`0x81`), the player selects **SNES · BRR**
automatically. These OSL1 files may use the `.sns` or `.med` extension.
No SoundFont, ROM or MIDI port is needed. A bank can contain samples
without any notes. The window flags a song with no notes and `check`
reports the number of sample triggers.

The [sampler](FORMAT.md#snes-samples) supports eight voices, loops,
envelopes, pitch slides, stereo pan and echo. Pitch calibration and
interpolation are approximate.

### Older songs

The window and `info` show the detected format. **RLD B4**, **RLD B6**
and **ALB** songs can be opened, dropped, played and converted directly.
The importer also recognizes **RLD B3** and **RLD B5**. Their layouts were
checked against one and two files respectively. Other variants may differ.

Older RLD files can contain MT-32 timbres, FM programs or both. Playback
prefers a populated FM editor bank. When converting, a matching definition
in either bank takes priority over a substitute. The old clock starts at
50 Hz with six ticks per row. An F command changes the row speed. See
[import details and limitations](FORMAT.md) for effects and percussion.

## Settings

The window saves the instrument panel visibility and three paths to
`config.txt` **beside the running executable**. It saves when you toggle
the panel, select a file, press Enter, leave an edited field or close
the window. Clear a field to forget its path. The directory
must be writable to save changes. Keep both executables in the same folder
to share the settings. Other entries in the file, including OpenJP options,
are preserved.

The file uses UTF-8. Paths inside the player folder are stored relative to
the executable, so you can move the folder with its instruments. For example,
the following configuration uses two subfolders.

```ini
osl_soundfont=Sounds/General MIDI.sf2
osl_mt32_control=Roms/MT32_CONTROL.ROM
osl_mt32_pcm=Roms/MT32_PCM.ROM
osl_show_instruments=true
```

The command line reads the same file for playback and export. Explicit
arguments take precedence and use the working directory for relative paths.
Running a console command leaves the settings file unchanged.

## Save as

Choose the format next to **Save as…**, then choose the output path. You
can save while listening. The player uses a snapshot of the loaded module
and settings. Playback, seeking and loading another file can continue while
the save finishes. **Cancel** cancels the save. The player protects the
source file and publishes the destination only after a successful write.

### Module conversion

Choose **ADL** for AdLib, **RLD** for MT-32 or **SC1** for Sound Canvas.
All six directions work without FFmpeg, ROMs, a SoundFont or an audio device.
SNES modules can also be saved to these three formats. The player substitutes
synthesizer patches for BRR samples and reports the number of substitutions.
To keep the sound of the samples, use audio export.
The saved module includes all songs and preserves pattern data, timing,
loops, effects and instrument slot numbers. The current playback speed and
seek position apply only to the player. A conversion leaves the stored
tempo intact. Older files are saved in OSL1 format with their row speed,
volume and pattern breaks translated for OSL1 playback.

If a slot already contains a definition for the chosen device, the player
uses it. Otherwise it picks a similar voice using the program number,
instrument name or synthesis parameters. The result shows the number
of replaced instruments out of all occupied slots. It also reports slots
outside the target's programmable range. Keep the source if you want to
try another conversion. Each output stores a single definition per slot.
The three synthesizers handle drums, polyphony and effects differently,
so an approximation can sound different from the source.

### Audio export

Install [FFmpeg](https://ffmpeg.org/) with `libvorbis` and `libmp3lame` and
make `ffmpeg` available on `PATH`. Playback and inspection work without it.
Choose a software method, pick **OGG** or **MP3** and press **Save as…**.
Rendering starts at the selected song's starting order and uses the speed
set when you start the export. Seeking during playback has no effect on
the exported audio. No audio device is needed for rendering. A live MIDI
port sends messages to another device and cannot supply audio for export.

The player streams stereo samples at 48 kHz directly to FFmpeg. The output
extension selects Ogg Vorbis at quality 5 or MP3 at VBR quality 2. A temporary
file in the destination directory holds the encoded audio until FFmpeg
finishes. ROMs, SoundFonts, modules and FFmpeg are supplied separately.

## Command line

These PowerShell examples assume the executables are in the current folder.
Substitute your own module, ROM, SoundFont and output paths.

```powershell
.\osl-player.exe info song.adl
.\osl-player.exe check song.adl --loops 2
.\osl-player.exe play song.adl --hz 47.5 --seek 12.25
.\osl-player.exe convert song.adl --output ".\song.rld"
.\osl-player.exe convert song.rld -o ".\song.sc1"
.\osl-player.exe convert song.sc1 -o ".\song.adl"
.\osl-player.exe play song.rld --mt32-control ".\roms\MT32_CONTROL.ROM" --mt32-pcm ".\roms\MT32_PCM.ROM"
.\osl-player.exe play song.sc1 --soundfont ".\sounds.sf2"
.\osl-player.exe check song.sns
.\osl-player.exe play song.sns --engine snes
.\osl-player.exe export song.adl --hz 60 --output ".\song.ogg"
.\osl-player.exe export song.rld --mt32-roms ".\roms" --output ".\MT-32 mix.mp3"
.\osl-player.exe export song.sc1 --soundfont ".\sounds.sf2" --output ".\SC mix.ogg"
.\osl-player.exe ports
.\osl-player.exe play song.sc1 --port 0
.\osl-player-gui.exe song.rld
```

With only a filename the command plays the module. Press Enter to stop.
`info` lists the device, instruments and songs. `check` runs the sequencer
without opening any sound device. Its message counts exclude setup and
instrument upload but include releasing active channels on stop.
`osl-player gui [FILE]` opens the desktop interface.

| Option | Meaning |
|---|---|
| `--song N`, `--order N` | Zero-based song and starting order, both initially 0. The window numbers songs from 1 |
| `--loops N` | Stop at the Nth wrap after the final row's remaining ticks. Defaults to one pass |
| `--seconds N` | End the timeline after N seconds, including any time skipped by seeking |
| `--level N` | Playback level from 0 to 127, default 127 |
| `--clock timer` | Follow the module timer, including tempo changes. This is the default |
| `--clock jp` | Use the 70 Hz outdoor game clock |
| `--hz N` | Set a fixed tick rate in Hz for playback, timing checks or audio export |
| `--seek N` | Start playback N seconds into the selected timeline. Fractions are allowed |
| `--engine NAME` | Select `auto`, `adlib`, `mt32`, `soundfont`, `snes` or `midi` |
| `--mt32-control FILE` | MT-32 control ROM |
| `--mt32-pcm FILE` | MT-32 PCM ROM |
| `--mt32-roms DIR` | Find one pair of .ROM files in a folder. Use this option on its own or specify the individual files above |
| `--soundfont FILE` | SF2 file for software playback of Sound Canvas modules |
| `--port N` | Number from `osl-player ports` for live MIDI output |
| `--output FILE`, `-o FILE` | Write .adl, .rld, .sc1, .ogg or .mp3. The destination directory must exist |
| `--overwrite` | Explicitly allow replacing an existing export |

In automatic mode the CLI uses AdLib for FM data and the built-in sampler
for SNES data. For MT-32 and Sound Canvas
it uses the corresponding software synth when given its data, or live MIDI
when a port is requested or the synth data is absent. Export requires the
appropriate software synth.

## Build

Use Rust 1.95 or newer in the crate directory. The default build produces
both applications in `target/release`. The desktop version uses egui, the
system file picker and OpenGL.

```powershell
cargo build --release --locked
.\target\release\osl-player-gui.exe
.\target\release\osl-player.exe info song.adl
.\target\release\osl-player.exe check song.adl --loops 2
.\target\release\osl-player.exe play song.adl
```

Use `cargo build --release --locked --no-default-features --features cli`
for just the command line, software synthesizers and export.

## Library

Disable default features to use the sequencer without audio, windowing or
runtime dependencies. For a crate next to your application's manifest,
add the following dependency.

```toml
[dependencies]
osl-player = { path = "osl-player", default-features = false }
```

For the writer and older song importer, add `features = ["convert"]` to
that dependency. This feature adds no external dependencies. It is included automatically
with the CLI and desktop builds. Call `Module::convert(bytes, Device::Mt32)`
to build an RLD bank in memory. The returned `Conversion` contains `bytes`, `instruments`,
`replaced` and `out_of_range`. Use `Device::AdLib` or
`Device::SoundCanvas` for the other two targets.

Implement `Output` to receive OPL writes or complete MIDI messages. For
`Device::Snes`, implement `load_sample` for the instrument bank and `sample`
for per-channel commands. The unit type `()` discards all output, which
is useful when inspecting timing.

```rust
use osl_player::{Module, Player};

fn inspect(bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let module = Module::parse(bytes)?;
    let mut player = Player::new((), &[module.device()]);
    let bank = player.register(module);
    let voice = player.start(&bank, 0, 0, 127).ok_or("cannot start")?;
    let requested_hz = player.tick();
    println!("{requested_hz} Hz, next row {:?}", player.position(voice));
    player.stop(voice);
    Ok(())
}
```

## Tests

```powershell
cargo test --locked
cargo test --locked --no-default-features
cargo test --locked --no-default-features --features convert
cargo test --locked --test export -- --include-ignored
```

The tests generate their own modules and SoundFont in memory. They cover
command timing, live speed changes, pitch slides, looping, instrument
uploads, all conversion pairs, UI input, settings beside the executable,
sample-accurate seeking, MIDI state, cancellation and output protection.
Only the last command needs FFmpeg for the optional encode/decode test.
The default suite needs no external music, ROMs, audio device or MIDI port.

### Coverage

Install `cargo-llvm-cov` and the Rust `llvm-tools-preview` component, then
run `cargo coverage` from the directory containing this README. The
Cargo alias in `.cargo/config.toml` checks that **each source file** exceeds
90% line coverage. It uses the default feature set, including the GUI.

For an extended run, put FFmpeg on `PATH` and use
`cargo coverage -- --include-ignored`. Two optional environment variables
enable local checks. Set `OSL_TEST_MT32_ROMS` to a directory with one
control and one PCM ROM to render a synthetic patch. Set `OSL_TEST_AUDIO=1`
to open the default output at zero level and check MIDI port selection.
The test sends no data to a MIDI device.

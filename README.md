<p align="center">
  <img src="logo.svg" alt="OSL Player" width="96">
</p>

<h1 align="center">OSL Player</h1>
<h3 align="center">Play, convert and export OSL1 modules and legacy RLD and ALB songs.</h3>

<p align="center">
  <a href="https://github.com/csrednicki/osl-player/releases"><img src="https://img.shields.io/badge/Releases-238636?style=for-the-badge&amp;logo=github&amp;logoColor=white" alt="Releases"></a>
  <a href="#quick-start"><img src="https://img.shields.io/badge/Quick_start-5FE7BE?style=for-the-badge" alt="Quick start"></a>
  <a href="#build"><img src="https://img.shields.io/badge/Build_from_source-2575B8?style=for-the-badge&amp;logo=rust&amp;logoColor=white" alt="Build from source"></a>
  <a href="FORMAT.md"><img src="https://img.shields.io/badge/File_format-27303B?style=for-the-badge&amp;logo=github&amp;logoColor=white" alt="File format"></a>
</p>
<p align="center">
  <img src="https://img.shields.io/badge/Windows-x64_%2B_ARM64-0078D4" alt="Windows x64 and ARM64">
  <img src="https://img.shields.io/badge/Linux-x64_%2B_ARM64-187C67" alt="Linux x64 and ARM64">
  <img src="https://img.shields.io/badge/macOS-Apple_Silicon_%2B_Intel-555555" alt="macOS Apple Silicon and Intel">
  <img src="https://img.shields.io/badge/Rust-1.95%2B-B45327?logo=rust&amp;logoColor=white" alt="Rust 1.95 or newer">
  <img src="https://img.shields.io/badge/Audio-48_kHz_stereo-187C67" alt="48 kHz stereo audio">
  <a href="#license"><img src="https://img.shields.io/badge/License-CC_BY--NC_4.0-555555" alt="License CC BY-NC 4.0"></a>
</p>

<p align="center">
  <img src="window.png" alt="OSL Player playing a Sound Canvas module with the note overview and instrument settings visible" width="718">
</p>

---

**OSL Player** is a music player and converter written in Rust. It reads the
file header and instrument bank to identify the format and choose a playback device.

- **Listen** with AdLib OPL2, Roland MT-32, Sound Canvas or the built-in SNES sampler.
- **Explore a song** in the note overview. Jump to a passage or slow it down without changing pitch.
- **[Convert modules](#save-as)** between ADL, RLD and SC1 while keeping every song and its original timing.
- **[Export audio](#audio-export)** to Ogg Vorbis or MP3 at the speed you choose.
- **[Use the command line](#command-line)** to inspect instruments, check timing or process files in scripts.

---

## Quick start

> [!NOTE]
> Supply your own music files. AdLib and SNES songs play without extra
> files. For MT-32 and Sound Canvas, see the requirements below.

### Desktop

Download the archive for your system from [Releases](https://github.com/csrednicki/osl-player/releases)
or [build from source](#build).

| System | Archive | Start the player |
|---|---|---|
| Windows x64 | `osl-player-release-*-windows-x64.zip` | `osl-player-gui.exe` |
| Windows ARM64 | `osl-player-release-*-windows-arm64.zip` | `osl-player-gui.exe` |
| Linux x64 | `osl-player-release-*-linux-x64.tar.gz` | `./osl-player-gui` |
| Linux ARM64 | `osl-player-release-*-linux-arm64.tar.gz` | `./osl-player-gui` |
| macOS Apple Silicon | `osl-player-release-*-macos-arm64.tar.gz` | `./osl-player-gui` |
| macOS Intel | `osl-player-release-*-macos-x64.tar.gz` | `./osl-player-gui` |

1. Extract the archive into a writable folder. On Linux and macOS, open a terminal in that folder and run the command above. On Windows, double-click the GUI executable.
2. Drag a module onto the window or click **Open file**. Use **Song** to select a track.
3. Check **Playback device**. If the player asks for instrument files, open **Settings** and use **Browse** or paste the paths.
4. Press **Play** or **Space**. Click the note overview to jump to a passage.

The GUI and [CLI](#command-line) run independently and share `config.txt`
when kept in the same folder. The GUI uses OpenGL. The Windows build
includes the C runtime. The Linux builds target Ubuntu 24.04 with ALSA
and an X11 or Wayland desktop. The macOS archives contain standalone
executables without Apple notarization. Only [audio export](#audio-export) needs FFmpeg.

| Instruments | Playback device | What you need |
|---|---|---|
| AdLib | **AdLib · OPL2** | Built-in FM synthesis with [Oplon](https://crates.io/crates/oplon) |
| MT-32 / LAPC-I | **MT-32 · ROM** | Both **MT-32 Control** and **MT-32 PCM** ROM files |
| Sound Canvas / SCC-1 | **Sound Canvas · SF2** | A **SoundFont SF2** file |
| SNES | **SNES · BRR** | Samples embedded in the module |
| MT-32 or Sound Canvas via MIDI | **MIDI output** | A compatible device selected under **MIDI port** |

<details>
<summary><b>Playback controls and keyboard shortcuts</b></summary>

| Key | Action |
|---|---|
| <kbd>Space</kbd> | Play, pause or resume |
| <kbd>Esc</kbd> | Stop and rewind |
| <kbd>←</kbd> / <kbd>→</kbd> | Move back or forward five seconds |
| <kbd>Home</kbd> | Jump to the start |
| <kbd>Ctrl</kbd> + <kbd>O</kbd> | Open a module |
| <kbd>Ctrl</kbd> + <kbd>S</kbd> | Save in the selected format |

The overview shows the notes, channel and instrument counts, orders and
initial timing. The clock follows tempo changes, jumps and repeats. Hover
over the module path to see it in full or click to copy it. Opening another
song during playback starts it if the required files or MIDI port are
available. An unreadable file leaves the current song playing.

**Speed.** Use **Auto** to follow the module timer, **50 Hz** or **60 Hz**
for a fixed rate, or drag the numeric field. You can also type a value such
as `47.5` or `47,5`. The range is 0.001 to 48,000 Hz with three decimal
places. Changing speed preserves the current tick and pitch. Commands that
change the number of ticks per row still work.

**Seeking.** Click the overview or progress bar, or drag to preview a time
and release to jump. Seeking while paused leaves the player paused. You
can also choose a position before pressing **Play**. Software playback
advances the synth silently to restore notes and effects. Long jumps show
progress as a percentage. Live MIDI restores the latest settings and
triggers held keys again.

</details>

<details>
<summary><b>Instrument files and live MIDI</b></summary>

To use software synthesis, select **MT-32 · ROM** or **Sound Canvas · SF2**
under **Playback device**. You can set instrument paths before opening a song.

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

</details>

<details>
<summary><b>Recognized files, embedded SNES samples and older songs</b></summary>

The file picker includes `.scc`, `.lap`, `.alb`, `.sav`, `.sns` and `.med` songs. Some files
with these extensions contain a single patch or an instrument directory.
Choose a song file for playback. In a mixed OSL1 bank the first occupied
slot determines the active device.

**Embedded SNES samples**

When a module uses device 129 (`0x81`), the player selects **SNES · BRR**
automatically. These OSL1 files may use the `.sns` or `.med` extension.
No SoundFont, ROM or MIDI port is needed. A bank can contain samples
without any notes. The window flags a song with no notes and `check`
reports the number of sample triggers.

The [sampler](FORMAT.md#snes-samples) supports eight voices, loops,
envelopes, pitch slides, stereo pan and echo. Pitch calibration and
interpolation are approximate.

**Older songs**

The window and `info` show the detected format. **RLD B4**, **RLD B6**
and **ALB** songs can be opened, dropped, played and converted directly.
The importer also recognizes **RLD B3** and **RLD B5**. Their layouts were
checked against one and two files respectively. Other variants may differ.

Older RLD files can contain MT-32 timbres, FM programs or both. Playback
prefers a populated FM editor bank. When converting, a matching definition
in either bank takes priority over a substitute. The old clock starts at
50 Hz with six ticks per row. An F command changes the row speed. See
[import details and limitations](FORMAT.md#songs-before-osl1) for effects and percussion.

</details>

<details>
<summary><b>Portable settings and config.txt</b></summary>

The window saves the instrument panel visibility and three paths to
`config.txt` **beside the running executable**. It saves when you toggle
the panel, select a file, press Enter, leave an edited field or close
the window. Clear a field to forget its path. The directory
must be writable to save changes. Keep both executables in the same folder
to share the settings. Other entries in the file, including OpenJP options,
are preserved.

The file uses UTF-8. Paths inside the player folder are stored relative to
the executable, so you can move the folder with its instruments. You can keep the instruments in two subfolders.

```ini
osl_soundfont=Sounds/General MIDI.sf2
osl_mt32_control=Roms/MT32_CONTROL.ROM
osl_mt32_pcm=Roms/MT32_PCM.ROM
osl_show_instruments=true
```

The command line reads the same file for playback and export. Explicit
arguments take precedence and use the working directory for relative paths.
Running a console command leaves the settings file unchanged.

</details>

---

## Save as

Select a format next to **Save as…**, then choose a destination. You can
keep listening, seek or load another song while the save runs. **Cancel**
stops the save. The player protects the source and only writes the final
file after the save succeeds.

| Output | What gets saved | Requirements |
|---|---|---|
| **ADL**, **RLD**, **SC1** | All songs with their original timing | No external tools or instrument files |
| **OGG**, **MP3** | The selected song from its starting order at the current speed | A software playback device and [FFmpeg](https://ffmpeg.org/) |

### Module conversion

Choose **ADL** for AdLib, **RLD** for MT-32 or **SC1** for Sound Canvas.
All six directions work. The player preserves patterns, timing, loops,
effects and instrument slot numbers. Older songs are saved as OSL1 with
their row speed, volume and pattern breaks translated for OSL1 playback.

> [!TIP]
> To keep the sound of embedded SNES samples, export audio. Converting
> a SNES module to ADL, RLD or SC1 replaces its BRR samples with synth patches.

<details>
<summary><b>How the converter chooses instruments</b></summary>

If a slot already contains a definition for the chosen device, the player
uses it. Otherwise it picks a similar voice using the program number,
instrument name or synthesis parameters. The result shows the number
of replaced instruments out of all occupied slots. It also reports slots
outside the target's programmable range. Keep the source if you want to
try another conversion. Each output stores a single definition per slot.
The three synthesizers handle drums, polyphony and effects differently,
so an approximation can sound different from the source.

</details>

### Audio export

1. Install FFmpeg with `libvorbis` and `libmp3lame` and make `ffmpeg` available on `PATH`.
2. Select a software synth or the SNES sampler, then choose the song and speed.
3. Pick **OGG** or **MP3** and click **Save as…**.

The player streams 48 kHz stereo audio directly to FFmpeg. Ogg Vorbis uses
quality 5 and MP3 uses VBR quality 2. A temporary file in the destination
folder holds the audio until encoding finishes. Seeking during playback
does not change the export. Rendering works without an audio device.
Live MIDI sends messages to another device and cannot supply audio for export.

---

## Command line

Run these PowerShell commands in the folder containing `osl-player.exe`.
On Linux and macOS, use `./osl-player` and `./osl-player-gui` in a terminal
and replace backslashes in file paths with forward slashes.
Replace `song.adl` with your own module.

```powershell
.\osl-player.exe info song.adl
.\osl-player.exe check song.adl --loops 2
.\osl-player.exe play song.adl --hz 47.5 --seek 12.25
.\osl-player.exe convert song.adl --output song.rld
.\osl-player.exe export song.adl --output song.ogg
```

With only a filename the command plays the module. Press Enter to stop.
`info` lists the device, instruments and songs. `check` runs the sequencer
without opening any sound device. Its message counts exclude setup and
instrument upload but include releasing active channels on stop.
`osl-player gui [FILE]` opens the desktop interface.

<details>
<summary><b>More examples for conversion, software synths and MIDI</b></summary>

```powershell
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

</details>

<details>
<summary><b>Command-line options and defaults</b></summary>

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

</details>

---

## Community

[Report a bug or suggest a feature](https://github.com/csrednicki/osl-player/issues).
For playback problems, include the detected format, the selected device
and what you heard. Include the output of `osl-player info FILE` if possible.

---

## For developers

The desktop and CLI applications share the [sequencer](src/player.rs)
and [audio renderer](src/app/render.rs). See the [format reference](FORMAT.md)
for instrument layouts, pattern commands and older song formats.

### Build

Use **Rust 1.95 or newer**. Install the Visual Studio C++ build tools on
Windows or the Xcode Command Line Tools on macOS. On Ubuntu, use these
commands to install the build dependencies.

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libasound2-dev libwayland-dev libxkbcommon-dev libgl1-mesa-dev
```

From the repository root, build both applications.

```sh
cargo build --release --locked
```

Start `./target/release/osl-player-gui` on Linux or macOS, or
`.\target\release\osl-player-gui.exe` on Windows.
For a CLI-only build with software synthesis and export, use the `cli` feature.

```powershell
cargo build --release --locked --no-default-features --features cli
```

### Desktop releases

Open [Actions → Desktop release](https://github.com/csrednicki/osl-player/actions/workflows/release.yml)
and select **Run workflow**. Choose the branch to build.

- Leave **Publish a GitHub Release** unchecked to download individual archives
  from the run's **Artifacts** section.
- Check it to create a tag using the version in `Cargo.toml` (for example,
  `release-1.0.0`) and publish all six archives together after all builds and tests pass.
  Use a new version for each release.
- Alternatively, pushing a tag such as `release-1.0.0` runs the same build and
  publishes the release if the tag matches `Cargo.toml`.

To package the current platform locally, run `pwsh -File scripts/release.ps1`
with PowerShell 7.4 or newer. The script runs the release tests and packages
both executables with `LICENSE` and `NOTICE.txt` under `target/dist`. On Windows
it also checks for dynamic C runtime dependencies.

### Library

Disable default features to use the sequencer without audio, windowing or
runtime dependencies. For a crate next to your application's manifest,
add the following dependency.

```toml
[dependencies]
osl-player = { path = "osl-player", default-features = false }
```

<details>
<summary><b>Module conversion and sequencer example</b></summary>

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

</details>

### Tests

Pull requests run `cargo llvm-cov` only on Windows x64. Each source file
must reach 90.01% line coverage. The **Desktop release** workflow builds
and tests all six targets across Windows, Linux and macOS.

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

<details>
<summary><b>Coverage and optional hardware checks</b></summary>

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

</details>

<details>
<summary><b>Repository layout</b></summary>

| Path | Contents |
|---|---|
| [`src/format`](src/format) | Legacy song import and module conversion |
| [`src/player.rs`](src/player.rs) | Sequencer, timing and effects |
| [`src/app`](src/app) | Desktop interface, CLI, playback and export |
| [`tests`](tests) | Integration tests and synthetic modules |
| [`FORMAT.md`](FORMAT.md) | OSL1 structures and older song formats |

</details>

---

## License

Copyright © 2026 Cezary Średnicki.

The original OSL Player code and documentation are licensed under
[Creative Commons Attribution-NonCommercial 4.0 International](LICENSE)
(CC BY-NC 4.0). You may share and adapt them for noncommercial purposes.
When sharing, credit the author, link to the license and indicate any changes.

[License summary](https://creativecommons.org/licenses/by-nc/4.0/deed.en)

Third-party components retain their own licenses. See [NOTICE.txt](NOTICE.txt).

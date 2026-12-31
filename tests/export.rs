#![cfg(feature = "cli")]
//! The optional round trip feeds FFmpeg only generated test signals.
mod common;

use common::fixture;
use std::{fs, path::Path, process::Command};

fn player(input: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_osl-player"));
    cmd.arg("export").arg(input);
    cmd
}

fn rejects(cmd: &mut Command, expected: &str) {
    let result = cmd.output().unwrap();
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success(), "unexpected success: {cmd:?}");
    assert!(error.contains(expected), "{error}");
}

// Configuration-dependent cases use a private copy so a developer's real
// config.txt beside the Cargo-built binary cannot affect the result.
fn isolated_player(directory: &Path) -> impl Fn(&Path) -> Command {
    let exe = directory.join(format!("test-player{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_osl-player"), &exe).unwrap();
    move |input| {
        let mut cmd = Command::new(&exe);
        cmd.arg("export").arg(input);
        cmd
    }
}

#[test]
fn export_reads_instrument_paths_beside_the_executable_and_allows_overrides() {
    let bin = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let player = isolated_player(bin.path());
    let file = cwd.path().join("input.osl");
    let out = cwd.path().join("out.ogg");
    fs::write(&file, fixture(4, 1, 0xf001, &[0])).unwrap();
    fs::write(
        cwd.path().join("config.txt"),
        "osl_mt32_control=wrong.rom\n",
    )
    .unwrap();
    let path = bin.path().join("config.txt");
    let paths = "osl_mt32_control=control file.rom\nosl_mt32_pcm=pcm.rom\n";
    fs::write(&path, paths).unwrap();
    let command = || {
        let mut cmd = player(&file);
        cmd.current_dir(cwd.path()).arg("-o").arg(&out);
        cmd
    };
    rejects(
        &mut command(),
        &bin.path().join("control file.rom").to_string_lossy(),
    );
    rejects(
        command().args(["--mt32-control", "custom.rom"]),
        "custom.rom",
    );
    rejects(
        command().args(["--mt32-control", "a.rom", "--mt32-roms", "."]),
        "or individual",
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), paths);
    assert!(!out.exists());
}

#[test]
fn export_requires_a_software_engine_matching_the_bank() {
    let dir = tempfile::tempdir().unwrap();
    let player = isolated_player(dir.path());
    let file = dir.path().join("input.osl");
    let out = dir.path().join("out.ogg");
    for (device, flag, expected) in [
        (4, "--mt32-roms", "control ROM"),
        (8, "--soundfont", "SoundFont"),
    ] {
        fs::write(&file, fixture(device, 1, 0xf001, &[0])).unwrap();
        rejects(player(&file).arg("-o").arg(&out), flag);
        rejects(
            player(&file)
                .arg("--output")
                .arg(&out)
                .arg(flag)
                .arg(if device == 4 { dir.path() } else { &file }),
            expected,
        );
        rejects(
            player(&file)
                .arg("-o")
                .arg(&out)
                .args(["--engine", "adlib"]),
            "cannot play",
        );
        assert!(!out.exists());
    }
}

#[test]
fn exports_protect_the_source_and_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("input.ogg");
    let raw = fixture(2, 1, 0xf001, &[0]);
    fs::write(&file, &raw).unwrap();
    let out = dir.path().join("old file.mp3");
    fs::write(&out, b"keep me").unwrap();
    rejects(&mut player(&file), "--output");
    rejects(player(&file).arg("-o").arg(&out), "already exists");
    rejects(
        player(&file).arg("-o").arg(&file).arg("--overwrite"),
        "input module",
    );
    rejects(
        player(&file).arg("-o").arg(&out).args(["--port", "1"]),
        "live playback",
    );
    rejects(player(&file).args(["--output", "file.wav"]), ".ogg or .mp3");
    rejects(
        player(&file).args(["--engine", "unknown", "-o", "file.ogg"]),
        "expected --engine",
    );
    assert_eq!(fs::read(&out).unwrap(), b"keep me");
    assert_eq!(fs::read(&file).unwrap(), raw);
}

#[test]
fn missing_encoder_leaves_no_partial_file_and_preserves_a_previous_export() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("input.adl");
    fs::write(&file, fixture(2, 1, 0xf001, &[0])).unwrap();
    let out = dir.path().join("previous.ogg");
    fs::write(&out, b"keep").unwrap();
    rejects(
        player(&file)
            .arg("--output")
            .arg(&out)
            .arg("--overwrite")
            .env("PATH", dir.path())
            .current_dir(dir.path()),
        "FFmpeg",
    );
    assert_eq!(fs::read(&out).unwrap(), b"keep");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
#[ignore = "requires FFmpeg with libvorbis and libmp3lame"]
fn ffmpeg_round_trip_decodes_stereo_for_both_formats() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("one tone.adl");
    let mut raw = fixture(2, 1, 0xf001, &[0x80, 60, 1]);
    raw[128..139].copy_from_slice(&[1, 63, 0xf2, 7, 0, 1, 0, 0xf2, 7, 0, 0]);
    fs::write(&input, raw).unwrap();
    for (ext, magic) in [("ogg", &b"OggS"[..]), ("MP3", &b"ID3"[..])] {
        let path = dir.path().join(format!("test stereo à.{ext}"));
        let mut cmd = player(&input);
        if ext == "MP3" {
            fs::write(&path, b"old").unwrap();
            cmd.arg("--overwrite");
        }
        let result = cmd
            .arg("--output")
            .arg(&path)
            .args(["--loops", "30", "--seconds", "1"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(fs::read(&path).unwrap().starts_with(magic));
        let result = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&path)
            .args(["-f", "f32le", "pipe:1"])
            .output()
            .unwrap();
        assert!(result.status.success());
        let samples = result.stdout.as_chunks::<4>().0;
        // Allow decoder priming at the start of an Ogg stream.
        assert!((47_744..=48_000).contains(&(samples.len() / 2)));
        assert!(samples.iter().all(|v| f32::from_le_bytes(*v).is_finite()));
        assert!(samples.iter().any(|v| f32::from_le_bytes(*v).abs() > 0.001));
    }
}

#[test]
fn command_line_conversion_needs_no_encoder_or_synth_and_protects_files() {
    use osl_player::{Device, Module};
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bank.rld");
    let bytes = fixture(4, 1, 0xf001, &[0x80, 60, 1]);
    fs::write(&input, &bytes).unwrap();
    let convert = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_osl-player"));
        cmd.current_dir(dir.path())
            .env("PATH", dir.path())
            .arg("convert")
            .arg(&input);
        cmd
    };
    rejects(&mut convert(), "--output");
    rejects(convert().args(["-o", "audio.mp3"]), ".adl");
    rejects(
        convert().arg("-o").arg(&input).arg("--overwrite"),
        "input module",
    );
    for (ext, device, count) in [
        ("AdL", Device::AdLib, 1),
        ("rld", Device::Mt32, 0),
        ("SC1", Device::SoundCanvas, 1),
    ] {
        let path = dir.path().join(format!("saved bank.{ext}"));
        fs::write(&path, b"preserve").unwrap();
        rejects(convert().arg("-o").arg(&path), "already exists");
        assert_eq!(fs::read(&path).unwrap(), b"preserve");
        let out = convert()
            .arg("-o")
            .arg(&path)
            .arg("--overwrite")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            String::from_utf8_lossy(&out.stdout)
                .contains(&format!("{count} of 1 instruments replaced"))
        );
        let result = Module::parse(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(result.device(), device);
    }
    assert_eq!(fs::read(&input).unwrap(), bytes);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 4);
}

#[test]
fn failed_conversion_does_not_replace_an_existing_module() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("damaged.adl");
    let output = dir.path().join("other.rld");
    fs::write(&input, b"OSL1").unwrap();
    fs::write(&output, b"keep").unwrap();
    rejects(
        player(&input).arg("--overwrite").arg("-o").arg(&output),
        "truncated",
    );
    assert_eq!(fs::read(output).unwrap(), b"keep");
}

#[test]
fn encoder_errors_keep_the_previous_destination_and_remove_temporary_files() {
    // Use a local program that rejects FFmpeg's arguments to exercise a
    // child that actually starts, writes to stderr and exits unsuccessfully.
    let dir = tempfile::tempdir().unwrap();
    let encoder = dir
        .path()
        .join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_osl-player"), &encoder).unwrap();
    let input = dir.path().join("input.sns");
    let mut raw = fixture(0x81, 1, 0xf001, &[0x80, 60, 1]);
    let song = u32::from_le_bytes(raw[72..76].try_into().unwrap()) as usize;
    raw[song..song + 5].copy_from_slice(b"Title");
    fs::write(&input, raw).unwrap();
    let out = dir.path().join("previous.ogg");
    fs::write(&out, b"preserve").unwrap();
    rejects(
        player(&input)
            .arg("-o")
            .arg(&out)
            .arg("--overwrite")
            .current_dir(dir.path())
            .env("PATH", dir.path()),
        "FFmpeg failed",
    );
    assert_eq!(fs::read(&out).unwrap(), b"preserve");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn over_limit_instrument_slots_are_reported_in_the_converted_file_summary() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.adl");
    let mut bytes = fixture(2, 1, 0xf001, &[0]);
    let song = u32::from_le_bytes(bytes[72..76].try_into().unwrap()) as usize + 256;
    bytes.splice(82..82, [0; 256]);
    common::offset(&mut bytes, 72, song);
    common::offset(&mut bytes, song + 336, song + 340);
    common::offset(&mut bytes, 78, 0);
    common::offset(&mut bytes, 78 + 64 * 4, 338);
    bytes[76] = 65;
    fs::write(&input, bytes).unwrap();
    let out = dir.path().join("saved.rld");
    let result = player(&input).arg("-o").arg(&out).output().unwrap();
    let status = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success() && status.contains("1 outside device limits"));
    let file = osl_player::Module::parse(&fs::read(out).unwrap()).unwrap();
    assert_eq!(file.diagnostics().skipped_timbres, 1);
}

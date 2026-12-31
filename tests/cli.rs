#![cfg(feature = "cli")]
//! Exercise the real executable without opening an audio device or MIDI port.
mod common;

use common::{fixture, offset};
use std::{io::Write, process::Command};

struct Input(tempfile::TempPath);

impl Input {
    fn new(raw: &[u8]) -> Self {
        let mut file = tempfile::Builder::new()
            .prefix("osl-player fixture ")
            .suffix(".osl")
            .tempfile()
            .unwrap();
        file.write_all(raw).unwrap();
        Self(file.into_temp_path())
    }

    fn run(&self, action: &str, options: &[&str], success: bool) -> (String, String) {
        let result = Command::new(env!("CARGO_BIN_EXE_osl-player"))
            .arg(action)
            .arg(&self.0)
            .args(options)
            .output()
            .unwrap();
        let stdout = String::from_utf8(result.stdout).unwrap();
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.success(), success, "{stdout}\n{stderr}");
        (stdout, stderr)
    }
}

#[test]
fn loop_count_includes_the_intro_only_on_the_first_pass() {
    for device in [4, 8] {
        let raw = common::sequence(device, 1, &[(0xf001, &[0]), (0xf002, &[0, 0])], &[0, 1], 1);
        let input = Input::new(&raw);
        for (passes, expected) in [("1", "9 ticks, 0.180 s"), ("2", "15 ticks, 0.300 s")] {
            let (out, errors) = input.run("check", &["--loops", passes], true);
            assert!(errors.is_empty(), "{errors}");
            assert!(out.contains(expected), "{out}");
        }
    }
}

#[test]
fn executable_checks_fm_and_midi_without_live_outputs() {
    let fm = Input::new(&fixture(2, 1, 0xf001, &[0x80, 60, 1]));
    let (info, _) = fm.run("info", &[], true);
    assert!(info.contains("AdLib") && info.contains("50 Hz") && !info.contains("OPL writes"));
    let (result, errors) = fm.run(
        "check",
        &[
            "--song", "0", "--order", "0", "--loops", "2", "--level", "50", "--clock", "timer",
        ],
        true,
    );
    assert!(errors.is_empty(), "{errors}");
    assert!(
        result.contains("6 ticks, 0.120 s, 32 OPL writes, 0 MIDI messages"),
        "{result}"
    );
    let (out, _) = fm.run(
        "check",
        &["--loops", "200", "--seconds", "1", "--clock", "jp"],
        true,
    );
    assert!(out.contains("1.000 s"), "{out}");
    let midi = Input::new(&fixture(8, 1, 0xf001, &[0x80, 60, 1]));
    let (out, _) = midi.run("check", &[], true);
    assert!(
        out.contains("SoundCanvas") && out.contains("0 OPL writes, 8 MIDI messages"),
        "{out}"
    );
    let help = Command::new(env!("CARGO_BIN_EXE_osl-player"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("--clock jp")
    );
}

#[test]
fn cli_reports_diagnostics_and_rejects_bad_selections() {
    let mut raw = fixture(4, 1, 0xf001, &[0x80, 60, 255]);
    offset(&mut raw, 82 + 42, 243);
    let input = Input::new(&raw);
    let (_, msg) = input.run("check", &[], true);
    assert!(
        msg.contains("missing instrument")
            && msg.contains("above 127")
            && msg.contains("uploads skipped"),
        "{msg}"
    );
    for (flag, value, expected) in [
        ("--song", "1", "song index"),
        ("--order", "1", "order position"),
        ("--clock", "50", "expected --clock"),
        ("--port", "1", "live playback"),
    ] {
        let (_, errors) = input.run("check", &[flag, value], false);
        assert!(errors.contains(expected), "{errors}");
    }
    offset(&mut raw, 78, 0);
    let silent = Input::new(&raw);
    let (out, err) = silent.run("check", &[], true);
    assert!(out.contains("0 OPL writes, 0 MIDI messages"));
    assert!(err.contains("No instruments assigned"));
    let unknown = Input::new(&fixture(130, 1, 0xf001, &[0]));
    let (_, err) = unknown.run("check", &[], false);
    assert!(err.contains("unsupported instrument device 130"));
    let bad = Input::new(b"OSL1");
    let (_, err) = bad.run("info", &[], false);
    assert!(err.contains("truncated record at file offset"));
}

#[test]
fn no_arguments_shows_help_and_invalid_play_requests_fail_before_io() {
    let help = Command::new(env!("CARGO_BIN_EXE_osl-player"))
        .output()
        .unwrap();
    assert!(help.status.success());
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("osl-player ports")
    );
    let fm = Input::new(&fixture(2, 1, 0xf001, &[0]));
    let (_, msg) = fm.run("play", &["--port", "65535"], false);
    assert!(msg.contains("AdLib uses audio"), "{msg}");
    let (_, msg) = fm.run("check", &["--unknown", "1"], false);
    assert!(msg.contains("unknown option"), "{msg}");
    let mut raw = fixture(4, 1, 0xf001, &[0]);
    offset(&mut raw, 78, 0);
    let silent = Input::new(&raw);
    let (_, msg) = silent.run("play", &["--port", "65535"], false);
    assert!(msg.contains("empty instrument bank"), "{msg}");
}

#[test]
fn fixed_clock_controls_playback_duration_and_seek_stays_on_the_timeline() {
    let input = Input::new(&fixture(2, 1, 0xf001, &[0x40, 15, 80]));
    for (hz, duration) in [("50", "0.060"), ("60", "0.050"), ("37,5", "0.080")] {
        let (output, _) = input.run("check", &["--hz", hz], true);
        assert!(
            output.contains(&format!("3 ticks, {duration} s")),
            "{output}"
        );
    }
    let (_, error) = input.run("play", &["--seek", "1.5"], false);
    assert!(error.contains("past the end"), "{error}");
    let (_, error) = input.run("check", &["--hz", "-10"], false);
    assert!(error.contains("frequency"), "{error}");
}

#[test]
fn instrument_files_directories_and_text_have_specific_messages() {
    let dir = tempfile::tempdir().unwrap();
    let mut index = vec![0; 64];
    index[26] = 4;
    index[32 + 20..32 + 22].fill(0xff);
    index[32 + 26] = 4;
    for (name, data, expected) in [
        ("raw.lap", vec![0; 244], "individual instrument"),
        ("raw.adl", vec![0; 16], "individual instrument"),
        ("raw.scc", vec![0; 128], "individual instrument"),
        ("directory.lap", index, "instrument directory"),
        ("note.rld", b"This is some text".to_vec(), "plain text"),
        ("unknown.rld", vec![1, 2, 3], "B6 and OSL1"),
    ] {
        let file = dir.path().join(name);
        std::fs::write(&file, data).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_osl-player"))
            .arg("info")
            .arg(&file)
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(expected));
    }
}

#[cfg(feature = "gui")]
#[test]
fn desktop_binary_accepts_help_without_requiring_a_display() {
    let help = Command::new(env!("CARGO_BIN_EXE_osl-player-gui"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("--hz"));
}

#[test]
fn sample_cli_uses_native_commands_and_refuses_incompatible_hardware() {
    let mut bytes = fixture(0x81, 1, 0xf002, &[0x80, 60, 1, 0x40, 9, 2]);
    bytes[40..44].fill(0);
    let sample = Input::new(&bytes);
    let (out, _) = sample.run("check", &["--engine", "snes"], true);
    assert!(out.contains("5 ticks") && out.contains("1 SNES sample triggers"));
    for (device, expected) in [("--port", "embedded samples"), ("--engine", "cannot play")] {
        let value = if device == "--port" { "0" } else { "midi" };
        let (_, err) = sample.run("play", &[device, value], false);
        assert!(err.contains(expected), "{err}");
    }
}

#[test]
fn local_audio_smoke_test_when_enabled_uses_zero_level_and_never_opens_midi() {
    if std::env::var_os("OSL_TEST_AUDIO").is_none() {
        return;
    }
    let input = Input::new(&fixture(0x81, 1, 0xf001, &[0x80, 60, 1]));
    input.run("play", &["--level", "0", "--seek", "0.01"], true);
    let ports = Command::new(env!("CARGO_BIN_EXE_osl-player"))
        .arg("ports")
        .output()
        .unwrap();
    assert!(ports.status.success());
    let midi = Input::new(&fixture(8, 1, 0xf001, &[0]));
    let (_, problem) = midi.run("play", &["--port", &usize::MAX.to_string()], false);
    assert!(problem.contains("invalid MIDI port"));
}

#![cfg(feature = "convert")]
//! Synthetic old headers and a single held test tone. No archive is needed.
use osl_player::{Device, Module, Output, Player};

fn word(bytes: &mut [u8], at: usize, n: usize) {
    bytes[at..at + 2].copy_from_slice(&(n as u16).to_le_bytes());
}

fn pointer(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

fn legacy(kind: u8, with_editor: bool) -> Vec<u8> {
    let tracks = if matches!(kind, 0xb6 | 0x20) {
        280
    } else {
        216
    };
    let table = match kind {
        0xb3 | 0xb4 => 280,
        0xb5 => 2328,
        0xb6 => 2392,
        0x20 => 360,
        _ => unreachable!(),
    };
    let stream = table
        + match kind {
            0xb3 => 0,
            0x20 => 16,
            _ => 512,
        };
    let mut raw = vec![0; stream];
    raw[..3].copy_from_slice(&[kind, if kind == 0x20 { 0xad } else { 0x9a }, 1]);
    raw[3..9].copy_from_slice(b"Signal");
    raw[152..154].copy_from_slice(&[1, 48]);
    raw[tracks] = 4;
    if kind == 0x20 {
        raw[282..284].copy_from_slice(&[1, 1]);
        // A stale instrument after the count must not affect table sizes.
        raw[156..158].copy_from_slice(&[1, 64]);
    }
    for i in 0..64 {
        // Old F05 changes speed, C40 overrides the default volume,
        // Exx has no effect, D00 ends the pattern on this row.
        let cell: [u8; 4] = match i {
            0 => [0, 0, 15, 5],
            1 => [60, 1, 0, 0],
            2 => [0, 0, 12, 64],
            3 => [0, 0, 14, 0],
            4 => [0, 0, 13, 0],
            _ => [0; 4],
        };
        match kind {
            0xb3 => {
                raw.extend([cell[0], 0, 0, 0, cell[1], cell[2], cell[3]]);
                raw.extend([0; 21]);
            }
            0x20 if i <= 4 => {
                raw.extend(0x8000u16.to_le_bytes());
                raw.extend(cell);
            }
            _ if i == 1 => {
                raw.extend(0x8000u16.to_le_bytes());
                raw.extend(&cell[..2]);
            }
            _ if i <= 4 => {
                raw.extend(0x4000u16.to_le_bytes());
                raw.extend(&cell[2..]);
            }
            _ => raw.extend([0; 2]),
        }
    }
    if kind != 0xb3 {
        let paragraphs = (raw.len() - table).div_ceil(16);
        raw.resize(table + 16 * paragraphs, 0);
        word(&mut raw, table, (stream - table) / 16);
        word(&mut raw, table + 2, paragraphs);
    }
    if kind != 0x20 {
        let mut block = [0; 256];
        block[..8].copy_from_slice(&[2, 0, 24, 50, 24, 0, 1, 0]);
        block[8..18].copy_from_slice(b"Flute     ");
        block[18..22].copy_from_slice(&[0, 0, 1, 0]);
        block[253] = 42;
        raw.extend(block);
    }
    if kind == 0x20 || with_editor {
        let mut editor = vec![0; if kind == 0x20 { 64 } else { 2048 }];
        editor[..10].copy_from_slice(b"FLUTE     ");
        for at in [10, 23] {
            editor[at..at + 13].copy_from_slice(&[0, 1, 5, 15, 13, 1, 5, 3, 44, 0, 0, 1, 1]);
        }
        editor[36..38].copy_from_slice(&[1, 2]);
        raw.extend(editor);
    }
    raw
}

#[derive(Default)]
struct Messages(Vec<Vec<u8>>);
impl Output for Messages {
    fn midi(&mut self, _: Device, data: &[u8]) {
        self.0.push(data.to_vec());
    }
}

#[test]
fn old_directories_keep_instruments_titles_and_tick_semantics() {
    for (kind, name) in [
        (0xb3, "RLD B3"),
        (0xb4, "RLD B4"),
        (0xb5, "RLD B5"),
        (0xb6, "RLD B6"),
    ] {
        let raw = legacy(kind, false);
        assert_eq!(Module::legacy_format(&raw), Some(name));
        let module = Module::parse(&raw).unwrap();
        assert_eq!(module.title(), "Signal");
        assert_eq!(module.device(), Device::Mt32);
        assert_eq!(module.instruments(), 1);
        let song = &module.songs()[0];
        assert_eq!(
            (song.channels(), song.patterns(), song.orders(), song.rows()),
            (4, 1, 1, 5)
        );
        assert_eq!((song.initial_rate(), song.ticks_per_row()), (50, 6));
        let mut player = Player::new(Messages::default(), &[module.device()]);
        let bank = player.register(module);
        let voice = player.start(&bank, 0, 0, 127).unwrap();
        player.output_mut().0.clear();
        for _ in 0..21 {
            assert_eq!(player.tick(), 50);
        }
        let pos = player.position(voice).unwrap();
        assert_eq!((pos.speed, pos.wraps), (5, 1));
        let messages = &player.output().0;
        assert!(messages.contains(&vec![0x90, 60, 127]));
        assert!(messages.contains(&vec![0xb0, 7, 94]));
        assert!(messages.contains(&vec![0xb0, 7, 125]));
        for device in [Device::AdLib, Device::SoundCanvas, Device::Mt32] {
            let result = Module::convert(&raw, device).unwrap();
            assert_eq!(result.replaced, usize::from(device != Device::Mt32));
            assert_eq!(&result.bytes[..4], b"OSL1");
            let saved = Module::parse(&result.bytes).unwrap();
            assert_eq!(saved.device(), device);
            assert_eq!(saved.songs(), Module::parse(&raw).unwrap().songs());
            if device == Device::Mt32 {
                let p = pointer(&result.bytes, 78);
                assert_eq!(&result.bytes[p + 10..p + 20], b"Flute     ");
                assert_eq!(
                    &result.bytes[p + 46..p + 58],
                    &[2, 0, 24, 50, 24, 0, 1, 0, 0, 0, 1, 0]
                );
                assert_eq!(result.bytes[p + 46 + 243], 42);
            }
        }
    }
}

#[test]
fn choose_the_requested_device_when_both_old_banks_are_present() {
    let raw = legacy(0xb4, true);
    assert_eq!(Module::parse(&raw).unwrap().device(), Device::AdLib);
    for device in [Device::Mt32, Device::AdLib] {
        let out = Module::convert(&raw, device).unwrap();
        assert_eq!(out.replaced, 0);
        let at = pointer(&out.bytes, 78) + 46;
        if device == Device::AdLib {
            assert_eq!(
                &out.bytes[at..at + 11],
                &[0x31, 19, 0xf5, 0x23, 1, 0x31, 19, 0xf5, 0x23, 2, 10]
            );
        } else {
            assert_eq!(out.bytes[at + 243], 42);
        }
    }
    let mut blank = raw;
    let bank = blank.len() - 2048;
    blank[bank..].fill(b' ');
    assert_eq!(Module::parse(&blank).unwrap().device(), Device::Mt32);
}

#[test]
fn album_masks_leave_room_for_the_last_five_channels() {
    let raw = legacy(0x20, true);
    let module = Module::parse(&raw).unwrap();
    assert_eq!(module.device(), Device::AdLib);
    assert_eq!(module.instruments(), 1);
    assert_eq!(module.songs()[0].channels(), 9);
    assert_eq!(module.songs()[0].rows(), 5);
    let out = Module::convert(&raw, Device::SoundCanvas).unwrap();
    assert_eq!(out.replaced, 1);
    assert_eq!(Module::parse(&out.bytes).unwrap().songs(), module.songs());
}

#[test]
fn invalid_legacy_counts_boundaries_and_partial_records_fail_cleanly() {
    let mut raw = legacy(0xb6, false);
    for end in [0, 2, 3, 24, 151, 280, 300, 2392, 2904, raw.len() - 1] {
        assert!(Module::parse(&raw[..end]).is_err());
    }
    for (at, value) in [
        (152, 2),
        (280, 0),
        (280, 9),
        (24, 255),
        (2392, 0),
        (2394, 32),
    ] {
        let original = raw[at];
        raw[at] = value;
        assert!(Module::parse(&raw).is_err());
        raw[at] = original;
    }
    let mut album = legacy(0x20, true);
    album[282] = 33;
    assert!(Module::parse(&album).is_err());
    let mut partial = legacy(0xb4, true);
    partial.pop();
    assert!(Module::convert(&partial, Device::Mt32).is_err());
}

#[cfg(feature = "cli")]
#[test]
fn a_pre_osl_file_works_with_the_cli() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.rld");
    std::fs::write(&path, legacy(0xb6, false)).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_osl-player"))
        .arg("check")
        .arg(path)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success());
    assert!(text.contains("RLD B6") && text.contains("25 ticks, 0.500 s"));
}

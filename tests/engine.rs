mod common;
use common::{fixture, offset};
use osl_player::{Device, Module, Output, Player};

#[derive(Default)]
struct Log {
    writes: Vec<(u8, u8)>,
    messages: Vec<Vec<u8>>,
}

impl Output for Log {
    fn opl(&mut self, r: u8, v: u8) {
        self.writes.push((r, v));
    }
    fn midi(&mut self, _: Device, m: &[u8]) {
        self.messages.push(m.to_vec());
    }
}

fn start(bytes: &[u8]) -> (Player<Log>, osl_player::Handle) {
    let m = Module::parse(bytes).unwrap();
    let mut p = Player::new(Log::default(), &[m.device()]);
    let b = p.register(m);
    let h = p.start(&b, 0, 0, 127).unwrap();
    *p.output_mut() = Log::default();
    (p, h)
}

#[test]
fn midi_intro_plays_once_and_the_repeat_keeps_all_continuation_ticks() {
    let intro = [0x40, 5, 0]; // Center the pan once.
    let section = [0x80, 60, 1, 0x40, 11, 1]; // Trigger, then jump back to order 1.
    for device in [4, 8] {
        let raw = common::sequence(
            device,
            1,
            &[(0xf001, &intro), (0xf002, &section)],
            &[0, 1],
            0,
        );
        let (mut player, handle) = start(&raw);
        let mut attacks = Vec::new();
        let mut pans = Vec::new();
        for tick in 0..15 {
            assert_eq!(player.tick(), 50);
            for message in player.output_mut().messages.drain(..) {
                match message.as_slice() {
                    [0x90, 60, 127] => attacks.push(tick),
                    [0xb0, 10, 64] => pans.push(tick),
                    _ => {}
                }
            }
            if tick == 8 || tick == 14 {
                let pos = player.position(handle).unwrap();
                assert_eq!((pos.order, pos.row, pos.tick, pos.speed), (1, 0, 2, 3));
                assert_eq!(pos.wraps, if tick == 8 { 1 } else { 2 });
            }
        }
        assert_eq!(pans, [0]);
        assert_eq!(attacks, [3, 9]);
    }
}

#[test]
fn formats_agree_on_single_cell_and_clock() {
    let mut unpacked = [0; 128];
    unpacked[..7].copy_from_slice(&[60, 0, 0, 0, 1, 12, 100]);
    let cases = [
        fixture(2, 1, 0x0001, &unpacked),
        fixture(2, 1, 0x8001, &[0, 0, 0, 0xc0, 60, 0, 0, 0, 1, 12, 100, 0]),
        fixture(2, 1, 0xe001, &[0xc0, 60, 0, 0, 0, 1, 12, 100]),
        fixture(2, 1, 0xf001, &[0xc0, 60, 1, 12, 100]),
    ];
    let mut reference = None;
    for bytes in &cases {
        let m = Module::parse(bytes).unwrap();
        assert_eq!(m.device(), Device::AdLib);
        assert_eq!(m.songs()[0].rows(), 1);
        let (mut player, h) = start(bytes);
        assert_eq!(player.tick(), 50);
        let pos = player.position(h).unwrap();
        assert_eq!((pos.row, pos.wraps, pos.speed), (0, 1, 3));
        assert_eq!(player.output().writes.len(), 15);
        assert_eq!(player.output().writes.last(), Some(&(0x43, 14)));
        player.stop(h);
        assert!(player.position(h).is_none());
        assert_eq!(player.output().writes.last().unwrap().1 & 0x20, 0);
        let writes = &player.output().writes;
        assert_eq!(reference.get_or_insert_with(|| writes.clone()), writes);
    }
}

#[test]
fn multibyte_row_masks_use_little_endian_words_and_high_pairs_first() {
    let bytes = fixture(2, 5, 0xf002, &[0x80, 0x40, 9, 2, 60, 1, 0, 0x40, 14, 0]);
    let (mut player, h) = start(&bytes);
    player.tick();
    assert!(
        player
            .output()
            .writes
            .iter()
            .any(|&(r, v)| r == 0xb0 && v & 32 != 0)
    );
    assert_eq!(player.position(h).unwrap().speed, 2);
    player.tick();
    assert_eq!(player.position(h).unwrap().tick, 1);
    player.tick();
    assert!(player.position(h).is_none());
}

#[test]
fn sound_canvas_sends_control_before_the_chord_and_packs_valid_checksums() {
    let bytes = fixture(8, 1, 0xe002, &[0xc0, 60, 64, 0, 0, 1, 12, 100, 0x40, 14, 0]);
    let (mut player, h) = start(&bytes);
    player.tick();
    let messages = &player.output().messages;
    let sys = &messages[0];
    assert_eq!(sys[0], 0xf0);
    assert_eq!(sys.last(), Some(&0xf7));
    assert_eq!(
        sys[5..sys.len() - 1]
            .iter()
            .copied()
            .fold(0u8, u8::wrapping_add)
            & 127,
        0
    );
    assert_eq!(messages[3], [0xb0, 7, 98]);
    assert_eq!(messages[4], [0xe0, 0, 64]);
    assert_eq!(messages[5], [0xb0, 123, 0]);
    assert_eq!(messages.iter().filter(|m| m[0] == 0x90).count(), 2);
    for _ in 0..3 {
        player.tick();
    }
    assert!(player.position(h).is_none());
}

#[test]
fn mt32_programming_uses_patch_common_and_four_partials() {
    let m = Module::parse(&fixture(4, 1, 0xf001, &[0])).unwrap();
    let mut player = Player::new(Log::default(), &[Device::Mt32]);
    player.output_mut().messages.clear();
    let _ = player.register(m);
    let lengths: Vec<_> = player.output().messages.iter().map(Vec::len).collect();
    assert_eq!(lengths, [18, 14, 68, 68, 68, 68]);
}

#[test]
fn timer_commands_and_repeat_boundaries_do_not_skip_rows() {
    let (mut player, h) = start(&fixture(2, 1, 0xf002, &[0x40, 15, 78, 0x40, 11, 0]));
    assert_eq!(player.tick(), 78);
    assert_eq!(player.position(h).unwrap().row, 1);
    for _ in 0..3 {
        player.tick();
    }
    let p = player.position(h).unwrap();
    assert_eq!((p.order, p.row, p.tick, p.wraps), (0, 0, 0, 1));
}

#[test]
fn shared_pool_releases_channels_and_reuses_the_lowest_slot() {
    let m = Module::parse(&fixture(2, 16, 0xf001, &[0; 4])).unwrap();
    let mut player = Player::new((), &[]);
    let bank = player.register(m);
    assert!(player.start(&bank, 0, 1, 127).is_none());
    assert!(player.start(&bank, 1, 0, 127).is_none());
    let a = player.start(&bank, 0, 0, 127).unwrap();
    let b = player.start(&bank, 0, 0, 127).unwrap();
    assert!(player.start(&bank, 0, 0, 127).is_none());
    player.stop(a);
    assert_eq!(player.start(&bank, 0, 0, 127), Some(a));
    assert!(player.position(b).is_some());
}

#[test]
fn input_bounds_are_checked_before_playback() {
    let valid = fixture(2, 1, 0xf001, &[0x80, 60, 1]);
    for end in 0..valid.len() {
        assert!(Module::parse(&valid[..end]).is_err());
    }
    for p in [72, 78, valid.len() - 13] {
        let mut bad = valid.clone();
        offset(&mut bad, p, u32::MAX as usize);
        assert!(Module::parse(&bad).is_err());
    }
    for invalid in [
        fixture(2, 0, 0xf001, &[0]),
        fixture(2, 17, 0xf001, &[0; 5]),
        fixture(2, 1, 0xf000, &[]),
        fixture(2, 1, 0xf001, &[0xc0, 60, 1, 12]),
    ] {
        assert!(Module::parse(&invalid).is_err());
    }
}

#[test]
fn early_truncated_block_never_reads_across_the_record_boundary() {
    let mut body = vec![0; 64 * 4 - 2];
    // Seven short controller events occupy fourteen bytes. The last row
    // has only half a mask, leaving an aligned legacy record.
    body[3] = 0x55;
    body[2] = 0x54;
    body.splice(4..4, [0; 14]);
    let mut raw = fixture(2, 7, 0x8040, &body);
    raw.extend([0xff; 64]);
    let module = Module::parse(&raw).unwrap();
    assert_eq!(module.incomplete_rows(), 1);
    assert_eq!(module.songs()[0].rows(), 64);
}

#[test]
fn empty_instrument_directory_leaves_even_tempo_commands_unrouted() {
    let mut raw = fixture(4, 1, 0xf002, &[0xc0, 60, 1, 15, 99, 0x40, 14, 0]);
    offset(&mut raw, 78, 0);
    let module = Module::parse(&raw).unwrap();
    assert_eq!(module.device(), Device::Mt32);
    assert_eq!(module.instruments(), 0);
    let (mut player, h) = start(&raw);
    for _ in 0..6 {
        assert_eq!(player.tick(), 50);
    }
    assert_eq!(player.position(h).unwrap().wraps, 1);
    player.stop(h);
    assert!(player.output().messages.is_empty());
}

#[test]
fn tracker_masks_row_and_tick_indices_but_preserves_device_commands() {
    for effect in [6, 0x26, 0x46, 0x66] {
        let (mut player, _) = start(&fixture(4, 1, 0xf001, &[0x40, effect, 0]));
        player.tick();
        assert_eq!(player.output().messages[0], [0xb0, 123, 0]);
    }
    for effect in [1, 0x61] {
        let (mut player, _) = start(&fixture(4, 1, 0xf001, &[0x40, effect, 1]));
        player.tick();
        player.tick();
        assert_eq!(player.output().messages.last().unwrap(), &[0xe0, 20, 0]);
    }
    let (mut player, _) = start(&fixture(8, 1, 0xf001, &[0x40, 0x80, 52]));
    player.tick();
    assert_eq!(player.output().messages[0], [0xb0, 91, 52]);
}

#[test]
fn sound_canvas_resets_one_part_or_the_whole_group() {
    for (command, parts, per_part) in [(25, 8, 9), (26, 1, 9), (27, 1, 32), (28, 8, 32)] {
        let (mut player, _) = start(&fixture(8, 1, 0xf001, &[0x40, 0x80 | command, 0]));
        player.tick();
        let data = &player.output().messages;
        assert_eq!(data.len(), per_part * parts + 1);
        for i in 0..parts {
            let first = &data[i * per_part];
            assert_eq!(first[0], 0xb0 | i as u8);
            assert_eq!(first[1], if per_part == 9 { 91 } else { 99 });
        }
        assert_eq!(data.last().unwrap(), &[0xb0, 7, 0]);
    }
}

#[test]
fn channels_past_the_midi_limit_do_not_overwrite_another_song() {
    let mut player = Player::new(Log::default(), &[Device::Mt32]);
    let first = player.register(Module::parse(&fixture(4, 16, 0xf001, &[0; 4])).unwrap());
    let second = player.register(Module::parse(&fixture(4, 1, 0xf001, &[0x80, 60, 1])).unwrap());
    player.start(&first, 0, 0, 127).unwrap();
    let h = player.start(&second, 0, 0, 127).unwrap();
    player.output_mut().messages.clear();
    player.tick();
    player.stop(h);
    let messages = &player.output().messages;
    assert_eq!(messages.len(), 16);
    for (channel, m) in messages.iter().enumerate() {
        assert_eq!(m, &[0xb0 | channel as u8, 7, 0]);
    }
}

#[test]
fn isolated_opl_keys_keep_the_measured_register_boundaries() {
    for (key, low, control) in [
        (1, 67, 1),
        (12, 87, 1),
        (107, 138, 30),
        (108, 10, 63),
        (127, 232, 26),
    ] {
        let (mut player, _) = start(&fixture(2, 1, 0xf001, &[0x80, key, 1]));
        player.tick();
        let w = &player.output().writes;
        assert!(
            w.ends_with(&[
                (0xa0, low),
                (0xb0, control),
                (0xb0, control | 0x20),
                (0x43, 1)
            ]),
            "key {key}"
        );
    }
}

#[test]
fn jump_to_the_order_count_obeys_the_restart_marker() {
    let (mut player, h) = start(&fixture(2, 1, 0xf002, &[0x40, 11, 1, 0]));
    player.tick();
    let pos = player.position(h).unwrap();
    assert_eq!((pos.order, pos.row, pos.wraps), (0, 0, 1));

    let mut raw = fixture(2, 1, 0xf002, &[0x40, 11, 1, 0]);
    let song = u32::from_le_bytes(raw[72..76].try_into().unwrap()) as usize;
    raw[song + 16..song + 18].fill(0xff);
    let (mut player, h) = start(&raw);
    player.tick();
    assert!(player.position(h).is_none());
}

#[test]
fn simultaneous_songs_use_levels_of_assigned_channels() {
    let mut raw = fixture(4, 1, 0xf001, &[0x80, 60, 1]);
    let song = u32::from_le_bytes(raw[72..76].try_into().unwrap()) as usize;
    raw[song + 23] = 64;
    let mut player = Player::new(Log::default(), &[Device::Mt32]);
    let bank = player.register(Module::parse(&raw).unwrap());
    player.start(&bank, 0, 0, 127).unwrap();
    player.start(&bank, 0, 0, 127).unwrap();
    player.output_mut().messages.clear();
    player.tick();
    let data = &player.output().messages;
    assert!(data.iter().any(|m| m == &[0xb0, 7, 125]));
    assert!(data.iter().any(|m| m == &[0xb1, 7, 62]));
}

#[test]
fn diagnostics_report_bad_programs_without_sending_midi_status_as_data() {
    let raw = fixture(4, 1, 0xf001, &[0x80, 240, 255]);
    let module = Module::parse(&raw).unwrap();
    let issues = module.diagnostics();
    assert_eq!(
        (issues.missing_instruments, issues.invalid_programs),
        (1, 1)
    );
    let (mut player, _) = start(&raw);
    player.tick();
    for message in &player.output().messages {
        assert!((0x80..0xf0).contains(&message[0]));
        assert!(message[1..].iter().all(|&b| b < 128));
    }
}

#[test]
fn truncated_timbre_is_never_uploaded() {
    let mut raw = fixture(4, 1, 0xf001, &[0]);
    offset(&mut raw, 82 + 42, 243);
    let module = Module::parse(&raw).unwrap();
    assert_eq!(module.diagnostics().skipped_timbres, 1);
    let mut player = Player::new(Log::default(), &[Device::Mt32]);
    player.output_mut().messages.clear();
    player.register(module);
    assert!(player.output().messages.is_empty());
}

#[test]
fn sound_canvas_ignores_undefined_extensions() {
    for command in [0x9d, 0xff] {
        let (mut player, _) = start(&fixture(8, 1, 0xf001, &[0x40, command, 0]));
        for _ in 0..3 {
            player.tick();
        }
        // Only the channel's initial volume, with no reset or SysEx.
        assert_eq!(player.output().messages, [[0xb0, 7, 0]]);
    }
}

#[test]
fn invalid_header_and_record_lengths_name_the_damaged_field() {
    let source = fixture(2, 1, 0xf001, &[0]);
    let song = u32::from_le_bytes(source[72..76].try_into().unwrap()) as usize;
    for (p, change, reason) in [
        (0, 0, "version"),
        (6, 1, "relocated"),
        (38, 0, "song count"),
        (77, 2, "directory too large"),
        (82, 41, "short instrument header"),
        (82 + 42, 17, "instrument size"),
        (song + 16, 1, "restart position"),
        (song + 20, 0, "order or pattern count"),
        (song + 80, 1, "missing pattern"),
    ] {
        let mut bytes = source.clone();
        bytes[p] = change;
        let error = Module::parse(&bytes).unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
    }
}

#[test]
fn directory_hint_and_instrument_data_do_not_leak_between_players() {
    let raw = fixture(2, 1, 0xf001, &[0x80, 60, 1]);
    let module = Module::parse(&raw).unwrap();
    let mut audible = Player::new(
        Log::default(),
        &[Device::AdLib, Device::AdLib, Device::Other(130)],
    );
    assert_eq!(audible.output().writes.len(), 256);
    let bank = audible.register(module);
    let mut muted = Player::new(Log::default(), &[]);
    let a = audible.start(&bank, 0, 0, 84).unwrap();
    let b = muted.start(&bank, 0, 0, 84).unwrap();
    assert_eq!(
        osl_player::Handle::from_index(u16::from(a.index())),
        Some(a)
    );
    assert!(osl_player::Handle::from_index(16).is_none());
    assert_eq!(audible.level(a), Some(84));
    audible.tick();
    muted.tick();
    assert!(muted.output().writes.is_empty());
    assert!(audible.output().writes.len() > 256);
    assert_eq!(audible.position(a), muted.position(b));
    audible.stop(a);
    assert_eq!(audible.level(a), None);
    assert!(muted.position(b).is_some());
}

#[test]
fn adlib_limits_chords_to_nine_voices_and_releases_every_oscillator() {
    let mut row = vec![0xff];
    for _ in 0..4 {
        row.extend([60, 64, 67, 72, 1, 0, 0]);
    }
    let raw = fixture(2, 4, 0xe001, &row);
    let (mut player, h) = start(&raw);
    player.tick();
    let writes = &player.output().writes;
    assert_eq!(writes.len(), 9 * 15);
    assert_eq!(
        writes
            .iter()
            .filter(|(r, v)| (0xb0..=0xb8).contains(r) && v & 0x20 != 0)
            .count(),
        9
    );
    player.output_mut().writes.clear();
    player.stop(h);
    let cuts = &player.output().writes;
    assert_eq!(cuts.len(), 9);
    for (i, &(r, v)) in cuts.iter().enumerate() {
        assert_eq!(r, 0xb0 + i as u8);
        assert_eq!(v & 0x20, 0);
    }
}

#[test]
fn truncated_final_event_keeps_previous_complete_events_on_the_same_row() {
    let mut cells = vec![0; 63 * 4];
    cells.extend(0xaaa80000u32.to_le_bytes()); // seven short events
    for _ in 0..6 {
        cells.extend([60, 1]);
    }
    let mut raw = fixture(2, 7, 0x8040, &cells);
    raw.extend([60, 1]); // belongs to a different record
    assert_eq!(Module::parse(&raw).unwrap().incomplete_rows(), 1);
    let (mut player, _) = start(&raw);
    for _ in 0..=63 * 3 {
        player.tick();
    }
    assert_eq!(player.output().writes.len(), 6 * 15);
}

#[test]
fn sound_canvas_rhythm_parts_do_not_send_a_bank_selection() {
    let mut raw = fixture(8, 1, 0xf001, &[0x80, 60, 1]);
    raw[128..131].copy_from_slice(&[1, 8, 2]);
    let (mut player, _) = start(&raw);
    player.tick();
    let messages = &player.output().messages;
    assert_eq!(&messages[0][5..9], &[0x40, 0x10, 0x15, 1]);
    assert_eq!(messages[1], [0xc0, 2]);
    assert!(!messages.iter().any(|m| m.starts_with(&[0xb0, 0])));
}

#[test]
fn jump_past_the_end_marker_stops_and_frees_the_voice() {
    let (mut player, h) = start(&fixture(2, 1, 0xf001, &[0x40, 11, 2]));
    player.tick();
    assert!(player.position(h).is_none());
    player.stop(h);
    assert!(player.output().writes.is_empty());
}

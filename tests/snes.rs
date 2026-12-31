mod common;

use common::{fixture, offset};
use osl_player::{Device, Module, Output, Player, SampleCommand, SnesSample};
use std::sync::Arc;

#[derive(Default)]
struct Trace {
    loaded: Option<Arc<SnesSample>>,
    commands: Vec<(u8, SampleCommand)>,
}

impl Output for Trace {
    fn opl(&mut self, _: u8, _: u8) {
        panic!("SNES events reached OPL");
    }

    fn midi(&mut self, _: Device, _: &[u8]) {
        panic!("SNES events reached a MIDI port");
    }

    fn load_sample(&mut self, slot: u8, sample: &Arc<SnesSample>) {
        assert_eq!(slot, 0);
        self.loaded = Some(sample.clone());
    }

    fn sample(&mut self, channel: u8, event: SampleCommand) {
        self.commands.push((channel, event));
    }
}

#[test]
fn sample_devices_are_detected_from_the_patch_and_get_tracker_commands() {
    let events = [
        0xc0, 60, 1, 5, 0x20, // trigger and pan
        0x40, 1, 3, // pitch slide
        0x40, 12, 64, // volume
        0x40, 0x89, 40, // echo
        0x40, 9, 2, // ticks per row
        0x40, 6, 0, // key off
    ];
    let mut raw = fixture(0x81, 1, 0xf006, &events);
    raw[7] = 4;
    raw[116] = 0xff; // transpose -1
    raw[128] = 9;
    raw[135] = 1;
    let module = Module::parse(&raw).unwrap();
    assert_eq!(module.device(), Device::Snes);
    assert_eq!(module.diagnostics(), Default::default());
    let mut player = Player::new(Trace::default(), &[Device::Snes]);
    let bank = player.register(module);
    let sample = player.output().loaded.as_ref().unwrap();
    assert_eq!(sample.blocks.len(), 2);
    assert_eq!(sample.loop_block, Some(1));
    assert_eq!(sample.adsr, [0xff, 0xe0]);
    assert!(sample.echo);
    assert_eq!(sample.pitch, 4096);
    let handle = player.start(&bank, 0, 0, 127).unwrap();
    for _ in 0..16 {
        player.tick();
    }
    assert_eq!(player.position(handle).unwrap().speed, 2);
    player.stop(handle);
    let trace = &player.output().commands;
    for command in [
        SampleCommand::Select(0),
        SampleCommand::Note(59, 8192),
        SampleCommand::Pan(72),
        SampleCommand::Bend(8252),
        SampleCommand::Volume(62),
        SampleCommand::Effect(0x89, 40),
        SampleCommand::Cut,
    ] {
        assert!(trace.contains(&(0, command)), "{command:?} in {trace:?}");
    }
}

#[test]
fn reject_bad_sample_extents_and_loops_but_ignore_one_shot_offsets() {
    let raw = fixture(0x81, 1, 0xf001, &[0]);
    for (offset, value, reason) in [
        (128, 1, "loop offset"),
        (128, 18, "loop offset"),
        (131, 0, "pitch"),
        (131, 64, "pitch"),
        (136, 0xa1, "end marker"),
        (145, 0xb2, "end marker"),
    ] {
        let mut broken = raw.clone();
        broken[offset] = value;
        assert!(Module::parse(&broken).unwrap_err().message.contains(reason));
    }
    for length in [0, 8, 16, 25] {
        let mut broken = raw.clone();
        offset(&mut broken, 124, length);
        assert!(
            Module::parse(&broken)
                .unwrap_err()
                .message
                .contains("BRR blocks")
        );
    }
    let mut once = raw;
    once[128] = 0xff;
    once[145] = 0xb1;
    let mut player = Player::new(Trace::default(), &[Device::Snes]);
    player.register(Module::parse(&once).unwrap());
    assert_eq!(player.output().loaded.as_ref().unwrap().loop_block, None);
    let mut disabled = Player::new(Trace::default(), &[]);
    let bank = disabled.register(Module::parse(&once).unwrap());
    disabled.start(&bank, 0, 0, 127).unwrap();
    disabled.tick();
    assert!(disabled.output().loaded.is_none() && disabled.output().commands.is_empty());
}

#[cfg(feature = "convert")]
#[test]
fn sampled_instruments_can_be_approximated_by_all_three_output_devices() {
    let mut raw = fixture(0x81, 1, 0xf001, &[0x80, 60, 1]);
    let original = Module::parse(&raw).unwrap();
    for (adsr, end, description, expected) in [
        (0xff, 0xb3, "", 81),
        (0xf3, 0xb3, "", 89),
        (0xff, 0xb1, "", 118),
        (0xff, 0xb1, "Kick", 116),
        (0xff, 0xb1, "Moog", 38),
    ] {
        raw[132] = adsr;
        raw[145] = end;
        raw[92..92 + description.len()].copy_from_slice(description.as_bytes());
        for target in [Device::AdLib, Device::Mt32, Device::SoundCanvas] {
            let saved = Module::convert(&raw, target).unwrap();
            assert_eq!(saved.replaced, 1);
            let result = Module::parse(&saved.bytes).unwrap();
            assert_eq!(result.device(), target);
            assert_eq!(result.songs(), original.songs());
            if target == Device::SoundCanvas {
                assert_eq!(saved.bytes[130], expected);
            }
        }
    }
    assert!(Module::convert(&raw, Device::Snes).is_err());
}

#[test]
fn silent_duration_scans_handle_unmapped_modulation_without_midi() {
    let raw = fixture(0x81, 1, 0xf001, &[0xc0, 60, 1, 4, 1]);
    let mut player = Player::new((), &[Device::Snes]);
    let module = player.register(Module::parse(&raw).unwrap());
    let id = player.start(&module, 0, 0, 127).unwrap();
    assert_eq!(player.tick(), 50);
    assert_eq!(player.position(id).unwrap().wraps, 1);
}

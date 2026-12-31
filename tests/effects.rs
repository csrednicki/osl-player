//! Regression checks for synthetic commands. Include silent ticks in
//! the checksum to detect timing and release changes.
mod common;
use common::fixture;
use osl_player::{Device, Module, Output, Player};

#[derive(Default)]
struct Packet(Vec<u8>);

impl Output for Packet {
    fn opl(&mut self, register: u8, value: u8) {
        self.0.extend([register, value]);
    }
    fn midi(&mut self, _: Device, message: &[u8]) {
        self.0.extend_from_slice(message);
    }
}

fn probe(hash: &mut crc32fast::Hasher, device: u8, command: u8, value: u8, notes: u8) {
    // Start a voice, exercise the command alone, on a note, or on a chord,
    // then cut the channel. The order list loops so state carries forward.
    let mut cells = vec![0x80, 60, 1];
    match notes {
        0 => cells.extend([0x40, command, value]),
        1 => cells.extend([0xc0, 62, 0, 0, 0, 1, command, value]),
        _ => cells.extend([0xc0, 62, 68, 72, 77, 1, command, value]),
    }
    cells.extend([0x40, 6, 0]);
    let raw = fixture(device, 1, 0xe003, &cells);
    hash_ticks(hash, &raw, 75);
}

fn hash_ticks(hash: &mut crc32fast::Hasher, raw: &[u8], ticks: usize) {
    let module = Module::parse(raw).unwrap();
    let mut p = Player::new(Packet::default(), &[module.device()]);
    let bank = p.register(module);
    let h = p.start(&bank, 0, 0, 127).unwrap();
    for _ in 0..ticks {
        p.output_mut().0.clear();
        let hz = p.tick();
        let row = p.position(h).map_or(u16::MAX, |pos| pos.row);
        let bytes = &p.output().0;
        hash.update(&(bytes.len() as u32).to_le_bytes());
        hash.update(bytes);
        hash.update(&hz.to_le_bytes());
        hash.update(&row.to_le_bytes());
    }
}

#[test]
fn command_output_and_timing_over_2580_cases() {
    for (device, expected) in [(2, 0x6a4e6cb7), (4, 0xb98560e1), (8, 0xad800887)] {
        let mut hash = crc32fast::Hasher::new();
        let gs = (128..=156).filter(|_| device == 8);
        for command in (0..=31).chain(gs) {
            // Jump targets must be in range or point at the end marker.
            let values: &[u8] = if command == 11 {
                &[0, 1]
            } else {
                &[0, 3, 7, 17, 32, 63, 127]
            };
            for &value in values {
                for notes in 0..3 {
                    probe(&mut hash, device, command, value, notes);
                }
            }
        }
        assert_eq!(hash.finalize(), expected, "device {device}");
    }
}

#[test]
fn adlib_pitch_slides_cover_all_eight_octaves() {
    let mut hash = crc32fast::Hasher::new();
    for direction in [1, 2] {
        for step in [1, 2, 4, 8, 17, 31, 53, 64, 80, 127, 193, 255] {
            for key in 12..=107 {
                // Three rows of ten ticks each. Start, slide, release.
                let cells = [0x80, key, 1, 0x40, direction, step, 0x40, 6, 0];
                let mut raw = fixture(2, 1, 0xe003, &cells);
                let song = u32::from_le_bytes(raw[72..76].try_into().unwrap()) as usize;
                raw[song + 44] = 10;
                hash_ticks(&mut hash, &raw, 30);
            }
        }
    }
    assert_eq!(hash.finalize(), 0xddfb4ca4);
}

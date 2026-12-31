#![cfg(feature = "convert")]
mod common;

use common::{fixture, offset, sequence};
use osl_player::{Device, Module};

fn ptr(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

#[test]
fn all_device_pairs_preserve_packed_and_unpacked_patterns() {
    let targets = [
        (2, Device::AdLib, 16),
        (4, Device::Mt32, 244),
        (8, Device::SoundCanvas, 128),
    ];
    for (id, from, _) in targets {
        let mut bytes = sequence(
            id,
            1,
            &[(0xf001, &[0xc0, 60, 1, 15, 71]), (1, &[0; 128])],
            &[1, 0, 1],
            1,
        );
        bytes[92..97].copy_from_slice(b"Flute");
        bytes[116] = 0xfe;
        bytes[117] = 94;
        let old_song = ptr(&bytes, 72);
        let source = Module::parse(&bytes).unwrap();
        for (code, to, length) in targets {
            let result = Module::convert(&bytes, to).unwrap();
            assert_eq!(result.replaced, usize::from(from != to));
            assert_eq!(result.instruments, 1);
            assert_eq!(result.out_of_range, 0);
            let out = &result.bytes;
            let module = Module::parse(out).unwrap();
            assert_eq!(module.device(), to);
            assert_eq!(module.songs(), source.songs());
            assert_eq!(out[7], code);
            assert_eq!(&out[92..118], &bytes[92..118]);
            assert_eq!(out[118], code);
            assert_eq!(ptr(out, 124), length);
            let new_song = ptr(out, 72);
            assert_eq!(
                &out[new_song..new_song + 336],
                &bytes[old_song..old_song + 336]
            );
            assert_eq!(&out[new_song + 344..], &bytes[old_song + 344..]);
            if from == to {
                assert_eq!(&out[8..], &bytes[8..]);
            } else {
                match to {
                    Device::SoundCanvas => assert_eq!(&out[128..131], &[0, 0, 73]),
                    Device::Mt32 => {
                        assert_eq!(out[128], 2);
                        assert_eq!(out[138], 1);
                        assert!(out[128..372].iter().all(|&b| b < 128));
                    }
                    Device::AdLib => assert!(out[135] >> 4 > 0),
                    _ => unreachable!(),
                }
            }
        }
    }
}

fn dual() -> Vec<u8> {
    let mut bytes = fixture(4, 1, 0xf001, &[0]);
    let second = fixture(2, 1, 0xf001, &[0]);
    let old = ptr(&bytes, 72);
    bytes.splice(old..old, second[92..144].iter().copied());
    bytes.splice(92..92, [2, 0, 18, 0]); // 2 + 16 * 18 = 290
    bytes[7] = 2;
    offset(&mut bytes, 82, 342);
    bytes[86] = 2;
    offset(&mut bytes, 88, 10);
    let song = old + 56;
    offset(&mut bytes, 72, song);
    offset(&mut bytes, song + 336, song + 340);
    bytes[96..100].copy_from_slice(b"Horn");
    bytes[376..380].copy_from_slice(b"Harp");
    bytes[412..428].fill(42);
    bytes
}

#[test]
fn embedded_variant_has_priority_over_an_approximation() {
    let bytes = dual();
    assert_eq!(Module::parse(&bytes).unwrap().device(), Device::AdLib);
    for (to, name) in [(Device::AdLib, b"Harp"), (Device::Mt32, b"Horn")] {
        let out = Module::convert(&bytes, to).unwrap();
        assert_eq!(out.replaced, 0);
        assert_eq!(&out.bytes[92..96], name);
        if to == Device::AdLib {
            assert_eq!(&out.bytes[128..144], &[42; 16]);
        }
    }
    let out = Module::convert(&bytes, Device::SoundCanvas).unwrap();
    assert_eq!(out.replaced, 1);
    assert_eq!(out.bytes[130], 46);
}

#[test]
fn a_sparse_bank_retains_shared_patterns_and_every_song() {
    let mut bytes = fixture(2, 1, 0xf001, &[0x80, 60, 1]);
    let song = ptr(&bytes, 72) + 8;
    bytes.splice(82..82, [0; 4]);
    bytes.splice(76..76, [0; 4]);
    bytes[38] = 2;
    bytes[80] = 2;
    offset(&mut bytes, 72, song);
    offset(&mut bytes, 82, 90);
    offset(&mut bytes, song + 336, song + 340);
    let other = bytes.len();
    bytes.extend_from_within(song..song + 340);
    bytes[other] = b'B';
    offset(&mut bytes, 76, other);
    let result = Module::convert(&bytes, Device::Mt32).unwrap();
    let out = &result.bytes;
    assert_eq!(ptr(out, 86), 0);
    assert_eq!(result.replaced, 1);
    assert_eq!(result.instruments, 1);
    assert_eq!(ptr(out, ptr(out, 72) + 336), ptr(out, ptr(out, 76) + 336));
    let module = Module::parse(out).unwrap();
    assert_eq!(module.songs()[1].title(), "B");
    assert_eq!(module.songs(), Module::parse(&bytes).unwrap().songs());
}

#[test]
fn reject_invalid_offsets_sizes_and_devices() {
    for (offset, value) in [(86, 0), (86, 257), (88, 6), (92, 0xffff), (408, 17)] {
        let mut bytes = dual();
        bytes[offset..offset + 2].copy_from_slice(&(value as u16).to_le_bytes());
        assert!(Module::convert(&bytes, Device::Mt32).is_err());
    }
    let bytes = fixture(9, 1, 0xf001, &[0]);
    assert!(Module::convert(&bytes, Device::AdLib).is_err());
    assert!(Module::convert(&bytes, Device::Other(1)).is_err());
    for end in 0..bytes.len() {
        assert!(Module::convert(&bytes[..end], Device::Mt32).is_err());
    }
}

#[test]
fn program_numbers_and_rhythm_flags_select_distinct_synth_parameters() {
    let mut bytes = fixture(8, 1, 0xf001, &[0]);
    let mut presets = std::collections::BTreeSet::new();
    for program in 0..128 {
        bytes[130] = program;
        let out = Module::convert(&bytes, Device::Mt32).unwrap().bytes;
        assert!(out[128..372].iter().all(|&b| b < 128));
        let out = Module::convert(&bytes, Device::AdLib).unwrap().bytes;
        presets.insert(out[128..139].to_vec());
    }
    assert!(presets.len() >= 12);
    bytes[130] = 0;
    let piano = Module::convert(&bytes, Device::AdLib).unwrap().bytes;
    bytes[128] = 1;
    let drums = Module::convert(&bytes, Device::AdLib).unwrap().bytes;
    assert_ne!(&piano[128..139], &drums[128..139]);
}

#[test]
fn full_programming_data_does_not_need_a_substitute_when_padding_is_absent() {
    for (id, device, len) in [(2, Device::AdLib, 11), (8, Device::SoundCanvas, 3)] {
        let mut bytes = fixture(id, 1, 0xf001, &[0]);
        offset(&mut bytes, 124, len);
        bytes[128..128 + len].fill(42);
        let converted = Module::convert(&bytes, device).unwrap();
        assert_eq!(converted.replaced, 0);
        assert_eq!(&converted.bytes[128..128 + len], &bytes[128..128 + len]);
    }
}

#[test]
fn empty_and_out_of_range_slots_do_not_disappear_or_shift_programs() {
    let mut bytes = fixture(2, 1, 0xf001, &[0]);
    offset(&mut bytes, 78, 0);
    let silent = Module::convert(&bytes, Device::Mt32).unwrap();
    assert_eq!((silent.instruments, silent.replaced), (0, 0));
    assert_eq!(Module::parse(&silent.bytes).unwrap().device(), Device::Mt32);
    let song = ptr(&bytes, 72) + 256;
    bytes.splice(82..82, [0; 256]);
    offset(&mut bytes, 72, song);
    offset(&mut bytes, song + 336, song + 340);
    bytes[76] = 65;
    offset(&mut bytes, 78 + 64 * 4, 82 + 256);
    let converted = Module::convert(&bytes, Device::Mt32).unwrap();
    assert_eq!(converted.instruments, 1);
    assert_eq!(converted.out_of_range, 1);
    let module = Module::parse(&converted.bytes).unwrap();
    assert_eq!(module.diagnostics().skipped_timbres, 1);
}

#[test]
fn named_and_unnamed_timbres_use_instrument_specific_fallbacks() {
    let mut bytes = fixture(2, 1, 0xf001, &[0]);
    let program = |data: &[u8]| Module::convert(data, Device::SoundCanvas).unwrap().bytes[130];
    for (label, expected) in [
        ("JAZZ GUIT", 26),
        ("Taiko", 116),
        ("FR Horn 2", 60),
        ("Pizzicato", 45),
        ("Orchestra", 48),
        ("Harmo Pan", 75),
        ("STRNLONG", 48),
        ("SYNSNR2", 118),
        ("Fretless", 35),
    ] {
        bytes[92..112].fill(0);
        bytes[92..92 + label.len()].copy_from_slice(label.as_bytes());
        assert_eq!(program(&bytes), expected, "{label}");
    }
    bytes[92..112].fill(0);
    assert_eq!(program(&bytes), 89);
    bytes[135] = 0xf1;
    bytes[129] = 40;
    assert_eq!(program(&bytes), 73);
    bytes[128] = 7;
    assert_eq!(program(&bytes), 10);
    bytes[135] = 0xf7;
    assert_eq!(program(&bytes), 12);
    let mut bytes = fixture(4, 1, 0xf001, &[0]);
    bytes[138] = 1;
    bytes[140 + 49] = 40;
    assert_eq!(program(&bytes), 89);
    bytes[140 + 49] = 3;
    assert_eq!(program(&bytes), 12);
    bytes[140 + 57] = 90;
    assert_eq!(program(&bytes), 73);
}

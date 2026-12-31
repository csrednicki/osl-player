//! Build a one-preset SF2 in memory so the SC1 audio path can be tested
//! without requiring a sample library.
use super::*;
use crate::app::common::fixture;

fn chunk(tag: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
    [tag.as_slice(), &(bytes.len() as u32).to_le_bytes(), bytes].concat()
}

fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn test_font() -> Vec<u8> {
    let mut info = b"INFO".to_vec();
    info.extend(chunk(b"ifil", &words(&[2, 1])));
    info.extend(chunk(b"isng", b"EMU8000\0"));
    info.extend(chunk(b"INAM", b"Test\0\0"));

    let mut wave = vec![0; 1648];
    for (i, sample) in wave[..1600].iter_mut().enumerate() {
        let phase = std::f32::consts::TAU * i as f32 / 160.;
        *sample = (9000. * phase.sin()) as i16 as u16;
    }
    let mut samples = b"sdta".to_vec();
    samples.extend(chunk(b"smpl", &words(&wave)));

    // Each directory ends in a terminal record pointing beyond its one entry.
    let mut presets = [0; 38 * 2];
    presets[38 + 24] = 1;
    let mut instruments = [0; 22 * 2];
    instruments[22 + 20] = 1;
    let mut header = [0; 46 * 2];
    for (i, value) in [0, 1600, 160, 1440, RATE].into_iter().enumerate() {
        header[20 + i * 4..24 + i * 4].copy_from_slice(&value.to_le_bytes());
    }
    header[40] = 60;
    header[44] = 1;
    let mut bank = b"pdta".to_vec();
    bank.extend(chunk(b"phdr", &presets));
    bank.extend(chunk(b"pbag", &words(&[0, 0, 1, 0])));
    bank.extend(chunk(b"pmod", &[0; 10]));
    bank.extend(chunk(b"pgen", &words(&[41, 0, 0, 0])));
    bank.extend(chunk(b"inst", &instruments));
    bank.extend(chunk(b"ibag", &words(&[0, 0, 2, 0])));
    bank.extend(chunk(b"imod", &[0; 10]));
    bank.extend(chunk(b"igen", &words(&[54, 1, 53, 0, 0, 0])));
    bank.extend(chunk(b"shdr", &header));

    let mut body = b"sfbk".to_vec();
    for list in [info, samples, bank] {
        body.extend(chunk(b"LIST", &list));
    }
    chunk(b"RIFF", &body)
}

#[test]
fn sound_canvas_drives_a_real_soundfont_and_respects_the_playback_level() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test sample.sf2");
    fs::write(&path, test_font()).unwrap();
    let raw = fixture(8, 1, 0xf001, &[0x80, 60, 1]);
    let module = Arc::new(Module::parse(&raw).unwrap());
    for level in [127, 0] {
        let options = Options {
            soundfont: Some(path.clone()),
            level,
            ..Options::default()
        };
        let engine = options.resolve(&module).unwrap();
        assert_eq!(engine, Engine::SoundFont);
        let mut renderer = Renderer::new(module.clone(), &options, engine).unwrap();
        let mut pcm = vec![[0.0; 2]; 4096];
        let count = renderer.read(&mut pcm);
        assert!(count > 2800 && count < 2900);
        let peak = pcm
            .iter()
            .flatten()
            .map(|sample| sample.abs())
            .fold(0., f32::max);
        assert_eq!(peak > 0.001, level != 0, "level {level}, peak {peak}");
    }
}

#[test]
fn rhythm_can_switch_to_any_part_and_back_to_melodic() {
    for ch in 0..16 {
        let offset = if ch == 9 { 128 } else { 0 };
        let kit = [
            0xf0,
            0x41,
            0x10,
            0x42,
            0x12,
            0x40,
            0x10 | ch,
            0x15,
            1,
            0,
            0xf7,
        ];
        assert_eq!(
            soundfont_message(&kit),
            Some((ch.into(), 0xb0, 0, 128 - offset))
        );
        assert_eq!(
            soundfont_message(&[0xb0 | ch, 0, 4]),
            Some((ch.into(), 0xb0, 0, 4 - offset))
        );
    }
    assert_eq!(soundfont_message(&[0xc5, 37]), Some((5, 0xc0, 37, 0)));
    assert_eq!(soundfont_message(&[0xf0, 0xf7]), None);
}

#[test]
fn reading_small_and_large_blocks_produces_the_same_audio() {
    let mut raw = fixture(2, 1, 0xf002, &[0x80, 60, 1, 0x40, 15, 80]);
    raw[128..139].copy_from_slice(&[1, 63, 0xf2, 7, 0, 1, 0, 0xf2, 7, 0, 0]);
    let module = Arc::new(Module::parse(&raw).unwrap());
    let options = Options::default();
    let read = |size| {
        let mut renderer = Renderer::new(module.clone(), &options, Engine::AdLib).unwrap();
        let mut data = vec![];
        let mut buffer = vec![[0.0; 2]; size];
        loop {
            let count = renderer.read(&mut buffer);
            data.extend_from_slice(&buffer[..count]);
            if count < size {
                break;
            }
        }
        assert_eq!(renderer.music.ticks(), 6);
        assert_eq!(renderer.music.frames(RATE), data.len() as u64);
        data
    };
    let audio = read(7);
    assert!(audio.iter().flatten().any(|v| v.abs() > 0.001));
    assert_eq!(read(8192), audio);
}

#[test]
fn seeking_restores_fm_soundfont_and_brr_audio_to_the_sample() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sf2");
    fs::write(&path, test_font()).unwrap();
    let options = Options {
        soundfont: Some(path),
        clock: Clock::fixed(47.25).unwrap(),
        ..Options::default()
    };
    for device in [2, 8, 0x81] {
        let mut raw = fixture(device, 1, 0xf004, &[0x80, 60, 1, 0, 0, 0]);
        if device == 2 {
            raw[128..139].copy_from_slice(&[1, 63, 0xf2, 7, 0, 1, 0, 0xf2, 7, 0, 0]);
        }
        let module = Arc::new(Module::parse(&raw).unwrap());
        let renderer =
            || Renderer::new(module.clone(), &options, options.resolve(&module).unwrap()).unwrap();
        let mut audio = vec![[0.0; 2]; 20_000];
        let count = renderer().read(&mut audio);
        assert_eq!(count, 12 * RATE as usize * 1000 / 47250);
        let offset = 3765;
        let mut seeked = renderer();
        let control = Transport::default();
        seeked.seek(offset as u64, &control).unwrap();
        let mut tail = vec![[0.0; 2]; audio.len()];
        assert_eq!(seeked.read(&mut tail), count - offset);
        assert!(tail.iter().flatten().any(|&v| v.abs() > 0.001));
        assert!(
            tail[..count - offset] == audio[offset..count],
            "device {device}"
        );
        assert!(seeked.seek(count as u64 + 1, &control).is_err());
        control.stop();
        let mut cancelled = renderer();
        cancelled.seek(1_000_000, &control).unwrap();
        assert_eq!(cancelled.rendered, 0);
    }
}

#[test]
fn rom_pair_is_selected_by_contents_and_ambiguous_sets_are_rejected() {
    let dir = Path::new("test");
    let control = (Kind::Control, dir.join("b.rom"));
    let pcm = (Kind::Pcm, dir.join("a.rom"));
    assert_eq!(
        rom_pair(dir, vec![pcm.clone(), control.clone()]).unwrap(),
        (control.1.clone(), pcm.1.clone())
    );
    for (files, reason) in [
        (vec![control.clone()], "PCM ROM"),
        (vec![pcm.clone()], "control ROM"),
        (
            vec![
                pcm.clone(),
                control.clone(),
                (Kind::Control, dir.join("extra.rom")),
            ],
            "Multiple Control",
        ),
        (
            vec![pcm, control, (Kind::Pcm, dir.join("extra.rom"))],
            "Multiple Pcm",
        ),
    ] {
        assert!(
            rom_pair(dir, files)
                .unwrap_err()
                .to_string()
                .contains(reason)
        );
    }
}

#[test]
fn matching_rom_size_is_insufficient_and_missing_inputs_return_descriptive_errors() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    let control = folder.join("fake.ROM");
    let size = rom::KNOWN_ROMS
        .iter()
        .find(|r| r.kind == Kind::Control)
        .unwrap()
        .size;
    fs::write(&control, vec![0; size]).unwrap();
    fs::write(folder.join("empty.rom"), []).unwrap();
    fs::create_dir(folder.join("subdir.rom")).unwrap();
    fs::write(folder.join("skip.txt"), []).unwrap();
    assert!(
        find_roms(folder)
            .unwrap_err()
            .to_string()
            .contains("No recognized")
    );
    assert!(
        find_roms(&control)
            .unwrap_err()
            .to_string()
            .contains("Cannot open")
    );
    for kind in [Kind::Control, Kind::Pcm] {
        assert!(
            read_rom(Some(&control), kind, "test")
                .unwrap_err()
                .to_string()
                .contains("Unrecognized")
        );
    }
    assert!(read_rom(None, Kind::Control, "control").is_err());
    assert!(open_soundfont(&folder.join("missing.sf2")).is_err());
    let module = Arc::new(Module::parse(&fixture(2, 1, 0xf001, &[0])).unwrap());
    assert!(Renderer::new(module, &Options::default(), Engine::Midi).is_err());
    let mut fm = Synth::AdLib(Box::new(Opl2::new(RATE)));
    fm.midi(Device::Mt32, &[0xc0, 0]);
}

#[test]
fn local_mt32_pair_can_render_a_synthetic_patch_when_supplied() {
    let Some(directory) = std::env::var_os("OSL_TEST_MT32_ROMS") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut options = Options {
        roms: Some(directory.into()),
        ..Options::default()
    };
    crate::app::config::load(&mut options, &dir.path().join("config.txt")).unwrap();
    assert!(options.pcm_rom.is_some() && options.control_rom.is_some());
    let bank = fixture(8, 1, 0xf004, &[0x80, 60, 1, 0, 0, 0]);
    let raw = Module::convert(&bank, Device::Mt32).unwrap();
    let module = Arc::new(Module::parse(&raw.bytes).unwrap());
    let engine = options.resolve(&module).unwrap();
    assert_eq!(engine, Engine::Mt32);
    let mut renderer = Renderer::new(module, &options, engine).unwrap();
    renderer.music.player.output_mut().midi(Device::Mt32, &[]);
    let mut samples = vec![[0.; 2]; 12_000];
    let len = renderer.read(&mut samples);
    assert!((11_500..=11_520).contains(&len));
    assert!(samples.iter().flatten().any(|v| v.abs() > 0.001));
    assert!(samples.iter().flatten().all(|v| v.abs() <= 1.));
}

#[test]
fn mt32_channel_packets_and_pcm_use_the_expected_byte_and_stereo_order() {
    for channel in 0..16 {
        for command in [0x80, 0x90, 0xa0, 0xb0, 0xe0] {
            let status = command | channel;
            assert_eq!(
                mt32_short(&[status, 45, 98]),
                Some(0x622d00 | u32::from(status))
            );
            assert_eq!(mt32_short(&[status, 45]), None);
        }
        for command in [0xc0, 0xd0] {
            let status = command | channel;
            assert_eq!(mt32_short(&[status, 57]), Some(0x3900 | u32::from(status)));
            assert_eq!(mt32_short(&[status, 57, 55]), None);
        }
    }
    assert_eq!(mt32_short(&[0xf0, 0x41, 0xf7]), None);
    assert_eq!(mt32_short(&[]), None);
    let mut frames = [[0.; 2]; 3];
    render_stereo_i16(&mut frames[..2], |pcm| {
        assert_eq!(pcm.len(), 2);
        pcm.copy_from_slice(&[(i16::MIN, i16::MAX), (16384, -8192)]);
    });
    assert_eq!(frames, [[-1., 32767. / 32768.], [0.5, -0.25], [0., 0.]]);
}

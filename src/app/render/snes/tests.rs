use super::*;
use crate::{Device, Module, Player, app::common::fixture};
use SampleCommand::*;

fn sampler() -> Sampler {
    let patch = Arc::new(SnesSample {
        loop_block: Some(0),
        blocks: Box::new([[0x93, 0x7b, 0x21, 0x65, 0x8f, 0x34, 0x43, 0xaf, 0x12]]),
        pitch: 4096,
        adsr: [0xff, 0xe0],
        gain: 0,
        echo: true,
    });
    let mut sampler = Sampler::default();
    sampler.load(0, &patch);
    sampler.command(0, Select(0));
    sampler.command(0, Volume(127));
    sampler
}

#[test]
fn echo_respects_stereo_delay_feedback_signed_taps_and_reset() {
    let mut echo = Echo::default();
    echo.effect(0x89, 64);
    echo.effect(0x8a, 64);
    echo.effect(0x8b, 0x11);
    assert_eq!(echo.mix(SILENCE, [1., -1.]), SILENCE);
    for _ in 1..DELAY_STEP {
        assert_eq!(echo.mix(SILENCE, SILENCE), SILENCE);
    }
    let wet = 127. / 256.;
    assert_eq!(echo.mix(SILENCE, SILENCE), [wet, -wet]);
    for _ in 1..DELAY_STEP {
        echo.mix(SILENCE, SILENCE);
    }
    assert_eq!(echo.mix(SILENCE, SILENCE), [wet * wet, -wet * wet]);
    echo.effect(0x87, 0);
    echo.effect(0x86, 128);
    assert_eq!(echo.mix(SILENCE, SILENCE), [-wet / 2., wet / 2.]);
    echo.effect(0x88, 0);
    echo.effect(0xff, 0);
    assert_eq!(echo.taps, DIRECT);
    echo.effect(0x8b, 0);
    assert_eq!(echo.cursor, 0);
}

#[test]
fn voices_release_retrigger_and_mix_to_the_requested_side() {
    let mut mixer = sampler();
    mixer.command(0, Pan(0));
    mixer.command(0, Note(60, 8192));
    mixer.command(0, Bend(4096));
    let mut frames = [SILENCE; 520];
    mixer.render(&mut frames);
    assert!(frames.iter().all(|f| f[1] == 0.));
    assert!(frames.iter().any(|f| f[0] != 0.));
    mixer.command(0, Cut);
    mixer.command(0, Note(72, 8192));
    assert_eq!(mixer.voices.iter().flatten().count(), 1);
    mixer.command(0, Cut);
    mixer.render(&mut frames);
    assert_eq!(frames.last(), Some(&SILENCE));
    assert!(mixer.voices.iter().all(Option::is_none));
    mixer.command(1, Note(60, 8192));
    assert!(mixer.voices.iter().all(Option::is_none));
}

#[test]
fn eight_voices_share_tracker_tracks_without_stealing_active_notes() {
    let mut mixer = sampler();
    for _ in 0..=VOICES {
        mixer.command(0, Note(60, 8192));
    }
    mixer.command(1, Select(0));
    mixer.command(1, Note(60, 8192));
    assert_eq!(
        mixer
            .voices
            .iter()
            .flatten()
            .filter(|v| v.channel == 0)
            .count(),
        VOICES
    );
    mixer.command(0, Cut);
    mixer.command(1, Note(60, 8192));
    assert!(mixer.voices.iter().flatten().any(|v| v.channel == 1));
}

#[test]
fn sample_echo_reaches_the_output_after_a_one_shot_stops() {
    let mut raw = fixture(0x81, 1, 0xf001, &[0x80, 60, 1]);
    raw[135] = 1;
    raw[145] = 0xa1;
    let rack = super::super::Synth::Snes(Box::default());
    let mut player = Player::new(rack, &[Device::Snes]);
    let bank = player.register(Module::parse(&raw).unwrap());
    player.start(&bank, 0, 0, 127).unwrap();
    player.tick();
    let super::super::Synth::Snes(mixer) = player.output_mut() else {
        unreachable!()
    };
    mixer.command(0, Effect(0x89, 64));
    mixer.command(0, Effect(0x8b, 1));
    let mut audio = [SILENCE; 900];
    mixer.render(&mut audio);
    assert!(audio[..50].iter().any(|f| *f != SILENCE));
    assert!(audio[64..768].iter().all(|f| *f == SILENCE));
    assert!(audio[768..].iter().any(|f| *f != SILENCE));
}

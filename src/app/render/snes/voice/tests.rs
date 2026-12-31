use super::*;

fn patch() -> SnesSample {
    SnesSample {
        loop_block: Some(0),
        blocks: Box::new([[0x13, 0x7b, 0x21, 0x65, 0x8f, 0x34, 0x43, 0xaf, 0x12]]),
        pitch: 4096,
        adsr: [0xff, 0xe0],
        gain: 0,
        echo: false,
    }
}

#[test]
fn signed_nibbles_predictors_and_clipping_follow_the_brr_format() {
    let mut sample = patch();
    for (filter, expected) in [(0, 7), (1, 307), (2, 767), (3, 712)] {
        let mut d = Decoder {
            history: [0, 0, -160, 320],
            ..Default::default()
        };
        sample.blocks[0][0] = 0x13 | filter << 2;
        assert!(d.advance(&sample));
        assert_eq!(d.history[3], expected);
        if filter == 0 {
            d.advance(&sample);
            assert_eq!(d.history[3], -5);
        }
    }
    let mut d = Decoder::default();
    sample.blocks[0][0] = 0xd3;
    sample.blocks[0][1] = 0x87;
    d.advance(&sample);
    d.advance(&sample);
    assert_eq!(d.history[2..], [-2048, 0]);
    sample.blocks[0][0] = 0xcb;
    sample.blocks[0][2] = 0x70;
    d.history = [0, 0, -16000, 16000];
    d.advance(&sample);
    assert_eq!(d.history[3], -1);
}

#[test]
fn loop_reuses_predictor_and_skips_the_intro_on_subsequent_passes() {
    let mut sample = patch();
    sample.blocks = Box::new([[0x60; 9], [0x07, 0, 0, 0, 0, 0, 0, 0, 0]]);
    sample.blocks[0][8] = 0x66;
    sample.loop_block = Some(1);
    let mut d = Decoder::default();
    for _ in 0..32 {
        assert!(d.advance(&sample));
    }
    let last = d.history[3];
    assert!(last > 0);
    assert!(d.advance(&sample));
    assert_eq!(d.block, 1);
    assert_eq!(d.history[3], last + (-last >> 4));
}

#[test]
fn pitch_bend_and_sample_pitch_change_the_duration_by_octaves() {
    let mut sample = patch();
    sample.loop_block = None;
    let sample = Arc::new(sample);
    for (note, bend, length) in [(60, 8192, 16), (72, 8192, 8), (60, 4096, 32)] {
        let mut v = Voice::new(0, sample.clone(), note, bend);
        for _ in 0..length {
            assert!(v.next().unwrap().abs() <= 1.);
        }
        assert!(v.next().is_none());
    }
}

#[test]
fn envelope_attacks_decays_holds_and_releases_at_dsp_speed() {
    let mut sample = patch();
    let mut env = Envelope::default();
    env.advance(&sample);
    assert_eq!(env.level, 1024);
    env.advance(&sample);
    assert!(env.stage == Stage::Decay && env.level == 2047);
    for _ in 0..512 {
        env.advance(&sample);
    }
    assert!(env.stage == Stage::Sustain && env.level == 2039);
    sample.adsr = [0xcf, 0x3f];
    let mut v = Voice::new(1, Arc::new(sample), 60, 8192);
    // Two attack steps, then 312 decay steps spaced ten DSP frames apart.
    for _ in 0..3121 {
        v.next().unwrap();
    }
    assert!(v.envelope.stage == Stage::Decay && v.envelope.level == 513);
    v.next().unwrap();
    assert!(v.envelope.stage == Stage::Sustain && v.envelope.level == 510);
    v.release();
    for _ in 0..256 {
        v.next();
    }
    assert!(v.next().is_none());
}

#[test]
fn direct_and_dynamic_gain_include_bent_attack_and_infinite_hold() {
    let mut sample = patch();
    sample.adsr = [0, 0];
    let mut env = Envelope::default();
    for (gain, level) in [
        (100, 1600),
        (0xff, 1608),
        (0xdf, 1640),
        (0x9f, 1608),
        (0xbf, 1601),
        (0xa0, 1601),
    ] {
        sample.gain = gain;
        env.advance(&sample);
        assert_eq!(env.level, level);
    }
    sample.adsr = [0x80, 0];
    let mut env = Envelope::default();
    for _ in 0..2047 {
        env.advance(&sample);
    }
    assert_eq!(env.level, 0);
    env.advance(&sample);
    assert_eq!(env.level, 32);
}

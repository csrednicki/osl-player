//! Cross-device approximations. The program numbers here are zero-based GM.
//! The FM and LA presets are synthesized locally without a ROM or SoundFont.
use super::{Definition, Device, Result, invalid};

pub(super) fn substitute(source: &Definition<'_>, target: Device) -> Result<Vec<u8>> {
    let program = identify(source)?;
    let voice = Voice::from_program(program);
    Ok(match target {
        Device::AdLib => voice.adlib(),
        Device::Mt32 => voice.mt32(),
        Device::SoundCanvas => {
            // Use pitched percussion programs, so the existing key values
            // don't turn into unrelated drum-kit selections.
            let mut data = vec![0; 128];
            data[2] = program;
            data
        }
        Device::Snes | Device::Other(_) => return Err(invalid(7, "unsupported conversion target")),
    })
}

fn identify(source: &Definition<'_>) -> Result<u8> {
    let data = source.data;
    let name: String = source.header[..20]
        .iter()
        .take_while(|&&b| b != 0)
        .filter(|b| b.is_ascii_alphabetic())
        .map(|b| char::from(b.to_ascii_lowercase()))
        .collect();
    if source.device() == Device::SoundCanvas && data.len() >= 3 && data[0] != 1 {
        return Ok(data[2] & 127);
    }
    if let Device::Other(_) = source.device() {
        return Err(invalid(source.offset + 26, "unsupported source instrument"));
    }
    if let Some(program) = named_program(&name) {
        return Ok(program);
    }
    // Untitled patches can still carry useful attack, sustain and brightness
    // information. Prefer smooth voices for slow attacks and short mallets
    // for a fast decay. A neutral keyboard is the last fallback.
    Ok(match source.device() {
        Device::SoundCanvas if data.first() == Some(&1) => 118,
        Device::AdLib if data.len() >= 11 => {
            let attack = data[7] >> 4;
            if attack < 7 {
                89
            } else if data[5] & 0x20 == 0 && data[7] & 15 >= 6 {
                12
            } else if data[0] & 15 >= 5 {
                10
            } else if data[1] & 63 >= 36 {
                73
            } else if data[10] & 14 >= 10 {
                62
            } else {
                4
            }
        }
        Device::Mt32 if data.len() >= 244 => {
            let index = data[10].trailing_zeros().min(3) as usize;
            let partial = &data[12 + 58 * index..];
            if partial[49] > 28 {
                89
            } else if partial[57] == 0 && partial[50] < 35 {
                12
            } else if partial[23] < 45 {
                73
            } else if partial[4] & 1 == 1 {
                81
            } else {
                80
            }
        }
        Device::Snes if data.get(4).is_some_and(|ad| ad & 15 < 7) => 89,
        Device::Snes if data.len() >= 17 && data[data.len() - 9] & 2 == 0 => 118,
        Device::Snes => 81,
        _ => 0,
    })
}

fn named_program(name: &str) -> Option<u8> {
    // Match specific names before their general family (e.g. bass drum).
    const MATCHES: &[(&str, u8)] = &[
        ("timp", 47),
        ("bassdr", 116),
        ("bdrum", 116),
        ("kick", 116),
        ("taiko", 116),
        ("snare", 118),
        ("snr", 118),
        ("cym", 119),
        ("ride", 119),
        ("tamb", 119),
        ("hat", 119),
        ("bongo", 117),
        ("tom", 117),
        ("drum", 118),
        ("perc", 118),
        ("thud", 116),
        ("honky", 3),
        ("keybrd", 0),
        ("epiano", 4),
        ("rhodes", 4),
        ("piano", 0),
        ("harpsi", 6),
        ("clav", 7),
        ("vib", 11),
        ("marim", 12),
        ("xylo", 13),
        ("glock", 9),
        ("celest", 8),
        ("bell", 14),
        ("chime", 14),
        ("glass", 98),
        ("organ", 16),
        ("elecorg", 16),
        ("harmonica", 22),
        ("accord", 21),
        ("jazzg", 26),
        ("dist", 30),
        ("guit", 24),
        ("gtr", 27),
        ("fretless", 35),
        ("slap", 36),
        ("bassoon", 70),
        ("bas", 33),
        ("violin", 40),
        ("viola", 41),
        ("cello", 42),
        ("pizz", 45),
        ("harp", 46),
        ("orchestra", 48),
        ("slowstr", 49),
        ("str", 48),
        ("choir", 52),
        ("chor", 52),
        ("vox", 53),
        ("orch", 55),
        ("trump", 56),
        ("tromb", 57),
        ("tbone", 57),
        ("tuba", 58),
        ("horn", 60),
        ("brass", 61),
        ("sax", 65),
        ("oboe", 68),
        ("clar", 71),
        ("picc", 72),
        ("elecfl", 73),
        ("panfl", 75),
        ("harmopan", 75),
        ("shakuhachi", 77),
        ("flut", 73),
        ("whist", 78),
        ("sine", 80),
        ("lead", 81),
        ("atmosphere", 99),
        ("fantasy", 88),
        ("pad", 89),
        ("sitar", 104),
        ("koto", 107),
        ("blip", 80),
        ("laser", 103),
        ("rain", 96),
        ("soundtrack", 97),
        ("moog", 38),
        ("synth", 81),
        ("syn", 81),
        ("wind", 122),
        ("bird", 123),
        ("explosion", 127),
        ("cannon", 127),
        ("missile", 127),
        ("door", 124),
    ];
    MATCHES
        .iter()
        .find_map(|&(part, id)| name.contains(part).then_some(id))
}

struct Voice {
    // OPL modulator (multiplier, level, attack/decay, sustain/release),
    // carrier envelope and feedback.
    fm: [u8; 7],
    // LA oscillator, cutoff, attack, decay, sustain, release.
    la: [u8; 6],
    drum: bool,
}

impl Voice {
    fn from_program(program: u8) -> Self {
        // Keep the 1x carrier on the original note. LA uses one partial
        // per key, leaving the full polyphony available for chords.
        let (fm, la) = match program {
            // Keyboard
            0..=7 => ([2, 24, 0xf4, 0x66, 0xf3, 0x76, 4], [1, 62, 1, 47, 0, 21]),
            // Mallets and bells
            8..=15 | 98 | 112..=115 => ([7, 27, 0xf5, 0x85, 0xf4, 0x95, 2], [0, 78, 0, 39, 0, 34]),
            // Organ
            16..=23 => (
                [0x23, 28, 0xf1, 0x17, 0xf1, 0x07, 2],
                [0, 62, 2, 16, 93, 10],
            ),
            // Plucked strings
            24..=31 | 45..=46 | 104..=111 => {
                ([3, 20, 0xe6, 0x65, 0xf4, 0x87, 6], [1, 71, 0, 36, 0, 17])
            }
            // Bass
            32..=39 => ([1, 13, 0xf6, 0x47, 0xf4, 0x38, 6], [0, 49, 0, 31, 65, 10]),
            // Bowed strings, slow pads
            40..=44 | 48..=51 | 88..=97 | 99..=103 => (
                [0x21, 21, 0x73, 0x27, 0x73, 0x25, 8],
                [1, 66, 24, 22, 86, 33],
            ),
            // Choir
            52..=54 | 85 => (
                [0x22, 27, 0x83, 0x26, 0x83, 0x15, 2],
                [0, 53, 17, 25, 78, 31],
            ),
            // Brass
            55..=63 => (
                [0x21, 13, 0x95, 0x25, 0xa2, 0x27, 8],
                [1, 78, 9, 22, 84, 18],
            ),
            // Reeds
            64..=71 => (
                [0x22, 19, 0xc3, 0x26, 0xb3, 0x16, 6],
                [0, 76, 6, 17, 80, 14],
            ),
            // Flutes and whistles
            72..=79 | 123 => (
                [0x21, 40, 0x93, 0x26, 0xa2, 0x17, 2],
                [0, 45, 10, 25, 88, 17],
            ),
            // Timpani and toms
            47 | 116..=117 => ([2, 15, 0xfa, 0xa8, 0xf6, 0xa7, 6], [1, 54, 0, 30, 0, 17]),
            // Metallic percussion and sound effects
            118..=122 | 124..=127 => ([13, 6, 0xf8, 0xa8, 0xf8, 0xb8, 14], [0, 96, 0, 19, 0, 9]),
            // Synth leads
            _ => (
                [0x22, 19, 0xf3, 0x17, 0xe3, 0x17, 8],
                [u8::from(program != 80), 82, 2, 19, 84, 15],
            ),
        };
        Self {
            fm,
            la,
            drum: matches!(program, 47 | 116..=119),
        }
    }

    fn adlib(&self) -> Vec<u8> {
        let [
            flags,
            level,
            attack,
            decay,
            carrier_ad,
            carrier_sr,
            feedback,
        ] = self.fm;
        let carrier = if self.la[4] == 0 { 1 } else { 0x21 };
        vec![
            flags, level, attack, decay, 0, carrier, 0, carrier_ad, carrier_sr, 0, feedback, 0, 0,
            0, 0, 0,
        ]
    }

    fn mt32(&self) -> Vec<u8> {
        let [wave, cutoff, attack, decay, sustain, release] = self.la;
        let mut data = vec![0; 244];
        // Memory timbre, neutral tuning and one enabled synth partial.
        data[..12].copy_from_slice(&[2, 0, 24, 50, 24, 0, 1, 0, 0, 0, 1, 0]);
        let p = &mut data[12..70];
        p[..8].copy_from_slice(&[36, 50, 11, 1, wave, 0, 48, 7]);
        p[15..20].fill(50);
        if self.drum {
            p[8] = 8;
            p[11] = 14;
            p[15] = 85;
        }
        // Filter and amplitude bias levels are centered.
        p[23..28].copy_from_slice(&[cutoff, 1, 11, 0, 7]);
        p[41..47].copy_from_slice(&[92, 50, 0, 12, 0, 12]);
        p[49..54].copy_from_slice(&[attack, decay, 0, 0, release]);
        p[54..58].copy_from_slice(&[100, sustain, sustain, sustain]);
        data
    }
}

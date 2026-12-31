use super::{
    Engine, Options, Result, Session, Transport,
    render::{BLOCK, Frame, RATE, Renderer},
};
use crate::{Device, Module, Output};
use cpal::{
    FromSample, SampleFormat, SizedSample, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use midir::MidiOutput;
use std::{
    io::{self, IsTerminal},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

// Keep the sequencer at its native rendering rate. The output may be a
// 44.1 kHz, 48 kHz or other device. A rational phase avoids long-term drift.
struct AudioOutput {
    renderer: Renderer,
    buffer: [Frame; BLOCK],
    offset: usize,
    count: usize,
    current: Option<Frame>,
    next: Option<Frame>,
    phase: u64,
    consumed: u64,
    rate: u64,
}

impl AudioOutput {
    fn new(renderer: Renderer, rate: u32) -> Self {
        let mut output = Self {
            consumed: renderer.rendered,
            renderer,
            buffer: [[0.0; 2]; BLOCK],
            offset: 0,
            count: 0,
            current: None,
            next: None,
            phase: 0,
            rate: u64::from(rate),
        };
        let mut needed = 2;
        output.current = output.fetch(&mut needed);
        output.next = output.fetch(&mut needed);
        output
    }

    fn fetch(&mut self, needed: &mut usize) -> Option<Frame> {
        if self.offset == self.count {
            self.count = self.renderer.read(&mut self.buffer[..(*needed).min(BLOCK)]);
            *needed -= self.count;
            self.offset = 0;
            if self.count == 0 {
                return None;
            }
        }
        let value = self.buffer[self.offset];
        self.offset += 1;
        Some(value)
    }

    fn frame(&mut self, needed: &mut usize) -> Option<Frame> {
        let current = self.current?;
        let next = self.next.unwrap_or(current);
        let t = self.phase as f32 / self.rate as f32;
        let result = std::array::from_fn(|i| current[i] + (next[i] - current[i]) * t);
        self.phase += u64::from(RATE);
        while self.phase >= self.rate && self.current.is_some() {
            self.phase -= self.rate;
            self.current = self.next;
            self.next = self.fetch(needed);
            self.consumed += 1;
        }
        Some(result)
    }

    fn fill<T: SizedSample + FromSample<f32>>(
        &mut self,
        output: &mut [T],
        channels: usize,
        control: &Transport,
    ) -> bool {
        output.fill(T::EQUILIBRIUM);
        if let Some(clock) = control.take_clock() {
            let queued = self.renderer.rendered.saturating_sub(self.consumed);
            self.renderer.set_clock(clock);
            self.consumed = self.renderer.rendered.saturating_sub(queued);
            control.update(self.consumed);
        }
        if control.stopped() || control.paused() {
            return !control.stopped();
        }
        // Render just the samples needed by this callback. Reading a whole
        // extra block ahead would move the cursor when changing speed on pause.
        let frames = output.chunks_exact_mut(channels);
        let source = self.phase + frames.len() as u64 * u64::from(RATE);
        let mut needed = (source / self.rate) as usize;
        for frame in frames {
            let Some([l, r]) = self.frame(&mut needed) else {
                break;
            };
            if channels == 1 {
                frame[0] = T::from_sample((l + r) * 0.5);
            } else {
                frame[0] = T::from_sample(l);
                frame[1] = T::from_sample(r);
            }
        }
        control.update(self.consumed);
        self.current.is_some()
    }
}

pub(super) fn on_enter(control: Transport) {
    if io::stdin().is_terminal() {
        println!("Press Enter to stop.");
        thread::spawn(move || stop_on_enter(io::stdin().lock(), &control));
    }
}

fn stop_on_enter(mut input: impl io::BufRead, control: &Transport) {
    if input.read_line(&mut String::new()).is_ok_and(|n| n != 0) {
        control.stop();
    }
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: impl DeviceTrait,
    config: StreamConfig,
    mut output: AudioOutput,
    control: &Transport,
) -> Result<()> {
    let channels = usize::from(config.channels);
    let (done, status) = mpsc::sync_channel(1);
    let errors = done.clone();
    let transport = control.clone();
    let mut playing = true;
    let stream = device.build_output_stream(
        &config,
        move |samples: &mut [T], _| {
            if playing {
                playing = output.fill(samples, channels, &transport);
            } else {
                samples.fill(T::EQUILIBRIUM);
                let _ = done.try_send(Ok(()));
            }
        },
        move |err| {
            let _ = errors.try_send(Err(err));
        },
        None,
    )?;
    stream.play()?;
    while !control.stopped() {
        match status.recv_timeout(Duration::from_millis(20)) {
            Ok(result) => return Ok(result?),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub(super) fn play(
    module: Arc<Module>,
    options: &Options,
    engine: Engine,
    control: &Transport,
) -> Result<()> {
    let mut renderer = Renderer::new(module, options, engine)?;
    renderer.seek(options.start_frame, control)?;
    if control.stopped() {
        return Ok(());
    }
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no default audio output")?;
    play_device(device, renderer, control)
}

fn play_device(device: impl DeviceTrait, renderer: Renderer, control: &Transport) -> Result<()> {
    let config = device.default_output_config()?;
    let output = AudioOutput::new(renderer, config.sample_rate());
    control.ready();
    match config.sample_format() {
        SampleFormat::I8 => stream::<i8>(device, config.into(), output, control),
        SampleFormat::I16 => stream::<i16>(device, config.into(), output, control),
        SampleFormat::I24 => stream::<cpal::I24>(device, config.into(), output, control),
        SampleFormat::I32 => stream::<i32>(device, config.into(), output, control),
        SampleFormat::I64 => stream::<i64>(device, config.into(), output, control),
        SampleFormat::U8 => stream::<u8>(device, config.into(), output, control),
        SampleFormat::U16 => stream::<u16>(device, config.into(), output, control),
        SampleFormat::U24 => stream::<cpal::U24>(device, config.into(), output, control),
        SampleFormat::U32 => stream::<u32>(device, config.into(), output, control),
        SampleFormat::U64 => stream::<u64>(device, config.into(), output, control),
        SampleFormat::F32 => stream::<f32>(device, config.into(), output, control),
        SampleFormat::F64 => stream::<f64>(device, config.into(), output, control),
        other => Err(format!("unsupported audio output format {other}").into()),
    }
}

pub(super) fn port_names() -> Result<Vec<String>> {
    let midi = MidiOutput::new("OSL Player")?;
    midi.ports()
        .iter()
        .map(|p| Ok(midi.port_name(p)?))
        .collect()
}

pub(super) fn list_ports() -> Result<()> {
    write_ports(&port_names()?, io::stdout().lock())?;
    Ok(())
}

fn write_ports(ports: &[String], mut writer: impl io::Write) -> io::Result<()> {
    if ports.is_empty() {
        writeln!(writer, "No MIDI outputs detected.")?;
    }
    for (i, port) in ports.iter().enumerate() {
        writeln!(writer, "{i}  {port}")?;
    }
    Ok(())
}

pub(super) fn system_synth(name: &str) -> bool {
    name.starts_with("Microsoft GS Wavetable Synth")
}

// A seek must never send a high-speed burst of old notes to a MIDI port.
// Remember the last controller, patch, bend, Roland address and NRPN values.
// Sequence numbers preserve dependencies such as bank select before program.
#[derive(Default)]
struct MidiState {
    settings: std::collections::BTreeMap<Vec<u8>, (u64, Vec<u8>)>,
    parameter: [u8; 16],
    serial: u64,
}

impl MidiState {
    fn remember(&mut self, message: &[u8]) {
        let status = message[0];
        let channel = usize::from(status & 15);
        let key = match status & 0xf0 {
            0x90 => return, // Held notes are tracked independently by Port.
            0xb0 => match message[1] {
                120 | 123 | 99 | 38 => return,
                98 => {
                    self.parameter[channel] = message[2];
                    return;
                }
                6 => vec![status, 6, self.parameter[channel]],
                id => vec![status, id],
            },
            0xf0 => message[..8].to_vec(),
            _ => vec![status],
        };
        self.serial += 1;
        self.settings.insert(key, (self.serial, message.to_vec()));
    }

    fn restore(self, mut send: impl FnMut(&[u8])) {
        let mut settings: Vec<_> = self.settings.into_iter().collect();
        settings.sort_unstable_by_key(|(_, (serial, _))| *serial);
        for (key, (_, message)) in settings {
            if let [status, 6, id] = key[..] {
                send(&[status, 99, 1]);
                send(&[status, 98, id]);
                send(&message);
                send(&[status, 38, 17]);
            } else {
                send(&message);
            }
        }
    }
}

struct Port<F> {
    seeking: Option<MidiState>,
    send: F,
    error: Option<midir::SendError>,
    held: [u128; 16],
}

impl<F> Output for Port<F>
where
    F: FnMut(&[u8], Duration) -> std::result::Result<(), midir::SendError>,
{
    fn midi(&mut self, _: Device, message: &[u8]) {
        if self.error.is_some() {
            return;
        }
        match *message {
            [status, key, velocity] if status & 0xf0 == 0x90 => {
                let notes = &mut self.held[usize::from(status & 15)];
                if velocity == 0 {
                    *notes &= !(1 << key);
                } else {
                    *notes |= 1 << key;
                }
            }
            [status, 120 | 123, _] if status & 0xf0 == 0xb0 => {
                self.held[usize::from(status & 15)] = 0
            }
            _ => {}
        }
        if let Some(state) = &mut self.seeking {
            state.remember(message);
            return;
        }
        // Allow hardware time to apply a reset or instrument write.
        let delay = match message {
            [0xf0, _, _, _, _, 0x7f, ..] | [0xf0, _, _, _, _, 0x40, 0, 0x7f, ..] => 100,
            [0xf0, ..] => 4,
            _ => 0,
        };
        self.error = (self.send)(message, Duration::from_millis(delay)).err();
    }
}

impl<F> Port<F>
where
    F: FnMut(&[u8], Duration) -> std::result::Result<(), midir::SendError>,
{
    fn pause(&mut self, paused: bool) {
        for (channel, mut keys) in self.held.into_iter().enumerate() {
            if keys == 0 {
                continue;
            }
            let ch = channel as u8;
            let mut send = |bytes: &[u8]| {
                if self.error.is_none() {
                    self.error = (self.send)(bytes, Duration::ZERO).err();
                }
            };
            if paused {
                send(&[0xb0 | ch, 123, 0]);
                send(&[0xb0 | ch, 120, 0]);
            } else {
                // All sequencer note-ons use velocity 127.
                while keys != 0 {
                    send(&[0x90 | ch, keys.trailing_zeros() as u8, 127]);
                    keys &= keys - 1;
                }
            }
        }
    }
}

fn perform(
    module: impl Into<Arc<Module>>,
    options: &Options,
    control: &Transport,
    send: impl FnMut(&[u8], Duration) -> std::result::Result<(), midir::SendError>,
    mut wait: impl FnMut(Duration) -> bool,
) -> Result<()> {
    let output = Port {
        seeking: None,
        send,
        error: None,
        held: [0; 16],
    };
    let module = module.into();
    let device = module.device();
    let mut session = Session::new(output, module, options)?;
    let mut paused = control.paused();
    if options.start_frame > 0 {
        session.player.output_mut().seeking = Some(MidiState::default());
        while session.frames(RATE) < options.start_frame {
            if control.stopped() {
                return Ok(());
            }
            if !session.advance() {
                return Err("Seek time is past the end of the song".into());
            }
            control.restoring(session.frames(RATE), options.start_frame);
        }
        let port = session.player.output_mut();
        if let Some(state) = port.seeking.take() {
            state.restore(|message| {
                if !control.stopped() {
                    port.midi(device, message);
                }
            });
        }
        paused = control.paused();
        if !paused && !control.stopped() {
            port.pause(false);
        }
    }
    control.update(options.start_frame);
    control.ready();
    let mut base = control.elapsed();
    let mut started = Instant::now();
    while !control.stopped() && session.player.output().error.is_none() {
        if paused != control.paused() {
            if !paused {
                base += started.elapsed();
            }
            paused = !paused;
            session.player.output_mut().pause(paused);
            started = Instant::now();
        }
        let mut position = if paused {
            base
        } else {
            base + started.elapsed()
        };
        if let Some(clock) = control.take_clock() {
            let frame = (position.as_secs_f64() * f64::from(RATE)).round() as u64;
            control.update(session.retime(clock, frame));
            base = control.elapsed();
            position = base;
            started = Instant::now();
        }
        if paused {
            if !wait(Duration::from_millis(5)) {
                control.stop();
            }
            continue;
        }
        // Update between interrupts too. A custom clock can be below 1 Hz.
        let frame = (position.as_secs_f64() * f64::from(RATE)).round() as u64;
        control.update(frame.min(session.frames(RATE)));
        let delay = session.elapsed().saturating_sub(position);
        let slice = delay.min(Duration::from_millis(5));
        if !wait(slice) || control.stopped() {
            break;
        }
        if control.paused() || delay > slice {
            continue;
        }
        control.update(session.frames(RATE));
        if !session.advance() {
            break;
        }
    }
    // Even on a send error, try releasing channels that may have sounded.
    // If releasing a channel also fails, report the first error.
    let first = session.player.output_mut().error.take();
    if session.ticks() != 0 {
        session.stop();
    }
    if let Some(error) = first.or(session.player.output_mut().error.take()) {
        return Err(error.into());
    }
    Ok(())
}

fn choose_port<T>(ports: &[T], index: Option<usize>, built_in: impl Fn(&T) -> bool) -> Result<&T> {
    if let Some(index) = index {
        ports
            .get(index)
            .ok_or_else(|| "invalid MIDI port, run 'osl-player ports'".into())
    } else {
        ports.iter().find(|p| built_in(p)).ok_or_else(|| {
            "select a MIDI output with --port N, run 'osl-player ports' to list ports".into()
        })
    }
}

pub(super) fn play_midi(module: Arc<Module>, options: &Options, control: &Transport) -> Result<()> {
    let midi = MidiOutput::new("OSL Player")?;
    let ports = midi.ports();
    let built_in = |p: &midir::MidiOutputPort| midi.port_name(p).is_ok_and(|n| system_synth(&n));
    let port = choose_port(&ports, options.port, built_in)?;
    println!("MIDI output  {}", midi.port_name(port)?);
    if built_in(port) && module.device() == Device::Mt32 {
        eprintln!(
            "This output cannot load custom timbres. Select an MT-32 compatible port or use --mt32-roms."
        );
    }
    let mut connection = midi.connect(port, "OSL Player")?;
    stream_midi(module, options, control, |message| connection.send(message))
}

// Hardware resets and timbre writes require a delay. Check cancellation
// between messages so a replacement song never waits for the entire bank.
fn stream_midi(
    module: Arc<Module>,
    options: &Options,
    control: &Transport,
    mut send: impl FnMut(&[u8]) -> std::result::Result<(), midir::SendError>,
) -> Result<()> {
    perform(
        module,
        options,
        control,
        |message, delay| {
            if control.stopped() && message.starts_with(&[0xf0]) {
                return Ok(());
            }
            send(message)?;
            if !delay.is_zero() {
                thread::sleep(delay);
            }
            Ok(())
        },
        |delay| {
            thread::sleep(delay);
            !control.stopped()
        },
    )
}

#[cfg(test)]
mod tests {
    mod device;
    use super::*;
    use crate::app::{Clock, common::fixture};

    #[test]
    fn callback_sizes_do_not_affect_resampling_or_advance_the_cursor_early() {
        let options = Options {
            passes: 8,
            clock: Clock::fixed(59.94).unwrap(),
            ..Options::default()
        };
        let mut bytes = fixture(2, 1, 0xf001, &[0x80, 60, 1]);
        bytes[128..139].copy_from_slice(&[1, 63, 0xf2, 0x07, 0, 1, 0, 0xf2, 0x07, 0, 0]);
        let module = Arc::new(Module::parse(&bytes).unwrap());
        for rate in [32000, 44100, 48000, 96000] {
            let capture = |sizes: &[usize]| {
                let renderer = Renderer::new(module.clone(), &options, Engine::AdLib).unwrap();
                let mut out = AudioOutput::new(renderer, rate);
                let mut audio = vec![0.0f32; 8192];
                let control = Transport::default();
                let mut offset = 0;
                for frames in sizes.iter().cycle() {
                    let end = (offset + frames * 2).min(audio.len());
                    assert!(out.fill(&mut audio[offset..end], 2, &control));
                    assert_eq!(
                        out.consumed,
                        (end / 2) as u64 * u64::from(RATE) / u64::from(rate)
                    );
                    assert_eq!(out.renderer.rendered, out.consumed + 2);
                    if end == audio.len() {
                        break;
                    }
                    offset = end;
                }
                audio
            };
            assert!(capture(&[4096]) == capture(&[1, 8, 212, 7, 128, 601]));
        }
    }

    #[test]
    fn live_clock_change_is_applied_without_reopening_a_paused_stream() {
        let options = Options {
            passes: 20,
            clock: Clock::fixed(50.).unwrap(),
            ..Options::default()
        };
        let raw = fixture(2, 1, 0xf001, &[0x80, 60, 1]);
        let module = Arc::new(Module::parse(&raw).unwrap());
        let control = Transport::default();
        let mut renderer = Renderer::new(module, &options, Engine::AdLib).unwrap();
        renderer.seek(4800, &control).unwrap();
        let mut out = AudioOutput::new(renderer, RATE);
        assert_eq!(out.consumed, 4800);
        let mut pcm = [1.0f32; 128];
        control.pause(true);
        control.set_clock(Clock::fixed(40.).unwrap());
        assert!(out.fill(&mut pcm, 2, &control));
        assert!(pcm.iter().all(|v| *v == 0.));
        assert!(out.consumed.abs_diff(6000) <= 1);
        assert_eq!(control.take_clock(), None);
        let base = out.consumed;
        control.pause(false);
        assert!(out.fill(&mut pcm, 2, &control));
        assert_eq!(out.consumed, base + 64);
    }

    #[test]
    fn midi_seek_replays_only_current_notes_and_supports_paused_start() {
        let options = Options {
            clock: Clock::fixed(50.).unwrap(),
            start_frame: 3360,
            ..Options::default()
        };
        for device in [4, 8] {
            for paused in [true, false] {
                let raw = fixture(device, 1, 0xf003, &[0x80, 60, 1, 0x80, 64, 1, 0]);
                let mut notes = Vec::new();
                let control = Transport::default();
                control.pause(paused);
                perform(
                    Module::parse(&raw).unwrap(),
                    &options,
                    &control,
                    |message, _| {
                        if message[0] & 0xf0 == 0x90 {
                            notes.push(message[1]);
                        }
                        Ok(())
                    },
                    |_| false,
                )
                .unwrap();
                assert_eq!(notes, if paused { vec![] } else { vec![64] });
                assert!((70..=80).contains(&control.elapsed().as_millis()));
            }
        }
        let raw = fixture(4, 1, 0xf001, &[0]);
        assert!(
            perform(
                Module::parse(&raw).unwrap(),
                &options,
                &Transport::default(),
                |_, _| Ok(()),
                |_| false
            )
            .unwrap_err()
            .to_string()
            .contains("past the end")
        );
    }

    #[test]
    fn midi_seek_coalesces_controls_without_losing_nrpn_or_bank_order() {
        let mut state = MidiState::default();
        for message in [
            &[0xb1, 7, 10][..],
            &[0xb1, 0, 9],
            &[0xc1, 17],
            &[0xb1, 7, 20],
            &[0xb1, 99, 1],
            &[0xb1, 98, 8],
            &[0xb1, 6, 47],
            &[0xb1, 38, 17],
            &[0xb1, 99, 1],
            &[0xb1, 98, 9],
            &[0xb1, 6, 2],
            &[0xb1, 38, 17],
            &[0xf0, 0x41, 0x10, 0x42, 0x12, 0x40, 1, 0x30, 9, 0, 0xf7],
            &[0xf0, 0x41, 0x10, 0x42, 0x12, 0x40, 1, 0x30, 4, 0, 0xf7],
        ] {
            state.remember(message);
        }
        let mut restored = vec![];
        state.restore(|message| restored.push(message.to_vec()));
        assert_eq!(
            &restored[..3],
            &[vec![0xb1, 0, 9], vec![0xc1, 17], vec![0xb1, 7, 20]]
        );
        assert_eq!(
            &restored[3..7],
            &[[0xb1, 99, 1], [0xb1, 98, 8], [0xb1, 6, 47], [0xb1, 38, 17]]
        );
        assert_eq!(restored[8], [0xb1, 98, 9]);
        assert_eq!(restored[9], [0xb1, 6, 2]);
        assert_eq!(restored[11][8], 4);
        assert_eq!(restored.len(), 12);
    }

    #[test]
    fn only_a_known_software_synth_is_selected_automatically() {
        let ports = ["external", "software"];
        let software = |port: &&str| *port == "software";
        assert_eq!(*choose_port(&ports, None, software).unwrap(), "software");
        assert_eq!(*choose_port(&ports, Some(0), software).unwrap(), "external");
        assert!(choose_port(&ports, Some(2), software).is_err());
        assert!(choose_port(&ports[..1], None, software).is_err());
    }

    #[test]
    fn cancellation_releases_a_note_before_advancing_another_tick() {
        let options = Options::parse(["bank".into()].into_iter()).unwrap();
        for device in [4, 8] {
            let raw = fixture(device, 1, 0xf001, &[0xc0, 60, 1, 1, 6]);
            let mut messages = vec![];
            let mut waits = 0;
            perform(
                Module::parse(&raw).unwrap(),
                &options,
                &Transport::default(),
                |bytes, delay| {
                    messages.push((bytes.to_vec(), delay.as_millis()));
                    Ok(())
                },
                |_| {
                    waits += 1;
                    waits < 2
                },
            )
            .unwrap();
            assert_eq!(messages[0].1, 100);
            assert!(
                messages
                    .iter()
                    .any(|(m, delay)| m[0] == 0xf0 && *delay == 4)
            );
            let end = &messages[messages.len() - 2..];
            assert_eq!(end[0], (vec![0x90, 60, 127], 0));
            assert_eq!(end[1], (vec![0xb0, 123, 0], 0));
        }
    }

    #[test]
    fn midi_send_error_stops_playback_and_preserves_the_first_failure() {
        let options = Options::parse(["bank".into()].into_iter()).unwrap();
        let raw = fixture(4, 1, 0xf001, &[0x80, 60, 1]);
        let mut failed = false;
        let mut release = false;
        let result = perform(
            Module::parse(&raw).unwrap(),
            &options,
            &Transport::default(),
            |m, _| {
                if failed {
                    release = m == [0xb0, 123, 0];
                    return Err(midir::SendError::Other("release"));
                }
                if m[0] == 0x90 {
                    failed = true;
                    return Err(midir::SendError::Other("first failure"));
                }
                Ok(())
            },
            |_| true,
        );
        assert!(result.unwrap_err().to_string().contains("first failure"));
        assert!(failed && release);
    }

    #[test]
    fn adlib_renders_audible_pcm_and_silences_the_rest_of_the_buffer() {
        let options = Options::parse([std::ffi::OsString::from("bank")].into_iter()).unwrap();
        let mut raw = fixture(2, 1, 0xf001, &[0x80, 60, 1]);
        // Isolated test tone with fast attack on both operators.
        raw[128..139].copy_from_slice(&[1, 63, 0xf2, 0x07, 0, 1, 0, 0xf2, 0x07, 0, 0]);
        for (rate, channels) in [(44100, 1), (48000, 2), (48000, 6)] {
            let mut pcm = vec![f32::NAN; channels * 4096];
            let render = Renderer::new(
                Arc::new(Module::parse(&raw).unwrap()),
                &options,
                Engine::AdLib,
            )
            .unwrap();
            let mut output = AudioOutput::new(render, rate);
            let control = Transport::default();
            assert!(output.fill(&mut pcm[..channels * 512], channels, &control));
            let elapsed = control.elapsed();
            control.pause(true);
            let mut silence = [1.0f32; 96];
            assert!(output.fill(&mut silence, channels, &control));
            assert!(silence.iter().all(|v| *v == 0.0));
            assert_eq!(control.elapsed(), elapsed);
            control.pause(false);
            assert!(!output.fill(&mut pcm[channels * 512..], channels, &control));
            let end =
                (output.consumed * u64::from(rate)).div_ceil(u64::from(RATE)) as usize * channels;
            assert_eq!(output.consumed, output.renderer.rendered);
            assert!(pcm.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
            assert!(pcm[..end].iter().any(|&v| v.abs() > 0.0001));
            assert!(pcm[end..].iter().all(|&v| v == 0.0));
            if channels > 2 {
                assert!(
                    pcm.chunks_exact(channels)
                        .all(|f| f[2..].iter().all(|&v| v == 0.0))
                );
            }
        }
    }

    #[test]
    fn midi_pause_silences_and_restarts_only_held_keys() {
        let mut sent = vec![];
        let mut port = Port {
            seeking: None,
            held: [0; 16],
            error: None,
            send: |bytes: &[u8], _delay: Duration| {
                sent.push(bytes.to_vec());
                Ok(())
            },
        };
        port.midi(Device::Mt32, &[0x92, 63, 127]);
        port.midi(Device::Mt32, &[0x92, 71, 127]);
        port.midi(Device::Mt32, &[0x93, 52, 127]);
        port.midi(Device::Mt32, &[0xb3, 123, 0]);
        port.pause(true);
        port.pause(false);
        assert_eq!(
            &sent[4..],
            &[
                [0xb2, 123, 0],
                [0xb2, 120, 0],
                [0x92, 63, 127],
                [0x92, 71, 127]
            ]
        );
    }
}

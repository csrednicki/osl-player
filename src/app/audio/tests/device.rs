//! A typed, synchronous CPAL test device. The real callback writes into
//! test buffers at the requested sample format without using an audio card.
use super::super::*;
use cpal::{
    BuildStreamError, Data, DefaultStreamConfigError, DeviceDescription, DeviceId, DeviceIdError,
    DeviceNameError, InputCallbackInfo, OutputCallbackInfo, OutputStreamTimestamp,
    PauseStreamError, PlayStreamError, StreamError, StreamInstant, SupportedBufferSize,
    SupportedStreamConfig, SupportedStreamConfigRange, SupportedStreamConfigsError,
};
use std::cell::RefCell;

struct DeviceUnderTest(SampleFormat, bool);
struct Stream(RefCell<Option<Box<dyn FnOnce()>>>);

impl StreamTrait for Stream {
    fn play(&self) -> std::result::Result<(), PlayStreamError> {
        self.0.take().expect("stream started twice")();
        Ok(())
    }

    fn pause(&self) -> std::result::Result<(), PauseStreamError> {
        unreachable!("pause must keep the callback running")
    }
}

impl DeviceTrait for DeviceUnderTest {
    type SupportedInputConfigs = std::iter::Empty<SupportedStreamConfigRange>;
    type SupportedOutputConfigs = std::iter::Empty<SupportedStreamConfigRange>;
    type Stream = Stream;

    fn default_output_config(
        &self,
    ) -> std::result::Result<SupportedStreamConfig, DefaultStreamConfigError> {
        Ok(SupportedStreamConfig::new(
            2,
            44100,
            SupportedBufferSize::Unknown,
            self.0,
        ))
    }

    fn build_output_stream<T, D, E>(
        &self,
        config: &StreamConfig,
        mut write: D,
        mut error: E,
        _: Option<Duration>,
    ) -> std::result::Result<Stream, BuildStreamError>
    where
        T: SizedSample,
        D: FnMut(&mut [T], &OutputCallbackInfo) + Send + 'static,
        E: FnMut(StreamError) + Send + 'static,
    {
        assert_eq!(T::FORMAT, self.0);
        assert_eq!(config.sample_rate, 44100);
        let disconnect = self.1;
        Ok(Stream(RefCell::new(Some(Box::new(move || {
            if disconnect {
                error(StreamError::DeviceNotAvailable);
                return;
            }
            let now = StreamInstant::new(0, 0);
            let info = OutputCallbackInfo::new(OutputStreamTimestamp {
                callback: now,
                playback: now,
            });
            let mut buffer = vec![T::EQUILIBRIUM; 8192];
            write(&mut buffer, &info);
            assert!(buffer.iter().any(|&v| v != T::EQUILIBRIUM));
            // The final callback must clear all channels to the format's
            // actual silence value, including unsigned PCM.
            write(&mut buffer, &info);
            assert!(buffer.iter().all(|&v| v == T::EQUILIBRIUM));
        })))))
    }

    fn description(&self) -> std::result::Result<DeviceDescription, DeviceNameError> {
        unreachable!()
    }
    fn id(&self) -> std::result::Result<DeviceId, DeviceIdError> {
        unreachable!()
    }
    fn supported_input_configs(
        &self,
    ) -> std::result::Result<Self::SupportedInputConfigs, SupportedStreamConfigsError> {
        unreachable!()
    }
    fn supported_output_configs(
        &self,
    ) -> std::result::Result<Self::SupportedOutputConfigs, SupportedStreamConfigsError> {
        unreachable!()
    }
    fn default_input_config(
        &self,
    ) -> std::result::Result<SupportedStreamConfig, DefaultStreamConfigError> {
        unreachable!()
    }
    fn build_input_stream_raw<D, E>(
        &self,
        _: &StreamConfig,
        _: SampleFormat,
        _: D,
        _: E,
        _: Option<Duration>,
    ) -> std::result::Result<Stream, BuildStreamError>
    where
        D: FnMut(&Data, &InputCallbackInfo) + Send + 'static,
        E: FnMut(StreamError) + Send + 'static,
    {
        unreachable!()
    }
    fn build_output_stream_raw<D, E>(
        &self,
        _: &StreamConfig,
        _: SampleFormat,
        _: D,
        _: E,
        _: Option<Duration>,
    ) -> std::result::Result<Stream, BuildStreamError>
    where
        D: FnMut(&mut Data, &OutputCallbackInfo) + Send + 'static,
        E: FnMut(StreamError) + Send + 'static,
    {
        unreachable!()
    }
}

#[test]
fn callbacks_convert_each_format_and_finish_or_report_disconnect() {
    use SampleFormat::*;
    let input = super::fixture(0x81, 1, 0xf001, &[0x80, 60, 1]);
    let module = Arc::new(Module::parse(&input).unwrap());
    let options = Options::default();
    let run = |device| {
        let control = Transport::default();
        let renderer = Renderer::new(module.clone(), &options, Engine::Snes).unwrap();
        play_device(device, renderer, &control)?;
        Ok::<_, Box<dyn std::error::Error>>(control.elapsed())
    };
    for format in [I8, I16, I24, I32, I64, U8, U16, U24, U32, U64, F32, F64] {
        let elapsed = run(DeviceUnderTest(format, false)).unwrap();
        assert!(elapsed.as_micros().abs_diff(60_000) <= 25);
    }
    assert!(
        run(DeviceUnderTest(DsdU8, false))
            .unwrap_err()
            .to_string()
            .contains("unsupported audio")
    );
    assert_eq!(
        run(DeviceUnderTest(F32, true)).unwrap_err().to_string(),
        StreamError::DeviceNotAvailable.to_string()
    );

    let stopped = Transport::default();
    stopped.stop();
    play(module, &options, Engine::Snes, &stopped).unwrap();
}

#[test]
fn live_midi_retimes_during_pause_and_resumes_held_notes() {
    let control = Transport::default();
    let data = super::fixture(8, 1, 0xf001, &[0x80, 60, 1]);
    let options = Options {
        clock: super::Clock::fixed(25.).unwrap(),
        start_frame: 960,
        ..Options::default()
    };
    let mut notes = Vec::new();
    let mut waits = 0;
    perform(
        Module::parse(&data).unwrap(),
        &options,
        &control,
        |message, _| {
            if message[0] & 0xf0 == 0x90 {
                notes.push(message.to_vec());
            }
            Ok(())
        },
        |_| {
            waits += 1;
            match waits {
                1 => {
                    control.pause(true);
                    control.set_clock(super::Clock::fixed(50.).unwrap());
                }
                2 => {
                    assert!(control.paused());
                    assert!(control.elapsed() <= Duration::from_millis(20));
                    control.pause(false);
                }
                _ => return false,
            }
            true
        },
    )
    .unwrap();
    assert_eq!(waits, 3);
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0], notes[1]);
    assert!(control.take_clock().is_none());
    control.stop();
    perform(
        Module::parse(&data).unwrap(),
        &options,
        &control,
        |_, _| Ok(()),
        |_| panic!("cancelled seek should not wait"),
    )
    .unwrap();
}

#[test]
fn midi_performance_finishes_naturally_and_zero_velocity_releases_a_key() {
    let options = Options {
        clock: super::Clock::fixed(48000.).unwrap(),
        ..Options::default()
    };
    let data = super::fixture(8, 1, 0xf001, &[0x80, 60, 1]);
    let control = Transport::default();
    perform(
        Module::parse(&data).unwrap(),
        &options,
        &control,
        |_, _| Ok(()),
        |_| true,
    )
    .unwrap();
    assert_eq!(control.elapsed().as_micros(), 62);
    let mut port = Port {
        seeking: None,
        send: |_: &[u8], _: Duration| Ok(()),
        error: None,
        held: [0; 16],
    };
    port.midi(Device::Mt32, &[0x92, 63, 127]);
    assert!(port.held[2] != 0);
    port.midi(Device::Mt32, &[0x92, 63, 0]);
    assert_eq!(port.held[2], 0);
    port.error = Some(midir::SendError::Other("disconnected"));
    port.midi(Device::Mt32, &[0x92, 63, 127]);
    assert_eq!(port.held[2], 0);
}

#[test]
fn midi_stream_cancellation_during_upload_skips_remaining_exclusive_messages() {
    let data = super::fixture(8, 1, 0xf001, &[0x80, 60, 1]);
    let module = Arc::new(Module::parse(&data).unwrap());
    let control = Transport::default();
    let mut uploads = 0;
    stream_midi(module.clone(), &Options::default(), &control, |message| {
        if message[0] == 0xf0 {
            uploads += 1;
            control.stop();
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(uploads, 1);

    let control = Transport::default();
    let mut note_count = 0;
    stream_midi(module, &Options::default(), &control, |message| {
        if message[0] & 0xf0 == 0x90 {
            note_count += 1;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(note_count, 1);
    assert!(control.elapsed().as_micros().abs_diff(60_000) < 32);
}

#[test]
fn stop_key_ignores_eof_and_consumes_one_line() {
    let control = Transport::default();
    stop_on_enter(&b""[..], &control);
    assert!(!control.stopped());
    let mut input = &b"\r\nnext"[..];
    stop_on_enter(&mut input, &control);
    assert!(control.stopped());
    assert_eq!(input, b"next");
}

#[test]
fn midi_listing_uses_the_same_indices_as_selection_and_handles_missing_ports() {
    let ports = [
        "USB MIDI".to_owned(),
        "Microsoft GS Wavetable Synth 0".to_owned(),
    ];
    let mut list = Vec::new();
    write_ports(&ports, &mut list).unwrap();
    assert_eq!(list, b"0  USB MIDI\n1  Microsoft GS Wavetable Synth 0\n");
    let selected = choose_port(&ports, None, |name| system_synth(name)).unwrap();
    assert_eq!(selected, &ports[1]);
    list.clear();
    write_ports(&[], &mut list).unwrap();
    assert_eq!(list, b"No MIDI outputs detected.\n");
    assert!(write_ports(&ports, &mut [0u8; 3][..]).is_err());
}

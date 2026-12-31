use crate::{Device, Module, SnesSample, fm::Fm, format::Payload, midi::Midi};
use std::sync::Arc;

/// Voice commands for OSL1 modules with an embedded SNES sample bank.
/// Channel and sample indices are zero-based. Pitch bend is centered at 8192.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleCommand {
    Select(u8),
    Note(u8, u16),
    Cut,
    Volume(u8),
    Bend(u16),
    Pan(u8),
    Effect(u8, u8),
}

/// An output receives writes in playback order, including repeated writes
/// on a single tick. Implement the callbacks for the selected devices. MIDI devices
/// can also emit system-exclusive messages while loading a bank.
pub trait Output {
    fn opl(&mut self, _register: u8, _value: u8) {}
    fn midi(&mut self, _device: Device, _message: &[u8]) {}
    fn load_sample(&mut self, _index: u8, _sample: &Arc<SnesSample>) {}
    fn sample(&mut self, _channel: u8, _command: SampleCommand) {}
}

impl Output for () {}

pub(crate) struct Rack<O> {
    pub output: O,
    enabled: Vec<Device>,
    fm: Fm,
    programs: [[u8; 3]; 100],
}

impl<O: Output> Rack<O> {
    pub fn new(mut output: O, devices: &[Device]) -> Self {
        let mut enabled = Vec::new();
        for &device in devices {
            if enabled.contains(&device) {
                continue;
            }
            match device {
                Device::AdLib => Fm::reset(&mut output),
                Device::Mt32 | Device::SoundCanvas => Midi {
                    device,
                    out: &mut output,
                }
                .reset(),
                Device::Snes => {}
                Device::Other(_) => continue,
            }
            enabled.push(device);
        }
        Self {
            output,
            enabled,
            fm: Fm::default(),
            programs: [[0; 3]; 100],
        }
    }

    pub fn upload(&mut self, module: &Module) {
        for (index, slot) in module.instruments.iter().enumerate() {
            let Some(instrument) = slot else { continue };
            match &instrument.data {
                Payload::AdLib(data) if self.enabled.contains(&Device::AdLib) => {
                    self.fm.upload(index, data)
                }
                Payload::Mt32(data) if self.enabled.contains(&Device::Mt32) => Midi {
                    device: Device::Mt32,
                    out: &mut self.output,
                }
                .timbre(index as u8, data),
                Payload::SoundCanvas(data) if self.enabled.contains(&Device::SoundCanvas) => {
                    if let (Some(slot), Some(raw)) = (self.programs.get_mut(index), data.get(..3)) {
                        slot.copy_from_slice(raw);
                    }
                }
                Payload::Snes(sample) if self.enabled.contains(&Device::Snes) => {
                    self.output.load_sample(index as u8, sample);
                }
                _ => {}
            }
        }
    }

    pub fn route(&mut self, module: &Module, channel: u8) -> Option<Route<'_, O>> {
        let device = module.output_device?;
        // MIDI has only four channel bits. A second song must never
        // turn a channel message into a system message or steal a part.
        if matches!(device, Device::Mt32 | Device::SoundCanvas) && channel >= 16 {
            return None;
        }
        self.enabled.contains(&device).then_some(Route {
            rack: self,
            device,
            channel,
        })
    }
}

pub(crate) struct Route<'a, O> {
    rack: &'a mut Rack<O>,
    device: Device,
    channel: u8,
}

impl<O: Output> Route<'_, O> {
    fn midi(&mut self) -> Midi<'_, O> {
        Midi {
            device: self.device,
            out: &mut self.rack.output,
        }
    }

    pub fn select(&mut self, patch: u8) {
        let ch = self.channel;
        if self.device == Device::AdLib {
            self.rack.fm.select(ch, patch);
        } else if self.device == Device::Snes {
            self.rack.output.sample(ch, SampleCommand::Select(patch));
        } else {
            let gs = self
                .rack
                .programs
                .get(usize::from(patch))
                .copied()
                .unwrap_or_default();
            self.midi().select(ch, patch, gs);
        }
    }

    pub fn cut(&mut self) {
        if self.device == Device::AdLib {
            self.rack.fm.cut(self.channel, &mut self.rack.output);
        } else if self.device == Device::Snes {
            self.rack.output.sample(self.channel, SampleCommand::Cut);
        } else {
            self.controller(123, 0);
        }
    }

    pub fn note(&mut self, note: u8, bend: u16) {
        let ch = self.channel;
        if self.device == Device::AdLib {
            self.rack.fm.note(ch, note, bend, &mut self.rack.output);
        } else if self.device == Device::Snes {
            self.rack.output.sample(ch, SampleCommand::Note(note, bend));
        } else if note != 0 {
            self.midi().note(ch, note);
        }
    }

    pub fn volume(&mut self, value: u8) {
        if self.device == Device::AdLib {
            self.rack
                .fm
                .volume(self.channel, value, &mut self.rack.output);
        } else {
            self.controller(7, value);
        }
    }

    pub fn bend(&mut self, value: u16) {
        let ch = self.channel;
        if self.device == Device::AdLib {
            self.rack.fm.bend(ch, value, &mut self.rack.output);
        } else if self.device == Device::Snes {
            self.rack.output.sample(ch, SampleCommand::Bend(value));
        } else {
            self.midi().bend(ch, value);
        }
    }

    pub fn center(&mut self) {
        if self.device != Device::AdLib {
            self.bend(8192);
        }
    }

    pub fn controller(&mut self, id: u8, value: u8) {
        let ch = self.channel;
        match self.device {
            Device::Snes => match id {
                7 => self.rack.output.sample(ch, SampleCommand::Volume(value)),
                10 => self.rack.output.sample(ch, SampleCommand::Pan(value)),
                _ => {}
            },
            Device::Mt32 | Device::SoundCanvas => self.midi().cc(ch, id, value),
            _ => {}
        }
    }

    pub fn reverb(&mut self, settings: [u8; 3]) {
        self.midi().reverb(settings);
    }

    pub fn extension(&mut self, effect: u8, value: u8) {
        let ch = self.channel;
        if self.device == Device::Snes {
            self.rack
                .output
                .sample(ch, SampleCommand::Effect(effect, value));
        } else {
            self.midi().extension(ch, effect & 127, value);
        }
    }
}

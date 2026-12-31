use super::{Options, Result, render::RATE};
use crate::{Handle, Module, Output, Player};
use std::sync::Arc;
use std::time::Duration;

const PIT_HZ: u64 = 1_193_180;
const RETRACE_HZ: u64 = 70;
const MILLI: u64 = 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Clock {
    #[default]
    Timer,
    Outdoor,
    /// Fixed tracker interrupts per second, in thousandths of a Hz.
    Fixed(u32),
}

impl Clock {
    pub fn fixed(hz: f64) -> Result<Self> {
        // At most one sequencer interrupt per output sample.
        if !(0.001..=f64::from(RATE)).contains(&hz) {
            return Err(format!("expected a frequency between 0.001 and {RATE} Hz").into());
        }
        Ok(Self::Fixed((hz * MILLI as f64).round() as u32))
    }

    #[cfg(feature = "gui")]
    pub fn display_hz(self, native: u16) -> f64 {
        match self {
            Self::Timer => f64::from(native.max(19)),
            Self::Outdoor => RETRACE_HZ as f64,
            Self::Fixed(value) => f64::from(value) / MILLI as f64,
        }
    }
}

/// Keep both clocks advancing so returning to Auto also restores any timer
/// commands that occurred while the fixed clock was active.
#[derive(Clone, Copy, Default)]
struct Time {
    pit: u64,
    ticks: u64,
    retraces: u64,
}

impl Time {
    fn frames(self, clock: Clock, rate: u32) -> u64 {
        let (units, hz) = match clock {
            Clock::Timer => (self.pit, PIT_HZ),
            Clock::Outdoor => (self.retraces, RETRACE_HZ),
            Clock::Fixed(milli_hz) => (self.ticks.saturating_mul(MILLI), u64::from(milli_hz)),
        };
        let frames = u128::from(units) * u128::from(rate) / u128::from(hz);
        u64::try_from(frames).unwrap_or(u64::MAX)
    }
}

pub struct Session<O> {
    pub player: Player<O>,
    handle: Handle,
    clock: Clock,
    time: Time,
    previous: Time,
    limit: Option<u32>,
    passes: u64,
    phase: u8,
}

impl<O: Output> Session<O> {
    pub fn new(output: O, module: impl Into<Arc<Module>>, options: &Options) -> Result<Self> {
        let module = module.into();
        let mut player = Player::new(output, &[module.device()]);
        let bank = player.register_shared(module);
        let handle = player
            .start(&bank, options.song, options.order, options.level)
            .ok_or("cannot start selected song")?;
        Ok(Self {
            player,
            handle,
            clock: options.clock,
            time: Time::default(),
            previous: Time::default(),
            limit: options.seconds,
            passes: u64::from(options.passes),
            phase: 0,
        })
    }

    pub fn ticks(&self) -> u64 {
        self.time.ticks
    }

    pub fn frames(&self, rate: u32) -> u64 {
        let frames = self.time.frames(self.clock, rate);
        self.limit.map_or(frames, |limit| {
            frames.min(u64::from(limit) * u64::from(rate))
        })
    }

    pub fn elapsed(&self) -> Duration {
        Duration::from_nanos(self.frames(1_000_000_000))
    }

    /// Keep the fractional position in the current tick. No synth reset,
    /// new note or resampling is needed to change the playback speed.
    pub fn retime(&mut self, clock: Clock, frame: u64) -> u64 {
        let result = self.map_frame(self.clock, clock, frame);
        self.clock = clock;
        result.min(self.frames(RATE))
    }

    /// During an offline duration pass, locate a stopped cursor in the
    /// previous clock and translate it to the same part of the same tick.
    #[cfg(feature = "gui")]
    pub fn map_cursor(&self, previous: Clock, elapsed: Duration) -> Option<Duration> {
        let frame = (elapsed.as_secs_f64() * f64::from(RATE)).round() as u64;
        if self.time.frames(previous, RATE) < frame {
            return None;
        }
        let mapped = self.map_frame(previous, self.clock, frame);
        Some(Duration::from_secs_f64(mapped as f64 / f64::from(RATE)))
    }

    fn map_frame(&self, before: Clock, after: Clock, frame: u64) -> u64 {
        let old_start = self.previous.frames(before, RATE);
        let old_length = self.time.frames(before, RATE).saturating_sub(old_start);
        let start = self.previous.frames(after, RATE);
        let end = self.time.frames(after, RATE);
        if old_length == 0 {
            return end;
        }
        let offset = frame.saturating_sub(old_start).min(old_length);
        let delta = u128::from(end - start) * u128::from(offset) / u128::from(old_length);
        start + delta as u64
    }

    pub fn stop(&mut self) {
        self.player.stop(self.handle);
    }

    fn tick(&mut self) -> bool {
        let Some(p) = self.player.position(self.handle) else {
            return false;
        };
        if p.wraps >= self.passes && p.tick.wrapping_add(1) == p.speed {
            self.stop();
            return false;
        }
        let rate = self.player.tick();
        self.time.ticks += 1;
        self.time.pit += PIT_HZ / u64::from(rate.max(19));
        true
    }

    pub fn advance(&mut self) -> bool {
        if self
            .limit
            .is_some_and(|limit| self.frames(1) >= u64::from(limit))
        {
            self.stop();
            return false;
        }
        self.previous = self.time;
        match self.clock {
            Clock::Timer | Clock::Fixed(_) => self.tick(),
            Clock::Outdoor => {
                // Add one call every 16 retraces and skip every third call.
                let calls = if self.time.retraces.is_multiple_of(16) {
                    2
                } else {
                    1
                };
                for _ in 0..calls {
                    self.phase = (self.phase + 1) % 3;
                    if self.phase != 0 && !self.tick() {
                        return false;
                    }
                }
                self.time.retraces += 1;
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::common::fixture;

    fn session(hz: f64) -> Session<()> {
        let options = Options {
            clock: Clock::fixed(hz).unwrap(),
            ..Options::default()
        };
        let raw = fixture(2, 1, 0xf002, &[0x40, 15, 80, 0x40, 9, 5]);
        Session::new((), Module::parse(&raw).unwrap(), &options).unwrap()
    }

    #[test]
    fn fixed_clock_overrides_timer_commands_but_keeps_ticks_per_row() {
        for hz in [0.001, 37.5, 50., 59.94, 60., 1000., 48_000.] {
            let mut session = session(hz);
            while session.advance() {}
            assert_eq!(session.ticks(), 8);
            assert_eq!(
                session.frames(RATE),
                (8.0 * f64::from(RATE) / hz).floor() as u64
            );
            assert_eq!(session.player.rate(), 80);
        }
        for hz in [0., -1., f64::NAN, f64::INFINITY, 48_001.] {
            assert!(Clock::fixed(hz).is_err());
        }
    }

    #[test]
    fn retiming_preserves_the_fraction_of_a_tick_and_restores_the_timer() {
        let mut s = session(50.);
        assert!(s.advance() && s.advance());
        assert_eq!(s.frames(RATE), 1920);
        let frame = s.retime(Clock::fixed(60.).unwrap(), 1440);
        assert_eq!(frame, 1200);
        assert_eq!(s.frames(RATE), 1600);
        let frame = s.retime(Clock::Timer, frame);
        assert!(frame.abs_diff(900) <= 1);
        assert!(s.frames(RATE).abs_diff(1200) <= 1);
        assert_eq!(s.ticks(), 2);
    }

    #[test]
    fn decimal_inputs_timing_bounds_and_playback_only_seek() {
        let parse = |args: &[&str]| Options::parse(args.iter().map(Into::into));
        let options = parse(&["gui", "file", "--hz", "49,987", "--seek", "1.25"]).unwrap();
        assert_eq!(options.clock, Clock::Fixed(49987));
        assert_eq!(options.start_frame, 60000);
        for (command, key, value) in [
            ("play", "--seek", "-1"),
            ("play", "--seek", "NaN"),
            ("check", "--seek", "2"),
            ("check", "--hz", "0"),
        ] {
            assert!(parse(&[command, "bank", key, value]).is_err());
        }
    }
}

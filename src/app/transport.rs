use super::{Clock, render::RATE};
use std::sync::{
    Arc,
    atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed},
};
use std::time::Duration;

#[derive(Clone, Default)]
pub(super) struct Transport(Arc<State>);

#[derive(Default)]
struct State {
    status: AtomicU8,
    frames: AtomicU64,
    preparation: AtomicU8,
    new_clock: AtomicU32,
}

#[cfg(any(feature = "gui", test))]
const PLAYING: u8 = 0;
const PAUSED: u8 = 1;
const STOPPED: u8 = 2;

impl Transport {
    pub fn stop(&self) {
        self.0.status.store(STOPPED, Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.0.status.load(Relaxed) == STOPPED
    }

    pub fn paused(&self) -> bool {
        self.0.status.load(Relaxed) == PAUSED
    }

    #[cfg(any(feature = "gui", test))]
    pub fn pause(&self, paused: bool) {
        let (from, to) = if paused {
            (PLAYING, PAUSED)
        } else {
            (PAUSED, PLAYING)
        };
        let _ = self.0.status.compare_exchange(from, to, Relaxed, Relaxed);
    }

    pub fn update(&self, frames: u64) {
        self.0.frames.store(frames, Relaxed);
    }

    pub fn elapsed(&self) -> Duration {
        Duration::from_secs_f64(self.0.frames.load(Relaxed) as f64 / f64::from(RATE))
    }

    pub fn restoring(&self, frame: u64, target: u64) {
        let percent = (u128::from(frame) * 100 / u128::from(target.max(1))).min(99);
        self.0.preparation.store(percent as u8, Relaxed);
    }

    pub fn ready(&self) {
        self.0.preparation.store(100, Relaxed);
    }

    #[cfg(feature = "gui")]
    pub fn preparation(&self) -> Option<u8> {
        let progress = self.0.preparation.load(Relaxed);
        (progress < 100).then_some(progress)
    }

    // Consume a pending change once, at a buffer boundary. The audio thread
    // must not block while the UI is editing the frequency.
    #[cfg(any(feature = "gui", test))]
    pub fn set_clock(&self, clock: Clock) {
        let value = match clock {
            Clock::Timer => u32::MAX,
            Clock::Outdoor => u32::MAX - 1,
            Clock::Fixed(milli_hz) => milli_hz,
        };
        self.0.new_clock.store(value, Relaxed);
    }

    pub fn take_clock(&self) -> Option<Clock> {
        match self.0.new_clock.swap(0, Relaxed) {
            0 => None,
            u32::MAX => Some(Clock::Timer),
            value if value == u32::MAX - 1 => Some(Clock::Outdoor),
            value => Some(Clock::Fixed(value)),
        }
    }
}

//! Decode OSL1 modules and send OPL register writes, MIDI messages or
//! SNES sample commands to an application-provided output.
#![forbid(unsafe_code)]

#[cfg(feature = "cli")]
pub mod app;

mod fm;
mod format;
mod midi;
mod output;
mod player;
#[cfg(feature = "convert")]
pub use format::convert::Conversion;
pub use format::{Device, Diagnostics, Module, ParseError, SnesSample, Song};
pub use output::{Output, SampleCommand};
pub use player::{Bank, Handle, Player, Position};

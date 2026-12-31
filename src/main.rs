#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    if let Err(error) = osl_player::app::run(std::env::args_os().skip(1)) {
        eprintln!("osl-player: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

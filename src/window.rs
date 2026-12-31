#![forbid(unsafe_code)]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use rfd::{MessageDialog, MessageDialogResult, MessageLevel};
use std::{ffi::OsString, process::ExitCode};

fn main() -> ExitCode {
    launch(std::env::args_os().skip(1), MessageDialog::show)
}

fn launch(
    args: impl Iterator<Item = OsString>,
    show: impl FnOnce(MessageDialog) -> MessageDialogResult,
) -> ExitCode {
    let mut args = args.peekable();
    // Allow scripts to read the same command-line help from either binary.
    // Always treat ordinary arguments as GUI input, including a file named "play".
    let help = args
        .peek()
        .is_some_and(|arg| arg == "--help" || arg == "-h");
    let prefix = (!help).then(|| OsString::from("gui"));
    if let Err(error) = osl_player::app::run(prefix.into_iter().chain(args)) {
        let dialog = MessageDialog::new()
            .set_level(MessageLevel::Error)
            .set_title("OSL Player")
            .set_description(error.to_string());
        show(dialog);
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_options_report_an_error_without_starting_the_event_loop() {
        let mut shown = false;
        let result = launch(["--hz", "0"].map(Into::into).into_iter(), |_| {
            shown = true;
            MessageDialogResult::Ok
        });
        assert!(shown);
        assert_eq!(result, ExitCode::FAILURE);
    }
}

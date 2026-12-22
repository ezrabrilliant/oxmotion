//! The `oxmotion` command.

mod project;
mod render;
mod signals;
mod still;

use std::fmt::Display;
use std::io::Write;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use oxmotion_render::{EncodeError, JsError, RenderError};

/// Programmatic video in TSX, rendered natively.
#[derive(Parser)]
#[command(version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Render a video as MP4
    Render(render::RenderArgs),
    /// Render one frame as a PNG image
    Still(still::StillArgs),
}

/// Why a command failed, which decides the exit code.
enum CliError {
    /// Something in the command or on this machine has to change: exit code 2, the same
    /// as clap uses for bad flags.
    Usage(String),
    /// The project couldn't be rendered: exit code 1.
    Render(String),
    /// The user pressed Ctrl+C: exit code 130, as in most programs.
    Cancelled,
}

impl From<RenderError> for CliError {
    fn from(error: RenderError) -> Self {
        let message = error.to_string();
        match error {
            RenderError::Js(
                JsError::UnknownComposition { .. }
                | JsError::FrameOutOfRange { .. }
                | JsError::InvalidInputProps { .. },
            )
            // The output, FFmpeg and the threads are on this machine, so the user changes
            // them and not the project.
            | RenderError::Encode(EncodeError::Output { .. } | EncodeError::Start(_))
            | RenderError::Threads(_) => CliError::Usage(message),
            RenderError::Cancelled => CliError::Cancelled,
            _ => CliError::Render(message),
        }
    }
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Render(args) => render::run(args),
        Command::Still(args) => still::run(&args),
    };
    let (message, code) = match result {
        Ok(()) => return ExitCode::SUCCESS,
        Err(CliError::Render(message)) => (message, 1),
        Err(CliError::Usage(message)) => (message, 2),
        Err(CliError::Cancelled) => ("cancelled".to_string(), 130),
    };
    print_error(format_args!("error: {message}\n"));
    ExitCode::from(code)
}

/// Writes to stderr. Unlike `eprint!`, it doesn't panic when nobody reads stderr any more,
/// which would turn a finished render into a failed one.
fn print_error(text: impl Display) {
    let _ = write!(std::io::stderr(), "{text}");
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[test]
    fn ffmpeg_that_cannot_start_and_missing_threads_are_environment_errors() {
        let start = RenderError::Encode(EncodeError::Start(io::Error::other("no such file")));
        let threads = RenderError::Threads(io::Error::other("out of threads"));
        for error in [start, threads] {
            assert!(matches!(CliError::from(error), CliError::Usage(_)));
        }
    }
}

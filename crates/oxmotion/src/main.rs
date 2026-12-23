//! The `oxmotion` command.

mod gpu;
mod licenses;
mod project;
mod render;
mod signals;
mod still;

use std::fmt::Display;
use std::io::Write;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use oxmotion_render::{Console, EncodeError, JsError, RasterError, RenderError};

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
    /// Show the licences of oxmotion and of the font it contains
    Licenses,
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
            // The output, FFmpeg, the GPU and the threads are on this machine, so the user
            // changes them and not the project.
            | RenderError::Encode(
                EncodeError::Output { .. } | EncodeError::Replace { .. } | EncodeError::Start(_),
            )
            | RenderError::Raster {
                error: RasterError::Gpu { .. } | RasterError::GpuFrameSize { .. },
                ..
            }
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
        Command::Licenses => {
            licenses::run();
            Ok(())
        }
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

/// Prints what the project logged with `console.log`. It goes to stderr, like the warnings:
/// stdout only says what was written.
fn print_logs(console: &Console) {
    for message in console.take() {
        print_error(format_args!("{message}\n"));
    }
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
    fn problems_of_the_machine_are_environment_errors() {
        let start = RenderError::Encode(EncodeError::Start(io::Error::other("no such file")));
        let threads = RenderError::Threads(io::Error::other("out of threads"));
        let gpu = RenderError::Raster {
            frame: 12,
            error: RasterError::Gpu {
                gpu: "GeForce".into(),
                reason: "it stopped working".into(),
            },
        };
        assert_eq!(
            gpu.to_string(),
            "frame 12: GeForce failed: it stopped working"
        );
        for error in [start, threads, gpu] {
            assert!(matches!(CliError::from(error), CliError::Usage(_)));
        }
    }
}

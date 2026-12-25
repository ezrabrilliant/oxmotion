//! The `oxmotion` command.

mod gpu;
mod licenses;
mod new;
mod preview;
mod project;
mod render;
mod signals;
mod still;
mod types;

use std::fmt::Display;
use std::io::Write;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use oxmotion_render::{
    Console, EncodeError, JsError, ProcessError, RenderError, SoundError, SoundProblem,
};

/// Programmatic video in TSX, rendered natively.
#[derive(Parser)]
#[command(version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Make a new project
    New(new::NewArgs),
    /// Play the project in a window that follows every change
    Preview(preview::PreviewArgs),
    /// Render a video as MP4
    Render(render::RenderArgs),
    /// Render one frame as a PNG image
    Still(still::StillArgs),
    /// Show the licences of oxmotion and of what it contains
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
            // The output, FFmpeg and the threads are on this machine, so the user
            // changes them and not the project.
            | RenderError::Encode(
                EncodeError::Output { .. }
                | EncodeError::Replace { .. }
                | EncodeError::NotLossless(_)
                | EncodeError::Ffmpeg(ProcessError::Start(_)),
            )
            | RenderError::Sound(SoundError {
                problem: SoundProblem::Storage(_) | SoundProblem::Ffmpeg(ProcessError::Start(_)),
                ..
            })
            | RenderError::Threads(_) => CliError::Usage(message),
            RenderError::Cancelled | RenderError::Js(JsError::Stopped) => CliError::Cancelled,
            RenderError::Encode(error @ EncodeError::Hardware { .. }) => {
                let advice = render::encoder_advice(&error).unwrap_or_default();
                CliError::Usage(format!("{message}. {advice}"))
            }
            RenderError::Raster { error, .. } => match gpu::advice(&error) {
                Some(advice) => CliError::Usage(format!("{message}. {advice}")),
                None => CliError::Render(message),
            },
            _ => CliError::Render(message),
        }
    }
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::New(args) => new::run(&args),
        Command::Preview(args) => preview::run(args),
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

    use oxmotion_render::{Encoder, RasterError};

    use super::*;

    #[test]
    fn problems_of_the_machine_are_environment_errors() {
        let start =
            RenderError::Encode(ProcessError::Start(io::Error::other("no such file")).into());
        let threads = RenderError::Threads(io::Error::other("out of threads"));
        let raster = |error| RenderError::Raster { frame: 12, error };
        let lost = raster(RasterError::Gpu {
            gpu: "GeForce".into(),
            reason: "it stopped working".into(),
        });
        let memory = raster(RasterError::GpuMemory {
            gpu: "GeForce".into(),
        });
        let chip = RenderError::Encode(EncodeError::Hardware {
            encoder: Encoder::QuickSync,
            reason: "Error creating a MFX session: -9".into(),
        });
        for (error, expected) in [
            (start, "can't run ffmpeg: no such file"),
            (
                chip,
                "Quick Sync can't encode this video here: Error creating a MFX session: -9. It needs a processor or graphics card from Intel with its driver. Without --encoder, oxmotion encodes on the processor",
            ),
            (threads, "can't start the render threads: out of threads"),
            (
                lost,
                "frame 12: GeForce failed: it stopped working. For a video, try --concurrency 1. Without --gpu, oxmotion draws on the processor",
            ),
            (
                memory,
                "frame 12: GeForce ran out of memory. Fewer frames at once need less: `oxmotion render` has --concurrency for that. Without --gpu, oxmotion draws on the processor",
            ),
        ] {
            let CliError::Usage(message) = CliError::from(error) else {
                panic!("{expected:?} is no usage error");
            };
            assert_eq!(message, expected);
        }
    }
}

//! The `oxmotion` command.

mod project;
mod render;
mod still;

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
            | RenderError::Encode(EncodeError::Output { .. }) => CliError::Usage(message),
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
    eprintln!("error: {message}");
    ExitCode::from(code)
}

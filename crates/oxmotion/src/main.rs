//! The `oxmotion` command.

mod still;

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use oxmotion_render::{JsError, RenderError};

/// Programmatic video in TSX, rendered natively.
#[derive(Parser)]
#[command(version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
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
}

impl From<RenderError> for CliError {
    fn from(error: RenderError) -> Self {
        let message = error.to_string();
        match error {
            RenderError::Js(
                JsError::UnknownComposition { .. }
                | JsError::FrameOutOfRange { .. }
                | JsError::InvalidInputProps { .. },
            ) => CliError::Usage(message),
            _ => CliError::Render(message),
        }
    }
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Still(args) => still::run(&args),
    };
    let (message, code) = match result {
        Ok(()) => return ExitCode::SUCCESS,
        Err(CliError::Render(message)) => (message, 1),
        Err(CliError::Usage(message)) => (message, 2),
    };
    eprintln!("error: {message}");
    ExitCode::from(code)
}

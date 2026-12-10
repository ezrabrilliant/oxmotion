use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use oxmotion_core::SourceLocation;

/// One line of a JS stack trace, mapped back to the user's TSX source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackFrame {
    pub function: String,
    pub location: SourceLocation,
}

/// Everything that can go wrong while loading a project or running a frame.
/// Every message names a file, a frame or a composition, so the user knows where to look.
#[derive(Debug, thiserror::Error)]
pub enum JsError {
    #[error("can't read {}: {message}", path.display())]
    Io { path: PathBuf, message: String },

    #[error("{location}: {message}\n{code_frame}")]
    Syntax {
        location: SourceLocation,
        message: String,
        code_frame: String,
    },

    #[error("can't import \"{specifier}\" from {importer}: {reason}")]
    Import {
        specifier: String,
        importer: String,
        reason: String,
    },

    #[error("{}", format_runtime(*frame, component_path, message, stack))]
    Runtime {
        message: String,
        frame: Option<u32>,
        component_path: Vec<String>,
        stack: Vec<StackFrame>,
    },

    #[error("{}JS ran longer than {} ms", frame_prefix(*frame), budget.as_millis())]
    Timeout {
        frame: Option<u32>,
        budget: Duration,
    },

    #[error("{}JS exceeded the {} MB memory limit", frame_prefix(*frame), limit_bytes / (1024 * 1024))]
    OutOfMemory {
        frame: Option<u32>,
        limit_bytes: usize,
    },

    /// `LoadOptions::input_props` (the CLI's `--props`) isn't a JSON object.
    #[error("input props must be a JSON object, got {found}")]
    InvalidInputProps { found: String },

    #[error("there is no composition \"{id}\"; available: {}", available.join(", "))]
    UnknownComposition { id: String, available: Vec<String> },

    #[error("composition \"{id}\" has {duration} frames, so frame {frame} doesn't exist")]
    FrameOutOfRange {
        id: String,
        frame: u32,
        duration: u32,
    },

    #[error("internal error: {0}")]
    Internal(String),
}

fn frame_prefix(frame: Option<u32>) -> String {
    match frame {
        Some(frame) => format!("frame {frame}: "),
        None => "while loading the project: ".to_string(),
    }
}

fn format_runtime(
    frame: Option<u32>,
    component_path: &[String],
    message: &str,
    stack: &[StackFrame],
) -> String {
    let mut out = String::new();
    match (frame, component_path.is_empty()) {
        (Some(frame), false) => {
            let _ = writeln!(out, "frame {frame} · {}", component_path.join(" › "));
        }
        (Some(frame), true) => {
            let _ = writeln!(out, "frame {frame}");
        }
        (None, false) => {
            let _ = writeln!(out, "while loading · {}", component_path.join(" › "));
        }
        (None, true) => {}
    }
    out.push_str(message);
    for line in stack {
        let _ = write!(out, "\n    at {} ({})", line.function, line.location);
    }
    out
}

impl From<rquickjs::Error> for JsError {
    fn from(error: rquickjs::Error) -> Self {
        JsError::Internal(error.to_string())
    }
}

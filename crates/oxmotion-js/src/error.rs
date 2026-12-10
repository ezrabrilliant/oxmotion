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
    let path = collapse_path(component_path);
    match (frame, component_path.is_empty()) {
        (Some(frame), false) => {
            let _ = writeln!(out, "frame {frame} · {path}");
        }
        (Some(frame), true) => {
            let _ = writeln!(out, "frame {frame}");
        }
        (None, false) => {
            let _ = writeln!(out, "while loading · {path}");
        }
        (None, true) => {}
    }
    out.push_str(message);
    for line in stack {
        let _ = write!(out, "\n    at {} ({})", line.function, line.location);
    }
    out
}

/// `<Main> › <R> ×412`: runs of the same component, as deep recursion makes, print once.
fn collapse_path(component_path: &[String]) -> String {
    component_path
        .chunk_by(|a, b| a == b)
        .map(|run| match run.len() {
            1 => run[0].clone(),
            n => format!("{} ×{n}", run[0]),
        })
        .collect::<Vec<_>>()
        .join(" › ")
}

impl From<rquickjs::Error> for JsError {
    fn from(error: rquickjs::Error) -> Self {
        JsError::Internal(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_component_path_segments_collapse() {
        let path = ["<Main>", "<R>", "<R>", "<R>", "<Box>", "<R>"].map(String::from);
        let error = JsError::Runtime {
            message: "RangeError: Maximum call stack size exceeded".into(),
            frame: Some(0),
            component_path: path.to_vec(),
            stack: Vec::new(),
        };
        assert_eq!(
            error.to_string(),
            "frame 0 · <Main> › <R> ×3 › <Box> › <R>\nRangeError: Maximum call stack size exceeded"
        );
    }
}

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

    #[error("{location}: {message}\n{code_frame}{}", format_stack(imported_by))]
    Syntax {
        location: SourceLocation,
        message: String,
        code_frame: String,
        /// If the file is in a package: the imports that led there from the project's files.
        imported_by: Vec<StackFrame>,
    },

    #[error(
        "can't import \"{specifier}\" from {importer}: {reason}{}",
        format_stack(imported_by)
    )]
    Import {
        specifier: String,
        importer: String,
        reason: String,
        /// If the importer is in a package: the imports that led there from the project's files.
        imported_by: Vec<StackFrame>,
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

    /// `LoadOptions::stop` was set.
    #[error("the JS was stopped")]
    Stopped,

    /// The JS heap reached `LoadOptions::memory_limit_bytes`. QuickJS throws `null` when
    /// it can't even allocate the error, so a literal `throw null` is reported as this.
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

fn format_stack(stack: &[StackFrame]) -> String {
    let line = |frame: &StackFrame| format!("\n    at {} ({})", frame.function, frame.location);
    stack.iter().map(line).collect()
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
    out + &format_stack(stack)
}

/// How many segments of a long component path print at each end.
const PATH_ENDS: usize = 10;

/// `<Main> › <R> ×412`: runs of the same component, as deep recursion makes, print
/// once. Paths still longer than 20 segments (mutual recursion, say) keep their first
/// and last 10, around `… N more …`.
fn collapse_path(component_path: &[String]) -> String {
    let mut segments: Vec<String> = component_path
        .chunk_by(|a, b| a == b)
        .map(|run| match run.len() {
            1 => run[0].clone(),
            n => format!("{} ×{n}", run[0]),
        })
        .collect();
    if segments.len() > 2 * PATH_ENDS {
        let hidden = segments.len() - 2 * PATH_ENDS;
        segments.splice(
            PATH_ENDS..PATH_ENDS + hidden,
            [format!("… {hidden} more …")],
        );
    }
    segments.join(" › ")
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

    #[test]
    fn long_component_paths_keep_their_ends() {
        // Mutual recursion: nothing repeats back to back, so only eliding helps.
        let mut path = vec!["<Main>".to_string()];
        for _ in 0..400 {
            path.extend(["<A>", "<B>"].map(String::from));
        }
        let first_10 = "<Main> › <A> › <B> › <A> › <B> › <A> › <B> › <A> › <B> › <A>";
        let last_10 = "<A> › <B> › <A> › <B> › <A> › <B> › <A> › <B> › <A> › <B>";
        assert_eq!(
            collapse_path(&path),
            format!("{first_10} › … 781 more … › {last_10}")
        );
        // 20 segments or fewer print in full.
        assert_eq!(collapse_path(&path[..20]).split(" › ").count(), 20);
    }
}

//! What every command that renders needs: the project's folder and its props.

use std::path::PathBuf;

use crate::CliError;

/// The file that registers the compositions, unless the user names another.
pub const ENTRY: &str = "src/index.tsx";

/// The project is the current folder, if it has the file `entry`.
pub fn find_project(entry: &str) -> Result<PathBuf, CliError> {
    let root = std::env::current_dir()
        .map_err(|e| CliError::Usage(format!("can't find the current folder: {e}")))?;
    if root.join(entry).is_file() {
        return Ok(root);
    }
    Err(CliError::Usage(format!(
        "there is no {entry} in {}; run oxmotion in your project's folder",
        root.display()
    )))
}

/// `--props` is JSON when it starts with `{` or `[`, and a file name otherwise. A byte
/// order mark at the start of the text is skipped, as PowerShell 5.1 writes one.
pub fn read_props(props: &str) -> Result<serde_json::Value, CliError> {
    let (text, origin) = if props.trim_start().starts_with(['{', '[']) {
        (props.to_string(), "--props".to_string())
    } else {
        let bytes = std::fs::read(props)
            .map_err(|e| CliError::Usage(format!("can't read the props file {props}: {e}")))?;
        let text = String::from_utf8(bytes).map_err(|_| {
            CliError::Usage(format!(
                "can't read the props file {props}: it isn't UTF-8; save it as UTF-8"
            ))
        })?;
        (text, props.to_string())
    };
    let json = text.strip_prefix('\u{feff}').unwrap_or(&text);
    serde_json::from_str(json)
        .map_err(|e| CliError::Usage(format!("{origin} isn't valid JSON: {e}")))
}

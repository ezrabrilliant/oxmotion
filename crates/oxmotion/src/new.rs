use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;

use crate::{CliError, types};

#[derive(Args)]
pub struct NewArgs {
    /// The folder to make. It can exist if it is empty, or a new git repository
    folder: PathBuf,
}

/// What a new project contains. The files are in `template/`.
const FILES: &[(&str, &str)] = &[
    ("src/index.tsx", include_str!("../template/src/index.tsx")),
    ("src/Intro.tsx", include_str!("../template/src/Intro.tsx")),
    (
        "public/README.md",
        include_str!("../template/public/README.md"),
    ),
    ("tsconfig.json", include_str!("../template/tsconfig.json")),
    // Without its dot, git doesn't use it for this repo, and cargo packages it.
    (".gitignore", include_str!("../template/gitignore")),
];

pub fn run(args: &NewArgs) -> Result<(), CliError> {
    let folder = &args.folder;
    let failed = |error| CliError::Usage(format!("can't write to {}: {error}", folder.display()));
    std::fs::create_dir_all(folder).map_err(failed)?;
    if !is_empty(folder).map_err(failed)? {
        return Err(CliError::Usage(format!(
            "{} isn't empty, so nothing was written; name a new folder",
            folder.display()
        )));
    }
    for (name, text) in FILES {
        write(&folder.join(name), text).map_err(failed)?;
    }
    types::write(folder).map_err(failed)?;

    let name = folder.display();
    let go = match &*folder.to_string_lossy() {
        "." => String::new(),
        path => format!("  cd {}\n", quoted(path)),
    };
    let _ = write!(
        std::io::stdout(),
        "\
Made a project in {name}. To see it and to change it:

{go}  oxmotion preview

To make the video:

  oxmotion render Intro
"
    );
    Ok(())
}

/// Whether a folder has nothing in it, apart from what git and macOS put there.
fn is_empty(folder: &Path) -> std::io::Result<bool> {
    for entry in std::fs::read_dir(folder)? {
        let name = entry?.file_name();
        if name != ".git" && name != ".DS_Store" {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A path as a command line needs it.
fn quoted(path: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "._-/\\:".contains(c);
    if path.chars().all(plain) {
        path.to_string()
    } else if cfg!(windows) {
        format!("\"{path}\"")
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_quoted_if_a_shell_would_change_them() {
        for plain in ["my-video", "../a/b_2.x", "видео"] {
            assert_eq!(quoted(plain), plain);
        }
        let cases = [
            ("my video", "'my video'"),
            ("a&b", "'a&b'"),
            ("x$HOME", "'x$HOME'"),
            ("it's", r"'it'\''s'"),
        ];
        for (path, unix) in cases {
            let windows = format!("\"{path}\"");
            let expected = if cfg!(windows) { &windows } else { unix };
            assert_eq!(quoted(path), expected);
        }
    }
}

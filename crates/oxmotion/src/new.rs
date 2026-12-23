use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;

use crate::{CliError, types};

#[derive(Args)]
pub struct NewArgs {
    /// The folder to make. It can exist if it is empty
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
    let mut entries = std::fs::read_dir(folder).map_err(failed)?;
    if entries.next().is_some() {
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
        path if path.contains(' ') => format!("  cd \"{path}\"\n"),
        path => format!("  cd {path}\n"),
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

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, text)
}

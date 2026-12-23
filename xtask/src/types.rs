//! `cargo xtask types`: runs the TypeScript compiler over a new project and over all TSX in
//! this repo, with the types that the program writes.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::json;

use crate::command::{Result, check, program, target_folder};

/// The version that checks the types. npx downloads it.
const TYPESCRIPT: &str = "typescript@7.1.2";

/// The folders with TSX. `tests/types` also has mistakes that the compiler must find.
const FOLDERS: [&str; 3] = ["tests/types", "tests/scenes", "bench/oxmotion/src"];

pub fn run() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("xtask is in the repo")?;
    let folder = target_folder(root)?.join("types");
    if folder.exists() {
        fs::remove_dir_all(&folder)?;
    }
    let project = folder.join("project");
    println!("Making a project");
    check(
        Command::new(env!("CARGO"))
            .current_dir(root)
            .args(["run", "--locked", "--package", "oxmotion", "--", "new"])
            .arg(&project),
    )?;
    compile(&project.join("tsconfig.json"))?;

    // The settings of the new project, for the files of this repo.
    let config = folder.join("tsconfig.json");
    let include = FOLDERS.map(|name| root.join(name));
    let settings = json!({ "extends": "./project/tsconfig.json", "include": include });
    fs::write(&config, settings.to_string())?;
    compile(&config)
}

fn compile(config: &Path) -> Result<()> {
    println!("Checking {}", config.display());
    check(
        program("npx")
            .args(["--yes", "--package", TYPESCRIPT, "tsc", "--project"])
            .arg(config),
    )
}

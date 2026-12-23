//! `cargo xtask types`: runs the TypeScript compiler over a new project, over the videos in this
//! repo and in its documentation, with the types that the program writes, and over the source of
//! the "oxmotion" module, which those types are made from.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::json;

use crate::command::{Result, check, program, target_folder};
use crate::docs;

/// The version that checks the types. npx downloads it.
const TYPESCRIPT: &str = "typescript@7.1.2";

/// The folders with videos. `tests/types` also has mistakes that the compiler must find.
const FOLDERS: [&str; 5] = [
    "tests/types",
    "tests/scenes",
    "examples/src",
    "bench/oxmotion/src",
    "crates/oxmotion-preview/assets",
];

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
    let examples = folder.join("docs");
    docs::write(root, &examples)?;
    let mut include = FOLDERS.map(|name| root.join(name)).to_vec();
    include.push(examples.join("src"));
    let settings = json!({ "extends": "./project/tsconfig.json", "include": include });
    fs::write(&config, settings.to_string())?;
    compile(&config)?;

    // The types are copied from the annotations in this source, so they are only right if the
    // code fits its annotations.
    let source = root.join("crates/oxmotion-js/js");
    let config = folder.join("source.json");
    let settings = json!({
        "extends": "./project/tsconfig.json",
        "compilerOptions": {
            // `style.ts` only exists as a declaration that the program writes.
            "rootDirs": [source, project.join(".oxmotion/types")],
        },
        "include": [source],
    });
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

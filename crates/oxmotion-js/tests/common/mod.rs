#![allow(dead_code)] // each test binary uses a different subset of these helpers

use std::path::{Path, PathBuf};

use oxmotion_js::{JsError, LoadOptions, QuickJsEngine};

/// The `tests/fixtures/<name>` project folder.
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Writes a throwaway project. `files` are (project-relative path, contents) pairs.
pub fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }
    dir
}

/// An entry file that registers one composition, "Main", rendering `Main` from `src/Main.tsx`.
pub const ENTRY: &str = r#"import { Composition } from "oxmotion";
import { Main } from "./Main";
export default <Composition id="Main" component={Main} width={100} height={100} fps={30} durationInFrames={30} />;
"#;

pub fn load(root: &Path) -> Result<QuickJsEngine, JsError> {
    load_with(root, LoadOptions::default())
}

pub fn load_with(root: &Path, options: LoadOptions) -> Result<QuickJsEngine, JsError> {
    QuickJsEngine::load(root, "src/index.tsx", options)
}

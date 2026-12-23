//! Projects for tests.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use crate::Source;

/// Two compositions of 10 frames. The red of `First` counts the frames, 10 levels each.
pub const TWO: &str = r#"
import { Composition, Fill, useCurrentFrame } from "oxmotion";

function First() {
  return <Fill style={{ background: `rgb(${useCurrentFrame() * 10}, 0, 0)` }} />;
}

export default (
  <>
    <Composition id="First" component={First} width={40} height={20} fps={10} durationInFrames={10} />
    <Composition id="Second" component={() => <Fill style={{ background: "blue" }} />}
      width={20} height={20} fps={10} durationInFrames={5} />
  </>
);
"#;

/// A project with one file.
pub struct TestProject(TempDir);

impl TestProject {
    pub fn new(code: &str) -> Self {
        let project = TestProject(tempfile::tempdir().unwrap());
        fs::create_dir(project.root().join("src")).unwrap();
        project.save(code);
        project
    }

    pub fn root(&self) -> &Path {
        self.0.path()
    }

    pub fn save(&self, code: &str) {
        fs::write(self.root().join("src/index.tsx"), code).unwrap();
    }

    /// Draws on the processor, or on the GPU that `OXMOTION_GPU` names.
    pub fn source(&self) -> Source {
        Source {
            root: self.root().to_path_buf(),
            entry: "src/index.tsx".to_string(),
            props: None,
            driver: oxmotion_render::Driver::from_env().unwrap(),
        }
    }
}

/// Asks again and again until there is an answer.
pub fn wait_for<T>(what: &str, mut ask: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(answer) = ask() {
            return answer;
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "no {what} after a minute"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

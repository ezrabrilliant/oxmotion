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

/// `TWO`, whose first composition plays `sound.wav`.
pub fn with_sound(props: &str) -> String {
    let audio = format!(r#"<Fill><Audio src="sound.wav" {props} /></Fill>"#);
    TWO.replace("{ Composition", "{ Audio, Composition")
        .replace(
            r#"<Fill style={{ background: `rgb(${useCurrentFrame() * 10}, 0, 0)` }} />"#,
            &audio,
        )
}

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

    /// Writes `sound.wav`: a second in which all samples have the same value.
    pub fn save_sound(&self, value: i16) {
        let samples = value.to_le_bytes().repeat(2 * 48_000);
        let size = samples.len() as u32;
        let mut file = Vec::new();
        file.extend(b"RIFF");
        file.extend((size + 36).to_le_bytes());
        file.extend(b"WAVEfmt ");
        // PCM with 2 channels, 48,000 samples and 192,000 bytes per second, and 4 bytes for each
        // sample, which are 16 bits per channel.
        file.extend(16_u32.to_le_bytes());
        file.extend([1_u16, 2].map(u16::to_le_bytes).as_flattened());
        file.extend([48_000_u32, 192_000].map(u32::to_le_bytes).as_flattened());
        file.extend([4_u16, 16].map(u16::to_le_bytes).as_flattened());
        file.extend(b"data");
        file.extend(size.to_le_bytes());
        file.extend(samples);
        fs::write(self.root().join("sound.wav"), file).unwrap();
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

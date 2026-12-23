//! End-to-end tests of videos with sound. They need FFmpeg, so a plain `cargo test` skips them;
//! run them with `cargo test --workspace -- --ignored`.

mod common;

use std::path::Path;
use std::process::Command;

use common::{oxmotion, write_project};

/// Three seconds at 30 frames per second.
fn project(element: &str) -> tempfile::TempDir {
    let dir = write_project(&format!(
        r#"import {{ Audio, Box, Composition, Loop, Sequence, interpolate, staticFile }} from "oxmotion";
const Main = () => {element};
export default <Composition id="Main" component={{Main}} width={{64}} height={{64}} fps={{30}} durationInFrames={{90}} />;
"#
    ));
    std::fs::create_dir(dir.path().join("public")).unwrap();
    // Ten seconds of 1 kHz, from -0.5 to 0.5.
    let tone = "aevalsrc=0.5*sin(2*PI*1000*t):s=48000:d=10:c=stereo";
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", tone])
        .arg(dir.path().join("public/tone.wav"))
        .status();
    assert!(status.unwrap().success());
    dir
}

/// The left channel of a video, decoded like a player would.
fn left(video: &Path) -> Vec<f32> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(video)
        .args(["-map", "0:a", "-f", "f32le", "-ac", "2", "-"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let samples = output.stdout.as_chunks::<8>().0.iter();
    samples
        .map(|bytes| f32::from_le_bytes(bytes[..4].try_into().unwrap()))
        .collect()
}

/// The kinds of the streams in a video.
fn streams(video: &Path) -> String {
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "stream=codec_name"])
        .args(["-of", "default=nw=1:nk=1"])
        .arg(video)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How loud the tone is around a second, as the height of its waves.
fn level(samples: &[f32], second: f64) -> f32 {
    let middle = (second * 48_000.0) as usize;
    let part = &samples[middle - 480..middle + 480];
    part.iter().fold(0.0, |peak, value| peak.max(value.abs()))
}

fn assert_level(samples: &[f32], second: f64, expected: f32) {
    let level = level(samples, second);
    let is_right = (level - expected).abs() < 0.03;
    assert!(is_right, "{level} at {second} s instead of {expected}");
}

/// The seconds at which the tone starts and ends.
fn ends(samples: &[f32]) -> (f64, f64) {
    let is_loud = |value: &f32| value.abs() > 0.1;
    let first = samples.iter().position(is_loud).unwrap();
    let last = samples.iter().rposition(is_loud).unwrap();
    (first as f64 / 48_000.0, last as f64 / 48_000.0)
}

fn assert_ends(samples: &[f32], expected: (f64, f64)) {
    let found = ends(samples);
    let is_right = (found.0 - expected.0).abs() < 0.001 && (found.1 - expected.1).abs() < 0.001;
    assert!(is_right, "{found:?} instead of {expected:?}");
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_sound_starts_and_ends_exactly_with_its_frames() {
    let dir = project(
        r#"<Sequence from={30} durationInFrames={45}>
  <Audio src={staticFile("tone.wav")} volume={0.5} />
</Sequence>"#,
    );
    let output = oxmotion(dir.path(), &["render", "Main"]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert_eq!(output.stderr, "");
    assert_eq!(output.stdout, "out/Main.mp4 (64x64, 90 frames, 3.00 s)\n");
    let video = dir.path().join("out/Main.mp4");
    assert_eq!(streams(&video), "h264 aac");
    let samples = left(&video);
    assert_ends(&samples, (1.0, 2.5));
    assert_level(&samples, 0.5, 0.0);
    assert_level(&samples, 1.75, 0.25);
    assert_level(&samples, 2.75, 0.0);

    // Only a part of the video, which starts in the middle of the sound.
    let part = ["render", "Main", "--frames", "45-89", "-o", "part.mp4"];
    assert_eq!(oxmotion(dir.path(), &part).code, 0);
    let samples = left(&dir.path().join("part.mp4"));
    assert_ends(&samples, (0.0, 1.0));
}

#[test]
#[ignore = "needs FFmpeg"]
fn volumes_change_and_sounds_add_up() {
    let dir = project(
        r#"<Box>
  <Audio src={staticFile("tone.wav")} volume={(f) => interpolate(f, [0, 60], [0, 0.5], { extrapolateRight: "clamp" })} />
  <Sequence from={75}><Audio src={staticFile("tone.wav")} volume={0.5} /></Sequence>
</Box>"#,
    );
    let output = oxmotion(dir.path(), &["render", "Main"]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    let samples = left(&dir.path().join("out/Main.mp4"));
    assert_level(&samples, 0.5, 0.065);
    assert_level(&samples, 1.0, 0.127);
    assert_level(&samples, 2.25, 0.25);
    // Both start with a whole wave.
    assert_level(&samples, 2.75, 0.5);
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_video_that_plays_nothing_has_no_sound() {
    let dir = project(r#"<Audio src={staticFile("tone.wav")} muted />"#);
    let output = oxmotion(dir.path(), &["render", "Main", "--frames", "0-9"]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert_eq!(streams(&dir.path().join("out/Main.mp4")), "h264");
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_file_without_a_sound_ends_the_render() {
    let dir = project(r#"<Audio src="src/index.tsx" />"#);
    let video = dir.path().join("old.mp4");
    std::fs::write(&video, "the old video").unwrap();
    let output = oxmotion(dir.path(), &["render", "Main", "-o", "old.mp4"]);
    assert_eq!(output.code, 1);
    let expected = "error: src/index.tsx:2:20: <Audio>: can't read the sound of src/index.tsx: ";
    assert!(output.stderr.starts_with(expected), "{}", output.stderr);
    assert_eq!(output.stderr.lines().count(), 1, "{}", output.stderr);
    assert_eq!(std::fs::read_to_string(&video).unwrap(), "the old video");
    let names = std::fs::read_dir(dir.path()).unwrap();
    let is_part = |name: std::ffi::OsString| name.to_string_lossy().ends_with(".part");
    assert!(!names.into_iter().any(|e| is_part(e.unwrap().file_name())));
}

#[test]
#[ignore = "needs FFmpeg"]
fn sounds_that_are_too_loud_together_are_a_warning() {
    let dir = project(
        r#"<Sequence from={30}>
  {[1, 2, 3].map(() => <Audio src={staticFile("tone.wav")} />)}
</Sequence>"#,
    );
    let output = oxmotion(dir.path(), &["render", "Main"]);
    let warning = "the sounds are too loud together, by up to 4 dB in frame 30, so they sound distorted there; play some of them with a lower volume";
    assert_eq!(output.code, 0);
    assert_eq!(output.stderr, format!("warning: {warning}\n"));
    let strict = oxmotion(dir.path(), &["render", "Main", "--strict", "-o", "a.mp4"]);
    assert_eq!(strict.code, 1);
    assert_eq!(
        strict.stderr,
        format!("warning: {warning}\nerror: stopped because of the warnings, as --strict asks\n")
    );
    assert!(!dir.path().join("a.mp4").exists());
}

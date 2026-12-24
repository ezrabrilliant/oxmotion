//! What a project plays. The tests that need FFmpeg are skipped by a plain `cargo test`.

use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use oxmotion_render::{
    Event, Ffmpeg, Project, RenderError, RenderOptions, RenderedFrame, Sound, Video, WarningLog,
};

/// A project with a composition of one second, whose component returns `element`.
fn project(element: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for folder in ["src", "public"] {
        std::fs::create_dir(dir.path().join(folder)).unwrap();
    }
    let entry = format!(
        r#"import {{ Audio, Composition, Sequence, staticFile, useCurrentFrame }} from "oxmotion";
const fail = (message: string) => {{ throw new Error(message); }};
const Main = () => {{ const frame = useCurrentFrame(); return {element}; }};
export default <Composition id="Main" component={{Main}} width={{16}} height={{16}} fps={{30}} durationInFrames={{30}} />;
"#
    );
    std::fs::write(dir.path().join("src/index.tsx"), entry).unwrap();
    std::fs::write(dir.path().join("public/a.mp3"), "not a sound").unwrap();
    dir
}

fn load(root: &Path) -> Project {
    let options = RenderOptions {
        system_fonts: false,
        ..RenderOptions::default()
    };
    Project::load(root, "src/index.tsx", options).unwrap()
}

#[test]
fn frames_come_with_what_they_play() {
    let dir = project(
        r#"<Sequence from={2}>
  <Audio src={staticFile("a.mp3")} />
  {frame === 4 ? fail("no") : null}
</Sequence>"#,
    );
    let mut counts = Vec::new();
    let mut add = |frame: RenderedFrame| {
        counts.push((frame.pixels.is_ok(), frame.sounds.len()));
        Ok::<_, RenderError>(())
    };
    let project = load(dir.path());
    let cancelled = AtomicBool::new(false);
    project
        .render_frames("Main", 0..=5, 2, &cancelled, &mut add)
        .unwrap();
    let silent = (true, 0);
    let playing = (true, 1);
    assert_eq!(
        counts,
        [silent, silent, playing, playing, (false, 0), playing]
    );
}

#[test]
fn a_missing_file_fails_the_frame_that_plays_it() {
    let dir = project(r#"<Sequence from={3}><Audio src={staticFile("b.mp3")} /></Sequence>"#);
    let project = load(dir.path());
    let mut errors = Vec::new();
    let mut add = |frame: RenderedFrame| {
        errors.push(frame.pixels.err().map(|error| error.to_string()));
        Ok::<_, RenderError>(())
    };
    let cancelled = AtomicBool::new(false);
    project
        .render_frames("Main", 2..=3, 1, &cancelled, &mut add)
        .unwrap();
    assert_eq!(
        errors,
        [
            None,
            Some("src/index.tsx:3:81: <Audio>: public/b.mp3 doesn't exist".into())
        ]
    );
}

#[test]
fn a_soundtrack_has_every_frame() {
    let dir = project(
        r#"<Sequence from={10} durationInFrames={9}>
  <Audio src={staticFile("b.mp3")} />
  {frame === 14 ? fail("no") : null}
</Sequence>"#,
    );
    let project = load(dir.path());
    let cancelled = AtomicBool::new(false);
    let track = project.soundtrack("Main", &cancelled).unwrap();
    assert_eq!(track.frames(), 30);
    let clips: Vec<(u32, usize, f64)> = track
        .clips()
        .iter()
        .map(|clip| (clip.first_frame, clip.volumes.len(), clip.sound.elapsed))
        .collect();
    // The failed frame is silent, and the sound goes on behind it.
    assert_eq!(clips, [(10, 4, 0.0), (15, 4, 5.0 / 30.0)]);
    cancelled.store(true, Ordering::Relaxed);
    let result = project.soundtrack("Main", &cancelled);
    assert!(matches!(result, Err(RenderError::Cancelled)));
}

#[test]
fn a_soundtrack_ends_with_a_frame_that_takes_too_long() {
    let dir = project("frame === 3 ? (() => { for (;;); })() : null");
    let options = RenderOptions {
        system_fonts: false,
        js: oxmotion_render::LoadOptions {
            // Loading has to fit into it too, on any machine.
            time_budget: std::time::Duration::from_secs(2),
            ..Default::default()
        },
        ..RenderOptions::default()
    };
    let project = Project::load(dir.path(), "src/index.tsx", options).unwrap();
    let error = project.soundtrack("Main", &AtomicBool::new(false));
    let error = error.unwrap_err().to_string();
    assert_eq!(error, "frame 3: JS ran longer than 2000 ms");
}

fn files(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.collect()
}

/// The video isn't there before it has its sound.
#[test]
#[ignore = "needs FFmpeg"]
fn a_render_can_be_cancelled_while_the_sound_is_added() {
    let dir = project(r#"<Audio src={staticFile("tone.wav")} />"#);
    let tone = dir.path().join("public/tone.wav");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=1"])
        .arg(tone)
        .status();
    assert!(status.unwrap().success());
    let output = dir.path().join("out/video.mp4");
    let video = Video::new("Main", &output);
    let project = load(dir.path());
    let ffmpeg = Ffmpeg::find().unwrap();
    let cancelled = AtomicBool::new(false);
    let mut warnings = WarningLog::default();
    let mut frames = 0;
    let report = |event| match event {
        Event::Sound => cancelled.store(true, Ordering::Relaxed),
        _ => frames += 1,
    };
    let result = project.render_video(&video, &ffmpeg, &cancelled, &mut warnings, report);
    assert!(matches!(result, Err(RenderError::Cancelled)), "{result:?}");
    assert_eq!(frames, 30);
    assert_eq!(files(output.parent().unwrap()), [""; 0]);

    let cancelled = AtomicBool::new(false);
    let result = project.render_video(&video, &ffmpeg, &cancelled, &mut warnings, |_| {});
    assert_eq!(result.unwrap(), 30);
    assert_eq!(files(output.parent().unwrap()), ["video.mp4"]);
}

/// For users of the library, who can play a soundtrack in their own way.
#[test]
fn a_sound_can_be_made_by_hand() {
    let sound = Sound {
        src: "public/a.mp3".into(),
        start: 0.0,
        end: None,
        elapsed: 0.0,
        rate: 1.0,
        is_loop: false,
        volume: 1.0,
        is_of_video: false,
        source: None,
    };
    let mut track = oxmotion_render::Soundtrack::new(30.0);
    track.push(vec![sound]);
    assert_eq!(track.clips()[0].volumes, [1.0]);
}

/// The volume moves on to that of the next frame, also if that isn't in the video.
#[test]
#[ignore = "needs FFmpeg"]
fn a_part_of_a_video_ends_like_the_whole_one() {
    let dir = project(r#"<Audio src={staticFile("tone.wav")} volume={(f) => (f < 16 ? 0 : 1)} />"#);
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=1"])
        .arg(dir.path().join("public/tone.wav"))
        .status()
        .unwrap();
    assert!(status.success());
    let output = dir.path().join("part.mp4");
    let video = Video {
        frames: Some(0..=15),
        ..Video::new("Main", &output)
    };
    let ffmpeg = Ffmpeg::find().unwrap();
    let mut warnings = WarningLog::default();
    let cancelled = AtomicBool::new(false);
    load(dir.path())
        .render_video(&video, &ffmpeg, &cancelled, &mut warnings, |_| {})
        .unwrap();
    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(output)
        .args(["-f", "f32le", "-ac", "1", "-"])
        .output()
        .unwrap();
    let (samples, _) = decoded.stdout.as_chunks::<4>();
    let samples = samples.iter().map(|&bytes| f32::from_le_bytes(bytes));
    let peaks: Vec<f32> = samples
        .collect::<Vec<_>>()
        .chunks(1600)
        .map(|frame| frame.iter().fold(0.0, |peak: f32, v| peak.max(v.abs())))
        .collect();
    // FFmpeg's tone has a level of 1/8, and its AAC makes the sudden end a bit louder.
    assert!(peaks[13] < 0.01, "{peaks:?}");
    assert!((0.1..0.25).contains(&peaks[15]), "{peaks:?}");
}

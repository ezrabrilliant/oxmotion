//! End-to-end tests of `<Video>`. They need FFmpeg, so a plain `cargo test` skips them; run them
//! with `cargo test --workspace -- --ignored`.

mod common;

use std::path::Path;
use std::process::Command;

use common::{command, oxmotion, run, write_project};

/// Runs FFmpeg, and returns what it writes.
fn ffmpeg(arguments: &[&str]) -> Vec<u8> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error"])
        .args(arguments)
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    output.stdout
}

/// Two seconds at 30 frames per second, with a video of one second at 15. Its pictures get
/// brighter, by 14 of 255 each, and its tone of 1 kHz plays in its second half.
fn project(element: &str) -> tempfile::TempDir {
    let dir = write_project(&format!(
        r#"import {{ Audio, Box, Composition, Fill, Sequence, Video, staticFile }} from "oxmotion";
const Main = () =>
<Fill style={{{{ background: "white" }}}}>{element}</Fill>;
export default <Composition id="Main" component={{Main}} width={{64}} height={{64}} fps={{30}} durationInFrames={{60}} />;
"#
    ));
    let public = dir.path().join("public");
    std::fs::create_dir(&public).unwrap();
    let pictures = "color=black:s=64x64:r=15:d=1,geq=lum='16+12*N':cb=128:cr=128,format=yuv420p";
    let tone = "aevalsrc='if(gte(t,0.5),0.5*sin(2*PI*1000*t),0)':s=48000:d=1:c=stereo";
    let inputs = ["-f", "lavfi", "-i", pictures, "-f", "lavfi", "-i", tone];
    let clip = public.join("clip.mov");
    let output = ["-qp", "0", "-c:a", "pcm_s16le", clip.to_str().unwrap()];
    ffmpeg(&[&inputs[..], &output].concat());
    let silent = public.join("silent.mp4");
    let output = ["-map", "0:v", "-qp", "0", silent.to_str().unwrap()];
    ffmpeg(&[&inputs[..], &output].concat());
    dir
}

/// Which picture of the clip each frame of a video shows, or -1 for none.
fn shown(video: &Path) -> Vec<i32> {
    let input = ["-i", video.to_str().unwrap()];
    let output = [
        "-vf",
        "scale=1:1:flags=area",
        "-pix_fmt",
        "gray",
        "-f",
        "rawvideo",
        "-",
    ];
    let grays = ffmpeg(&[&input[..], &output].concat());
    // The background is white.
    let picture = |gray: u8| match gray {
        230.. => -1,
        gray => (f64::from(gray) / (12.0 * 255.0 / 219.0)).round() as i32,
    };
    grays.into_iter().map(picture).collect()
}

/// When the tone starts and ends, in seconds, or `None` if a video has no sound.
fn tones(video: &Path) -> Option<Vec<(f64, f64)>> {
    let streams = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type",
            "-of",
            "csv=p=0",
        ])
        .arg(video)
        .output()
        .unwrap();
    if !String::from_utf8(streams.stdout).unwrap().contains("audio") {
        return None;
    }
    let input = ["-i", video.to_str().unwrap()];
    let output = [
        "-map", "0:a", "-f", "f32le", "-ac", "1", "-ar", "48000", "-",
    ];
    let bytes = ffmpeg(&[&input[..], &output].concat());
    let samples = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes));
    let mut tones: Vec<(f64, f64)> = Vec::new();
    for (index, value) in samples.enumerate() {
        let time = index as f64 / 48_000.0;
        if value.abs() > 0.1 {
            match tones.last_mut() {
                Some((_, end)) if time - *end < 0.01 => *end = time,
                _ => tones.push((time, time)),
            }
        }
    }
    Some(tones)
}

/// Renders the project, and checks what each frame shows and when the tone plays.
#[track_caller]
fn check(element: &str, picture: impl Fn(i32) -> i32, tones_at: Option<&[(f64, f64)]>) {
    let dir = project(element);
    let output = oxmotion(dir.path(), &["render", "Main"]);
    assert_eq!((output.code, output.stderr.as_str()), (0, ""), "{element}");
    assert_eq!(output.stdout, "out/Main.mp4 (64x64, 60 frames, 2.00 s)\n");
    let video = dir.path().join("out/Main.mp4");
    let expected: Vec<i32> = (0..60).map(picture).collect();
    assert_eq!(shown(&video), expected, "{element}");
    let found = tones(&video);
    let is_right = match (&found, tones_at) {
        (None, None) => true,
        (Some(found), Some(expected)) => {
            // A change of the speed can move it a bit.
            let near = |a: f64, b: f64| (a - b).abs() < 0.005;
            let mut pairs = found.iter().zip(expected);
            found.len() == expected.len() && pairs.all(|(a, b)| near(a.0, b.0) && near(a.1, b.1))
        }
        _ => false,
    };
    assert!(is_right, "{element}: {found:?} instead of {tones_at:?}");
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_video_plays_its_pictures_and_its_sound() {
    // Each picture is on for two frames, and the last one stays.
    check(
        r#"<Video src={staticFile("clip.mov")} />"#,
        |frame| (frame / 2).min(14),
        Some(&[(0.5, 1.0)]),
    );
    check(
        r#"<Sequence from={15} durationInFrames={30}><Video src={staticFile("clip.mov")} /></Sequence>"#,
        |frame| match frame {
            15..45 => (frame - 15) / 2,
            _ => -1,
        },
        Some(&[(1.0, 1.5)]),
    );
    // From 0.3 s to 0.8 s of the file.
    check(
        r#"<Video src={staticFile("clip.mov")} trimBefore={9} trimAfter={24} />"#,
        |frame| ((frame + 9) / 2).min(11),
        Some(&[(0.2, 0.5)]),
    );
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_video_can_be_faster_and_start_again() {
    check(
        r#"<Video src={staticFile("clip.mov")} playbackRate={2} />"#,
        |frame| frame.min(14),
        Some(&[(0.25, 0.5)]),
    );
    check(
        r#"<Video src={staticFile("clip.mov")} loop />"#,
        |frame| frame % 30 / 2,
        Some(&[(0.5, 1.0), (1.5, 2.0)]),
    );
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_video_without_a_sound_adds_none() {
    let pictures = |frame: i32| (frame / 2).min(14);
    check(
        r#"<Video src={staticFile("silent.mp4")} />"#,
        pictures,
        None,
    );
    check(
        r#"<Video src={staticFile("silent.mp4")} loop />"#,
        |frame| frame % 30 / 2,
        None,
    );
    check(
        r#"<Video src={staticFile("clip.mov")} muted />"#,
        pictures,
        None,
    );
    check(
        r#"<Video src={staticFile("clip.mov")} volume={0} />"#,
        pictures,
        Some(&[]),
    );
    // Another sound still plays, but an <Audio> needs one.
    check(
        r#"<Video src={staticFile("silent.mp4")} /><Audio src={staticFile("clip.mov")} />"#,
        pictures,
        Some(&[(0.5, 1.0)]),
    );
    let both =
        r#"<Video src={staticFile("silent.mp4")} /><Audio src={staticFile("silent.mp4")} />"#;
    let dir = project(both);
    let output = oxmotion(dir.path(), &["render", "Main"]);
    assert_eq!(output.code, 1);
    assert!(
        output
            .stderr
            .ends_with("<Audio>: there is no sound in public/silent.mp4\n"),
        "{}",
        output.stderr
    );
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_still_shows_a_video() {
    let dir = project(r#"<Video src={staticFile("clip.mov")} trimBefore={60} />"#);
    let output = oxmotion(
        dir.path(),
        &["still", "Main", "--frame", "20", "-o", "a.png"],
    );
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert_eq!(
        output.stderr,
        "warning: src/index.tsx:3:39: <Video> src: public/clip.mov is over before `trimBefore`, so only its last picture shows\n"
    );
    assert_eq!(shown(&dir.path().join("a.png")), [14]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn problems_are_errors_at_the_element() {
    let dir = project(r#"<Video src={staticFile("missing.mp4")} />"#);
    let output = oxmotion(dir.path(), &["render", "Main"]);
    let error = "src/index.tsx:3:39: <Video>: public/missing.mp4 doesn't exist\n";
    assert_eq!(
        (output.code, output.stderr.as_str()),
        (1, format!("error: frame 0: {error}").as_str())
    );
    let dir = project(r#"<Video src={staticFile("text.mp4")} />"#);
    std::fs::write(dir.path().join("public/text.mp4"), "no video").unwrap();
    let output = oxmotion(dir.path(), &["render", "Main"]);
    assert_eq!(output.code, 1);
    let error = "<Video>: can't decode public/text.mp4: ";
    assert!(output.stderr.contains(error), "{}", output.stderr);
}

/// This one makes its file without FFmpeg, because it isn't there.
#[test]
fn without_ffmpeg_a_video_says_what_to_install() {
    let dir = write_project(
        r#"import { Composition, Video } from "oxmotion";
const Main = () => <Video src="a.mp4" />;
export default <Composition id="Main" component={Main} width={64} height={64} fps={30} durationInFrames={60} />;
"#,
    );
    std::fs::write(dir.path().join("a.mp4"), "").unwrap();
    let mut still = command(dir.path(), &["still", "Main"]);
    still.env("PATH", "").env_remove("OXMOTION_FFMPEG");
    let output = run(&mut still);
    assert_eq!(output.code, 1);
    assert!(output.stderr.contains("<Video>: "), "{}", output.stderr);
    assert!(output.stderr.contains("FFmpeg"), "{}", output.stderr);
}

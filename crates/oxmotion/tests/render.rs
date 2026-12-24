//! End-to-end tests of `oxmotion render`. The ones that need FFmpeg are skipped by a plain
//! `cargo test`; run them with `cargo test --workspace -- --ignored`.

mod common;

use std::path::Path;
use std::process::{Command, Stdio};

use common::{command, oxmotion, run, write_project};

const WIDTH: usize = 320;
const HEIGHT: usize = 48;
const BITS: usize = 16;

/// Each frame shows its own number as 16 black or white blocks, the lowest bit first.
/// Frames take different times, so the workers finish them out of order.
const BARCODE: &str = r#"import { Box, Composition, Fill, useCurrentFrame } from "oxmotion";

function Barcode() {
  const frame = useCurrentFrame();
  let sum = 0;
  for (let i = 0; i < (frame % 7) * 20000; i++) sum += i;
  return (
    <Fill style={{ flexDirection: "row" }}>
      {Array.from({ length: 16 }, (_, bit) => (
        <Box style={{ width: 20, height: 48, background: (frame >> bit) & 1 ? "white" : "black" }} />
      ))}
    </Fill>
  );
}

export default (
  <Composition id="Barcode" component={Barcode} width={320} height={48} fps={30} durationInFrames={90} />
);
"#;

/// The frame numbers a video shows.
fn barcodes(video: &Path) -> Vec<usize> {
    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(video)
        .args(["-f", "rawvideo", "-pix_fmt", "gray", "-"])
        .output()
        .unwrap();
    let read = |frame: &[u8]| {
        let block = WIDTH / BITS;
        let middle = |bit: usize| frame[HEIGHT / 2 * WIDTH + bit * block + block / 2];
        (0..BITS)
            .filter(|bit| middle(*bit) > 127)
            .map(|bit| 1 << bit)
            .sum()
    };
    decoded.stdout.chunks(WIDTH * HEIGHT).map(read).collect()
}

/// What ffprobe says about a video's streams, one `name=value` per line.
fn probe(video: &Path) -> String {
    let entries = "stream=codec_type,codec_name,width,height,pix_fmt,r_frame_rate,nb_frames,duration,color_space";
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            entries,
            "-of",
            "default=nw=1",
        ])
        .arg(video)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    text.lines()
        .map(|line| format!("{}\n", line.trim_end()))
        .collect()
}

fn files(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Whether a render is writing a video in `folder`, which may not exist yet.
#[cfg(unix)]
fn has_part_file(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.path().extension().is_some_and(|end| end == "part"))
    })
}

#[test]
#[ignore = "needs FFmpeg"]
fn every_frame_is_in_the_video_once_and_in_order() {
    let dir = write_project(BARCODE);
    let output = oxmotion(dir.path(), &["render", "Barcode", "--concurrency", "8"]);
    assert_eq!(output.stderr, "");
    assert_eq!(
        output.stdout,
        "out/Barcode.mp4 (320x48, 90 frames, 3.00 s)\n"
    );
    assert_eq!(output.code, 0);
    assert_eq!(files(&dir.path().join("out")), ["Barcode.mp4"]);
    let video = dir.path().join("out/Barcode.mp4");
    assert_eq!(barcodes(&video), (0..90).collect::<Vec<usize>>());
    // One stream, so there is no sound.
    assert_eq!(
        probe(&video),
        "\
codec_name=h264
codec_type=video
width=320
height=48
pix_fmt=yuv420p
color_space=bt709
r_frame_rate=30/1
duration=3.000000
nb_frames=90
"
    );
}

/// Runs only if `OXMOTION_GPU` is set, as `cargo xtask test-gpu` does.
#[test]
#[ignore = "needs FFmpeg"]
fn the_gpu_draws_every_frame_once_and_in_order() {
    if std::env::var_os("OXMOTION_GPU").is_none() {
        return;
    }
    let dir = write_project(BARCODE);
    let args = ["render", "Barcode", "--gpu", "--concurrency", "8"];
    let output = oxmotion(dir.path(), &args);
    let lines: Vec<&str> = output.stderr.lines().collect();
    assert!(
        lines.len() == 1 && lines[0].starts_with("GPU: "),
        "{lines:?}"
    );
    assert_eq!(output.code, 0);
    let video = dir.path().join("out/Barcode.mp4");
    assert_eq!(barcodes(&video), (0..90).collect::<Vec<usize>>());

    // The processor can draw this one and GPUs can't, so the GPU is really used.
    let dir = write_project(&BARCODE.replace("width={320}", "width={50000}"));
    let output = oxmotion(dir.path(), &["render", "Barcode", "--gpu"]);
    let expected = "a frame of 50000x48 pixels is too large for ";
    assert!(output.stderr.contains(expected), "{}", output.stderr);
    assert_eq!(output.code, 2);
}

#[test]
#[ignore = "needs FFmpeg"]
fn two_renders_to_one_output_do_not_damage_each_other() {
    let dir = write_project(BARCODE);
    let start = |frames: &str| {
        command(dir.path(), &["render", "Barcode", "--frames", frames])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    for render in [start("0-59"), start("30-89")] {
        let output = render.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{stderr}");
    }
    assert_eq!(files(&dir.path().join("out")), ["Barcode.mp4"]);
    // The last one to finish wins, and its video is whole.
    let shown = barcodes(&dir.path().join("out/Barcode.mp4"));
    let first: Vec<usize> = (0..60).collect();
    let second: Vec<usize> = (30..90).collect();
    assert!(shown == first || shown == second, "{shown:?}");
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_part_of_the_video_can_be_rendered() {
    let dir = write_project(BARCODE);
    let args = [
        "render", "Barcode", "--frames", "60-74", "-o", "a/b.MP4", "--crf", "30",
    ];
    let output = oxmotion(dir.path(), &args);
    assert_eq!(output.stdout, "a/b.MP4 (320x48, 15 frames, 0.50 s)\n");
    let video = dir.path().join("a/b.MP4");
    assert_eq!(barcodes(&video), (60..75).collect::<Vec<usize>>());
}

#[test]
#[ignore = "needs FFmpeg"]
fn one_frame_is_counted_in_the_singular() {
    let dir = write_project(BARCODE);
    let output = oxmotion(dir.path(), &["render", "Barcode", "--frames", "5-5"]);
    assert_eq!(output.stdout, "out/Barcode.mp4 (320x48, 1 frame, 0.03 s)\n");
    assert_eq!(output.code, 0);
    assert_eq!(barcodes(&dir.path().join("out/Barcode.mp4")), [5]);
}

/// The same barcode, but each frame shows the frame number plus the `offset` prop.
const OFFSET: &str = r#"import { Box, Composition, Fill, useCurrentFrame } from "oxmotion";

function Offset({ offset }: { offset: number }) {
  const value = useCurrentFrame() + offset;
  return (
    <Fill style={{ flexDirection: "row" }}>
      {Array.from({ length: 16 }, (_, bit) => (
        <Box style={{ width: 20, height: 48, background: (value >> bit) & 1 ? "white" : "black" }} />
      ))}
    </Fill>
  );
}

export default (
  <Composition id="Offset" component={Offset} width={320} height={48} fps={30} durationInFrames={90}
    defaultProps={{ offset: 0 }} />
);
"#;

#[test]
#[ignore = "needs FFmpeg"]
fn props_come_from_a_file_or_from_json() {
    let dir = write_project(OFFSET);
    std::fs::write(dir.path().join("props.json"), r#"{ "offset": 5 }"#).unwrap();
    let file = oxmotion(
        dir.path(),
        &[
            "render",
            "Offset",
            "--frames",
            "0-9",
            "--props",
            "props.json",
        ],
    );
    assert_eq!(file.code, 0, "{}", file.stderr);
    let video = dir.path().join("out/Offset.mp4");
    assert_eq!(barcodes(&video), (5..15).collect::<Vec<usize>>());

    let json = oxmotion(
        dir.path(),
        &[
            "render",
            "Offset",
            "--frames",
            "0-9",
            "-o",
            "json.mp4",
            "--props",
            r#"{ "offset": 20 }"#,
        ],
    );
    assert_eq!(json.code, 0, "{}", json.stderr);
    assert_eq!(
        barcodes(&dir.path().join("json.mp4")),
        (20..30).collect::<Vec<usize>>()
    );
}

/// Every column has its own colour, so the picture has much detail for the encoder to lose.
const TEXTURE: &str = r#"import { Box, Composition, Fill, useCurrentFrame } from "oxmotion";

function Texture() {
  const frame = useCurrentFrame();
  return (
    <Fill style={{ flexDirection: "row" }}>
      {Array.from({ length: 320 }, (_, column) => (
        <Box style={{ width: 1, height: 48, background: `rgb(${(column * 97 + frame * 31) % 256}, ${(column * 53 + frame * 7) % 256}, ${(column * 151) % 256})` }} />
      ))}
    </Fill>
  );
}

export default (
  <Composition id="Texture" component={Texture} width={320} height={48} fps={30} durationInFrames={90} />
);
"#;

#[test]
#[ignore = "needs FFmpeg"]
fn crf_sets_the_quality() {
    let dir = write_project(TEXTURE);
    let size = |crf: &str, name: &str| {
        let args = [
            "render", "Texture", "--frames", "0-29", "--crf", crf, "-o", name,
        ];
        let output = oxmotion(dir.path(), &args);
        assert_eq!((output.code, output.stderr.as_str()), (0, ""));
        std::fs::metadata(dir.path().join(name)).unwrap().len()
    };
    let lossless = size("0", "lossless.mp4");
    let smallest = size("51", "smallest.mp4");
    assert!(
        lossless > 4 * smallest,
        "crf 0 gave {lossless} bytes and crf 51 gave {smallest} bytes"
    );
}

/// The barcodes are only 48 pixels high, so NVENC refuses them, if there is one.
#[test]
#[ignore = "needs FFmpeg"]
fn a_chip_that_cannot_encode_is_no_mistake_in_the_project() {
    let dir = write_project(BARCODE);
    for (options, start, end) in [
        (
            &["--encoder", "nvenc"][..],
            "error: NVENC can't encode this video here: ",
            "at least 146x50 and at most 4096x4096 pixels. Without --encoder, oxmotion encodes on the processor\n",
        ),
        (
            &["--encoder", "qsv", "--crf", "0"],
            "error: Quick Sync can't encode without loss, ",
            "The best that it can do is 1\n",
        ),
    ] {
        let output = oxmotion(dir.path(), &[&["render", "Barcode"], options].concat());
        let text = &output.stderr;
        assert!(text.starts_with(start) && text.ends_with(end), "{text}");
        assert_eq!((output.code, output.stdout.as_str()), (2, ""));
        assert!(files(&dir.path().join("out")).is_empty() || !dir.path().join("out").exists());
    }
}

/// A project that warns on every frame, and fails at frame 20.
fn warning_project() -> tempfile::TempDir {
    write_project(
        r#"import { Box, Composition, useCurrentFrame } from "oxmotion";

function Main() {
  const frame = useCurrentFrame();
  if (frame === 20) throw new Error("boom");
  Math.random();
  return <Box style={{ width: `${frame}vw` }} />;
}

export default <Composition id="Main" component={Main} width={64} height={64} fps={30} durationInFrames={30} />;
"#,
    )
}

const WARNING: &str = "warning: src/index.tsx:7:10: <Box> style.width: expected a length such as 12px or 50%, found \"0vw\" (character 1)";
const HINT: &str = "hint: Math.random() returns other values in each frame, but the same ones in each render. For values that stay, use random(seed)";

#[test]
#[ignore = "needs FFmpeg"]
fn warnings_are_counted_and_strict_makes_them_errors() {
    let dir = warning_project();
    let output = oxmotion(dir.path(), &["render", "Main", "--frames", "0-9"]);
    assert_eq!(
        output.stderr,
        format!("{HINT} (10 times)\n{WARNING} (10 times)\n")
    );
    assert_eq!(output.code, 0);

    let args = [
        "render",
        "Main",
        "--frames",
        "0-9",
        "--strict",
        "-o",
        "strict.mp4",
    ];
    let strict = oxmotion(dir.path(), &args);
    assert_eq!(
        strict.stderr,
        format!("{HINT}\n{WARNING}\nerror: stopped because of the warnings, as --strict asks\n")
    );
    assert_eq!((strict.code, strict.stdout.as_str()), (1, ""));
    assert_eq!(files(dir.path()), ["out", "src"]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn console_messages_are_printed_in_order_and_strict_ignores_them() {
    let dir = write_project(
        r#"import { Box, Composition, useCurrentFrame } from "oxmotion";
console.log("loading");
function Main() {
  useCurrentFrame() % 2 ? console.warn("odd") : console.log("even");
  return <Box />;
}
export default <Composition id="Main" component={Main} width={64} height={64} fps={30} durationInFrames={4} />;
"#,
    );
    let output = oxmotion(dir.path(), &["render", "Main", "--strict"]);
    let expected = "\
[log] src/index.tsx:2:9: loading
[log] src/index.tsx:4:57: frame 0: even
[warn] src/index.tsx:4:35: frame 1: odd
[log] src/index.tsx:4:57: frame 2: even
[warn] src/index.tsx:4:35: frame 3: odd
";
    assert_eq!(output.stderr, expected);
    assert_eq!(output.code, 0);
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_failed_render_keeps_the_old_video() {
    let dir = warning_project();
    std::fs::write(dir.path().join("old.mp4"), "the old video").unwrap();
    let output = oxmotion(dir.path(), &["render", "Main", "-o", "old.mp4"]);
    assert_eq!(output.code, 1);
    let (warnings, error) = output.stderr.split_once("error: ").unwrap();
    assert!(warnings.contains("(20 times)"), "{warnings}");
    assert!(
        error.starts_with("frame 20 · <Main>\nError: boom"),
        "{error}"
    );
    assert_eq!(files(dir.path()), ["old.mp4", "src"]);
    let old = std::fs::read_to_string(dir.path().join("old.mp4")).unwrap();
    assert_eq!(old, "the old video");
}

#[test]
#[ignore = "needs FFmpeg"]
fn odd_sizes_are_errors() {
    let dir = write_project(&BARCODE.replace("height={48} fps", "height={47} fps"));
    let output = oxmotion(dir.path(), &["render", "Barcode"]);
    assert_eq!(
        output.stderr,
        "error: an MP4 video needs an even width and height, but this one is 320x47\n"
    );
    assert_eq!(output.code, 1);
}

/// Windows can't send Ctrl+C to a single program, so this runs on Linux and macOS.
#[cfg(unix)]
#[test]
#[ignore = "needs FFmpeg"]
fn ctrl_c_stops_the_render_and_cleans_up() {
    use std::time::{Duration, Instant};

    let long = BARCODE.replace("durationInFrames={90}", "durationInFrames={100000}");
    let dir = write_project(&long);
    let mut render = command(dir.path(), &["render", "Barcode"])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let out = dir.path().join("out");
    let start = Instant::now();
    while !has_part_file(&out) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "it never started"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let id = render.id().to_string();
    assert!(
        Command::new("kill")
            .args(["-INT", &id])
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(render.wait().unwrap().code(), Some(130));
    assert_eq!(files(&dir.path().join("out")), [""; 0]);
}

/// `nohup` makes the program ignore the hang-up that a closed terminal sends. The render
/// must go on then, and still stop when it's told to.
#[cfg(unix)]
#[test]
#[ignore = "needs FFmpeg"]
fn a_hang_up_under_nohup_is_ignored_and_a_terminate_stops_the_render() {
    use std::time::{Duration, Instant};

    let long = BARCODE.replace("durationInFrames={90}", "durationInFrames={100000}");
    let dir = write_project(&long);
    // nohup runs the program in its own place, so the process id stays the same.
    let mut render = Command::new("nohup")
        .arg(env!("CARGO_BIN_EXE_oxmotion"))
        .args(["render", "Barcode"])
        .current_dir(dir.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let out = dir.path().join("out");
    let start = Instant::now();
    while !has_part_file(&out) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "it never started"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let id = render.id().to_string();
    assert!(
        Command::new("kill")
            .args(["-HUP", &id])
            .status()
            .unwrap()
            .success()
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        render.try_wait().unwrap().is_none(),
        "the hang-up stopped the render"
    );
    assert!(
        Command::new("kill")
            .args(["-TERM", &id])
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(render.wait().unwrap().code(), Some(130));
    assert_eq!(files(&dir.path().join("out")), [""; 0]);
}

#[test]
fn wrong_arguments_exit_with_2() {
    let dir = write_project(BARCODE);
    for (args, message) in [
        (
            &["-o", "video.mov"][..],
            "error: the output needs a name that ends in .mp4, such as out/video.mp4 (got video.mov)\n",
        ),
        (
            &["--frames", "5"],
            "error: invalid value '5' for '--frames <A-B>': write the first and the last frame, for example 0-89\n",
        ),
        (
            &["--crf", "52"],
            "error: invalid value '52' for '--crf <N>': 52 is not in 0..=51\n",
        ),
        (
            &["--encoder", "gpu"],
            "error: invalid value 'gpu' for '--encoder <ENCODER>'\n  [possible values: x264, nvenc, qsv]\n",
        ),
        (
            &["--concurrency", "0"],
            "error: invalid value '0' for '--concurrency <N>': 0 is not in 1..=65535\n",
        ),
    ] {
        let output = oxmotion(dir.path(), &[&["render", "Barcode"], args].concat());
        assert!(output.stderr.starts_with(message), "{}", output.stderr);
        assert_eq!((output.code, output.stdout.as_str()), (2, ""));
    }
    assert_eq!(files(dir.path()), ["src"]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn compositions_and_frames_must_exist() {
    let dir = write_project(BARCODE);
    for (args, message) in [
        (
            &["render", "Intro"][..],
            "error: there is no composition \"Intro\"; available: Barcode\n",
        ),
        (
            &["render", "Barcode", "--frames", "80-90"],
            "error: composition \"Barcode\" has 90 frames, so frame 90 doesn't exist\n",
        ),
    ] {
        let output = oxmotion(dir.path(), args);
        assert_eq!((output.code, output.stderr.as_str()), (2, message));
    }
    assert_eq!(files(dir.path()), ["src"]);
}

#[test]
fn without_ffmpeg_nothing_starts() {
    let dir = write_project(BARCODE);
    let output = run(command(dir.path(), &["render", "Barcode"]).env("PATH", ""));
    let expected = "error: oxmotion needs FFmpeg 6 or newer for videos and sound, but there is no ffmpeg on the PATH. Install it with";
    assert!(output.stderr.starts_with(expected), "{}", output.stderr);
    assert_eq!(output.code, 2);
    assert_eq!(files(dir.path()), ["src"]);
}

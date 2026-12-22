use std::path::Path;
use std::process::Command;

const INDEX: &str = r#"import { Box, Composition, Fill, useCurrentFrame } from "oxmotion";

function Main({ color }: { color: string }) {
  return (
    <Fill style={{ background: color }}>
      <Box style={{ width: useCurrentFrame(), height: 5, background: "blue", zIndex: 1 }} />
      <Box style={{ zIndex: 1 }} />
    </Fill>
  );
}

export default (
  <Composition id="Main" component={Main} width={20} height={10} fps={30} durationInFrames={30}
    defaultProps={{ color: "red" }} />
);
"#;

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/index.tsx"), INDEX).unwrap();
    dir
}

struct Output {
    code: i32,
    stdout: String,
    stderr: String,
}

/// Runs `oxmotion` in `folder`.
fn oxmotion(folder: &Path, args: &[&str]) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_oxmotion"))
        .current_dir(folder)
        .args(args)
        .output()
        .unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap().replace('\\', "/");
    Output {
        code: output.status.code().unwrap(),
        stdout: text(output.stdout),
        stderr: text(output.stderr),
    }
}

/// The RGBA pixel at (x, y) of a PNG file.
fn pixel(path: &Path, x: usize, y: usize) -> [u8; 4] {
    let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (20, 10));
    pixels[(y * 20 + x) * 4..][..4].try_into().unwrap()
}

#[test]
fn writes_a_png_and_lists_each_warning_once() {
    let dir = project();
    let output = oxmotion(dir.path(), &["still", "Main", "--frame", "8"]);
    assert_eq!(output.stdout, "out/Main.png (20x10, frame 8)\n");
    assert_eq!(
        output.stderr,
        "\
warning: src/index.tsx:6:7: <Box> style.zIndex isn't supported, so it has no effect
warning: src/index.tsx:7:7: <Box> style.zIndex isn't supported, so it has no effect
"
    );
    assert_eq!(output.code, 0);
    let image = dir.path().join("out/Main.png");
    assert_eq!(pixel(&image, 7, 2), [0, 0, 255, 255]);
    assert_eq!(pixel(&image, 8, 2), [255, 0, 0, 255]);
}

#[test]
fn props_come_from_json_or_a_file() {
    let dir = project();
    std::fs::write(dir.path().join("props.json"), r#"{ "color": "lime" }"#).unwrap();
    for (props, expected) in [
        (r#"{"color":"white"}"#, [255, 255, 255, 255]),
        ("props.json", [0, 255, 0, 255]),
    ] {
        let args = ["still", "Main", "--props", props, "-o", "a/b/still.PNG"];
        let output = oxmotion(dir.path(), &args);
        assert_eq!(output.code, 0, "{}", output.stderr);
        assert_eq!(pixel(&dir.path().join("a/b/still.PNG"), 15, 8), expected);
    }
}

#[test]
fn wrong_arguments_exit_with_2() {
    let dir = project();
    for (args, message) in [
        (
            &["still", "Intro"][..],
            "error: there is no composition \"Intro\"; available: Main\n",
        ),
        (
            &["still", "Main", "--frame", "30"],
            "error: composition \"Main\" has 30 frames, so frame 30 doesn't exist\n",
        ),
        (
            &["still", "Main", "-o", "still.jpg"],
            "error: a still is a PNG image, so still.jpg must end in .png\n",
        ),
        (
            &["still", "Main", "--props", "{color}"],
            "error: --props isn't valid JSON: key must be a string at line 1 column 2\n",
        ),
    ] {
        let output = oxmotion(dir.path(), args);
        assert_eq!((output.code, output.stderr.as_str()), (2, message));
        assert_eq!(output.stdout, "");
    }
    assert!(!dir.path().join("out").exists());

    let missing = oxmotion(dir.path(), &["still", "Main", "--props", "none.json"]);
    assert_eq!(missing.code, 2);
    let expected = "error: can't read the props file none.json: ";
    assert!(missing.stderr.starts_with(expected), "{}", missing.stderr);

    let elsewhere = oxmotion(&dir.path().join("src"), &["still", "Main"]);
    assert_eq!(elsewhere.code, 2);
    let expected = "error: there is no src/index.tsx in ";
    assert!(
        elsewhere.stderr.starts_with(expected),
        "{}",
        elsewhere.stderr
    );
}

#[test]
fn a_project_that_fails_to_render_exits_with_1() {
    let dir = project();
    std::fs::write(dir.path().join("src/index.tsx"), "export default 5 +;").unwrap();
    let output = oxmotion(dir.path(), &["still", "Main"]);
    assert_eq!(output.code, 1);
    let expected = "error: src/index.tsx:1:19: ";
    assert!(output.stderr.starts_with(expected), "{}", output.stderr);
}

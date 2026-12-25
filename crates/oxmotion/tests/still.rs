mod common;

use std::path::Path;

use common::{command, oxmotion, run, write_project};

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

/// A composition with an unknown prop whose component throws while rendering.
const THROWING: &str = r#"import { Composition } from "oxmotion";

function Main(): never {
  throw new Error("boom");
}

export default (
  <Composition id="Main" component={Main} width={20} height={10} fps={30} durationInFrames={30}
    unknownProp={1} />
);
"#;

fn project() -> tempfile::TempDir {
    write_project(INDEX)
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

/// Exercise the actual installed font and rasterizer, including Apple's bitmap emoji.
#[test]
fn explicit_emoji_presentation_gets_colour_or_a_warning_about_the_missing_font() {
    for symbol in ["\u{2764}\u{fe0f}", "\u{2600}\u{fe0f}", "\u{26a0}\u{fe0f}"] {
        let dir = write_project(&format!(
            r#"import {{ Composition, Text }} from "oxmotion";
const Main = () => <Text style={{{{ fontSize: 64 }}}}>{symbol}</Text>;
export default <Composition id="Main" component={{Main}} width={{128}} height={{128}} fps={{30}} durationInFrames={{1}} />;
"#
        ));
        let output = oxmotion(dir.path(), &["still", "Main"]);
        assert_eq!(output.code, 0, "{}", output.stderr);
        if !cfg!(target_os = "macos") && output.stderr.contains("no colour emoji font") {
            continue;
        }
        assert!(output.stderr.contains("for emoji"), "{}", output.stderr);
        let file = std::fs::File::open(dir.path().join("out/Main.png")).unwrap();
        let mut reader = png::Decoder::new(std::io::BufReader::new(file))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 128 && p[0].abs_diff(p[2]) > 40),
            "{symbol} was monochrome"
        );
    }
}

#[test]
fn props_come_from_json_or_a_file() {
    let dir = project();
    std::fs::write(dir.path().join("props.json"), r#"{ "color": "lime" }"#).unwrap();
    // PowerShell 5.1 writes a byte order mark before the text of a UTF-8 file.
    std::fs::write(
        dir.path().join("bom.json"),
        "\u{feff}{ \"color\": \"blue\" }",
    )
    .unwrap();
    for (props, expected) in [
        (r#"{"color":"white"}"#, [255, 255, 255, 255]),
        ("props.json", [0, 255, 0, 255]),
        ("bom.json", [0, 0, 255, 255]),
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
            "error: a still is a PNG image, so the output needs a name that ends in .png, such as out/still.png (got still.jpg)\n",
        ),
        (
            &["still", "Main", "-o", ".png"],
            "error: a still is a PNG image, so the output needs a name that ends in .png, such as out/still.png (got .png)\n",
        ),
        (
            &["still", "Main", "--props", "[1]"],
            "error: input props must be a JSON object, got an array\n",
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
fn without_a_gpu_nothing_is_drawn() {
    // wgpu then finds none, because this system doesn't have that interface.
    let missing = if cfg!(windows) { "metal" } else { "dx12" };
    let dir = project();
    let mut still = command(dir.path(), &["still", "Main", "--gpu"]);
    let output = run(still.env("WGPU_BACKEND", missing));
    let expected = format!(
        "error: found no GPU with a driver for Vulkan, DirectX 12 or Metal (WGPU_BACKEND is set to \"{missing}\"). Without --gpu, oxmotion draws on the processor\n"
    );
    assert_eq!(output.stderr, expected);
    assert_eq!((output.code, output.stdout.as_str()), (2, ""));
    assert!(!dir.path().join("out").exists());
}

#[test]
fn the_gpu_must_have_a_known_kind() {
    let dir = project();
    let mut still = command(dir.path(), &["still", "Main", "--gpu"]);
    let output = run(still.env("OXMOTION_GPU", "fast"));
    assert_eq!(
        output.stderr,
        "error: OXMOTION_GPU must be hardware or software (got \"fast\")\n"
    );
    assert_eq!(output.code, 2);

    // An empty one is like none. This stops at the next problem, which needs no GPU.
    let mut still = command(dir.path(), &["still", "Main", "--gpu"]);
    let missing = if cfg!(windows) { "metal" } else { "dx12" };
    let output = run(still.env("OXMOTION_GPU", "").env("WGPU_BACKEND", missing));
    assert!(output.stderr.contains("found no GPU"), "{}", output.stderr);
}

/// Runs only if `OXMOTION_GPU` is set, as `cargo xtask test-gpu` does.
#[test]
fn a_still_can_be_drawn_on_the_gpu() {
    if std::env::var_os("OXMOTION_GPU").is_none() {
        return;
    }
    let dir = project();
    let output = oxmotion(dir.path(), &["still", "Main", "--gpu", "--frame", "8"]);
    assert!(output.stderr.starts_with("GPU: "), "{}", output.stderr);
    assert_eq!(output.stdout, "out/Main.png (20x10, frame 8)\n");
    let image = dir.path().join("out/Main.png");
    assert_eq!(pixel(&image, 7, 2), [0, 0, 255, 255]);
    assert_eq!(pixel(&image, 8, 2), [255, 0, 0, 255]);

    // The processor can draw this one and GPUs can't, so the GPU is really used.
    let index = INDEX.replace("width={20}", "width={50000}");
    std::fs::write(dir.path().join("src/index.tsx"), index).unwrap();
    let output = oxmotion(dir.path(), &["still", "Main", "--gpu"]);
    assert!(
        output
            .stderr
            .contains("error: frame 0: a frame of 50000x10 pixels is too large for ")
            && output
                .stderr
                .ends_with(". Without --gpu, oxmotion draws on the processor\n"),
        "{}",
        output.stderr
    );
    assert_eq!(output.code, 2);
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

#[test]
fn a_picture_that_cannot_be_read_is_an_error_at_its_element() {
    let still = |name: &str, src: &str| {
        let picture = format!("<{name} src=\"{src}\" />");
        let index = INDEX
            .replace("<Box style={{ zIndex: 1 }} />", &picture)
            .replace("Fill,", "Fill, Img, Svg,");
        let dir = write_project(&index);
        std::fs::create_dir(dir.path().join("public")).unwrap();
        for (file, text) in [("text.png", "not an image"), ("cut.svg", "<svg")] {
            std::fs::write(dir.path().join("public").join(file), text).unwrap();
        }
        let output = oxmotion(dir.path(), &["still", "Main"]);
        assert_eq!(output.code, 1);
        let error = output.stderr.lines().last().unwrap().to_string();
        error
            .strip_prefix(&format!("error: frame 0: src/index.tsx:7:7: <{name}>: "))
            .unwrap()
            .to_string()
    };
    assert_eq!(still("Img", "cat.png"), "cat.png doesn't exist");
    assert_eq!(still("Svg", "cat.svg"), "cat.svg doesn't exist");
    assert_eq!(
        still("Img", "text.png"),
        "text.png doesn't exist, but public/text.png does; write \
         staticFile(\"text.png\")"
    );
    assert_eq!(
        still("Img", "public/text.png"),
        "public/text.png is of an unknown kind; only PNG, JPEG and WebP images can be used"
    );
    assert_eq!(
        still("Img", "public/cut.svg"),
        "public/cut.svg is an SVG drawing; use <Svg> instead of <Img>"
    );
    assert_eq!(
        still("Svg", "public/cut.svg"),
        "can't decode public/cut.svg: the document does not have a root node"
    );
}

#[test]
fn a_props_file_that_is_not_utf8_says_to_save_it_as_utf8() {
    let dir = project();
    // PowerShell 5.1's `>` writes UTF-16, which starts with the bytes FF FE.
    std::fs::write(
        dir.path().join("utf16.json"),
        [0xFF, 0xFE, b'{', 0, b'}', 0],
    )
    .unwrap();
    let output = oxmotion(dir.path(), &["still", "Main", "--props", "utf16.json"]);
    assert_eq!(output.code, 2);
    assert_eq!(output.stdout, "");
    assert_eq!(
        output.stderr,
        "error: can't read the props file utf16.json: it isn't UTF-8; save it as UTF-8\n"
    );
}

#[test]
fn a_failed_write_exits_with_2() {
    let dir = project();
    std::fs::create_dir(dir.path().join("d.png")).unwrap();
    let output = oxmotion(dir.path(), &["still", "Main", "-o", "d.png"]);
    assert_eq!(output.code, 2);
    assert_eq!(output.stdout, "");
    let expected = "error: can't write d.png: ";
    assert!(output.stderr.contains(expected), "{}", output.stderr);
}

#[test]
fn warnings_are_printed_before_a_render_error() {
    let dir = project();
    std::fs::write(dir.path().join("src/index.tsx"), THROWING).unwrap();
    let output = oxmotion(dir.path(), &["still", "Main"]);
    assert_eq!(output.code, 1);
    assert_eq!(output.stdout, "");
    let expected = "\
warning: src/index.tsx:8:3: <Composition id=\"Main\"> doesn't support the prop \"unknownProp\", so it has no effect
error: frame 0 · <Main>
";
    assert!(output.stderr.starts_with(expected), "{}", output.stderr);
}

#[test]
fn a_closed_stderr_does_not_fail_a_finished_still() {
    // The project warns, so there is something to write to stderr.
    let dir = project();
    let (reader, writer) = std::io::pipe().unwrap();
    // Nobody reads stderr any more, as after `2>&1 | head -0`.
    drop(reader);
    let output = command(dir.path(), &["still", "Main"])
        .stderr(writer)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(dir.path().join("out/Main.png").is_file());
}

#[test]
fn console_messages_are_printed_also_when_the_render_fails() {
    let dir = write_project(
        r#"import { Box, Composition, useCurrentFrame } from "oxmotion";
console.log("loading");
function Main() {
  const frame = useCurrentFrame();
  console.log("state", { frame, on: true });
  if (frame === 1) throw new Error("boom");
  return <Box />;
}
export default <Composition id="Main" component={Main} width={4} height={4} fps={30} durationInFrames={2} />;
"#,
    );
    let output = oxmotion(dir.path(), &["still", "Main"]);
    assert_eq!(
        output.stderr,
        "[log] src/index.tsx:2:9: loading\n[log] src/index.tsx:5:11: frame 0: state { frame: 0, on: true }\n"
    );
    assert_eq!(
        (output.code, output.stdout.as_str()),
        (0, "out/Main.png (4x4, frame 0)\n")
    );

    let output = oxmotion(dir.path(), &["still", "Main", "--frame", "1"]);
    let (messages, error) = output.stderr.split_once("error: ").unwrap();
    assert!(
        messages.ends_with("frame 1: state { frame: 1, on: true }\n"),
        "{messages}"
    );
    assert!(error.contains("boom"), "{error}");
    assert_eq!(output.code, 1);
}

#[test]
fn licenses_come_with_the_program() {
    let output = oxmotion(Path::new("."), &["licenses"]);
    assert_eq!((output.code, output.stderr.as_str()), (0, ""));
    for text in [
        "MIT or Apache-2.0",
        "The Inter Project Authors",
        "SIL OPEN FONT LICENSE Version 1.1",
        "Copyright (c) 2014 Gaëtan Renaudeau",
        "Copyright (c) Meta Platforms, Inc. and affiliates.",
    ] {
        assert!(
            output.stdout.contains(text),
            "{text} is missing:\n{}",
            output.stdout
        );
    }
}

#[test]
fn many_messages_while_loading_do_not_hide_those_of_the_frame() {
    let dir = write_project(
        r#"import { Box, Composition } from "oxmotion";
for (let i = 0; i < 1002; i++) console.log(i);
const Main = () => { console.error("the frame"); return <Box />; };
export default <Composition id="Main" component={Main} width={4} height={4} fps={30} durationInFrames={1} />;
"#,
    );
    let output = oxmotion(dir.path(), &["still", "Main"]);
    let lines: Vec<&str> = output.stderr.lines().collect();
    assert_eq!(lines.len(), 1002);
    assert_eq!(lines[1000], "[log] … and 2 more messages");
    assert_eq!(
        lines[1001],
        "[error] src/index.tsx:3:30: frame 0: the frame"
    );
}

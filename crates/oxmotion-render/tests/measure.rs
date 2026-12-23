//! `measureText()` and `fitText()`, from a project's TSX to the numbers that it gets.

use std::path::Path;

use oxmotion_core::{ElementTree, LogMessage, StyleValue, Warning};
use oxmotion_render::{FrameRenderer, RenderError, RenderOptions, on_render_thread};

const ENTRY: &str = r#"import { Composition } from "oxmotion";
import { Main } from "./Main";
export default <Composition id="Main" component={Main} width={800} height={600} fps={30} durationInFrames={30} />;
"#;

/// Everything in this font is a lot narrower than in the built-in one.
const HEAD: &str = r#"import { Box, Fill, Text, fitText, loadFont, measureText, staticFile, useCurrentFrame } from "oxmotion";
loadFont({ family: "Brand", src: staticFile("Quicksand.ttf") });
"#;

struct Rendered {
    result: Result<ElementTree, String>,
    warnings: Vec<Warning>,
    logs: Vec<LogMessage>,
}

/// Renders the first frame of a project whose `src/Main.tsx` is `HEAD` and `main`, which starts
/// in line 3.
fn render(main: &str) -> Rendered {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, contents: &[u8]| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    };
    write("src/index.tsx", ENTRY.as_bytes());
    write("src/Main.tsx", format!("{HEAD}{main}").as_bytes());
    let font = include_bytes!("../../../tests/fonts/Quicksand.ttf");
    write("public/Quicksand.ttf", font);
    on_render_thread(|| {
        let mut warnings = Vec::new();
        let mut renderer = match load(dir.path()) {
            Ok(renderer) => renderer,
            Err(error) => {
                return Rendered {
                    result: Err(error.to_string()),
                    warnings,
                    logs: Vec::new(),
                };
            }
        };
        let result = renderer.scene("Main", 0, &mut warnings);
        Rendered {
            result: result.map(|scene| scene.0).map_err(|e| e.to_string()),
            warnings,
            logs: renderer.take_logs(),
        }
    })
}

fn load(root: &Path) -> Result<FrameRenderer, RenderError> {
    let options = RenderOptions {
        system_fonts: false,
        ..RenderOptions::default()
    };
    FrameRenderer::load(root, "src/index.tsx", options)
}

/// What `expression`, a list of numbers, is inside of a component.
fn numbers(expression: &str) -> Vec<f64> {
    let main = format!("export const Main = () => {{ console.log({expression}); return null; }};");
    let rendered = render(&main);
    rendered.result.unwrap();
    assert_eq!(rendered.warnings, []);
    serde_json::from_str(&rendered.logs[0].text).unwrap()
}

fn error(main: &str) -> String {
    render(main).result.unwrap_err()
}

#[test]
fn a_text_is_measured_with_the_fonts_of_the_project() {
    let sizes = numbers(
        r#"["Brand", "Inter"].flatMap((fontFamily) => {
          const { width, height } = measureText("Hello", { fontFamily, fontSize: 100 });
          return [width, height];
        })"#,
    );
    // The font files say how high a line is: 1.25 and 1.21 times the size.
    assert_eq!((sizes[1], sizes[3]), (125.0, 121.0));
    assert!((200.0..260.0).contains(&sizes[0]), "{sizes:?}");
    assert!((200.0..260.0).contains(&sizes[2]), "{sizes:?}");
    assert_ne!(sizes[0], sizes[2]);
}

#[test]
fn numbers_are_texts_and_a_style_is_not_needed() {
    let sizes = numbers(
        r#"[measureText(2026).width, measureText("2026", {}).width, measureText("2026", undefined).width,
           fitText(2026, undefined, { width: 100 }), fitText("2026", {}, { width: 100 })]"#,
    );
    assert!(sizes[0] > 10.0);
    assert_eq!(sizes[0], sizes[1]);
    assert_eq!(sizes[0], sizes[2]);
    assert!(sizes[3] > 10.0);
    assert_eq!(sizes[3], sizes[4]);
}

#[test]
fn a_fitted_text_has_the_width_that_was_asked_for() {
    let sizes = numbers(
        r#"[1, 80, 1600].map((width) => {
          const style = { fontFamily: "Brand", fontWeight: 700 };
          const fontSize = fitText("A title that fits", style, { width });
          return measureText("A title that fits", { ...style, fontSize }).width / width;
        })"#,
    );
    for size in sizes {
        assert!((0.9..=1.0).contains(&size), "{size}");
    }
}

#[test]
fn the_result_can_be_used_in_the_same_frame() {
    let rendered = render(
        r#"export const Main = () => {
          const style = { fontFamily: "Brand" };
          const text = `Frame ${useCurrentFrame()}`;
          return <Text style={{ ...style, fontSize: Math.min(90, fitText(text, style, { width: 300 })) }}>{text}</Text>;
        };"#,
    );
    let tree = rendered.result.unwrap();
    assert_eq!(rendered.warnings, []);
    let size = &tree.nodes[0].style["fontSize"];
    assert!(
        matches!(size, StyleValue::Number(size) if (50.0..=90.0).contains(size)),
        "{size:?}"
    );
}

#[test]
fn half_an_emoji_can_be_measured() {
    let widths = numbers(r#"[measureText("😀".slice(0, 1)).width, measureText("\uFFFD").width]"#);
    assert!(widths[0] > 0.0);
    assert_eq!(widths[0], widths[1]);
}

#[test]
fn mistakes_in_the_style_are_warnings_where_the_function_is_called() {
    let rendered = render(
        r#"const size = () => measureText("Hi", { colour: "red", width: NaN });
export const Main = () => {
  size();
  size();
  fitText("Hi", { alignItems: "center", fontSize: "big" }, { width: 90 });
  return null;
};"#,
    );
    rendered.result.unwrap();
    let warnings: Vec<String> = rendered
        .warnings
        .iter()
        .map(|w| format!("{}: {}", w.source.as_ref().unwrap().line, w.message))
        .collect();
    let of_size = [
        "3: measureText() style.width: the value is NaN, so it was skipped",
        "3: measureText() style.colour isn't supported, so it has no effect",
    ];
    assert_eq!(warnings[..2], of_size);
    assert_eq!(warnings[2..4], of_size);
    assert_eq!(
        warnings[4..],
        ["7: fitText() style.alignItems has no effect: a <Text> has no child boxes to arrange",]
    );
}

#[test]
fn an_unknown_font_is_an_error_where_the_function_is_called() {
    let error = error(
        "export const Main = () => {\n  fitText(\"Hi\", { fontFamily: \"Brnad\" }, { width: 9 });\n  return null;\n};",
    );
    assert_eq!(
        error,
        "frame 0 · <Main>\n\
         Error: fitText(): there is no font family \"Brnad\"; available: Brand, Inter\n\
         \x20   at Main (src/Main.tsx:4:3)"
    );
}

#[test]
fn wrong_arguments_are_errors() {
    for (call, expected) in [
        ("measureText()", "measureText() needs a text, got undefined"),
        (
            "measureText([\"a\"])",
            "measureText() needs a text, got an array",
        ),
        (
            "fitText(\"a\", {})",
            "fitText() needs a width as { width: 1600 }, got undefined",
        ),
        (
            "fitText(\"a\", {}, 90)",
            "fitText() needs a width as { width: 1600 }, got 90",
        ),
        (
            "fitText(\"a\", {}, {})",
            "fitText() width must be a finite number, got undefined",
        ),
        (
            "fitText(\"a\", {}, { width: NaN })",
            "fitText() width must be a finite number, got NaN",
        ),
        (
            "fitText(\"a\", {}, { width: 9, height: 9 })",
            "fitText() can only fit a text in a width, not in a \"height\"",
        ),
    ] {
        let error = error(&format!(
            "export const Main = () => {{ {call}; return null; }};"
        ));
        assert!(error.contains(&format!("Error: {expected}\n")), "{error}");
        assert!(error.contains("src/Main.tsx:3:"), "{error}");
    }
}

/// Fonts are known only after every module has loaded.
#[test]
fn text_cannot_be_measured_outside_of_a_component() {
    let error = error("const size = measureText(\"Hi\");\nexport const Main = () => null;");
    assert!(
        error.contains("measureText() can only be called inside a component while a frame renders"),
        "{error}"
    );
}

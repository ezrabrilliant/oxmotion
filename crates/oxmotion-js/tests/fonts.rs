mod common;

use oxmotion_core::{FontRegistration, FontSlant};
use oxmotion_js::JsEngine;

use common::{ENTRY, load, project};

const MAIN: &str = "export const Main = () => null;\n";

/// Loads a project whose `src/fonts.ts` is `fonts`, imported before the entry's module.
fn fonts_of(fonts: &str) -> Result<Vec<FontRegistration>, String> {
    let entry = format!("import \"./fonts\";\n{ENTRY}");
    let dir = project(&[
        ("src/index.tsx", &entry),
        ("src/Main.tsx", MAIN),
        ("src/fonts.ts", fonts),
    ]);
    load(dir.path())
        .map(|engine| engine.fonts().to_vec())
        .map_err(|e| e.to_string())
}

#[test]
fn load_font_records_the_call_and_its_location() {
    let mut fonts = fonts_of(
        "import { loadFont, staticFile } from \"oxmotion\";\n\
         loadFont({ family: \" Inter \", src: staticFile(\"fonts/Inter.ttf\") });\n\
         loadFont({ family: \"Inter\", src: \"assets/b.otf\", weight: \"bold\", style: \"italic\" });\n",
    )
    .unwrap();
    // Only the line: the column QuickJS reports depends on the call's arguments.
    let lines: Vec<(String, u32)> = fonts
        .iter_mut()
        .map(|font| font.source.take().unwrap())
        .map(|source| (source.file, source.line))
        .collect();
    assert_eq!(
        lines,
        [("src/fonts.ts".into(), 2), ("src/fonts.ts".into(), 3)]
    );
    assert_eq!(
        fonts,
        [
            FontRegistration {
                family: "Inter".into(),
                src: "public/fonts/Inter.ttf".into(),
                weight: None,
                style: None,
                source: None,
            },
            FontRegistration {
                family: "Inter".into(),
                src: "assets/b.otf".into(),
                weight: Some(700.0),
                style: Some(FontSlant::Italic),
                source: None,
            },
        ]
    );
}

#[test]
fn a_project_without_fonts_has_none() {
    assert_eq!(fonts_of("export {};").unwrap(), []);
}

#[test]
fn numeric_and_normal_weights_are_recorded() {
    let fonts = fonts_of(
        "import { loadFont } from \"oxmotion\";\n\
         loadFont({ family: \"Inter\", src: \"a.ttf\", weight: 300 });\n\
         loadFont({ family: \"Inter\", src: \"b.ttf\", weight: \"normal\" });\n",
    )
    .unwrap();
    let weights: Vec<_> = fonts.iter().map(|font| font.weight).collect();
    assert_eq!(weights, [Some(300.0), Some(400.0)]);
}

#[test]
fn bad_font_options_are_errors() {
    let cases = [
        (
            "loadFont({ src: \"a.ttf\" })",
            "loadFont() needs a family name, got undefined",
        ),
        (
            "loadFont({ family: \"Inter\" })",
            "loadFont() needs src, the font file of \"Inter\", got undefined",
        ),
        (
            "loadFont({ family: \"Inter\", src: \"a.ttf\", weight: \"100 900\" })",
            "loadFont() weight must be a number from 1 to 1000, \"normal\" or \"bold\", got \"100 900\". Leave it out for a variable font.",
        ),
        (
            "loadFont({ family: \"Inter\", src: \"a.ttf\", style: \"oblique\" })",
            "loadFont() style must be \"normal\" or \"italic\", got \"oblique\"",
        ),
        (
            "staticFile(\"./a.ttf\")",
            "staticFile(\"./a.ttf\"): write the path relative to public/, with forward slashes, e.g. staticFile(\"fonts/Inter.ttf\")",
        ),
        (
            "staticFile(\"public/a.ttf\")",
            "staticFile(\"public/a.ttf\"): write the path relative to public/, with forward slashes, e.g. staticFile(\"fonts/Inter.ttf\")",
        ),
        (
            "staticFile(undefined)",
            "staticFile() needs the name of a file in public/, got undefined",
        ),
        (
            "loadFont()",
            "loadFont() needs an object with family and src, got undefined",
        ),
        (
            "loadFont({ family: \"Inter\", src: \"a.ttf\", wieght: 700 })",
            "loadFont() doesn't support the option \"wieght\"; it takes family, src, weight and style",
        ),
        (
            "loadFont({ family: \"Inter\", src: \"a.ttf\", weight: true })",
            "loadFont() weight must be a number from 1 to 1000, \"normal\" or \"bold\", got true",
        ),
        (
            "loadFont({ family: \"Inter\", src: \"a.ttf\", weight: \" \" })",
            "loadFont() weight must be a number from 1 to 1000, \"normal\" or \"bold\", got \" \"",
        ),
        (
            "loadFont({ family: \"Inter\", src: \"a.ttf\", weight: 0 })",
            "loadFont() weight must be a number from 1 to 1000, \"normal\" or \"bold\", got 0",
        ),
        (
            "loadFont({ family: \"  \", src: \"a.ttf\" })",
            "loadFont() needs a family name, got \"  \"",
        ),
        (
            "staticFile(\"/a.ttf\")",
            "staticFile(\"/a.ttf\"): write the path relative to public/, with forward slashes, e.g. staticFile(\"fonts/Inter.ttf\")",
        ),
        (
            "staticFile(\"../a.ttf\")",
            "staticFile(\"../a.ttf\"): write the path relative to public/, with forward slashes, e.g. staticFile(\"fonts/Inter.ttf\")",
        ),
        (
            "staticFile(\"fonts/../../a.ttf\")",
            "staticFile(\"fonts/../../a.ttf\"): write the path relative to public/, with forward slashes, e.g. staticFile(\"fonts/Inter.ttf\")",
        ),
        (
            "staticFile(\"..\")",
            "staticFile(\"..\"): write the path relative to public/, with forward slashes, e.g. staticFile(\"fonts/Inter.ttf\")",
        ),
        (
            "staticFile(\"fonts\\\\a.ttf\")",
            "staticFile(\"fonts\\\\a.ttf\"): write the path relative to public/, with forward slashes, e.g. staticFile(\"fonts/Inter.ttf\")",
        ),
        (
            "staticFile(\"\")",
            "staticFile() needs the name of a file in public/, got \"\"",
        ),
    ];
    for (call, expected) in cases {
        let error = fonts_of(&format!(
            "import * as oxmotion from \"oxmotion\";\nconst {{ loadFont, staticFile }} = oxmotion as any;\nvoid loadFont, staticFile;\n{call};\n"
        ))
        .unwrap_err();
        assert!(error.contains(expected), "{call}:\n{error}");
        assert!(error.contains("src/fonts.ts:4:"), "{call}:\n{error}");
    }
}

#[test]
fn load_font_inside_a_component_is_an_error() {
    let main = "import { loadFont } from \"oxmotion\";\n\
        export const Main = () => {\n  loadFont({ family: \"Inter\", src: \"a.ttf\" });\n  return null;\n};\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let error = load(dir.path())
        .unwrap()
        .render_frame("Main", 0)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains(
            "loadFont() must be called at the top level of a module, not inside a component"
        ),
        "{error}"
    );
    assert!(error.contains("src/Main.tsx:3:"), "{error}");
}

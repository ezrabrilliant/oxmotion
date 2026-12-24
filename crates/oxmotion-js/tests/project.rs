mod common;

use oxmotion_js::{JsEngine, JsError, LoadOptions, QuickJsEngine};
use serde_json::json;

use common::{ENTRY, fixture, load, project};

#[test]
fn lists_the_registered_compositions() {
    let engine = load(&fixture("basic")).unwrap();
    let compositions = engine.compositions();
    assert_eq!(compositions.len(), 2);
    assert_eq!(compositions[0].id, "Intro");
    assert_eq!(
        (compositions[0].width, compositions[0].height),
        (1920, 1080)
    );
    assert_eq!(compositions[0].fps, 30.0);
    assert_eq!(compositions[0].duration_in_frames, 150);
    assert_eq!(compositions[0].default_props, json!({ "title": "Hello" }));
    assert_eq!(compositions[1].id, "Card");
    assert_eq!(compositions[1].default_props, json!({}));
}

#[test]
fn renders_frame_0_before_the_sequence_starts() {
    let mut engine = load(&fixture("basic")).unwrap();
    let output = engine.render_frame("Intro", 0).unwrap();
    output.tree.validate().unwrap();
    assert!(output.warnings.is_empty());
    insta::assert_snapshot!(output.tree.to_text());
}

#[test]
fn sequence_children_see_frames_relative_to_from() {
    let mut engine = load(&fixture("basic")).unwrap();
    let first = engine.render_frame("Intro", 45).unwrap();
    insta::assert_snapshot!("intro_frame_45", first.tree.to_text());
    let last = engine.render_frame("Intro", 104).unwrap();
    insta::assert_snapshot!("intro_frame_104", last.tree.to_text());
}

#[test]
fn sequence_hides_children_after_its_duration() {
    let mut engine = load(&fixture("basic")).unwrap();
    let after = engine.render_frame("Intro", 105).unwrap();
    let before = engine.render_frame("Intro", 44).unwrap();
    assert_eq!(after.tree.nodes.len(), before.tree.nodes.len());
    assert!(!after.tree.to_text().contains("Box"));
}

#[test]
fn use_video_config_returns_the_composition_settings() {
    let mut engine = load(&fixture("basic")).unwrap();
    let output = engine.render_frame("Card", 0).unwrap();
    assert!(
        output
            .tree
            .to_text()
            .contains("\"Card 1080x1920 @60fps, 90 frames\"")
    );
}

#[test]
fn input_props_override_default_props() {
    let options = LoadOptions {
        input_props: Some(json!({ "title": "Overridden" })),
        ..LoadOptions::default()
    };
    let mut engine = QuickJsEngine::load(&fixture("basic"), "src/index.tsx", options).unwrap();
    let output = engine.render_frame("Intro", 0).unwrap();
    assert!(output.tree.to_text().contains("\"Overridden\""));
}

#[test]
fn rejects_unknown_compositions_and_frames_out_of_range() {
    let mut engine = load(&fixture("basic")).unwrap();
    let unknown = engine.render_frame("Outro", 0).unwrap_err();
    assert_eq!(
        unknown.to_string(),
        "there is no composition \"Outro\"; available: Intro, Card"
    );
    let out_of_range = engine.render_frame("Intro", 150).unwrap_err();
    assert_eq!(
        out_of_range.to_string(),
        "composition \"Intro\" has 150 frames, so frame 150 doesn't exist"
    );
}

#[test]
fn rejects_invalid_compositions() {
    let cases = [
        (
            r#"import { Composition } from "oxmotion";
const Main = () => null;
export default <><Composition id="A" component={Main} width={10} height={10} fps={30} durationInFrames={5} /><Composition id="A" component={Main} width={10} height={10} fps={30} durationInFrames={5} /></>;
"#,
            "<Composition id=\"A\">: another composition already uses this id (src/index.tsx:3:110)",
        ),
        (
            r#"import { Composition } from "oxmotion";
const Main = () => null;
export default <Composition id="A" component={Main} width={10} height={10} fps={0} durationInFrames={5} />;
"#,
            "<Composition id=\"A\">: fps must be a positive number, got 0 (src/index.tsx:3:16)",
        ),
        (
            r#"import { Composition } from "oxmotion";
const Main = () => null;
export default <Composition id="my video" component={Main} width={10} height={10} fps={30} durationInFrames={5} />;
"#,
            "A composition id may only use letters, digits, \"-\" and \"_\", got \"my video\" (src/index.tsx:3:16)",
        ),
        (
            "export default null;\n",
            "The default export of src/index.tsx contains no <Composition>",
        ),
    ];
    for (entry, expected) in cases {
        let dir = project(&[("src/index.tsx", entry)]);
        let error = load(dir.path()).err().expect("loading should fail");
        let JsError::Runtime { message, .. } = &error else {
            panic!("expected a runtime error, got {error:?}");
        };
        assert_eq!(message, &format!("Error: {expected}"));
    }
}

#[test]
fn imports_json_and_index_files() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        (
            "src/Main.tsx",
            r#"import { Text } from "oxmotion";
import data from "./data.json";
import { shout } from "./lib";
export const Main = () => <Text>{shout(data.word)}</Text>;
"#,
        ),
        ("src/data.json", r#"{ "word": "hi" }"#),
        (
            "src/lib/index.ts",
            "export const shout = (s: string): string => s.toUpperCase() + \"!\";\n",
        ),
    ]);
    let mut engine = load(dir.path()).unwrap();
    let output = engine.render_frame("Main", 0).unwrap();
    assert_eq!(output.tree.nodes[1].text.as_deref(), Some("HI!"));
}

#[test]
fn json_imports_preserve_nested_values_and_escaped_text() {
    let data =
        r#"{"a\"b":[null,true,false,1,-2,1.25,{"text":"\uD83D\uDE00\n\\\""}],"__proto__":4}"#;
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        ("src/Main.tsx", "export const Main = () => null;"),
        ("src/data.json", &format!("\u{feff}{data}")),
        (
            "src/check.ts",
            r#"import data from "./data.json"; export default data;"#,
        ),
    ]);
    let mut engine = load(dir.path()).unwrap();
    assert_eq!(
        engine.evaluate_module("src/check.ts").unwrap(),
        serde_json::from_str::<serde_json::Value>(data).unwrap()
    );
}

#[test]
fn invalid_json_imports_keep_the_parser_error_and_location() {
    let deep = format!("{}0{}", "[".repeat(150), "]".repeat(150));
    for data in [
        "{\n  \"items\": [1,]\n}",
        r#"{"n":1e500}"#,
        r#"["\uD800"]"#,
        r#"{"\uDC00":0}"#,
        r#"{"value":"\q"}"#,
        "[] false",
        &deep,
    ] {
        let expected = serde_json::from_str::<serde_json::Value>(data).unwrap_err();
        let dir = project(&[
            ("src/index.tsx", ENTRY),
            (
                "src/Main.tsx",
                r#"import "./data.json"; export const Main = () => null;"#,
            ),
            ("src/data.json", data),
        ]);
        let Err(JsError::Syntax {
            location,
            message,
            code_frame,
            ..
        }) = load(dir.path())
        else {
            panic!("expected a JSON syntax error for {data}");
        };
        assert_eq!(location.file, "src/data.json");
        assert_eq!(location.line as usize, expected.line());
        assert_eq!(location.column as usize, expected.column());
        assert_eq!(message, format!("invalid JSON: {expected}"));
        assert!(!code_frame.is_empty());
    }
}

#[test]
fn entry_paths_may_use_backslashes_and_dot_segments() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        (
            "src/Main.tsx",
            r#"import { Text } from "oxmotion";
import { word } from "./parts/word";
export const Main = () => <Text>{word}</Text>;
"#,
        ),
        ("src/parts/word.ts", "export const word = \"hi\";\n"),
        ("src/check.ts", "export default 42;\n"),
    ]);
    // Relative imports resolve against the entry's id, so every spelling must give
    // the same id.
    for entry in ["src\\index.tsx", "./src/index.tsx", ".\\src\\.\\index.tsx"] {
        let mut engine = QuickJsEngine::load(dir.path(), entry, LoadOptions::default())
            .unwrap_or_else(|e| panic!("{entry}: {e}"));
        let output = engine.render_frame("Main", 0).unwrap();
        assert_eq!(output.tree.nodes[1].text.as_deref(), Some("hi"), "{entry}");
        assert_eq!(
            engine.evaluate_module(".\\src\\check.ts").unwrap(),
            json!(42)
        );
    }
}

#[test]
fn evaluate_module_returns_the_default_export_as_json() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        ("src/Main.tsx", "export const Main = () => null;\n"),
        (
            "src/check.ts",
            "export default { sum: [1, 2, 3].reduce((a, b) => a + b, 0), label: \"ok\" };\n",
        ),
    ]);
    let mut engine = load(dir.path()).unwrap();
    assert_eq!(
        engine.evaluate_module("src/check.ts").unwrap(),
        json!({ "sum": 6, "label": "ok" })
    );
}

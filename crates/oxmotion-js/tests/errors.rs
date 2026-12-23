mod common;

use oxmotion_js::{JsEngine, JsError, LoadOptions, QuickJsEngine};

use common::{ENTRY, load, project};

/// Loads a project whose `src/Main.tsx` is `main`, and renders frame `frame`.
fn render_main(main: &str, frame: u32) -> Result<oxmotion_core::FrameOutput, JsError> {
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    load(dir.path())?.render_frame("Main", frame)
}

#[test]
fn syntax_errors_point_at_the_tsx_line() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        (
            "src/Main.tsx",
            "import { Box } from \"oxmotion\";\nexport const Main = () => (\n  <Box>hi</Bx>\n);\n",
        ),
    ]);
    let error = load(dir.path()).err().unwrap();
    insta::assert_snapshot!(error.to_string(), @r#"
    src/Main.tsx:3:12: Expected corresponding JSX closing tag for 'Box'.
      1 | import { Box } from "oxmotion";
      2 | export const Main = () => (
    > 3 |   <Box>hi</Bx>
        |            ^
      4 | );
    "#);
}

#[test]
fn unsupported_imports_explain_why() {
    // Each import is used: TypeScript drops imports whose bindings are never used.
    let cases = [
        (
            "import fs from \"node:fs\";\nvoid fs;",
            "can't import \"node:fs\" from src/Main.tsx: Node.js built-in modules aren't available in oxmotion",
        ),
        (
            "import { scaleLinear } from \"d3-scale\";\nvoid scaleLinear;",
            "can't import \"d3-scale\" from src/Main.tsx: the package d3-scale isn't installed; run `npm install d3-scale` in the project's folder",
        ),
        (
            "import { x } from \"./missing\";\nvoid x;",
            "can't import \"./missing\" from src/Main.tsx: file not found (tried src/missing.tsx, src/missing.ts, src/missing.jsx, src/missing.js, src/missing/index.tsx, src/missing/index.ts, src/missing/index.jsx, src/missing/index.js)",
        ),
    ];
    for (import, expected) in cases {
        let main = format!("{import}\nexport const Main = () => null;\n");
        let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", &main)]);
        let error = load(dir.path()).err().unwrap();
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn long_import_errors_keep_their_details() {
    // QuickJS cuts its own error messages at 255 bytes; the details must survive that.
    let name = "a".repeat(120);
    let main =
        format!("import {{ x }} from \"./{name}\";\nvoid x;\nexport const Main = () => null;\n");
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", &main)]);
    let error = load(dir.path()).err().unwrap();
    let JsError::Import { reason, .. } = &error else {
        panic!("expected an import error, got {error:?}");
    };
    assert!(
        reason.ends_with(&format!("src/{name}/index.js)")),
        "{reason}"
    );
}

#[test]
fn backslash_imports_cannot_leave_the_project() {
    // On Windows `\` is a path separator, so this would read the file above the project.
    // Every OS must give the same error.
    let main = r#"import { Text } from "oxmotion";
import secret from "./..\\..\\outside.json";
export const Main = () => <Text>{JSON.stringify(secret)}</Text>;
"#;
    let dir = project(&[
        ("outside.json", r#"{ "secret": 42 }"#),
        ("proj/src/index.tsx", ENTRY),
        ("proj/src/Main.tsx", main),
    ]);
    let error = load(&dir.path().join("proj")).err().unwrap();
    assert!(matches!(error, JsError::Import { .. }), "{error:?}");
    assert_eq!(
        error.to_string(),
        r#"can't import "./..\..\outside.json" from src/Main.tsx: import paths must use `/` separators"#
    );
}

#[test]
fn module_ids_from_rust_cannot_leave_the_project() {
    let dir = project(&[
        ("outside.tsx", ENTRY),
        ("proj/src/index.tsx", ENTRY),
        ("proj/src/Main.tsx", "export const Main = () => null;\n"),
    ]);
    let root = dir.path().join("proj");
    let error = QuickJsEngine::load(&root, "../outside.tsx", LoadOptions::default())
        .err()
        .unwrap();
    let JsError::Io { message, .. } = &error else {
        panic!("expected an I/O error, got {error:?}");
    };
    assert_eq!(message, "the file is outside the project folder");
    // Paths from Rust may use either separator, so this is `src/../../outside.tsx`.
    let mut engine = load(&root).unwrap();
    let error = engine
        .evaluate_module("src/..\\..\\outside.tsx")
        .unwrap_err();
    let JsError::Io { message, .. } = &error else {
        panic!("expected an I/O error, got {error:?}");
    };
    assert_eq!(message, "the file is outside the project folder");
    for path in ["/src/index.tsx", "\\src\\index.tsx", "C:\\src\\index.tsx"] {
        let error = engine.evaluate_module(path).unwrap_err();
        let JsError::Io { message, .. } = &error else {
            panic!("expected an I/O error, got {error:?}");
        };
        assert_eq!(
            message, "use a path relative to the project folder",
            "{path}"
        );
    }
}

#[test]
fn module_ids_from_rust_cannot_name_built_in_modules() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        ("src/Main.tsx", "export const Main = () => null;\n"),
    ]);
    let error = QuickJsEngine::load(
        dir.path(),
        "oxmotion/internal/expand.ts",
        LoadOptions::default(),
    )
    .err()
    .unwrap();
    let JsError::Io { message, .. } = &error else {
        panic!("expected an I/O error, got {error:?}");
    };
    assert_eq!(
        message,
        "oxmotion/internal/expand.ts has the name of a built-in oxmotion module; rename its folder"
    );
}

#[test]
fn a_caught_import_failure_does_not_replace_later_errors() {
    let main = r#"import { Text, useCurrentFrame } from "oxmotion";
try { await import("./optional"); } catch {}
export const Main = () => {
  const o: any = undefined;
  return <Text>{useCurrentFrame() === 3 ? o.x : "ok"}</Text>;
};
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let mut engine = load(dir.path()).unwrap();
    let error = engine.render_frame("Main", 3).unwrap_err();
    let JsError::Runtime { message, .. } = &error else {
        panic!("expected a runtime error, got {error:?}");
    };
    assert_eq!(message, "TypeError: cannot read property 'x' of undefined");

    // The same while loading: the later throw is the error, not the caught import.
    let main = "try { await import(\"./optional\"); } catch {}\nthrow new Error(\"later\");\nexport const Main = () => null;\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let error = load(dir.path()).err().unwrap();
    let JsError::Runtime { message, .. } = &error else {
        panic!("expected a runtime error, got {error:?}");
    };
    assert_eq!(message, "Error: later");

    // Code that catches the failure sees the full reason.
    let check = "let message = \"\";\ntry { await import(\"./optional\"); } catch (e) { message = (e as Error).message; }\nexport default message;\n";
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        ("src/Main.tsx", "export const Main = () => null;\n"),
        ("src/check.ts", check),
    ]);
    let message = load(dir.path())
        .unwrap()
        .evaluate_module("src/check.ts")
        .unwrap();
    assert!(
        message
            .as_str()
            .unwrap()
            .starts_with("can't import \"./optional\" from src/check.ts: file not found (tried"),
        "{message}"
    );
}

#[test]
fn html_elements_are_rejected_with_a_hint() {
    let error = render_main("export const Main = () => <div>hi</div>;\n", 0).unwrap_err();
    let JsError::Runtime { message, .. } = error else {
        panic!()
    };
    assert_eq!(
        message,
        "Error: <div> isn't an oxmotion element (src/Main.tsx:1:27). Use <Box> for containers and <Text> for text."
    );
}

#[test]
fn text_must_be_inside_text() {
    let error = render_main(
        "import { Box } from \"oxmotion\";\nexport const Main = () => <Box>hello</Box>;\n",
        0,
    )
    .unwrap_err();
    let JsError::Runtime { message, .. } = error else {
        panic!()
    };
    assert_eq!(
        message,
        "Error: The text \"hello\" must be inside <Text> (src/Main.tsx:2:27)"
    );
}

#[test]
fn span_must_be_inside_text_and_box_cannot_be() {
    let span = render_main(
        "import { Span } from \"oxmotion\";\nexport const Main = () => <Span>x</Span>;\n",
        0,
    )
    .unwrap_err();
    assert!(
        span.to_string()
            .contains("<Span> must be inside <Text> (src/Main.tsx:2:27)")
    );
    let boxed = render_main(
        "import { Box, Text } from \"oxmotion\";\nexport const Main = () => <Text><Box /></Text>;\n",
        0,
    )
    .unwrap_err();
    assert!(
        boxed.to_string().contains(
            "<Box> can't be inside <Text> (src/Main.tsx:2:33). Only text and <Span> can."
        )
    );
}

#[test]
fn bad_style_values_and_unknown_props_become_warnings() {
    let output = render_main(
        "import { Box } from \"oxmotion\";\nexport const Main = () => <Box src=\"x.png\" style={{ opacity: NaN, width: 10, color: true }} />;\n",
        0,
    )
    .unwrap();
    let messages: Vec<String> = output
        .warnings
        .iter()
        .map(|w| format!("{} @{}", w.message, w.source.as_ref().unwrap()))
        .collect();
    assert_eq!(
        messages,
        [
            "<Box> style.opacity: the value is NaN, so it was skipped @src/Main.tsx:2:27",
            "<Box> style.color: must be a string or a number, got true @src/Main.tsx:2:27",
            "<Box> doesn't support the prop \"src\", so it has no effect @src/Main.tsx:2:27",
        ]
    );
    assert_eq!(
        output.tree.to_text(),
        "Box {width: 10}  @src/Main.tsx:2:27\n"
    );
}

#[test]
fn a_bad_value_that_changes_with_the_frame_has_one_warning_group() {
    let main = r#"import { Box, useCurrentFrame } from "oxmotion";
export const Main = () => {
  const frame = useCurrentFrame();
  return (
    <>
      <Box style={{ width: frame ? Infinity : NaN, color: frame ? true : [] }} />
      <Box style={`frame ${frame}`} />
    </>
  );
};
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let mut engine = load(dir.path()).unwrap();
    let mut warnings = |frame| engine.render_frame("Main", frame).unwrap().warnings;
    let (first, second) = (warnings(0), warnings(1));
    for (a, b) in first.iter().zip(&second) {
        assert_ne!(a.message, b.message);
    }
    for frame in [first, second] {
        let groups: Vec<Option<&str>> = frame.iter().map(|w| w.group.as_deref()).collect();
        assert_eq!(
            groups,
            [Some("style.width"), Some("style.color"), Some("style")]
        );
    }
}

#[test]
fn unknown_sequence_props_become_warnings() {
    let main = r#"import { Text, Sequence } from "oxmotion";
export const Main = () => <Sequence from={5} durationInFrame={2} name="intro"><Text>hi</Text></Sequence>;
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let mut engine = load(dir.path()).unwrap();
    // Before the sequence starts and after: the typo is reported on every frame.
    for frame in [0, 20] {
        let output = engine.render_frame("Main", frame).unwrap();
        let messages: Vec<String> = output
            .warnings
            .iter()
            .map(|w| format!("{} @{}", w.message, w.source.as_ref().unwrap()))
            .collect();
        assert_eq!(
            messages,
            [
                "<Sequence> doesn't support the prop \"durationInFrame\", so it has no effect @src/Main.tsx:2:27"
            ],
            "frame {frame}"
        );
    }
}

#[test]
fn unknown_composition_props_become_load_warnings() {
    let entry = r#"import { Composition } from "oxmotion";
import { Main } from "./Main";
export default <Composition id="Main" component={Main} width={100} height={100} fps={30} durationInFrames={30} durationInSeconds={1} />;
"#;
    let dir = project(&[
        ("src/index.tsx", entry),
        ("src/Main.tsx", "export const Main = () => null;\n"),
    ]);
    let engine = load(dir.path()).unwrap();
    let messages: Vec<String> = engine
        .load_warnings()
        .iter()
        .map(|w| format!("{} @{}", w.message, w.source.as_ref().unwrap()))
        .collect();
    assert_eq!(
        messages,
        [
            "<Composition id=\"Main\"> doesn't support the prop \"durationInSeconds\", so it has no effect @src/index.tsx:3:16"
        ]
    );
    let clean = project(&[
        ("src/index.tsx", ENTRY),
        ("src/Main.tsx", "export const Main = () => null;\n"),
    ]);
    assert!(load(clean.path()).unwrap().load_warnings().is_empty());
}

#[test]
fn input_props_must_be_an_object() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        ("src/Main.tsx", "export const Main = () => null;\n"),
    ]);
    for (props, expected) in [
        (
            serde_json::json!([1, 2]),
            "input props must be a JSON object, got an array",
        ),
        (
            serde_json::json!(5),
            "input props must be a JSON object, got the number 5",
        ),
    ] {
        let options = LoadOptions {
            input_props: Some(props),
            ..LoadOptions::default()
        };
        let error = QuickJsEngine::load(dir.path(), "src/index.tsx", options)
            .err()
            .expect("loading should fail");
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn hooks_outside_a_frame_fail_clearly() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        (
            "src/Main.tsx",
            "import { useCurrentFrame } from \"oxmotion\";\nconst f = useCurrentFrame();\nexport const Main = () => null;\n",
        ),
    ]);
    let error = load(dir.path()).err().unwrap();
    assert!(
        error.to_string().starts_with(
            "Error: useCurrentFrame() can only be called inside a component while a frame renders"
        ),
        "{error}"
    );
}

#[test]
fn runtime_errors_show_frame_component_path_and_tsx_stack() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        (
            "src/Main.tsx",
            r#"import { Fill, Sequence } from "oxmotion";
import { Badge } from "./Badge";
export const Main = () => (
  <Fill>
    <Sequence from={10}>
      <Badge />
    </Sequence>
  </Fill>
);
"#,
        ),
        (
            "src/Badge.tsx",
            r#"type Theme = { color: string };
const theme: Theme | undefined = undefined;
export function Badge() {
  return theme!.color;
}
"#,
        ),
    ]);
    let mut engine = load(dir.path()).unwrap();
    assert!(
        engine.render_frame("Main", 9).is_ok(),
        "the sequence hasn't started at frame 9"
    );
    let error = engine.render_frame("Main", 12).unwrap_err();
    let JsError::Runtime {
        frame,
        component_path,
        stack,
        ..
    } = &error
    else {
        panic!("expected a runtime error, got {error:?}");
    };
    assert_eq!(*frame, Some(12));
    assert_eq!(
        component_path,
        &["<Main>", "<Sequence from={10}>", "<Badge>"]
    );
    assert_eq!(stack[0].function, "Badge");
    assert_eq!(stack[0].location.file, "src/Badge.tsx");
    assert_eq!(stack[0].location.line, 4);
    insta::assert_snapshot!(error.to_string(), @r"
    frame 12 · <Main> › <Sequence from={10}> › <Badge>
    TypeError: cannot read property 'color' of undefined
        at Badge (src/Badge.tsx:4:10)
    ");
}

#[test]
fn a_project_folder_named_oxmotion_holds_project_files() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        (
            "src/Main.tsx",
            "import { helper } from \"../oxmotion/helper\";\nexport const Main = () => helper();\n",
        ),
        (
            "oxmotion/helper.ts",
            r#"import { message } from "./registry.ts";
export function helper(): null {
  throw new Error(message);
}
"#,
        ),
        (
            "oxmotion/registry.ts",
            "export const message = \"from the project's registry.ts\";\n",
        ),
    ]);
    let error = load(dir.path())
        .unwrap()
        .render_frame("Main", 0)
        .unwrap_err();
    // helper's frame is a project frame, so it isn't hidden like oxmotion's own frames.
    insta::assert_snapshot!(error.to_string(), @r"
    frame 0 · <Main>
    Error: from the project's registry.ts
        at helper (oxmotion/helper.ts:3:19)
        at Main (src/Main.tsx:2:27)
    ");
}

#[test]
fn thrown_strings_keep_their_text_component_path_and_location() {
    let error = render_main(
        r#"import { Box } from "oxmotion";
const Inner = () => { throw "boom"; };
export const Main = () => <Box><Inner /></Box>;
"#,
        2,
    )
    .unwrap_err();
    // A string has no stack, so the location is where <Inner /> was written.
    insta::assert_snapshot!(error.to_string(), @r"
    frame 2 · <Main> › <Inner>
    a non-Error value was thrown: boom
        at <Inner> (src/Main.tsx:3:32)
    ");
}

#[test]
fn thrown_values_are_shortened_and_described() {
    let message = |thrown: &str| {
        let main =
            format!("const Inner = () => {{ {thrown} }};\nexport const Main = () => <Inner />;\n");
        match render_main(&main, 0).unwrap_err() {
            JsError::Runtime { message, .. } => message,
            other => panic!("expected a runtime error, got {other:?}"),
        }
    };
    // Neither JSON.stringify (a cycle) nor String() (no prototype) can print this one.
    assert_eq!(
        message("const o = Object.create(null); o.self = o; throw o;"),
        "a non-Error value was thrown: an object"
    );
    assert_eq!(
        message("throw \"x\".repeat(1000);"),
        format!("a non-Error value was thrown: {}…", "x".repeat(200))
    );
    assert_eq!(
        message("throw { list: \"y\".repeat(1000) };"),
        format!(
            "a non-Error value was thrown: {{\"list\":\"{}…",
            "y".repeat(191)
        )
    );
}

#[test]
fn frozen_errors_keep_their_message_and_component_path() {
    let error = render_main(
        r#"import { Box } from "oxmotion";
const Inner = () => { throw Object.freeze(new RangeError("frozen")); };
export const Main = () => <Box><Inner /></Box>;
"#,
        2,
    )
    .unwrap_err();
    let JsError::Runtime {
        message,
        component_path,
        stack,
        ..
    } = &error
    else {
        panic!("expected a runtime error, got {error:?}");
    };
    assert_eq!(message, "RangeError: frozen");
    assert_eq!(component_path, &["<Main>", "<Inner>"]);
    assert_eq!(stack[0].function, "Inner");
    assert_eq!(
        (stack[0].location.file.as_str(), stack[0].location.line),
        ("src/Main.tsx", 2)
    );
}

#[test]
fn errors_raised_by_oxmotion_itself_still_name_a_location() {
    // Only built-in code is on the stack, so the innermost component's element is used.
    let error = render_main(
        "import { Box } from \"oxmotion\";\nconst Inner = () => <div />;\nexport const Main = () => <Box><Inner /></Box>;\n",
        0,
    )
    .unwrap_err();
    insta::assert_snapshot!(error.to_string(), @r"
    frame 0 · <Main> › <Inner>
    Error: <div> isn't an oxmotion element (src/Main.tsx:2:21). Use <Box> for containers and <Text> for text.
        at <Inner> (src/Main.tsx:3:32)
    ");
}

#[test]
fn root_level_render_errors_point_at_the_composition() {
    let text = render_main("export const Main = () => \"hello\";\n", 0).unwrap_err();
    let object = render_main("export const Main = () => ({ a: 1 });\n", 0).unwrap_err();
    // The message already names the location, so no stack line repeats it.
    insta::assert_snapshot!(text.to_string(), @r#"
    frame 0 · <Main>
    Error: The text "hello" must be inside <Text> (src/index.tsx:3:16)
    "#);
    insta::assert_snapshot!(object.to_string(), @r"
    frame 0 · <Main>
    Error: Can't render an object (src/index.tsx:3:16). Components must return elements, strings, numbers, arrays or null.
    ");
    let JsError::Runtime { stack, .. } = &text else {
        panic!("expected a runtime error, got {text:?}");
    };
    assert!(stack.is_empty(), "{stack:?}");
}

/// The message of the error that loading an entry file with this source gives.
fn load_entry_error(entry: &str) -> String {
    let dir = project(&[("src/index.tsx", entry)]);
    let error = load(dir.path()).err().expect("loading should fail");
    let JsError::Runtime { message, .. } = &error else {
        panic!("expected a runtime error, got {error:?}");
    };
    message.clone()
}

#[test]
fn an_entry_without_compositions_is_named() {
    assert_eq!(
        load_entry_error("export default null;\n"),
        "Error: The default export of src/index.tsx contains no <Composition>"
    );
}

#[test]
fn exporting_a_component_instead_of_an_element_gets_a_hint() {
    let root = |export: &str| {
        format!(
            r#"import {{ Composition }} from "oxmotion";
const Main = () => null;
{export}
"#
        )
    };
    let compositions = r#"<Composition id="Main" component={Main} width={100} height={100} fps={30} durationInFrames={30} />"#;
    let named = root(&format!(
        "const Root = () => {compositions};\nexport default Root;"
    ));
    assert_eq!(
        load_entry_error(&named),
        "Error: The default export of src/index.tsx must contain <Composition> elements, found a function (Root); write `export default <Root />`, not `export default Root`"
    );
    let anonymous = root(&format!("export default () => {compositions};"));
    assert_eq!(
        load_entry_error(&anonymous),
        "Error: The default export of src/index.tsx must contain <Composition> elements, found a function (default); give the component a name, such as Root, and use <Root />"
    );
    let nested = root(&format!(
        "const Root = () => {compositions};\nexport default <>{{Root}}</>;"
    ));
    assert_eq!(
        load_entry_error(&nested),
        "Error: The default export of src/index.tsx must contain <Composition> elements, found a function (Root); write <Root />, not {Root}"
    );
}

#[test]
fn composition_sizes_must_fit_in_32_bits() {
    let entry = r#"import { Composition } from "oxmotion";
const Main = () => null;
export default <Composition id="Main" component={Main} width={5000000000} height={100} fps={30} durationInFrames={30} />;
"#;
    assert_eq!(
        load_entry_error(entry),
        "Error: <Composition id=\"Main\">: width must be a whole number from 1 to 4294967295, got 5000000000 (src/index.tsx:3:16)"
    );
}

#[test]
fn default_props_that_are_not_json_name_the_composition() {
    let entry = r#"import { Composition } from "oxmotion";
const Main = () => null;
export default <Composition id="Main" component={Main} width={100} height={100} fps={30} durationInFrames={30} defaultProps={{ n: 1n }} />;
"#;
    assert_eq!(
        load_entry_error(entry),
        "Error: <Composition id=\"Main\">: defaultProps can't be stored as JSON: BigInt are forbidden in JSON.stringify (src/index.tsx:3:16)"
    );
}

#[test]
fn thrown_messages_with_half_an_emoji_keep_a_replacement_character() {
    let message = |thrown: &str| {
        let main = format!(
            "const h = \"🚀\".slice(0, 1);\nconst Inner = () => {{ {thrown} }};\nexport const Main = () => <Inner />;\n"
        );
        match render_main(&main, 0).unwrap_err() {
            JsError::Runtime { message, .. } => message,
            other => panic!("expected a runtime error, got {other:?}"),
        }
    };
    assert_eq!(
        message("throw new Error(\"no title \" + h);"),
        "Error: no title \u{fffd}"
    );
    assert_eq!(
        message("throw \"no title \" + h;"),
        "a non-Error value was thrown: no title \u{fffd}"
    );
    assert_eq!(
        message("const e = new Error(\"x\"); e.name = \"Bad\" + h; throw e;"),
        "Bad\u{fffd}: x"
    );
}

#[test]
fn a_load_font_option_with_half_an_emoji_loads() {
    let entry = format!("import \"./fonts\";\n{ENTRY}");
    let dir = project(&[
        ("src/index.tsx", &entry),
        ("src/Main.tsx", "export const Main = () => null;\n"),
        (
            "src/fonts.ts",
            "import { loadFont } from \"oxmotion\";\nconst h = \"🚀\".slice(0, 1);\nloadFont({ family: \"Fam\" + h, src: \"public/x.ttf\" });\n",
        ),
    ]);
    let engine = load(dir.path()).unwrap();
    let families: Vec<&str> = engine.fonts().iter().map(|f| f.family.as_str()).collect();
    assert_eq!(families, ["Fam\u{fffd}"]);
}

#[test]
fn messages_survive_a_patched_to_well_formed() {
    // The patch is made at render time: the engine's own loading uses toWellFormed too.
    let error = render_main(
        r#"import { Box } from "oxmotion";
const Inner = () => {
  String.prototype.toWellFormed = () => { throw new Error("patched"); };
  throw new Error("boom");
};
export const Main = () => <Box><Inner /></Box>;
"#,
        0,
    )
    .unwrap_err();
    match &error {
        JsError::Runtime { message, .. } => assert_eq!(message, "Error: boom"),
        other => panic!("expected a runtime error, got {other:?}"),
    }
    assert!(
        error.to_string().contains("(src/Main.tsx:4:"),
        "the TSX line is missing: {error}"
    );
}

#[test]
fn circular_default_props_report_a_circular_reference() {
    let entry = r#"import { Composition } from "oxmotion";
const Main = () => null;
const p = {};
p.self = p;
export default <Composition id="Main" component={Main} width={100} height={100} fps={30} durationInFrames={30} defaultProps={p} />;
"#;
    let message = load_entry_error(entry);
    assert!(
        message.contains("circular reference"),
        "unexpected message: {message}"
    );
}

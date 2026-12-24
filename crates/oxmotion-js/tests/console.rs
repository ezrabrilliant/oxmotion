//! console.log and its relatives.

mod common;

use common::{ENTRY, load_with, project};
use oxmotion_core::LogLevel;
use oxmotion_js::{Console, JsEngine, JsError, LoadOptions};

/// Options whose console the test can read.
fn options() -> (Console, LoadOptions) {
    let options = LoadOptions::default();
    (options.console.clone(), options)
}

fn lines(console: &Console) -> Vec<String> {
    console.take().iter().map(ToString::to_string).collect()
}

/// What `console.log(<arguments>)` prints.
fn logged(arguments: &str) -> String {
    let main = format!(
        "import {{ Box }} from \"oxmotion\";\n\
         export const Main = () => {{ console.log({arguments}); return null; }};\n"
    );
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", &main)]);
    let (console, options) = options();
    let mut engine = load_with(dir.path(), options).unwrap();
    engine.render_frame("Main", 0).unwrap();
    let mut messages = console.take();
    assert_eq!(messages.len(), 1);
    messages.remove(0).text
}

#[test]
fn messages_know_their_frame_and_place() {
    let main = r#"import { Text, useCurrentFrame } from "oxmotion";
console.log("loading");
export const Main = () => {
  const frame = useCurrentFrame();
  console.log("half:", frame / 2);
  if (frame === 3) console.warn("three");
  helper();
  return <Text>{frame}</Text>;
};
const helper = () => console.error("from a helper");
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let (console, options) = options();
    let mut engine = load_with(dir.path(), options).unwrap();
    assert_eq!(lines(&console), ["[log] src/Main.tsx:2:9: loading"]);

    engine.render_frame("Main", 3).unwrap();
    // QuickJS puts a call where the last calculation in its arguments is.
    assert_eq!(
        lines(&console),
        [
            "[log] src/Main.tsx:5:32: frame 3: half: 1.5",
            "[warn] src/Main.tsx:6:28: frame 3: three",
            "[error] src/Main.tsx:10:30: frame 3: from a helper",
        ]
    );
    assert_eq!(lines(&console), [""; 0], "take empties the console");
}

#[test]
fn values_are_shown_as_in_the_source() {
    for (arguments, expected) in [
        ("", ""),
        (r#""a", "b c", 1, true"#, "a b c 1 true"),
        (
            r#"["a", 1.5, -0, null, undefined]"#,
            r#"["a", 1.5, -0, null, undefined]"#,
        ),
        (
            r#"{ x: 1, "a-b": { y: [2] }, e: {} }"#,
            r#"{ x: 1, "a-b": { y: [2] }, e: {} }"#,
        ),
        (
            r#"new Map([["a", 1]]), new Set([1, "b"]), new Map()"#,
            r#"Map { "a" => 1 } Set { 1, "b" } Map {}"#,
        ),
        (
            "new Uint8Array([1, 2]), 10n, /a+/g",
            "Uint8Array [1, 2] 10n /a+/g",
        ),
        (
            "new Date(0), new Date(NaN)",
            "1970-01-01T00:00:00.000Z Invalid Date",
        ),
        (
            "Main, () => 1, Symbol('s')",
            "[function Main] [function (anonymous)] Symbol(s)",
        ),
        (
            "<Main />, <Box />, <></>",
            "<Main> <Box> <Symbol(oxmotion.fragment)>",
        ),
        ("new TypeError('no')", "TypeError: no"),
        ("new (class Point { x = 1 })()", "Point { x: 1 }"),
        ("Object.create(null)", "{}"),
        (r#""🚀".slice(1)"#, "\u{fffd}"),
    ] {
        assert_eq!(logged(arguments), expected, "console.log({arguments})");
    }
}

#[test]
fn values_that_are_hard_to_show_are_cut_or_skipped() {
    for (arguments, expected) in [
        (
            "(() => { const a = { b: [] }; a.b.push(a); return a; })()",
            "{ b: [[circular]] }",
        ),
        ("[[[[[[1]]]]]]", "[[[[[…]]]]]"),
        (
            "{ a: { b: { c: { d: { e: 1 } } } } }",
            "{ a: { b: { c: { d: {…} } } } }",
        ),
        ("{ get a() { throw new Error('no'); } }", "{ a: [getter] }"),
        (
            "new Proxy({}, { ownKeys() { throw new Error('no'); } })",
            "(a value that can't be shown)",
        ),
    ] {
        assert_eq!(logged(arguments), expected, "console.log({arguments})");
    }
    let list = logged("Array.from({ length: 1000 }, (_, i) => i)");
    assert!(list.ends_with("98, 99, … 900 more]"), "{list}");
    let text = logged(r#""x".repeat(10_005)"#);
    assert!(text.ends_with("xxx… 5 more characters"), "{text}");
    // 100 million numbers.
    let list = logged(
        "(() => { let a = 1; for (let i = 0; i < 4; i++) a = Array(100).fill(a); return a; })()",
    );
    assert!(list.len() < 10_100, "{} bytes", list.len());
}

#[test]
fn messages_survive_what_fails() {
    // The loading …
    let main = "console.log(\"before\");\nthrow new Error(\"boom\");\nexport const Main = 1;\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let (console, options) = options();
    assert!(load_with(dir.path(), options).is_err());
    assert_eq!(lines(&console), ["[log] src/Main.tsx:1:1: before"]);

    // … a frame …
    let main = "export const Main = () => {\n  console.log(\"before\");\n  throw new Error(\"boom\");\n};\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let (console, options) = self::options();
    let mut engine = load_with(dir.path(), options).unwrap();
    assert!(engine.render_frame("Main", 7).is_err());
    assert_eq!(
        lines(&console),
        ["[log] src/Main.tsx:2:11: frame 7: before"]
    );
}

#[test]
fn an_endless_loop_that_logs_does_not_fill_the_memory() {
    let main = "export const Main = () => { for (;;) console.log(\"again\"); };\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let (console, options) = options();
    let options = LoadOptions {
        // Loading has to fit into it too, on any machine.
        time_budget: std::time::Duration::from_secs(2),
        ..options
    };
    let mut engine = load_with(dir.path(), options).unwrap();
    let error = engine.render_frame("Main", 0).unwrap_err();
    assert!(matches!(error, JsError::Timeout { .. }), "{error}");
    let messages = console.take();
    assert_eq!(messages.len(), 1001);
    let last = &messages[1000];
    assert!(last.text.starts_with("… and ") && last.text.ends_with(" more messages"));
    assert_eq!((last.level, last.frame), (LogLevel::Log, Some(0)));
}

#[test]
fn a_project_can_replace_the_console() {
    let main = "globalThis.console = { log: () => {} };\nconsole.log(\"unseen\");\nexport const Main = () => null;\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let (console, options) = options();
    load_with(dir.path(), options).unwrap();
    assert_eq!(lines(&console), [""; 0]);
}

#[test]
fn a_function_name_with_half_an_emoji_does_not_stop_the_message() {
    let main = r#"const half = "🚀".slice(0, 1);
const helpers = { [half]: () => console.log("hi") };
export const Main = () => { helpers[half](); return null; };
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let (console, options) = options();
    let mut engine = load_with(dir.path(), options).unwrap();
    engine.render_frame("Main", 0).unwrap();
    assert_eq!(lines(&console), ["[log] src/Main.tsx:2:41: frame 0: hi"]);
}

#[test]
fn the_other_methods_print_too() {
    let main = r#"export const Main = () => {
  for (const name of ["info", "debug", "dir", "table", "trace", "group", "groupCollapsed"]) {
    console[name](name);
  }
  console.groupEnd();
  console.assert(true, "unseen");
  console.assert(false, "seen", 1);
  return null;
};
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let (console, options) = options();
    let mut engine = load_with(dir.path(), options).unwrap();
    engine.render_frame("Main", 0).unwrap();
    let messages = console.take();
    let texts: Vec<&str> = messages.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "info",
            "debug",
            "dir",
            "table",
            "trace",
            "group",
            "groupCollapsed",
            "Assertion failed seen 1"
        ]
    );
    assert_eq!(messages[7].level, LogLevel::Error);
}

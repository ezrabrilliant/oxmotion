//! What Rust gets of the elements: strings and finite numbers, whatever a video puts into them.

mod common;

use common::{ENTRY, load, project};
use oxmotion_core::{FrameOutput, StyleValue};
use oxmotion_js::JsEngine;

/// Draws a frame of a project whose src/Main.tsx is `code`, after its imports.
fn render(code: &str, frame: u32) -> FrameOutput {
    let main =
        format!("import {{ Box, Path, Text, useCurrentFrame }} from \"oxmotion\";\n{code}\n");
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", &main)]);
    let mut engine = load(dir.path()).unwrap();
    engine.render_frame("Main", frame).unwrap()
}

/// The style of the first element, as `name: value` with numbers written out.
fn style(output: &FrameOutput) -> Vec<String> {
    let style = output.tree.nodes[0].style.iter();
    style
        .map(|(name, value)| match value {
            StyleValue::Number(number) => format!("{name}: {number}"),
            StyleValue::Text(text) => format!("{name}: {text:?}"),
        })
        .collect()
}

fn messages(output: &FrameOutput) -> Vec<&str> {
    let warnings = output.warnings.iter();
    warnings.map(|w| w.message.as_str()).collect()
}

#[test]
fn values_that_are_not_set_are_left_out() {
    let output = render(
        r#"export const Main = () => <Box style={{ left: 1.5, top: undefined, right: null, color: "red", bottom: -0 }} />;"#,
        0,
    );
    assert_eq!(style(&output), ["bottom: 0", "color: \"red\"", "left: 1.5"]);
    assert_eq!(messages(&output), [""; 0]);
}

#[test]
fn one_wrong_value_does_not_affect_the_others() {
    let output = render(
        r#"export const Main = () => <Box style={{ left: NaN, top: 3, color: true, width: Infinity }} />;"#,
        0,
    );
    assert_eq!(style(&output), ["top: 3"]);
    assert_eq!(
        messages(&output),
        [
            "<Box> style.left: the value is NaN, so it was skipped",
            "<Box> style.color: must be a string or a number, got true",
            "<Box> style.width: the value is Infinity, so it was skipped",
        ]
    );
}

#[test]
fn a_style_can_be_any_object() {
    for (value, expected) in [
        (
            "new (class { left = 1; get top() { return 2; } })()",
            vec!["left: 1"],
        ),
        (
            "Object.assign(Object.create(null), { left: 1 })",
            vec!["left: 1"],
        ),
        ("Object.create({ left: 1 })", vec![]),
        ("{ left: 1, toJSON() { return 5; } }", vec!["left: 1"]),
        // These have a toJSON() or a value of their own.
        ("new Date(0)", vec![]),
        ("new Number(5)", vec![]),
    ] {
        let code = format!(
            "const style: any = {value};\nexport const Main = () => <Box style={{style}} />;"
        );
        assert_eq!(style(&render(&code, 0)), expected, "{value}");
    }
}

#[test]
fn half_an_emoji_becomes_a_replacement_character_everywhere() {
    let output = render(
        r#"const half = "🚀".slice(0, 1);
export const Main = () => (
  <Box style={{ fontFamily: "a" + half, [half]: 1 } as any}>
    <Path d={"M0 0" + half} />
    <Text>{half + "b🚀" + half}</Text>
  </Box>
);"#,
        0,
    );
    assert_eq!(style(&output), ["fontFamily: \"a\u{fffd}\"", "\u{fffd}: 1"]);
    let nodes = &output.tree.nodes;
    assert_eq!(nodes[1].props["d"], StyleValue::Text("M0 0\u{fffd}".into()));
    assert_eq!(nodes[3].text.as_deref(), Some("\u{fffd}b🚀\u{fffd}"));
}

#[test]
fn text_that_looks_like_an_escape_stays_as_it_is() {
    // With half an emoji in the same frame, and with one and two backslashes.
    let output = render(
        r#"export const Main = () => (
  <Text>
    {String.raw`\ud83d \\ud83d "\n"`}
    {"🚀".slice(1) + "\n\\"}
  </Text>
);"#,
        0,
    );
    let nodes = &output.tree.nodes;
    assert_eq!(nodes[1].text.as_deref(), Some(r#"\ud83d \\ud83d "\n""#));
    assert_eq!(nodes[2].text.as_deref(), Some("\u{fffd}\n\\"));
}

#[test]
fn an_element_that_is_used_again_shows_its_current_style() {
    // Not how videos should be written, but it must not show an old value.
    let code = r#"const style = { left: 0 };
const once = <Box style={style} />;
export const Main = () => {
  style.left = useCurrentFrame() * 10;
  return once;
};"#;
    let main = format!("import {{ Box, useCurrentFrame }} from \"oxmotion\";\n{code}\n");
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", &main)]);
    let mut engine = load(dir.path()).unwrap();
    for frame in [1, 2, 1] {
        let output = engine.render_frame("Main", frame).unwrap();
        assert_eq!(style(&output), [format!("left: {}", frame * 10)]);
    }
}

#[test]
fn reused_fields_reflect_changes_and_keep_warning_locations() {
    let main = r#"import { Box, Path, useCurrentFrame } from "oxmotion";
const style: any = { left: 3 };
const dashes = [4, 2];
const path = <Path d="M0 0H9" fill="red" strokeDasharray={dashes} style={style} />;
export const Main = () => {
  const frame = useCurrentFrame();
  if (frame === 3) {
    delete style.left;
    style.top = 3;
    delete path.props.fill;
    dashes[1] = 5;
  }
  if (frame === 4) {
    style.top = NaN;
    path.props.strokeWidth = Infinity;
  }
  return frame % 2 ? <Box>{path}</Box> : path;
};"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let mut engine = load(dir.path()).unwrap();
    for frame in 0..6 {
        let output = engine.render_frame("Main", frame).unwrap();
        let node = output.tree.nodes.last().unwrap();
        assert_eq!(node.parent, (frame % 2 == 1).then_some(0));
        assert_eq!(node.props.contains_key("fill"), frame < 3);
        let dashes = if frame < 3 { "4 2" } else { "4 5" };
        assert_eq!(
            node.props["strokeDasharray"],
            StyleValue::Text(dashes.into())
        );
        if frame < 4 {
            let field = if frame < 3 { "left" } else { "top" };
            assert_eq!(node.style.len(), 1);
            assert_eq!(node.style[field], StyleValue::Number(3.0));
            assert!(output.warnings.is_empty());
        } else {
            assert!(node.style.is_empty());
            assert!(!node.props.contains_key("strokeWidth"));
            assert_eq!(
                messages(&output),
                [
                    "<Path> style.top: the value is NaN, so it was skipped",
                    "<Path> strokeWidth: the value is Infinity, so it was skipped",
                ]
            );
            assert!(
                output
                    .warnings
                    .iter()
                    .all(|warning| warning.source.is_some() && warning.source == node.source)
            );
        }
    }
}

#[test]
fn changing_a_reused_prop_does_not_read_earlier_getters_twice() {
    let output = render(
        r#"
const path = <Path d="M0 0H9" />;
let reads = 0;
Object.defineProperty(path.props, "fill", {
  get() { reads++; return "red"; }
});
const Change = () => { path.props.strokeWidth = 7; return path; };
const Count = () => <Text>{reads}</Text>;
export const Main = () => <>{path}{path}{path}<Change /><Count /></>;"#,
        0,
    );
    assert!(output.warnings.is_empty());
    let nodes = output.tree.nodes;
    assert!(!nodes[2].props.contains_key("strokeWidth"));
    assert_eq!(nodes[3].props["strokeWidth"], StyleValue::Number(7.0));
    assert_eq!(nodes.last().unwrap().text.as_deref(), Some("4"));
}

#[test]
fn sharing_style_between_elements_keeps_current_keys_and_values() {
    let output = render(
        r#"
const style: any = { color: "red" };
const shared = <Box style={style}/>;
const Change = () => {
  Object.defineProperty(style, "color", { get() { return "blue"; } });
  return shared;
};
export const Main = () => <>{shared}{shared}{shared}<Change /></>;"#,
        0,
    );
    assert!(output.warnings.is_empty());
    let nodes = output.tree.nodes;
    assert_eq!(nodes[2].style["color"], StyleValue::Text("red".into()));
    assert_eq!(nodes[3].style["color"], StyleValue::Text("blue".into()));
}

#[test]
fn repeated_locations_keep_the_current_column_and_file() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        (
            "src/Main.tsx",
            r#"import { Box } from "oxmotion";
import { Other } from "./Other";
export const Main = () => <><Box /><Box /><Other /><Box /></>;"#,
        ),
        (
            "src/Other.tsx",
            r#"import { Box } from "oxmotion";

export const Other = () => <Box />;"#,
        ),
    ]);
    let mut engine = load(dir.path()).unwrap();
    for frame in [0, 1, 2, 0] {
        let output = engine.render_frame("Main", frame).unwrap();
        let locations: Vec<_> = output
            .tree
            .nodes
            .iter()
            .map(|node| node.source.as_ref().unwrap())
            .collect();
        assert_eq!(locations.len(), 4);
        assert_eq!(locations[0].file, "src/Main.tsx");
        assert_ne!(locations[0].column, locations[1].column);
        assert_eq!(locations[2].file, "src/Other.tsx");
        assert_eq!(locations[3].file, "src/Main.tsx");
        assert!(locations[3].column > locations[1].column);
    }
}

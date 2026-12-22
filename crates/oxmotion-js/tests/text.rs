mod common;

use oxmotion_core::StyleValue;
use oxmotion_js::JsEngine;

use common::{ENTRY, load, project};

#[test]
fn text_cut_inside_an_emoji_gets_a_replacement_character() {
    // A typewriter effect does this on every emoji it passes.
    let main = r#"import { Text, useCurrentFrame } from "oxmotion";
export const Main = () => <Text style={{ color: "🚀".slice(1) }}>{"Go 🚀!".slice(0, 3 + useCurrentFrame())}</Text>;
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let mut engine = load(dir.path()).unwrap();
    for (frame, expected) in [(0, "Go "), (1, "Go \u{fffd}"), (2, "Go 🚀"), (3, "Go 🚀!")] {
        let output = engine.render_frame("Main", frame).unwrap();
        let text = output.tree.nodes[1].text.as_deref();
        assert_eq!(text, Some(expected), "frame {frame}");
    }
}

#[test]
fn the_style_value_with_half_an_emoji_becomes_a_replacement_character() {
    let main = r#"import { Text } from "oxmotion";
export const Main = () => <Text style={{ color: "🚀".slice(1) }}>Go</Text>;
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let output = load(dir.path()).unwrap().render_frame("Main", 0).unwrap();
    assert_eq!(
        output.tree.nodes[0].style.get("color"),
        Some(&StyleValue::Text("\u{fffd}".into()))
    );
}

#[test]
fn a_style_key_with_half_an_emoji_becomes_a_replacement_character() {
    let main = r#"import { Box } from "oxmotion";
const h = "🚀".slice(0, 1);
export const Main = () => <Box style={{ ["col" + h]: "red", width: 10 }} />;
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let output = load(dir.path()).unwrap().render_frame("Main", 0).unwrap();
    assert_eq!(
        output.tree.nodes[0].style.get("col\u{fffd}"),
        Some(&StyleValue::Text("red".into()))
    );
}

#[test]
fn an_unknown_prop_name_with_half_an_emoji_becomes_a_replacement_character() {
    let main = r#"import { Box } from "oxmotion";
const h = "🚀".slice(0, 1);
const props = { ["bad" + h]: 1 };
export const Main = () => <Box {...props} />;
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let output = load(dir.path()).unwrap().render_frame("Main", 0).unwrap();
    let messages: Vec<&str> = output.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        messages,
        ["<Box> doesn't support the prop \"bad\u{fffd}\", so it has no effect"]
    );
}

#[test]
fn default_props_with_half_an_emoji_load_and_render() {
    let entry = r#"import { Composition, Text } from "oxmotion";
const h = "🚀".slice(0, 1);
const Main = ({ title }) => <Text>{title}</Text>;
export default <Composition id="Main" component={Main} width={100} height={100} fps={30} durationInFrames={30} defaultProps={{ title: h, ["key" + h]: 1 }} />;
"#;
    let dir = project(&[("src/index.tsx", entry)]);
    let output = load(dir.path()).unwrap().render_frame("Main", 0).unwrap();
    assert_eq!(output.tree.nodes[1].text.as_deref(), Some("\u{fffd}"));
}

mod common;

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

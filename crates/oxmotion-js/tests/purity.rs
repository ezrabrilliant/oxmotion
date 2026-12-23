//! A frame is a pure function of (composition, frame, props): the same inputs give the
//! same tree on every engine, every thread and every render.

mod common;

use common::{ENTRY, fixture, load, project};
use oxmotion_core::FrameOutput;
use oxmotion_js::{JsEngine, LoadOptions, QuickJsEngine};

const RANDOM_TEXT: &str = r#"import { Text } from "oxmotion";
export const Main = () => <Text>{Math.random()}</Text>;
"#;

/// The text a frame of the RANDOM_TEXT project renders.
fn random_text(engine: &mut QuickJsEngine, frame: u32) -> String {
    let output = engine.render_frame("Main", frame).unwrap();
    output.tree.nodes[1].text.clone().unwrap()
}

#[test]
fn math_random_is_seeded_from_the_frame_number() {
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", RANDOM_TEXT)]);
    let mut first = load(dir.path()).unwrap();
    let mut second = load(dir.path()).unwrap();

    let frame_5 = random_text(&mut first, 5);
    assert_ne!(random_text(&mut first, 6), frame_5);
    assert_eq!(
        random_text(&mut first, 5),
        frame_5,
        "rendering a frame again"
    );
    assert_eq!(random_text(&mut second, 5), frame_5, "another engine");
}

#[test]
fn math_random_comes_with_a_hint_on_every_frame() {
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", RANDOM_TEXT)]);
    let mut engine = load(dir.path()).unwrap();
    let hint = "Math.random() is seeded from the frame number, so it returns the same values for the same frame on every render";

    // Not only on the first one: a frame's output must not depend on which frames the
    // same engine rendered before.
    for frame in [0, 1, 0] {
        let output = engine.render_frame("Main", frame).unwrap();
        assert_eq!(output.warnings.len(), 1, "frame {frame}");
        assert_eq!(output.warnings[0].message, hint);
        assert!(output.warnings[0].hint);
    }
}

#[test]
fn math_random_while_loading_is_deterministic_and_silent() {
    let main = r#"import { Text } from "oxmotion";
const seed = Math.random();
export const Main = () => <Text>{seed}</Text>;
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let mut first = load(dir.path()).unwrap();
    let mut second = load(dir.path()).unwrap();

    let output = first.render_frame("Main", 0).unwrap();
    assert!(output.warnings.is_empty(), "{:?}", output.warnings);
    assert_eq!(random_text(&mut first, 3), random_text(&mut second, 3));
}

#[test]
fn a_kept_math_random_is_seeded_from_the_frame_number_too() {
    // d3-random and others keep the function when they load.
    let main = r#"import { Text } from "oxmotion";
const { random } = Math;
export const Main = () => <Text>{random()}</Text>;
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let mut first = load(dir.path()).unwrap();
    let mut second = load(dir.path()).unwrap();
    for frame in 0..5 {
        first.render_frame("Main", frame).unwrap();
    }
    assert_eq!(random_text(&mut first, 7), random_text(&mut second, 7));
    assert_ne!(random_text(&mut first, 7), random_text(&mut first, 8));
    assert_eq!(first.render_frame("Main", 9).unwrap().warnings.len(), 1);
}

#[test]
fn math_random_is_seeded_before_any_project_module_runs() {
    // stars.ts runs before anything imports "oxmotion", so it must not see QuickJS's
    // own generator, which is seeded from the OS.
    let entry = r#"import { Main } from "./Main";
import { Composition } from "oxmotion";
export default <Composition id="Main" component={Main} width={100} height={100} fps={30} durationInFrames={30} />;
"#;
    let main = r#"import { stars } from "./stars";
import { Text } from "oxmotion";
export const Main = () => <Text>{stars}</Text>;
"#;
    let dir = project(&[
        ("src/index.tsx", entry),
        ("src/Main.tsx", main),
        (
            "src/stars.ts",
            "export const stars = String(Math.random());\n",
        ),
    ]);
    let mut first = load(dir.path()).unwrap();
    let mut second = load(dir.path()).unwrap();
    assert_eq!(random_text(&mut first, 0), random_text(&mut second, 0));
}

#[test]
fn engines_on_different_threads_render_identical_frames() {
    let render_all = || -> Vec<FrameOutput> {
        let options = LoadOptions::default();
        let mut engine = QuickJsEngine::load(&fixture("basic"), "src/index.tsx", options).unwrap();
        (0..150)
            .map(|frame| engine.render_frame("Intro", frame).unwrap())
            .collect()
    };
    let here = render_all();
    let threads: Vec<_> = (0..2).map(|_| std::thread::spawn(render_all)).collect();
    for thread in threads {
        assert_eq!(thread.join().unwrap(), here);
    }
}

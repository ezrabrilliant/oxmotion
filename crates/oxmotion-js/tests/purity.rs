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
fn math_random_shows_its_hint_once() {
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", RANDOM_TEXT)]);
    let mut engine = load(dir.path()).unwrap();
    let hint = "Math.random() is seeded from the frame number, so it returns the same values for the same frame on every render";

    let first = engine.render_frame("Main", 0).unwrap();
    assert_eq!(first.warnings.len(), 1);
    assert_eq!(first.warnings[0].message, hint);
    assert!(engine.render_frame("Main", 1).unwrap().warnings.is_empty());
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

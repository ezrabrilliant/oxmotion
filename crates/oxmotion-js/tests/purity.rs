//! A frame is a pure function of (composition, frame, props): the same inputs give the
//! same tree on every engine, every thread and every render.

mod common;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::{ENTRY, fixture, load, load_with, project};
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
    let hint = "Math.random() returns other values in each frame, but the same ones in each render. For values that stay, use random(seed)";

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

#[test]
fn a_replaced_math_random_is_only_replaced_in_its_frame() {
    // Some generators with a seed have a mode that replaces it for everyone.
    let main = r#"import { Text, useCurrentFrame } from "oxmotion";
export const Main = () => {
  if (useCurrentFrame() === 0) Math.random = () => 0.5;
  return <Text>{Math.random()}</Text>;
};
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let mut first = load(dir.path()).unwrap();
    let mut second = load(dir.path()).unwrap();
    assert_eq!(random_text(&mut first, 0), "0.5");
    assert_eq!(random_text(&mut first, 1), random_text(&mut second, 1));
    assert_ne!(random_text(&mut first, 1), "0.5");
}

#[test]
fn the_clock_stands_still() {
    let main = r#"import { Text } from "oxmotion";
const loaded = [Date.now(), performance.now()];
class Day extends Date {
  double() { return this.getTime() * 2; }
}
export const Main = () => {
  for (let i = 0; i < 1e5; i++);
  const now = new Date();
  const copy = new now.constructor(5);
  const day = new Day();
  return (
    <Text>
      {JSON.stringify([
        loaded, Date.now(), +now, performance.now(), performance.timeOrigin, Date() === String(now),
        now instanceof Date, copy instanceof Date, +copy, day instanceof Day, day.double(),
        new Date(2020, 0, 2).getDate(), Date.UTC(1970, 0, 2), Date.parse("1970-01-01T00:00:01Z"),
        Date.name, new Date("2020-02-03T00:00:00Z").toISOString(),
      ])}
    </Text>
  );
};
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let options = LoadOptions {
        now: UNIX_EPOCH + Duration::from_millis(1_800_000_000_123),
        ..LoadOptions::default()
    };
    let expected = r#"[[1800000000123,0],1800000000123,1800000000123,0,1800000000123,true,true,true,5,true,3600000000246,2,86400000,1000,"Date","2020-02-03T00:00:00.000Z"]"#;
    for _ in 0..2 {
        let mut engine = load_with(dir.path(), options.clone()).unwrap();
        assert_eq!(random_text(&mut engine, 3), expected);
        std::thread::sleep(Duration::from_millis(20));
    }
    // Without a time of its own, it is the present.
    let before = SystemTime::now();
    let now = LoadOptions::default().now;
    assert!(before <= now && now <= SystemTime::now());
}

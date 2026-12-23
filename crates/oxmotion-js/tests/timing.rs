//! `<Sequence>`, `<Series>` and `<Loop>`: which frames show their children, and which frame
//! number the children see.

mod common;

use common::{ENTRY, load, project};
use oxmotion_js::{JsEngine, QuickJsEngine};

const PART: &str = r#"
import { Box, Loop, Sequence, Series, Text, useCurrentFrame } from "oxmotion";
const Part = ({ name = "" }) => <Text>{`${name}${useCurrentFrame()}`}</Text>;
"#;

fn engine(content: &str) -> (tempfile::TempDir, QuickJsEngine) {
    let main = format!("{PART}export const Main = () => {content};\n");
    let entry = ENTRY.replace("durationInFrames={30}", "durationInFrames={900}");
    assert_ne!(entry, ENTRY);
    let dir = project(&[("src/index.tsx", &entry), ("src/Main.tsx", &main)]);
    let engine = load(dir.path()).unwrap();
    (dir, engine)
}

/// The texts of each frame, separated by spaces.
fn texts(content: &str, frames: std::ops::Range<u32>) -> Vec<String> {
    let (_dir, mut engine) = engine(content);
    let mut frame = |frame| {
        let output = engine.render_frame("Main", frame).unwrap();
        assert!(output.warnings.is_empty(), "{:?}", output.warnings);
        let nodes = output.tree.nodes.into_iter();
        let texts: Vec<String> = nodes.filter_map(|node| node.text).collect();
        texts.join(" ")
    };
    frames.map(&mut frame).collect()
}

/// The error in frame 0.
fn error(content: &str) -> String {
    let (_dir, mut engine) = engine(content);
    engine.render_frame("Main", 0).unwrap_err().to_string()
}

#[test]
fn a_loop_starts_again_and_ends_after_its_last_round() {
    let content = "<Loop durationInFrames={3}><Part /></Loop>";
    assert_eq!(
        texts(content, 0..8),
        ["0", "1", "2", "0", "1", "2", "0", "1"]
    );
    let content = "<Loop durationInFrames={2} times={2}><Part /></Loop>";
    assert_eq!(texts(content, 0..6), ["0", "1", "0", "1", "", ""]);
    // The children of a sequence start at 0, so the loop does too.
    let content = "<Sequence from={2}><Loop durationInFrames={2}><Part /></Loop></Sequence>";
    assert_eq!(texts(content, 0..5), ["", "", "0", "1", "0"]);
    // A long one doesn't end too early.
    let content =
        "<Sequence from={-3999998}><Loop durationInFrames={4e6}><Part /></Loop></Sequence>";
    assert_eq!(texts(content, 0..3), ["3999998", "3999999", "0"]);
    // One round without an end is a loop too.
    let content = "<Loop durationInFrames={Infinity}><Part /></Loop>";
    assert_eq!(texts(content, 0..2), ["0", "1"]);
}

#[test]
fn the_parts_of_a_series_follow_each_other() {
    let content = r#"
      <Series>
        <Series.Sequence durationInFrames={2}><Part name="a" /></Series.Sequence>
        <Series.Sequence durationInFrames={1}><Part name="b" /></Series.Sequence>
        <Series.Sequence><Part name="c" /></Series.Sequence>
      </Series>"#;
    assert_eq!(texts(content, 0..6), ["a0", "a1", "b0", "c0", "c1", "c2"]);
}

#[test]
fn offsets_move_everything_that_follows() {
    let content = r#"
      <Series>
        <Series.Sequence durationInFrames={2}><Part name="a" /></Series.Sequence>
        <Series.Sequence durationInFrames={3} offset={-1}><Part name="b" /></Series.Sequence>
        <Series.Sequence durationInFrames={1} offset={2}><Part name="c" /></Series.Sequence>
        <Series.Sequence durationInFrames={1}><Part name="d" /></Series.Sequence>
      </Series>"#;
    let expected = ["a0", "a1 b0", "b1", "b2", "", "", "c0", "d0", ""];
    assert_eq!(texts(content, 0..9), expected);
}

#[test]
fn lengths_in_seconds_are_whole_frames_in_spite_of_rounding_errors() {
    // 0.28 * 25 is 7.000000000000001, and 1.16 * 25 is 28.999999999999996.
    let content = r#"
      <Series>
        <Series.Sequence durationInFrames={0.28 * 25}><Part name="a" /></Series.Sequence>
        <Series.Sequence durationInFrames={3}><Part name="b" /></Series.Sequence>
        <Series.Sequence><Part name="c" /></Series.Sequence>
      </Series>"#;
    let expected = ["a5", "a6", "b0", "b1", "b2", "c0", "c1"];
    assert_eq!(texts(content, 5..12), expected);
    let content = "<Loop durationInFrames={0.28 * 25}><Part /></Loop>";
    assert_eq!(texts(content, 5..9), ["5", "6", "0", "1"]);
    assert_eq!(texts(content, 20..22), ["6", "0"]);
    let content = "<Sequence from={1.16 * 25} durationInFrames={0.28 * 25}><Part /></Sequence>";
    assert_eq!(texts(content, 28..31), ["", "0", "1"]);
    assert_eq!(texts(content, 35..37), ["6", ""]);
}

#[test]
fn a_loop_can_follow_a_beat_that_is_not_a_whole_number_of_frames() {
    // At 76 beats a minute, beat 19 starts exactly at frame 450. The sequence inside is a
    // flash at the start of each beat.
    let content = r#"
      <Loop durationInFrames={60 / 76 * 30}>
        <Sequence durationInFrames={1}><Part /></Sequence>
      </Loop>"#;
    assert_eq!(texts(content, 449..452), ["", "0", ""]);
    // The first frame of a beat is less than one frame after the beat itself.
    let flashes = texts(content, 0..900);
    assert_eq!(flashes.iter().filter(|text| !text.is_empty()).count(), 38);
}

#[test]
fn a_loop_can_end_in_the_middle_of_a_round() {
    let content = "<Loop durationInFrames={4} times={1.5}><Part /></Loop>";
    let expected = ["0", "1", "2", "3", "0", "1", "", ""];
    assert_eq!(texts(content, 0..8), expected);
}

#[test]
fn a_series_can_be_made_of_data() {
    let content = r#"
      <Series>
        {["x", "y"].map((name) => (
          <Series.Sequence key={name} durationInFrames={2}><Part name={name} /></Series.Sequence>
        ))}
        {false}
        <><Series.Sequence durationInFrames={1}><Part name="z" /></Series.Sequence></>
      </Series>"#;
    assert_eq!(texts(content, 0..6), ["x0", "x1", "y0", "y1", "z0", ""]);
}

#[test]
fn timing_elements_add_nothing_to_the_layout() {
    let content = r#"
      <Box><Series><Series.Sequence><Loop durationInFrames={9}><Part /></Loop></Series.Sequence></Series></Box>"#;
    let (_dir, mut engine) = engine(content);
    let tree = engine.render_frame("Main", 0).unwrap().tree;
    assert_eq!(tree.nodes.len(), 3, "{}", tree.to_text());
}

#[test]
fn mistakes_are_errors_that_name_the_element() {
    for (content, expected) in [
        (
            "<Loop><Part /></Loop>",
            "<Loop> durationInFrames must be a positive number, got undefined (src/Main.tsx:4:27)",
        ),
        (
            "<Loop durationInFrames={0}><Part /></Loop>",
            "<Loop> durationInFrames must be a positive number, got 0 (src/Main.tsx:4:27)",
        ),
        (
            r#"<Loop durationInFrames={2} times="3"><Part /></Loop>"#,
            r#"<Loop> times must be a positive number, got "3" (src/Main.tsx:4:27)"#,
        ),
        (
            "<Sequence from={NaN}><Part /></Sequence>",
            "<Sequence> from must be a finite number, got NaN (src/Main.tsx:4:27)",
        ),
        (
            "<Series><Part /></Series>",
            "<Series> can only contain <Series.Sequence>, got <Part> (src/Main.tsx:4:35)",
        ),
        (
            "<Series>text</Series>",
            r#"<Series> can only contain <Series.Sequence>, got "text" (src/Main.tsx:4:27)"#,
        ),
        (
            "<Series.Sequence><Part /></Series.Sequence>",
            "<Series.Sequence> must be directly inside <Series> (src/Main.tsx:4:27)",
        ),
        (
            "<Series><Series.Sequence /><Series.Sequence /></Series>",
            "<Series.Sequence> needs durationInFrames, because another one follows it (src/Main.tsx:4:35)",
        ),
        (
            "<Series><Series.Sequence durationInFrames={-1} /></Series>",
            "<Series.Sequence> durationInFrames must be a positive number, got -1 (src/Main.tsx:4:35)",
        ),
        (
            "<Series><Series.Sequence offset={Infinity} /></Series>",
            "<Series.Sequence> offset must be a finite number, got Infinity (src/Main.tsx:4:35)",
        ),
        (
            "Loop({ durationInFrames: 3 })",
            "<Loop> must be used as a JSX element, not called as a function",
        ),
    ] {
        let error = error(content);
        assert!(error.contains(expected), "{content}\n{error}");
    }
}

#[test]
fn unknown_props_are_warnings_also_while_nothing_is_shown() {
    let content = r#"
      <><Loop durationInFrames={1} times={1} count={3} />
      <Series layout="none"><Series.Sequence durationInFrames={1} from={2} /></Series></>"#;
    let (_dir, mut engine) = engine(content);
    for frame in [0, 9] {
        let warnings = engine.render_frame("Main", frame).unwrap().warnings;
        let messages: Vec<_> = warnings.iter().map(|w| &*w.message).collect();
        let expected = [
            ("<Loop>", "count"),
            ("<Series>", "layout"),
            ("<Series.Sequence>", "from"),
        ]
        .map(|(element, prop)| {
            format!("{element} doesn't support the prop \"{prop}\", so it has no effect")
        });
        assert_eq!(messages, expected);
    }
}

#[test]
fn errors_name_the_part_that_they_come_from() {
    let content = r#"
      <Series>
        <Series.Sequence durationInFrames={1} />
        <Series.Sequence><Loop durationInFrames={5}><Broken /></Loop></Series.Sequence>
      </Series>;
      const Broken = () => { throw new Error("broken"); }"#;
    let (_dir, mut engine) = engine(content);
    let error = engine.render_frame("Main", 2).unwrap_err().to_string();
    let path = "<Main> › <Series.Sequence> 2 › <Loop durationInFrames={5}> › <Broken>";
    assert!(error.contains(path), "{error}");
}

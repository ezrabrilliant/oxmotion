//! `<Audio>`: what each frame plays, as Rust gets it.

mod common;

use common::{ENTRY, load, project};
use oxmotion_core::{FrameOutput, Sound};
use oxmotion_js::{JsEngine, JsError, QuickJsEngine};

/// A project whose composition, at 30 frames per second, renders `element`.
fn engine(element: &str) -> QuickJsEngine {
    let main = format!(
        "import {{ Audio, Box, Loop, Sequence, Span, Text }} from \"oxmotion\";\n\
         export const Main = () => {element};\n"
    );
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", &main)]);
    load(dir.path()).unwrap()
}

fn render(element: &str, frame: u32) -> Result<FrameOutput, JsError> {
    engine(element).render_frame("Main", frame)
}

/// The only sound of a frame.
fn sound(element: &str, frame: u32) -> Sound {
    let mut output = render(element, frame).unwrap();
    assert!(output.warnings.is_empty(), "{:?}", output.warnings);
    assert_eq!(output.sounds.len(), 1);
    output.sounds.remove(0)
}

#[test]
fn a_sound_starts_with_its_sequence() {
    let element = r#"<Sequence from={6}><Audio src="a.mp3" /></Sequence>"#;
    assert_eq!(render(element, 5).unwrap().sounds, []);
    let first = sound(element, 6);
    let source = first.source.clone().unwrap();
    assert_eq!(source.to_string(), "src/Main.tsx:2:46");
    assert_eq!(
        first,
        Sound {
            src: "a.mp3".into(),
            start: 0.0,
            end: None,
            elapsed: 0.0,
            rate: 1.0,
            is_loop: false,
            volume: 1.0,
            is_of_video: false,
            source: Some(source),
        }
    );
    assert_eq!(sound(element, 21).elapsed, 0.5);
}

#[test]
fn trimmed_frames_are_frames_of_the_file() {
    let element = r#"<Audio src="a.mp3" trimBefore={15} trimAfter={30} playbackRate={1.5} />"#;
    let first = sound(element, 0);
    assert_eq!((first.start, first.end), (0.5, Some(1.0)));
    let last = sound(element, 9);
    assert_eq!((last.elapsed, last.rate), (0.45, 1.5));
    // 10 frames at that speed are the 15 frames that are left.
    assert_eq!(render(element, 10).unwrap().sounds, []);
    let looped = sound(&element.replace("/>", "loop />"), 10);
    assert_eq!((looped.elapsed, looped.is_loop), (0.5, true));
    // Without an end, as a project might get it from its props.
    let endless = sound(&element.replace("{30}", "{null as any}"), 10);
    assert_eq!(endless.end, None);
}

#[test]
fn a_volume_can_follow_the_frame() {
    let element = r#"<Sequence from={10}><Audio src="a" volume={(f) => f / 10} /></Sequence>"#;
    assert_eq!(sound(element, 15).volume, 0.5);
    // Silence is a sound too, so that a video whose music fades in has a sound from the start.
    assert_eq!(sound(element, 10).volume, 0.0);
    let element = r#"<Audio src="a" volume={-0.5} />"#;
    assert_eq!(sound(element, 0).volume, 0.0);

    let output = render(r#"<Audio src="a" volume={(f) => 1 + f} />"#, 2).unwrap();
    assert_eq!(output.sounds[0].volume, 1.0);
    let warning = &output.warnings[0];
    assert!(warning.hint);
    assert_eq!(
        warning.message,
        "<Audio> volume is 3, but it can't be louder than its file, so that counts as 1"
    );
}

#[test]
fn a_muted_sound_is_none() {
    assert_eq!(render(r#"<Audio src="a" muted />"#, 0).unwrap().sounds, []);
    assert!(!sound(r#"<Audio src="a" muted={false} />"#, 0).is_loop);
}

#[test]
fn a_sound_can_be_anywhere_and_takes_no_space() {
    let element = r#"<Box><Audio src="a" /><Text>a<Span><Audio src="b" /></Span></Text></Box>"#;
    let output = render(element, 0).unwrap();
    let files: Vec<&str> = output.sounds.iter().map(|s| s.src.as_str()).collect();
    assert_eq!(files, ["a", "b"]);
    assert_eq!(output.tree.nodes.len(), 4, "{}", output.tree.to_text());
}

#[test]
fn a_loop_starts_its_sounds_again() {
    let element = r#"<Loop durationInFrames={6}><Audio src="a" /></Loop>"#;
    assert_eq!(sound(element, 9).elapsed, 0.1);
}

#[test]
fn unknown_props_are_warnings() {
    let output = render(r#"<Audio src="a" style={{ width: 3 }} startFrom={3} />"#, 0).unwrap();
    let messages: Vec<&str> = output.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "<Audio> doesn't support the prop \"style\", so it has no effect",
            "<Audio> doesn't support the prop \"startFrom\", so it has no effect",
        ]
    );
}

#[test]
fn wrong_props_are_errors_at_the_element() {
    for (props, expected) in [
        ("", "src must be the name of a file, got undefined"),
        ("src=\"\"", "src must be the name of a file, got \"\""),
        (
            "src=\"a\" trimBefore={-1}",
            "trimBefore must be a number that isn't negative, got -1",
        ),
        (
            "src=\"a\" trimAfter={Infinity}",
            "trimAfter must be a number that isn't negative, got Infinity",
        ),
        (
            "src=\"a\" trimBefore={9} trimAfter={9}",
            "trimAfter must be more than trimBefore, which is 9, got 9",
        ),
        (
            "src=\"a\" playbackRate={0}",
            "playbackRate must be from 0.0625 to 16, got 0",
        ),
        (
            "src=\"a\" volume=\"1\"",
            "volume must be a number, got \"1\"",
        ),
        (
            "src=\"a\" volume={() => NaN}",
            "volume must return a number, got NaN",
        ),
    ] {
        let error = render(&format!("<Audio {props} />"), 0).unwrap_err();
        let JsError::Runtime { message, .. } = &error else {
            panic!("{error}");
        };
        assert_eq!(
            message.strip_prefix("Error: ").unwrap_or(message),
            format!("<Audio> {expected} (src/Main.tsx:2:27)")
        );
    }
    let error = render("<audio />", 0).unwrap_err().to_string();
    assert!(error.contains("Use <Audio>."), "{error}");
}

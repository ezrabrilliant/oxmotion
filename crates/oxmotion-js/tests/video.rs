//! `<Video>`: which picture each frame shows and what it plays, as Rust gets it.

mod common;

use common::{ENTRY, load, project};
use oxmotion_core::{ElementKind, FrameOutput, StyleValue};
use oxmotion_js::{JsEngine, JsError};

/// Renders `element` at 30 frames per second.
fn render(element: &str, frame: u32) -> Result<FrameOutput, JsError> {
    let main = format!(
        "import {{ Fill, Sequence, Text, Video }} from \"oxmotion\";\n\
         export const Main = () => {element};\n"
    );
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", &main)]);
    load(dir.path()).unwrap().render_frame("Main", frame)
}

/// The props that the only video of a frame has in Rust.
fn props(output: &FrameOutput) -> String {
    assert!(output.warnings.is_empty(), "{:?}", output.warnings);
    let mut videos = output.tree.nodes.iter();
    let video = videos.find(|node| node.kind == ElementKind::Video).unwrap();
    let props = video.props.iter().map(|(name, value)| match value {
        StyleValue::Number(number) => format!("{name}={number}"),
        StyleValue::Text(text) => format!("{name}={text}"),
    });
    props.collect::<Vec<_>>().join(" ")
}

#[test]
fn a_video_starts_with_its_sequence() {
    let element = r#"<Fill><Sequence from={6}><Video src="a.mp4" /></Sequence></Fill>"#;
    let before = render(element, 5).unwrap();
    assert_eq!((before.tree.nodes.len(), before.sounds.len()), (1, 0));
    let output = render(element, 21).unwrap();
    assert_eq!(props(&output), "elapsed=0.5 src=a.mp4 start=0");
    let [sound] = &output.sounds[..] else {
        panic!("{:?}", output.sounds);
    };
    assert_eq!((sound.src.as_str(), sound.elapsed), ("a.mp4", 0.5));
    assert!(sound.is_of_video && !sound.is_loop);
    assert_eq!(
        sound.source.as_ref().unwrap().to_string(),
        "src/Main.tsx:2:52"
    );
}

#[test]
fn a_video_stays_after_its_end_but_its_sound_does_not() {
    let element =
        r#"<Video src="a.mp4" trimBefore={15} trimAfter={30} playbackRate={1.5} volume={0.5} />"#;
    let last = render(element, 9).unwrap();
    assert_eq!(props(&last), "elapsed=0.45 end=1 src=a.mp4 start=0.5");
    assert_eq!((last.sounds[0].rate, last.sounds[0].volume), (1.5, 0.5));
    let after = render(element, 10).unwrap();
    assert_eq!(props(&after), "elapsed=0.5 end=1 src=a.mp4 start=0.5");
    assert_eq!(after.sounds, []);

    let looped = render(&element.replace("/>", "loop />"), 10).unwrap();
    assert_eq!(
        props(&looped),
        "elapsed=0.5 end=1 loop=1 src=a.mp4 start=0.5"
    );
    assert!(looped.sounds[0].is_loop);
}

#[test]
fn a_muted_video_has_no_sound() {
    let muted = render(r#"<Video src="a.mp4" muted />"#, 3).unwrap();
    assert_eq!(props(&muted), "elapsed=0.1 src=a.mp4 start=0");
    assert_eq!(muted.sounds, []);
    let silent = render(r#"<Video src="a.mp4" volume={() => 0} />"#, 0).unwrap();
    assert_eq!(silent.sounds[0].volume, 0.0);
}

#[test]
fn a_video_has_the_style_of_a_picture() {
    let output = render(r#"<Video src="a.mp4" style={{ objectFit: "cover" }} />"#, 0).unwrap();
    assert_eq!(props(&output), "elapsed=0 src=a.mp4 start=0");
    let style = &output.tree.nodes[0].style;
    assert_eq!(style["objectFit"], StyleValue::Text("cover".into()));
}

#[test]
fn problems_name_the_video() {
    let output = render(r#"<Video src="a.mp4" volume={2} controls />"#, 0).unwrap();
    let messages: Vec<&str> = output.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "<Video> doesn't support the prop \"controls\", so it has no effect",
            "<Video> volume is 2, but it can't be louder than its file, so that counts as 1",
        ]
    );
    for (element, expected) in [
        (
            "<Video />",
            "<Video> src must be the name of a file, got undefined",
        ),
        (
            "<Video src=\"a.mp4\" playbackRate={20} />",
            "<Video> playbackRate must be from 0.0625 to 16, got 20",
        ),
        ("<video src=\"a.mp4\" />", "Use <Video>."),
        ("<Text><Video src=\"a.mp4\" /></Text>", "<Text>"),
    ] {
        let error = render(element, 0).unwrap_err().to_string();
        assert!(error.contains(expected), "{element}: {error}");
    }
}

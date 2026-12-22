//! Renders every scene in `tests/scenes/` and compares it with `tests/snapshots/`: the
//! element tree and the display list as text, and the pixels as a PNG.
//!
//! `cargo xtask bless` accepts the current output as the new snapshots.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use oxmotion_core::FrameBuffer;
use oxmotion_render::{FrameRenderer, RenderOptions, encode_png, on_render_thread};

/// How far a colour channel may be from the snapshot. The snapshots come from x86-64;
/// other processors use other SIMD instructions, which may round differently.
const TOLERANCE: u8 = if cfg!(target_arch = "x86_64") { 0 } else { 1 };

fn tests_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests")
}

macro_rules! scenes {
    ($($name:ident)*) => {
        const SCENES: &[&str] = &[$(stringify!($name)),*];
        $(
            #[test]
            fn $name() {
                on_render_thread(|| check(stringify!($name)));
            }
        )*
    };
}

scenes! { animation backgrounds blend borders effects layout shadows text transforms }

#[test]
fn every_scene_file_is_listed() {
    let files: BTreeSet<String> = std::fs::read_dir(tests_folder().join("scenes"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| path.file_stem().unwrap().to_str().unwrap().to_string())
        .filter(|name| name != "setup")
        .collect();
    let listed: BTreeSet<String> = SCENES.iter().map(|name| (*name).to_string()).collect();
    assert_eq!(files, listed);
}

/// True while `cargo xtask bless` is writing new snapshots.
fn blessing() -> bool {
    std::env::var_os("OXMOTION_BLESS").is_some_and(|value| value == "1")
}

/// Every snapshot belongs to a frame a scene still lists, and every such frame has both.
#[test]
fn snapshots_match_the_frames_of_the_scenes() {
    let mut expected = BTreeSet::new();
    for &name in SCENES {
        let frames = on_render_thread(|| load(name).1);
        for frame in frames {
            expected.insert(format!("{name}-{frame}.png"));
            expected.insert(format!("{name}-{frame}.snap"));
        }
    }
    // Only `.png` and `.snap`: a failing scene test may be writing a `.snap.new`.
    let found: BTreeSet<String> = std::fs::read_dir(tests_folder().join("snapshots"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".png") || name.ends_with(".snap"))
        .collect();
    let too_many: Vec<&String> = found.difference(&expected).collect();
    // While blessing, the scene tests may not have written their files yet.
    let missing: Vec<&String> = if blessing() {
        Vec::new()
    } else {
        expected.difference(&found).collect()
    };
    assert!(
        too_many.is_empty() && missing.is_empty(),
        "tests/snapshots/ doesn't match the scenes\ntoo many: {too_many:?}\nmissing: {missing:?}"
    );
}

/// Loads a scene, and the frames it wants compared.
fn load(name: &str) -> (FrameRenderer, Vec<u32>) {
    let options = RenderOptions {
        system_fonts: false,
        ..RenderOptions::default()
    };
    let entry = format!("scenes/{name}.tsx");
    let renderer = FrameRenderer::load(&tests_folder(), &entry, options).unwrap();
    let frames: Vec<u32> = renderer.compositions()[0].default_props["frames"]
        .as_array()
        .unwrap()
        .iter()
        .map(|frame| frame.as_u64().unwrap() as u32)
        .collect();
    (renderer, frames)
}

fn check(name: &str) {
    let (mut renderer, frames) = load(name);
    // The pixels of every frame come first: a text snapshot that differs panics, and the
    // images of what was drawn must be written by then.
    let mut problems = Vec::new();
    let mut texts = Vec::new();
    for frame in frames {
        let mut warnings = Vec::new();
        let (tree, list) = renderer.scene("Scene", frame, &mut warnings).unwrap();
        let text = format!("{}\n{}", tree.to_text(), list.to_text());
        let snapshot = format!("{name}-{frame}");
        let pixels = renderer.render("Scene", frame, &mut Vec::new()).unwrap();
        problems.extend(compare(&snapshot, &pixels));
        texts.push((snapshot, text, warnings));
    }
    if !problems.is_empty() {
        eprintln!("\n{}", problems.join("\n"));
    }
    for (snapshot, text, warnings) in texts {
        assert_eq!(warnings, [], "{snapshot}");
        insta::with_settings!({
            snapshot_path => tests_folder().join("snapshots"),
            prepend_module_to_snapshot => false,
            omit_expression => true,
        }, {
            insta::assert_snapshot!(snapshot.as_str(), text);
        });
    }
    assert!(problems.is_empty(), "the pixels differ, as listed above");
}

/// Compares a frame with its PNG. Returns what is wrong, if anything.
fn compare(name: &str, actual: &FrameBuffer) -> Option<String> {
    let expected_path = tests_folder().join(format!("snapshots/{name}.png"));
    let file = encode_png(actual);
    if blessing() {
        std::fs::write(&expected_path, &file).unwrap();
        return None;
    }
    // Next to cargo's own output, wherever that is.
    let results = Path::new(env!("CARGO_TARGET_TMPDIR")).with_file_name("snapshots");
    std::fs::create_dir_all(&results).unwrap();
    let actual_path = results.join(format!("{name}.actual.png"));
    let diff_path = results.join(format!("{name}.diff.png"));

    let actual = decode(&file);
    let Ok(expected) = std::fs::read(&expected_path) else {
        std::fs::write(&actual_path, &file).unwrap();
        return Some(format!(
            "{name}: there is no snapshot yet; the output is {}",
            actual_path.display()
        ));
    };
    let expected = decode(&expected);
    if (expected.width, expected.height) != (actual.width, actual.height) {
        std::fs::write(&actual_path, &file).unwrap();
        return Some(format!("{name}: the size changed to {actual:?}"));
    }
    let mut diff = actual.clone();
    let mut different = 0;
    let mut largest = 0;
    let pairs = actual.pixels.chunks(4).zip(expected.pixels.chunks(4));
    for (output, (a, e)) in diff.pixels.chunks_mut(4).zip(pairs) {
        let distance = a.iter().zip(e).map(|(a, e)| a.abs_diff(*e)).max().unwrap();
        largest = largest.max(distance);
        if distance > TOLERANCE {
            different += 1;
            output.copy_from_slice(&[255, 0, 255, 255]);
        } else {
            // Faded, so the magenta stands out.
            for (output, a) in output.iter_mut().zip(&a[..3]) {
                *output = 192 + a / 4;
            }
        }
    }
    if different == 0 {
        return None;
    }
    std::fs::write(&actual_path, &file).unwrap();
    std::fs::write(&diff_path, encode_png(&diff)).unwrap();
    Some(format!(
        "{name}: {different} pixels differ, by up to {largest}; see {}",
        diff_path.display()
    ))
}

/// Reads a PNG that `encode_png` wrote. The scenes are opaque, so its colours are the
/// frame's colours.
fn decode(file: &[u8]) -> FrameBuffer {
    let mut reader = png::Decoder::new(std::io::Cursor::new(file))
        .read_info()
        .unwrap();
    let (width, height) = reader.info().size();
    let mut frame = FrameBuffer::new(width, height);
    reader.next_frame(&mut frame.pixels).unwrap();
    frame
}

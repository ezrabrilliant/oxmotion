//! Renders every scene in `tests/scenes/` and compares it with `tests/snapshots/`: the
//! element tree and the display list as text, and the pixels as a PNG.
//!
//! `cargo xtask bless` accepts the current output as the new snapshots.
//!
//! With `OXMOTION_GPU` set to `hardware` or `software`, the frames are also drawn on the GPU
//! and compared with what the CPU draws: `cargo xtask test-gpu`.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use common::gpu;
use oxmotion_core::FrameBuffer;
use oxmotion_render::{FrameRenderer, Gpu, RenderOptions, encode_png, on_render_thread};

/// How far a colour channel may be from the snapshot. The snapshots come from x86-64;
/// other processors use other SIMD instructions, which may round differently.
const TOLERANCE: u8 = if cfg!(target_arch = "x86_64") { 0 } else { 1 };

/// How far most channels of a frame from the GPU may be from the CPU's. One pixel in 100 may
/// differ up to `GPU_MAX`: blurs, shadows and scaled images do.
const GPU_TOLERANCE: u8 = 2;
const GPU_MAX: u8 = 5;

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

scenes! { animation backgrounds blend borders clips drawings effects glass images layout measure paths shadows svg text transforms }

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
        let frames = on_render_thread(|| load(name, None).1);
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
fn load(name: &str, gpu: Option<Gpu>) -> (FrameRenderer, Vec<u32>) {
    let options = RenderOptions {
        system_fonts: false,
        gpu,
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
    let (mut renderer, frames) = load(name, None);
    let mut on_gpu = gpu().map(|gpu| load(name, Some(gpu)).0);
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
        if let Some(renderer) = &mut on_gpu {
            let drawn = renderer.render("Scene", frame, &mut Vec::new()).unwrap();
            problems.extend(compare_gpu(&format!("{snapshot}.gpu"), &drawn, &pixels));
        }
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
    let actual = decode(&file);
    let Ok(expected) = std::fs::read(&expected_path) else {
        return Some(format!(
            "{name}: there is no snapshot yet; the output is {}",
            write_result(&format!("{name}.actual"), &actual).display()
        ));
    };
    let expected = decode(&expected);
    if (expected.width, expected.height) != (actual.width, actual.height) {
        write_result(&format!("{name}.actual"), &actual);
        return Some(format!("{name}: the size changed to {actual:?}"));
    }
    let difference = Difference::new(&actual, &expected, TOLERANCE);
    (difference.pixels > 0).then(|| difference.report(name, &actual))
}

/// Compares a frame from the GPU with the CPU's. Returns what is wrong, if anything.
fn compare_gpu(name: &str, actual: &FrameBuffer, expected: &FrameBuffer) -> Option<String> {
    let size = |frame: &FrameBuffer| (frame.width, frame.height, frame.pixels.len());
    if size(actual) != size(expected) {
        return Some(format!("{name}: {actual:?} isn't as large as the CPU's"));
    }
    let difference = Difference::new(actual, expected, GPU_TOLERANCE);
    let allowed = expected.pixels.len() / 4 / 100;
    let wrong = difference.largest > GPU_MAX || difference.pixels > allowed;
    wrong.then(|| difference.report(name, actual))
}

/// How two frames of the same size differ.
struct Difference {
    /// How many pixels differ by more than the tolerance.
    pixels: usize,
    /// The largest difference of a channel.
    largest: u8,
    /// The actual frame, faded, with those pixels in magenta.
    image: FrameBuffer,
}

impl Difference {
    fn new(actual: &FrameBuffer, expected: &FrameBuffer, tolerance: u8) -> Self {
        let mut difference = Difference {
            pixels: 0,
            largest: 0,
            image: actual.clone(),
        };
        let pairs = actual.pixels.chunks(4).zip(expected.pixels.chunks(4));
        for (output, (a, e)) in difference.image.pixels.chunks_mut(4).zip(pairs) {
            let distance = a.iter().zip(e).map(|(a, e)| a.abs_diff(*e)).max().unwrap();
            difference.largest = difference.largest.max(distance);
            if distance > tolerance {
                difference.pixels += 1;
                output.copy_from_slice(&[255, 0, 255, 255]);
            } else {
                // Faded, so the magenta stands out.
                for (output, a) in output.iter_mut().zip(&a[..3]) {
                    *output = 192 + a / 4;
                }
            }
        }
        difference
    }

    /// Writes what was drawn and where it differs, and says where that is.
    fn report(&self, name: &str, actual: &FrameBuffer) -> String {
        write_result(&format!("{name}.actual"), actual);
        format!(
            "{name}: {} pixels differ, by up to {}; see {}",
            self.pixels,
            self.largest,
            write_result(&format!("{name}.diff"), &self.image).display()
        )
    }
}

/// Writes an image next to cargo's own output, wherever that is.
fn write_result(name: &str, frame: &FrameBuffer) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).with_file_name("snapshots");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(format!("{name}.png"));
    std::fs::write(&path, encode_png(frame)).unwrap();
    path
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

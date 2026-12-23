//! The videos in examples/ can be made without a warning, and look like their pictures.

#[allow(dead_code)]
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::oxmotion;

/// Each video with the frame that its picture shows.
const EXAMPLES: [(&str, u32); 3] = [("Captions", 200), ("Chart", 290), ("Logo", 66)];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The width and the pixels of a PNG file.
fn decode(path: &Path) -> (u32, Vec<u8>) {
    let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    (info.width, pixels)
}

/// `cargo xtask bless` accepts new pictures.
#[test]
fn the_examples_look_like_their_pictures() {
    let dir = tempfile::tempdir().unwrap();
    for (id, frame) in EXAMPLES {
        let file = dir.path().join(format!("{id}.png"));
        let frame = frame.to_string();
        let options = ["still", id, "--frame", &frame, "-o", file.to_str().unwrap()];
        let output = oxmotion(&repo().join("examples"), &options);
        assert_eq!((output.code, &*output.stderr), (0, ""), "{id}");

        let picture = repo().join(format!("examples/pictures/{id}.png"));
        if std::env::var_os("OXMOTION_BLESS").is_some_and(|value| value == "1") {
            std::fs::copy(&file, &picture).unwrap();
        }
        let (width, drawn) = decode(&file);
        let (expected_width, expected) = decode(&picture);
        assert_eq!(
            (width, drawn.len()),
            (expected_width, expected.len()),
            "{id}"
        );
        // Processors round differently, and so do the sines of the operating systems.
        let differ = drawn.iter().zip(&expected);
        let differ = differ.filter(|(a, b)| a.abs_diff(**b) > 2).count();
        let part = differ as f64 / drawn.len() as f64;
        assert!(
            part < 0.0005,
            "{id}: {:.3}% of the picture differ",
            part * 100.0
        );
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn the_examples_can_be_rendered() {
    let dir = tempfile::tempdir().unwrap();
    // Parts in which something moves and there is a sound.
    for (id, frames, has_sound) in [
        ("Captions", "60-89", false),
        ("Chart", "100-129", false),
        ("Logo", "40-79", true),
        ("Showcase", "70-109", true),
    ] {
        let file = dir.path().join(format!("{id}.mp4"));
        let options = ["render", id, "--strict", "--frames", frames, "-o"];
        let options = [&options[..], &[file.to_str().unwrap()]].concat();
        let output = oxmotion(&repo().join("examples"), &options);
        assert_eq!((output.code, &*output.stderr), (0, ""), "{id}");
        let output = Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "stream=codec_type"])
            .args(["-of", "csv=p=0"])
            .arg(&file)
            .output()
            .unwrap();
        let streams = String::from_utf8(output.stdout).unwrap();
        let streams: Vec<&str> = streams.split_whitespace().collect();
        let expected: &[&str] = if has_sound {
            &["video", "audio"]
        } else {
            &["video"]
        };
        assert_eq!(streams, expected, "{id}");
    }
}

//! This test changes the working folder of the whole process, so it lives alone in its own
//! test binary. FFmpeg needed: `cargo test --workspace -- --ignored`

use std::path::Path;
use std::sync::atomic::AtomicBool;

use oxmotion_encode::{Encoder, VideoEncoder, VideoSettings};
use oxmotion_ffmpeg::Ffmpeg;

#[test]
#[ignore = "needs FFmpeg"]
fn relative_names_are_written_as_given() {
    let original = std::env::current_dir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();

    // FFmpeg reads a relative name that starts with `-` as an option, and `take:2.mp4` as a
    // protocol. Windows has no `:` in names.
    let mut names = vec!["-dash.mp4", "100% ü.mp4"];
    if !cfg!(windows) {
        names.push("take:2.mp4");
    }
    let mut results = Vec::new();
    for name in &names {
        let settings = VideoSettings {
            width: 64,
            height: 64,
            fps: 30.0,
            crf: 18,
            encoder: Encoder::X264,
        };
        let ffmpeg = Ffmpeg::find().unwrap();
        let result =
            VideoEncoder::start(&ffmpeg, &settings, Path::new(name)).and_then(|mut encoder| {
                encoder.write(&[255; 64 * 64 * 4])?;
                encoder.finish(&AtomicBool::new(false))?.publish()
            });
        results.push((*name, result.map_err(|error| error.to_string())));
    }
    let leftovers: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".part"))
        .collect();
    let exists: Vec<bool> = names
        .iter()
        .map(|name| dir.path().join(name).is_file())
        .collect();

    // Changes back before the folder is deleted.
    std::env::set_current_dir(&original).unwrap();

    for (name, result) in &results {
        assert_eq!(result, &Ok(()), "{name}");
    }
    assert!(exists.iter().all(|&found| found), "{exists:?}");
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

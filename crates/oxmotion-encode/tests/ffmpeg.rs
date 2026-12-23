//! These tests run FFmpeg, so a plain `cargo test` skips them:
//! `cargo test --workspace -- --ignored`

use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use oxmotion_encode::{EncodeError, Ffmpeg, VideoEncoder, VideoSettings};

const SIZE: usize = 64;

/// A cancel flag that is never set.
static CONTINUE: AtomicBool = AtomicBool::new(false);

fn settings() -> VideoSettings {
    VideoSettings {
        width: SIZE as u32,
        height: SIZE as u32,
        fps: 30.0,
        crf: 18,
    }
}

fn frame(color: [u8; 4]) -> Vec<u8> {
    color.repeat(SIZE * SIZE)
}

fn start(output: &Path) -> Result<VideoEncoder, EncodeError> {
    VideoEncoder::start(&Ffmpeg::find().unwrap(), &settings(), output)
}

fn files(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// The RGB colour in the middle of each frame, decoded like a player would.
fn colors(video: &Path) -> Vec<[u8; 3]> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(video)
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    let middle = 3 * (SIZE * SIZE / 2 + SIZE / 2);
    output
        .stdout
        .chunks(3 * SIZE * SIZE)
        .map(|frame| frame[middle..][..3].try_into().unwrap())
        .collect()
}

#[test]
#[ignore = "needs FFmpeg"]
fn colours_survive_and_transparency_becomes_black() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("new/folder/video.mp4");
    let mut encoder = start(&output).unwrap();
    let opaque = [[124, 92, 255], [255, 0, 0], [0, 255, 0], [15, 23, 42]];
    for [r, g, b] in opaque {
        encoder.write(&frame([r, g, b, 255])).unwrap();
    }
    // Half transparent red, premultiplied.
    encoder.write(&frame([128, 0, 0, 128])).unwrap();
    encoder.finish(&CONTINUE).unwrap();
    assert_eq!(files(output.parent().unwrap()), ["video.mp4"]);

    let expected = opaque.into_iter().chain([[128, 0, 0]]);
    let decoded = colors(&output);
    assert_eq!(decoded.len(), 5);
    for (actual, expected) in decoded.iter().zip(expected) {
        let close = actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 4);
        assert!(close, "{actual:?} isn't close to {expected:?}");
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn an_unfinished_video_leaves_the_old_one_alone() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("video.mp4");
    std::fs::write(&output, "the old video").unwrap();
    let mut encoder = start(&output).unwrap();
    encoder.write(&frame([255; 4])).unwrap();
    // The name has the process id, so that two renders don't write to one file.
    let part = format!("video.mp4.{}.part", std::process::id());
    assert_eq!(files(dir.path()), ["video.mp4", part.as_str()]);
    drop(encoder);
    assert_eq!(files(dir.path()), ["video.mp4"]);
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "the old video");

    let mut encoder = start(&output).unwrap();
    encoder.write(&frame([255; 4])).unwrap();
    encoder.finish(&CONTINUE).unwrap();
    assert_eq!(files(dir.path()), ["video.mp4"]);
    assert_eq!(colors(&output).len(), 1);
}

/// Two threads of one program have the same process id, and so do programs in two
/// containers that share a folder.
#[test]
#[ignore = "needs FFmpeg"]
fn two_encoders_with_one_output_do_not_share_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("video.mp4");
    let mut red = start(&output).unwrap();
    let mut blue = start(&output).unwrap();
    for _ in 0..3 {
        red.write(&frame([255, 0, 0, 255])).unwrap();
    }
    for _ in 0..5 {
        blue.write(&frame([0, 0, 255, 255])).unwrap();
    }
    let check = |count: usize, color: [u8; 3]| {
        let shown = colors(&output);
        assert_eq!(shown.len(), count);
        for actual in shown {
            let close = actual.iter().zip(color).all(|(a, c)| a.abs_diff(c) <= 4);
            assert!(close, "{actual:?} isn't close to {color:?}");
        }
    };
    red.finish(&CONTINUE).unwrap();
    check(3, [255, 0, 0]);
    blue.finish(&CONTINUE).unwrap();
    check(5, [0, 0, 255]);
    assert_eq!(files(dir.path()), ["video.mp4"]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_failure_shows_what_ffmpeg_printed() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("video.mp4");
    let wrong = VideoSettings {
        height: 0,
        ..settings()
    };
    let mut encoder = VideoEncoder::start(&Ffmpeg::find().unwrap(), &wrong, &output).unwrap();
    // FFmpeg may stop before or after it has read the first frames.
    let error = match (0..50).try_for_each(|_| encoder.write(&frame([255; 4]))) {
        Ok(()) => encoder.finish(&CONTINUE).unwrap_err(),
        Err(error) => {
            // After a failed write, neither another frame nor the end of the video is accepted.
            assert!(matches!(
                encoder.write(&frame([255; 4])),
                Err(EncodeError::Pipe(_))
            ));
            assert!(encoder.finish(&CONTINUE).is_err());
            error
        }
    };
    let EncodeError::Failed { status, messages } = &error else {
        panic!("{error}");
    };
    assert!(!status.success());
    assert!(messages.contains("64x0"), "{messages}");
    assert_eq!(files(dir.path()), [""; 0]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn bad_sizes_and_paths_fail_before_the_first_frame() {
    let dir = tempfile::tempdir().unwrap();
    let odd = VideoSettings {
        width: 63,
        ..settings()
    };
    let error = VideoEncoder::start(&Ffmpeg::find().unwrap(), &odd, &dir.path().join("a.mp4"));
    assert_eq!(
        error.err().unwrap().to_string(),
        "an MP4 video needs an even width and height, but this one is 63x64"
    );
    std::fs::write(dir.path().join("file"), "").unwrap();
    let error = start(&dir.path().join("file/a.mp4")).err().unwrap();
    assert!(matches!(error, EncodeError::Output { .. }), "{error}");
    assert_eq!(files(dir.path()), ["file"]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn an_output_that_cannot_be_replaced_fails_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    // A folder can't be a video.
    std::fs::create_dir(dir.path().join("folder.mp4")).unwrap();
    let error = start(&dir.path().join("folder.mp4")).err().unwrap();
    assert!(matches!(error, EncodeError::Output { .. }), "{error}");
    assert_eq!(files(dir.path()), ["folder.mp4"]);

    // On Windows, a video that another program holds can't be replaced at the end.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        let output = dir.path().join("held.mp4");
        std::fs::write(&output, "the old video").unwrap();
        let holder = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&output)
            .unwrap();
        let error = start(&output).err().unwrap();
        assert!(matches!(error, EncodeError::Output { .. }), "{error}");
        drop(holder);
        assert_eq!(files(dir.path()), ["folder.mp4", "held.mp4"]);
        assert_eq!(std::fs::read_to_string(&output).unwrap(), "the old video");
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_finished_video_that_cannot_get_its_name_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("video.mp4");
    let mut encoder = start(&output).unwrap();
    encoder.write(&frame([255; 4])).unwrap();
    // A folder that appears during the render can't be replaced on any system.
    std::fs::create_dir(&output).unwrap();
    std::fs::write(output.join("file"), "").unwrap();
    let error = encoder.finish(&CONTINUE).unwrap_err();
    let EncodeError::Replace { part, .. } = &error else {
        panic!("{error}");
    };
    assert!(
        error.to_string().contains(&part.display().to_string()),
        "{error}"
    );
    assert_eq!(colors(part).len(), 1);
    let name = part.file_name().unwrap().to_str().unwrap();
    assert_eq!(files(dir.path()), ["video.mp4", name]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_cancelled_finish_leaves_the_old_video_alone() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("video.mp4");
    std::fs::write(&output, "the old video").unwrap();
    let mut encoder = start(&output).unwrap();
    for _ in 0..10 {
        encoder.write(&frame([255; 4])).unwrap();
    }
    // Ctrl+C reached oxmotion but not FFmpeg, so FFmpeg is still finishing the video.
    let cancelled = AtomicBool::new(true);
    assert!(matches!(
        encoder.finish(&cancelled),
        Err(EncodeError::Cancelled)
    ));
    assert_eq!(files(dir.path()), ["video.mp4"]);
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "the old video");
}

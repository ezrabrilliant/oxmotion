//! These tests run FFmpeg, so a plain `cargo test` skips them:
//! `cargo test --workspace -- --ignored`

use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use oxmotion_core::SAMPLE_RATE;
use oxmotion_encode::{EncodeError, Encoder, VideoEncoder, VideoSettings};
use oxmotion_ffmpeg::{Ffmpeg, ProcessError};

const SIZE: usize = 64;

/// A cancel flag that is never set.
static CONTINUE: AtomicBool = AtomicBool::new(false);

fn settings() -> VideoSettings {
    VideoSettings {
        width: SIZE as u32,
        height: SIZE as u32,
        fps: 30.0,
        crf: 18,
        encoder: Encoder::X264,
    }
}

fn frame(color: [u8; 4]) -> Vec<u8> {
    color.repeat(SIZE * SIZE)
}

fn start(output: &Path) -> Result<VideoEncoder, EncodeError> {
    VideoEncoder::start(&Ffmpeg::find().unwrap(), &settings(), output)
}

fn finish(encoder: VideoEncoder) -> Result<(), EncodeError> {
    encoder.finish(&CONTINUE)?.publish()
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
    finish(encoder).unwrap();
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
    finish(encoder).unwrap();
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
    finish(red).unwrap();
    check(3, [255, 0, 0]);
    finish(blue).unwrap();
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
        Ok(()) => finish(encoder).unwrap_err(),
        Err(error) => {
            // After a failed write, neither another frame nor the end of the video is accepted.
            assert!(matches!(
                encoder.write(&frame([255; 4])),
                Err(EncodeError::Pipe(_))
            ));
            assert!(finish(encoder).is_err());
            error
        }
    };
    let EncodeError::Ffmpeg(ProcessError::Failed { status, messages }) = &error else {
        panic!("{error}");
    };
    assert!(!status.success());
    assert!(messages.contains("64x0"), "{messages}");
    assert_eq!(files(dir.path()), [""; 0]);
}

/// Encodes 40 frames of 256×256 pixels: a grey that gets lighter, with noise that stays. Returns
/// one byte for each pixel, from 0 for black to 255: as a player would show it, and as it was.
fn encode(settings: &VideoSettings, output: &Path) -> Result<[Vec<u8>; 2], EncodeError> {
    let mut encoder = VideoEncoder::start(&Ffmpeg::find().unwrap(), settings, output)?;
    let mut expected = Vec::new();
    for index in 0..40 {
        let level = |pixel: usize| (40 + index * 4 + pixel * 7919 % 31) as u8;
        let frame: Vec<u8> = (0..256 * 256).map(level).collect();
        let pixels: Vec<u8> = frame.iter().flat_map(|&v| [v, v, v, 255]).collect();
        encoder.write(&pixels)?;
        expected.extend(frame);
    }
    finish(encoder)?;
    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(output)
        .args(["-f", "rawvideo", "-pix_fmt", "gray", "-"])
        .output()
        .unwrap();
    assert!(
        decoded.status.success(),
        "{}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    Ok([decoded.stdout, expected])
}

/// A computer may have none of the chips, as in CI. Then the error says so, which is what the
/// next test checks.
#[test]
#[ignore = "needs FFmpeg"]
fn chips_encode_every_frame_as_well_as_x264() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("video.mp4");
    let settings = |encoder, crf| VideoSettings {
        width: 256,
        height: 256,
        crf,
        encoder,
        ..settings()
    };
    let error = |encoder, crf| match encode(&settings(encoder, crf), &output) {
        Ok([decoded, expected]) => {
            assert_eq!(decoded.len(), expected.len(), "{encoder}");
            let squares = decoded.iter().zip(&expected).map(|(a, b)| {
                let difference = f64::from(*a) - f64::from(*b);
                difference * difference
            });
            Some(squares.sum::<f64>() / decoded.len() as f64)
        }
        Err(EncodeError::Hardware { reason, .. }) => {
            if encoder == Encoder::QuickSync && std::env::var_os("OXMOTION_TEST_QSV").is_some() {
                panic!("Quick Sync required at CRF {crf}: {reason}");
            }
            eprintln!("skipped {encoder}: {reason}");
            None
        }
        Err(error) => panic!("{error}"),
    };
    for crf in [10, 18, 28] {
        let x264 = error(Encoder::X264, crf).unwrap();
        for encoder in [Encoder::Nvenc, Encoder::QuickSync] {
            if let Some(chip) = error(encoder, crf) {
                assert!(
                    chip < x264 * 1.5 + 0.5,
                    "{encoder} {crf}: {chip}, x264 {x264}"
                );
            }
        }
    }
    let x264 = encode(&settings(Encoder::X264, 0), &output).unwrap();
    if let Ok(nvenc) = encode(&settings(Encoder::Nvenc, 0), &output) {
        assert!(nvenc == x264, "NVENC isn't lossless");
    }
}

/// NVENC takes no video that is this small, so this fails on every computer.
#[test]
#[ignore = "needs FFmpeg"]
fn a_chip_that_cannot_encode_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("video.mp4");
    let settings = |encoder, crf| VideoSettings {
        crf,
        encoder,
        ..settings()
    };
    let start = |settings| VideoEncoder::start(&Ffmpeg::find().unwrap(), &settings, &output);
    let mut encoder = start(settings(Encoder::Nvenc, 18)).unwrap();
    let error = match (0..50).try_for_each(|_| encoder.write(&frame([255; 4]))) {
        Ok(()) => finish(encoder).unwrap_err(),
        Err(error) => {
            drop(encoder);
            error
        }
    };
    let text = error.to_string();
    let reason = text.strip_prefix("NVENC can't encode this video here: ");
    let reason = reason.unwrap_or_else(|| panic!("{text}"));
    assert!(!reason.is_empty() && !reason.contains('\n'), "{text}");
    assert_eq!(files(dir.path()), [""; 0]);

    let error = start(settings(Encoder::QuickSync, 0)).err().unwrap();
    assert_eq!(
        error.to_string(),
        "Quick Sync can't encode without loss, which is what quality 0 means. The best that it can do is 1"
    );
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
    let error = finish(encoder).unwrap_err();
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
        Err(EncodeError::Ffmpeg(ProcessError::Cancelled))
    ));
    assert_eq!(files(dir.path()), ["video.mp4"]);
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "the old video");
}

/// The first channel of a video's sound, decoded like a player would.
fn left(video: &Path) -> Vec<f32> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(video)
        .args([
            "-map", "0:a", "-f", "f32le", "-ar", "48000", "-ac", "2", "-",
        ])
        .output()
        .unwrap();
    let value = |bytes: &[u8; 8]| f32::from_le_bytes(bytes[..4].try_into().unwrap());
    output.stdout.as_chunks::<8>().0.iter().map(value).collect()
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_sound_is_added_to_the_finished_video() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("video.mp4");
    let mut encoder = start(&output).unwrap();
    for _ in 0..30 {
        encoder.write(&frame([255, 0, 0, 255])).unwrap();
    }
    let video = encoder.finish(&CONTINUE).unwrap();
    let mut writer = video.add_sound(&Ffmpeg::find().unwrap()).unwrap();
    // Half a second of silence, and then a tone of 440 Hz.
    let rate = SAMPLE_RATE as usize;
    let sample = |i: usize| {
        let phase = i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU;
        if i < rate / 2 { 0.0 } else { 0.5 * phase.sin() }
    };
    let samples: Vec<[f32; 2]> = (0..rate).map(|i| [sample(i), 0.0]).collect();
    for block in samples.chunks(1600) {
        writer.write(block).unwrap();
    }
    writer.finish(&CONTINUE).unwrap().publish().unwrap();

    assert_eq!(files(dir.path()), ["video.mp4"]);
    assert_eq!(colors(&output).len(), 30);
    let sound = left(&output);
    let first = sound.iter().position(|value| value.abs() > 0.1).unwrap();
    assert!(first.abs_diff(rate / 2) < rate / 1000, "{first}");
    let peak = sound
        .iter()
        .fold(0.0, |peak: f32, value| peak.max(value.abs()));
    assert!((0.45..0.55).contains(&peak), "{peak}");
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_dropped_sound_leaves_the_old_video_alone() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("video.mp4");
    std::fs::write(&output, "the old video").unwrap();
    let mut encoder = start(&output).unwrap();
    encoder.write(&frame([255; 4])).unwrap();
    let video = encoder.finish(&CONTINUE).unwrap();
    let mut writer = video.add_sound(&Ffmpeg::find().unwrap()).unwrap();
    writer.write(&[[0.0; 2]; 1600]).unwrap();
    assert_eq!(files(dir.path()).len(), 3);
    drop(writer);
    assert_eq!(files(dir.path()), ["video.mp4"]);
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "the old video");
}

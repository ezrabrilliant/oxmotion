//! These tests run FFmpeg, so a plain `cargo test` skips them:
//! `cargo test --workspace -- --ignored`

use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use oxmotion_core::Sound;
use oxmotion_ffmpeg::Ffmpeg;
use oxmotion_media::{SoundError, Sounds, Soundtrack};

const FPS: f64 = 30.0;

/// Makes a file with FFmpeg.
fn make(folder: &Path, name: &str, arguments: &[&str]) {
    let status = Command::new("ffmpeg")
        .args(["-v", "error"])
        .args(arguments)
        .arg(folder.join(name))
        .status()
        .unwrap();
    assert!(status.success(), "{name}");
}

/// Three seconds with a beep of 10 ms at second 1, as loud as `level`.
fn beep(channels: &str) -> String {
    format!("aevalsrc='if(between(t,1,1.01),0.5*sin(2*PI*1000*t),0)':s=44100:d=3:c={channels}")
}

fn sound(src: &str) -> Sound {
    Sound {
        src: src.into(),
        start: 0.0,
        end: None,
        elapsed: 0.0,
        rate: 1.0,
        is_loop: false,
        volume: 1.0,
        is_of_video: false,
        source: None,
    }
}

/// The left channel of a video of `seconds`, during all of which the sound plays.
fn play(
    folder: &Path,
    sounds: &Sounds,
    sound: &Sound,
    seconds: u32,
) -> Result<Vec<f32>, SoundError> {
    let mut track = Soundtrack::new(FPS);
    for frame in 0..seconds * FPS as u32 {
        track.push(vec![Sound {
            elapsed: f64::from(frame) / FPS * sound.rate,
            ..sound.clone()
        }]);
    }
    assert_eq!(track.clips().len(), 1);
    let ffmpeg = Ffmpeg::find().unwrap();
    let mut mix = sounds.mix(&ffmpeg, folder, track, &AtomicBool::new(false))?;
    let mut left = Vec::new();
    while let Some(samples) = mix.next_frame()? {
        left.extend(samples.iter().map(|sample| sample[0]));
    }
    Ok(left)
}

/// When the beeps start, in milliseconds.
fn beeps(samples: &[f32]) -> Vec<f64> {
    let mut starts: Vec<usize> = Vec::new();
    let loud = samples.iter().enumerate().filter(|(_, v)| v.abs() > 0.15);
    let mut last = None;
    for (index, _) in loud {
        if last.is_none_or(|last| index - last > 4800) {
            starts.push(index);
        }
        last = Some(index);
    }
    starts
        .into_iter()
        .map(|start| start as f64 / 48.0)
        .collect()
}

fn assert_beeps(samples: &[f32], expected: &[f64], tolerance: f64, name: &str) {
    let found = beeps(samples);
    let close = found.len() == expected.len()
        && found
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() <= tolerance);
    assert!(close, "{name}: {found:?} instead of {expected:?}");
}

#[test]
#[ignore = "needs FFmpeg"]
fn every_format_starts_exactly_in_time() {
    let dir = tempfile::tempdir().unwrap();
    let sounds = Sounds::default();
    for name in ["a.wav", "a.flac", "a.mp3", "a.m4a", "a.ogg", "a.opus"] {
        make(dir.path(), name, &["-f", "lavfi", "-i", &beep("stereo")]);
        let samples = play(dir.path(), &sounds, &sound(name), 3).unwrap();
        assert_eq!(samples.len(), 3 * 48_000);
        assert_beeps(&samples, &[1000.0], 1.0, name);
        let trimmed = Sound {
            start: 0.75,
            ..sound(name)
        };
        let samples = play(dir.path(), &sounds, &trimmed, 3).unwrap();
        assert_beeps(&samples, &[250.0], 1.0, name);
        let ended = Sound {
            end: Some(0.99),
            ..trimmed
        };
        let samples = play(dir.path(), &sounds, &ended, 3).unwrap();
        assert_beeps(&samples, &[], 1.0, name);
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn mono_and_stereo_are_equally_loud() {
    let dir = tempfile::tempdir().unwrap();
    let sounds = Sounds::default();
    for channels in ["mono", "stereo"] {
        let name = format!("{channels}.wav");
        make(dir.path(), &name, &["-f", "lavfi", "-i", &beep(channels)]);
        let samples = play(dir.path(), &sounds, &sound(&name), 2).unwrap();
        let peak = samples.iter().fold(0.0, |peak: f32, v| peak.max(v.abs()));
        assert!((peak - 0.5).abs() < 0.01, "{channels}: {peak}");
    }
}

/// A beep of 10 ms lasts about as long at any speed, but its middle has to be in time.
#[test]
#[ignore = "needs FFmpeg"]
fn a_changed_speed_keeps_the_time() {
    let dir = tempfile::tempdir().unwrap();
    make(dir.path(), "a.wav", &["-f", "lavfi", "-i", &beep("mono")]);
    let sounds = Sounds::default();
    for rate in [0.25, 0.5, 0.8, 1.25, 2.0, 3.0, 4.0] {
        let fast = Sound {
            rate,
            ..sound("a.wav")
        };
        let samples = play(dir.path(), &sounds, &fast, 6).unwrap();
        let is_loud = |v: &f32| v.abs() > 0.15;
        let first = samples.iter().position(is_loud).unwrap();
        let last = samples.iter().rposition(is_loud).unwrap();
        let middle = (first + last) as f64 / 2.0 / 48.0;
        let expected = 1005.0 / rate;
        let blur = 10.0 / rate.min(1.0);
        assert!(
            (middle - expected).abs() < blur,
            "{rate}: {middle} instead of {expected}"
        );
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_loop_goes_on_in_time() {
    let dir = tempfile::tempdir().unwrap();
    make(dir.path(), "a.wav", &["-f", "lavfi", "-i", &beep("mono")]);
    let sounds = Sounds::default();
    let looped = Sound {
        is_loop: true,
        ..sound("a.wav")
    };
    let samples = play(dir.path(), &sounds, &looped, 8).unwrap();
    assert_beeps(&samples, &[1000.0, 4000.0, 7000.0], 1.0, "all of it");
    let part = Sound {
        start: 0.5,
        end: Some(1.25),
        ..looped
    };
    let samples = play(dir.path(), &sounds, &part, 3).unwrap();
    assert_beeps(&samples, &[500.0, 1250.0, 2000.0, 2750.0], 1.0, "a part");
}

/// The sound of a video often starts a bit later than its first picture.
#[test]
#[ignore = "needs FFmpeg"]
fn a_sound_that_starts_late_in_its_file_stays_late() {
    let dir = tempfile::tempdir().unwrap();
    let beep = beep("mono");
    let color = "color=red:s=64x64:d=4:r=30";
    let arguments = [
        "-f",
        "lavfi",
        "-i",
        color,
        "-itsoffset",
        "0.5",
        "-f",
        "lavfi",
        "-i",
        &beep,
        "-map",
        "0:v",
        "-map",
        "1:a",
    ];
    // MP2 is up to 11 ms late by itself.
    for (name, tolerance) in [
        ("a.mp4", 1.0),
        ("a.mkv", 1.0),
        ("a.ts", 25.0),
        ("a.mpg", 12.0),
    ] {
        make(dir.path(), name, &arguments);
        let samples = play(dir.path(), &Sounds::default(), &sound(name), 4).unwrap();
        assert_beeps(&samples, &[1500.0], tolerance, name);
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn files_without_a_sound_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let color = ["-f", "lavfi", "-i", "color=red:s=64x64:d=1"];
    make(dir.path(), "silent.mp4", &color);
    std::fs::write(dir.path().join("text.mp3"), "not a sound").unwrap();
    let sounds = Sounds::default();
    let ffmpeg = Ffmpeg::find().unwrap();
    for (name, expected) in [
        ("silent.mp4", "<Audio>: there is no sound in silent.mp4"),
        ("text.mp3", "<Audio>: can't read the sound of text.mp3: "),
        ("none.mp3", "<Audio>: none.mp3 doesn't exist"),
    ] {
        let error = play(dir.path(), &sounds, &sound(name), 1).unwrap_err();
        assert!(error.to_string().starts_with(expected), "{error}");
        let error = sounds.check(&ffmpeg, dir.path(), &sound(name));
        let error = error.unwrap_err();
        assert!(error.to_string().starts_with(expected), "{error}");
        assert_eq!(error.to_string().lines().count(), 1, "{error}");
    }
}

/// Files are decoded in another order than they play, and only some of them at the same time.
#[test]
#[ignore = "needs FFmpeg"]
fn the_first_of_several_problems_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let mut track = Soundtrack::new(FPS);
    for name in ('a'..='z').rev() {
        let name = format!("{name}.wav");
        std::fs::write(dir.path().join(&name), "not a sound").unwrap();
        track.push(vec![sound(&name)]);
    }
    let ffmpeg = Ffmpeg::find().unwrap();
    let mix = Sounds::default().mix(&ffmpeg, dir.path(), track, &AtomicBool::new(false));
    let error = mix.err().unwrap().to_string();
    assert!(error.contains("z.wav"), "{error}");
}

/// A beep at second 1 of 3, with pictures for so many seconds.
fn make_video(folder: &Path, name: &str, seconds: u32) {
    let color = format!("color=red:s=64x64:r=30:d={seconds}");
    let beep = beep("stereo");
    let inputs = ["-f", "lavfi", "-i", &color, "-f", "lavfi", "-i", &beep];
    // Some versions of FFmpeg make AAC a bit longer than it was.
    let sound: &[&str] = match name.ends_with(".mov") {
        true => &["-c:a", "pcm_s16le"],
        false => &[],
    };
    make(folder, name, &[&inputs, sound].concat());
}

#[test]
#[ignore = "needs FFmpeg"]
fn the_loop_of_a_video_is_as_long_as_its_pictures() {
    let dir = tempfile::tempdir().unwrap();
    make_video(dir.path(), "short.mp4", 2);
    make_video(dir.path(), "long.mov", 4);
    let sounds = Sounds::default();
    let looped = |src: &str, start: f64, end: Option<f64>| {
        let video = Sound {
            is_of_video: true,
            is_loop: true,
            start,
            end,
            ..sound(src)
        };
        play(dir.path(), &sounds, &video, 9).unwrap()
    };
    let all = looped("short.mp4", 0.0, None);
    assert_beeps(&all, &[1000.0, 3000.0, 5000.0, 7000.0], 1.0, "short");
    let all = looped("long.mov", 0.0, None);
    assert_beeps(&all, &[1000.0, 5000.0], 1.0, "long");
    let part = looped("long.mov", 0.5, Some(3.5));
    assert_beeps(&part, &[500.0, 3500.0, 6500.0], 1.0, "a part");
    let part = looped("long.mov", 0.5, Some(9.0));
    assert_beeps(&part, &[500.0, 4000.0, 7500.0], 1.0, "to the end");
    // The sound alone has its own length.
    let sound = Sound {
        is_loop: true,
        ..sound("long.mov")
    };
    let samples = play(dir.path(), &sounds, &sound, 9).unwrap();
    assert_beeps(&samples, &[1000.0, 4000.0, 7000.0], 1.0, "a sound");
}

#[test]
#[ignore = "needs FFmpeg"]
fn videos_do_not_need_a_sound() {
    let dir = tempfile::tempdir().unwrap();
    let color = ["-f", "lavfi", "-i", "color=red:s=64x64:d=1"];
    make(dir.path(), "silent.mp4", &color);
    make_video(dir.path(), "beep.mp4", 1);
    let video = |src: &str, start: f64| Sound {
        is_of_video: true,
        start,
        ..sound(src)
    };
    let sounds = Sounds::default();
    let ffmpeg = Ffmpeg::find().unwrap();
    let silent = video("silent.mp4", 0.0);
    sounds.check(&ffmpeg, dir.path(), &silent).unwrap();
    let mix = |frame: Vec<Sound>| {
        let mut track = Soundtrack::new(FPS);
        track.push(frame);
        let cancelled = AtomicBool::new(false);
        sounds.mix(&ffmpeg, dir.path(), track, &cancelled)
    };
    assert!(mix(vec![silent.clone()]).unwrap().is_empty());
    assert!(
        !mix(vec![silent.clone(), video("beep.mp4", 0.0)])
            .unwrap()
            .is_empty()
    );
    // A sound that is over earlier than the pictures is nothing to warn about.
    let mut over = mix(vec![video("beep.mp4", 5.0)]).unwrap();
    assert_eq!(over.next_frame().unwrap().unwrap()[0], [0.0; 2]);
    assert!(over.warnings(0).is_empty());
    // An <Audio> with the same file needs one.
    let error = mix(vec![silent, sound("silent.mp4")]).err().unwrap();
    assert_eq!(
        error.to_string(),
        "<Audio>: there is no sound in silent.mp4"
    );
    let error = mix(vec![video("none.mp4", 0.0)]).err().unwrap();
    assert_eq!(error.to_string(), "<Video>: none.mp4 doesn't exist");
}

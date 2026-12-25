//! These tests run FFmpeg, so a plain `cargo test` skips them:
//! `cargo test --workspace -- --ignored`

use std::fmt::Display;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use oxmotion_core::{Moment, VideoPicture};
use oxmotion_media::{VideoError, Videos};

/// Nobody cancels anything.
static GO_ON: AtomicBool = AtomicBool::new(false);

/// Fixture encoders differ between Homebrew and the builds used on Linux.
fn has_encoder(name: &str) -> bool {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-encoders"])
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .any(|line| line.split_whitespace().nth(1) == Some(name))
}

/// Makes a file with FFmpeg.
fn make(folder: &Path, name: &str, arguments: &[&str]) {
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(arguments)
        .arg(folder.join(name))
        .status()
        .unwrap();
    assert!(status.success(), "{name}");
}

/// Pictures of 160x32 pixels that show their number: each column of 16 pixels is a bit of it,
/// the lowest one first.
fn numbers(fps: impl Display) -> String {
    format!(
        "nullsrc=s=160x32:r={fps},\
         geq=lum='if(bitand(N,pow(2,floor(X/16))),235,16)':cb=128:cr=128,format=yuv420p"
    )
}

/// Makes a file with so many numbered pictures.
fn make_numbers(folder: &Path, name: &str, fps: impl Display, count: u32, arguments: &[&str]) {
    let (numbers, count) = (numbers(fps), count.to_string());
    let input = ["-f", "lavfi", "-i", &numbers, "-frames:v", &count];
    make(folder, name, &[&input, arguments].concat());
}

/// Red, green, blue and opacity at a place from 0 to 1.
fn pixel(picture: &VideoPicture, x: f64, y: f64) -> [u8; 4] {
    let image = &picture.image;
    let pixels = image.levels()[0].prepared(|pixels| pixels);
    let (width, height) = (f64::from(image.width()), f64::from(image.height()));
    let index = (y * height) as usize * usize::from(image.width()) + (x * width) as usize;
    pixels.as_chunks::<4>().0[index]
}

/// The number that a picture shows.
fn number(picture: &VideoPicture) -> u32 {
    let is_set = |bit: u32| pixel(picture, (f64::from(bit) + 0.5) / 10.0, 0.5)[0] > 128;
    (0..10).map(|bit| u32::from(is_set(bit)) << bit).sum()
}

/// A video from its start, after some seconds.
fn after(elapsed: f64) -> Moment {
    Moment {
        start: 0.0,
        end: None,
        elapsed,
        is_loop: false,
    }
}

/// The number of the picture of a file at a time.
fn shown(videos: &Videos, folder: &Path, name: &str, elapsed: f64) -> u32 {
    let picture = videos.picture(folder, name, &after(elapsed), &GO_ON);
    let picture = picture.unwrap_or_else(|error| panic!("{name} at {elapsed}: {error}"));
    assert_eq!(picture.problem, None, "{name}");
    number(&picture)
}

#[test]
#[ignore = "needs FFmpeg"]
fn each_time_has_its_picture_in_every_format() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    let av1: &[&str] = if has_encoder("libaom-av1") {
        &["-c:v", "libaom-av1", "-cpu-used", "8"]
    } else {
        // SVT needs at least 64 rows. Duplicate each row of the numbered image.
        &[
            "-vf",
            "scale=160:64:flags=neighbor",
            "-c:v",
            "libsvtav1",
            "-preset",
            "10",
        ]
    };
    let formats: [(&str, u32, &[&str]); 11] = [
        ("a.mp4", 30, &[]),
        (
            "hevc.mp4",
            30,
            &["-c:v", "libx265", "-x265-params", "log-level=error"],
        ),
        ("av1.mp4", 24, av1),
        ("a.mkv", 24, &["-g", "10"]),
        ("a.webm", 60, &["-c:v", "libvpx-vp9", "-g", "50"]),
        ("vp8.webm", 30, &["-c:v", "libvpx"]),
        ("a.mov", 30, &["-c:v", "prores_ks"]),
        ("a.ts", 25, &["-g", "20"]),
        ("a.mpg", 25, &["-q:v", "2", "-bf", "2"]),
        ("a.avi", 30, &["-c:v", "mpeg4", "-q:v", "2"]),
        ("a.gif", 25, &[]),
    ];
    for (name, fps, arguments) in formats {
        make_numbers(folder, name, fps, 150, arguments);
        let time = |picture: u32| f64::from(picture) / f64::from(fps);
        // In the usual order, from the same FFmpeg.
        let videos = Videos::default();
        for picture in 0..150 {
            assert_eq!(
                shown(&videos, folder, name, time(picture)),
                picture,
                "{name}"
            );
        }
        // After its end, the last one stays.
        assert_eq!(shown(&videos, folder, name, time(150)), 149, "{name}");
        assert_eq!(shown(&videos, folder, name, 1000.0), 149, "{name}");
        // Each from an FFmpeg of its own, which begins close to it.
        for picture in [0, 1, 37, 80, 113, 148, 149] {
            let videos = Videos::default();
            assert_eq!(
                shown(&videos, folder, name, time(picture)),
                picture,
                "{name}"
            );
        }
        // Somewhere between two pictures, the first one is still on.
        let videos = Videos::default();
        for picture in [140, 20, 100] {
            let time = time(picture) + 0.9 / f64::from(fps);
            assert_eq!(shown(&videos, folder, name, time), picture, "{name}");
        }
        assert_eq!(
            shown(&Videos::default(), folder, name, 1000.0),
            149,
            "{name}"
        );
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_picture_far_from_the_others_is_decoded_once() {
    // The next place where FFmpeg can start is up to 10 seconds away, and it starts late in some
    // of these files.
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    for name in ["a.mp4", "a.ts", "a.h264", "a.mpg", "a.flv"] {
        make_numbers(folder, name, 25, 1000, &["-g", "250"]);
        let videos = Videos::default();
        for picture in [955, 10, 533, 534, 640, 200, 999] {
            let time = f64::from(picture) / 25.0;
            assert_eq!(shown(&videos, folder, name, time), picture, "{name}");
        }
    }
}

/// The number of the picture at a moment, and what is wrong.
fn at(videos: &Videos, folder: &Path, name: &str, moment: Moment) -> (u32, Option<String>) {
    let picture = videos.picture(folder, name, &moment, &GO_ON).unwrap();
    (number(&picture), picture.problem)
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_part_of_a_video_stays_or_starts_again() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    make_numbers(folder, "a.mp4", 30, 90, &[]);
    let videos = Videos::default();
    let part = |frames: u32, is_loop: bool| Moment {
        start: 1.0,
        end: Some(1.5),
        elapsed: f64::from(frames) / 30.0,
        is_loop,
    };
    let numbers = |is_loop: bool| {
        [0, 1, 14, 15, 16, 29, 30, 44, 300].map(|frames| {
            let (number, problem) = at(&videos, folder, "a.mp4", part(frames, is_loop));
            assert_eq!(problem, None);
            number
        })
    };
    assert_eq!(numbers(false), [30, 31, 44, 44, 44, 44, 44, 44, 44]);
    assert_eq!(numbers(true), [30, 31, 44, 30, 31, 44, 30, 44, 30]);
    // Without an end, a round ends with the file.
    let rest = |frames| Moment {
        end: None,
        ..part(frames, true)
    };
    let numbers = [59, 60, 61, 60 * 1000 + 7].map(|frames| {
        let (number, problem) = at(&videos, folder, "a.mp4", rest(frames));
        assert_eq!(problem, None);
        number
    });
    assert_eq!(numbers, [89, 30, 31, 37]);
    // An end after that of the file changes nothing.
    let late = Moment {
        end: Some(9.0),
        ..rest(60)
    };
    assert_eq!(at(&videos, folder, "a.mp4", late), (30, None));
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_part_after_the_end_is_the_last_picture_and_a_problem() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    make_numbers(folder, "a.mp4", 30, 30, &[]);
    for is_loop in [false, true] {
        let moment = Moment {
            start: 2.0,
            is_loop,
            ..after(0.5)
        };
        let (number, problem) = at(&Videos::default(), folder, "a.mp4", moment);
        assert_eq!(number, 29);
        assert_eq!(
            problem.unwrap(),
            "a.mp4 is over before `trimBefore`, so only its last picture shows"
        );
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_picture_can_be_on_for_any_time() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    // Only the pictures 0, 1, 2, 40, 41 and 119 of 120, at their times.
    let kept = "select='between(n,0,2)+between(n,40,41)+eq(n,119)'";
    let arguments = ["-vf", kept, "-fps_mode", "vfr"];
    for name in ["a.mp4", "a.mkv"] {
        let numbers = numbers(10);
        let input = ["-f", "lavfi", "-t", "12", "-i", &numbers];
        make(folder, name, &[&input[..], &arguments].concat());
        let times = [0, 1, 2, 3, 39, 40, 41, 42, 118, 119, 500];
        let expected = [0, 1, 2, 2, 2, 40, 41, 41, 41, 119, 119];
        let videos = Videos::default();
        let shared = times.map(|time| shown(&videos, folder, name, f64::from(time) / 10.0));
        assert_eq!(shared, expected, "{name}");
        let own = times.map(|time| {
            let time = f64::from(time) / 10.0;
            shown(&Videos::default(), folder, name, time)
        });
        assert_eq!(own, expected, "{name}");
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn threads_share_what_is_decoded() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    make_numbers(folder, "a.mp4", 30, 300, &["-g", "60"]);
    let videos = Videos::default();
    let next = AtomicU32::new(0);
    let work = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            if index >= 600 {
                return;
            }
            // Two places of the file, and a jump now and then.
            let number = match index % 20 {
                19 => index * 7 % 300,
                i if i % 2 == 0 => index / 2,
                _ => 299 - index / 2,
            };
            let time = f64::from(number) / 30.0;
            assert_eq!(shown(&videos, folder, "a.mp4", time), number);
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..16 {
            scope.spawn(work);
        }
    });
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_picture_is_turned_and_has_its_right_shape() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    // The left half is red, the right one blue, and the top is a bit brighter.
    let halves = "color=red:s=160x90,drawbox=x=80:w=80:h=90:c=blue:t=fill,format=yuv420p";
    make(
        folder,
        "a.mp4",
        &["-f", "lavfi", "-i", halves, "-frames:v", "5"],
    );
    let a = folder.join("a.mp4");
    let input = ["-display_rotation", "-90", "-i", a.to_str().unwrap()];
    make(
        folder,
        "turned.mp4",
        &[&input[..], &["-c", "copy"]].concat(),
    );
    let videos = Videos::default();
    let picture = videos
        .picture(folder, "turned.mp4", &after(0.0), &GO_ON)
        .unwrap();
    assert_eq!((picture.width, picture.height), (90, 160));
    assert_eq!((picture.image.width(), picture.image.height()), (90, 160));
    // As phones store it: what was on the left is on top.
    let is_red = |picture: &VideoPicture, x, y| {
        let [red, _, blue, _] = pixel(picture, x, y);
        assert!(red.abs_diff(blue) > 200);
        red > blue
    };
    assert!(is_red(&picture, 0.5, 0.2) && !is_red(&picture, 0.5, 0.8));

    let wide = ["-vf", "setsar=2", "-frames:v", "1"];
    let input = ["-i", a.to_str().unwrap()];
    make(folder, "wide.mp4", &[&input[..], &wide].concat());
    let picture = videos
        .picture(folder, "wide.mp4", &after(0.0), &GO_ON)
        .unwrap();
    assert_eq!((picture.width, picture.height), (320, 90));
    assert_eq!((picture.image.width(), picture.image.height()), (160, 90));
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_video_can_be_transparent() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    let source = "color=red@0.5:s=64x64,format=rgba,\
                  geq=r=255:g=0:b=0:a='if(lt(X,32),0,if(lt(Y,32),128,255))'";
    let input = ["-f", "lavfi", "-i", source, "-frames:v", "5"];
    let formats: [(&str, &[&str]); 5] = [
        ("vp9.webm", &["-c:v", "libvpx-vp9", "-pix_fmt", "yuva420p"]),
        (
            "vp8.webm",
            &[
                "-c:v",
                "libvpx",
                "-pix_fmt",
                "yuva420p",
                "-auto-alt-ref",
                "0",
            ],
        ),
        (
            "prores.mov",
            &[
                "-c:v",
                "prores_ks",
                "-profile:v",
                "4444",
                "-pix_fmt",
                "yuva444p10le",
            ],
        ),
        ("png.mov", &["-c:v", "png"]),
        ("a.webp", &["-c:v", "libwebp_anim", "-lossless", "1"]),
    ];
    let videos = Videos::default();
    for (name, arguments) in formats {
        if name == "a.webp" && !has_encoder("libwebp_anim") {
            // The five input frames are identical. A single lossless WebP
            // tests the same alpha samples with a decoder-only FFmpeg.
            image::RgbaImage::from_fn(64, 64, |x, y| {
                let alpha = if x < 32 {
                    0
                } else if y < 32 {
                    128
                } else {
                    255
                };
                image::Rgba([255, 0, 0, alpha])
            })
            .save(folder.join(name))
            .unwrap();
        } else {
            make(folder, name, &[&input[..], arguments].concat());
        }
        let picture = videos.picture(folder, name, &after(0.1), &GO_ON).unwrap();
        assert!(!picture.image.is_opaque(), "{name}");
        let near = |[r, g, b, a]: [u8; 4], expected: [u8; 4]| {
            let pairs = [r, g, b, a].into_iter().zip(expected);
            pairs
                .into_iter()
                .all(|(value, expected)| value.abs_diff(expected) < 12)
        };
        let shown = [(0.25, 0.5), (0.75, 0.25), (0.75, 0.75)].map(|(x, y)| pixel(&picture, x, y));
        assert!(shown[0][3] < 3, "{name}: {shown:?}");
        // Premultiplied.
        assert!(near(shown[1], [128, 0, 0, 128]), "{name}: {shown:?}");
        assert!(near(shown[2], [255, 0, 0, 255]), "{name}: {shown:?}");
    }
}

/// What the values of a file look like is tested with the code that converts them. This is
/// about the way from the file to that code.
#[test]
#[ignore = "needs FFmpeg"]
fn colors_are_those_that_the_file_says() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    let make_color = |name: &str, [bright, blue, red]: [u32; 3], tags: &str, encode: &[&str]| {
        let source = format!(
            "nullsrc=s=64x64:r=30,format=yuv420p10le,geq=lum={bright}:cb={blue}:cr={red},setparams={tags}"
        );
        let input = ["-f", "lavfi", "-i", &source, "-frames:v", "5"];
        make(folder, name, &[&input[..], encode].concat());
    };
    let x264: &[&str] = &["-pix_fmt", "yuv420p", "-qp", "0"];
    let vp9: &[&str] = &["-c:v", "libvpx-vp9", "-lossless", "1"];
    let tags = |space: &str, primaries: &str, transfer: &str, range: &str| {
        format!("colorspace={space}:color_primaries={primaries}:color_trc={transfer}:range={range}")
    };
    // The same values, which are red in HD.
    let red = [63 * 4, 102 * 4, 240 * 4];
    make_color("hd.mp4", red, &tags("bt709", "bt709", "bt709", "tv"), x264);
    make_color(
        "sd.mp4",
        red,
        &tags("smpte170m", "bt709", "bt709", "tv"),
        x264,
    );
    make_color("small.mp4", red, "range=tv", x264);
    make_color(
        "full.mp4",
        red,
        &tags("bt709", "bt709", "bt709", "pc"),
        x264,
    );
    // An HDR gray, whose value is 0.6.
    let gray = [64 + 876 * 3 / 5, 512, 512];
    make_color(
        "hlg.webm",
        gray,
        &tags("bt2020nc", "bt2020", "arib-std-b67", "tv"),
        vp9,
    );
    make_color(
        "pq.webm",
        gray,
        &tags("bt2020nc", "bt2020", "smpte2084", "tv"),
        vp9,
    );
    let videos = Videos::default();
    let expected = [
        ("hd.mp4", [255, 0, 0]),
        ("sd.mp4", [234, 0, 2]),
        ("small.mp4", [234, 0, 2]),
        ("full.mp4", [239, 15, 15]),
        ("hlg.webm", [126, 126, 126]),
        ("pq.webm", [200, 200, 200]),
    ];
    for (name, expected) in expected {
        let picture = videos.picture(folder, name, &after(0.1), &GO_ON).unwrap();
        let [red, green, blue, _] = pixel(&picture, 0.5, 0.5);
        let mut pairs = [red, green, blue].into_iter().zip(expected);
        let is_near = pairs.all(|(a, b): (u8, u8)| a.abs_diff(b) <= 2);
        assert!(
            is_near,
            "{name}: {red} {green} {blue} instead of {expected:?}"
        );
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_file_that_is_no_video_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    make(folder, "a.wav", &["-f", "lavfi", "-i", "sine=d=1"]);
    make(
        folder,
        "cover.png",
        &["-f", "lavfi", "-i", "color=red", "-frames:v", "1"],
    );
    let cover = folder.join("cover.png");
    let sound = folder.join("a.wav");
    let input = ["-i", sound.to_str().unwrap(), "-i", cover.to_str().unwrap()];
    let copy = [
        "-map",
        "0:a",
        "-map",
        "1:v",
        "-disposition:v",
        "attached_pic",
    ];
    make(folder, "cover.mp3", &[&input[..], &copy].concat());
    std::fs::write(folder.join("text.mp4"), "no video").unwrap();
    std::fs::write(folder.join("empty.mp4"), "").unwrap();

    let videos = Videos::default();
    let error = |name: &str, elapsed: f64| {
        let error = videos
            .picture(folder, name, &after(elapsed), &GO_ON)
            .unwrap_err();
        (error.to_string(), error)
    };
    let (text, _) = error("missing.mp4", 0.0);
    assert!(text.contains("missing.mp4"), "{text}");
    for name in ["a.wav", "cover.mp3"] {
        let (text, error) = error(name, 0.0);
        assert!(matches!(error, VideoError::NoPictures { .. }), "{text}");
        assert_eq!(
            text,
            format!("there are no pictures in {name}; use <Audio> if it is a sound")
        );
    }
    for name in ["text.mp4", "empty.mp4"] {
        let (text, error) = error(name, 0.0);
        assert!(matches!(error, VideoError::Broken { .. }), "{text}");
        assert!(
            text.starts_with(&format!("can't decode {name}: ")),
            "{text}"
        );
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_file_that_was_cut_off_says_so_after_its_last_picture() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    for name in ["a.mp4", "a.webm"] {
        make_numbers(folder, name, 30, 90, &["-movflags", "faststart"]);
        let whole = std::fs::read(folder.join(name)).unwrap();
        std::fs::write(folder.join(name), &whole[..whole.len() * 7 / 10]).unwrap();
        // In the usual order, and only the end.
        for first in [0.5, 2.9] {
            let videos = Videos::default();
            if first < 1.0 {
                assert_eq!(shown(&videos, folder, name, first), 15, "{name}");
            }
            let (last, problem) = at(&videos, folder, name, after(2.9));
            assert!((30..80).contains(&last), "{name}: {last}");
            let end = f64::from(last + 1) / 30.0;
            assert_eq!(
                problem.unwrap(),
                format!(
                    "{name} is damaged: its pictures end after {end:.1} of 3.0 seconds, \
                     so the last one stays"
                )
            );
            // Nothing is wrong with those that are there.
            assert_eq!(shown(&videos, folder, name, end - 0.02), last, "{name}");
        }
    }
}

/// What a file says about itself isn't taken for what FFmpeg says about it.
#[test]
#[ignore = "needs FFmpeg"]
fn a_title_can_say_anything() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    let titles = [
        "-metadata",
        "title=Music Video: vp8, yuv420p",
        "-metadata",
        "comment=Duration: 00:00:01.00, start: 5.0",
    ];
    let source = "color=red@0.5:s=64x64,format=yuva420p";
    let encode = ["-c:v", "libvpx-vp9", "-frames:v", "60"];
    let input = ["-f", "lavfi", "-i", source];
    make(folder, "a.webm", &[&input[..], &encode, &titles].concat());
    let moment = Moment {
        start: 1.5,
        ..after(0.0)
    };
    let picture = Videos::default().picture(folder, "a.webm", &moment, &GO_ON);
    let picture = picture.unwrap();
    assert_eq!(picture.problem, None);
    assert!(!picture.image.is_opaque());
}

/// A sound of 5 seconds, as the first input.
const SOUND: [&str; 4] = ["-f", "lavfi", "-i", "sine=d=5"];

#[test]
#[ignore = "needs FFmpeg"]
fn pictures_that_start_after_the_sound_stay_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    let numbers = numbers(10);
    let late = ["-itsoffset", "1.5", "-f", "lavfi", "-i", &numbers];
    for name in ["a.ts", "a.mpg", "a.mp4", "a.mkv"] {
        // MPEG-1 and 2 have no 10 pictures per second.
        let rate: &[&str] = match name {
            "a.mpg" => &["-r", "30", "-c:v", "mpeg2video", "-q:v", "2"],
            _ => &[],
        };
        let output = ["-map", "0:a", "-map", "1:v", "-t", "4.5"];
        make(folder, name, &[&SOUND[..], &late, &output, rate].concat());
        // In the middle of each, because the sound can begin a bit before the file.
        for (time, number) in [
            (0.0, 0),
            (1.45, 0),
            (1.55, 0),
            (1.65, 1),
            (2.55, 10),
            (4.45, 29),
        ] {
            let own = Videos::default();
            assert_eq!(shown(&own, folder, name, time), number, "{name} at {time}");
        }
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn recordings_that_were_put_together_play_one_after_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    // The clock starts again after the first one, and jumps after the second one.
    let starts = [("1.ts", "0"), ("2.ts", "0"), ("3.ts", "500")];
    for (name, start) in starts {
        let arguments = ["-g", "10", "-output_ts_offset", start];
        make_numbers(folder, name, 25, 50, &arguments);
    }
    let all = starts.map(|(name, _)| std::fs::read(folder.join(name)).unwrap());
    std::fs::write(folder.join("all.ts"), all.concat()).unwrap();
    let time = |index: u32| (f64::from(index) + 0.5) / 25.0;
    let videos = Videos::default();
    for index in 0..150 {
        assert_eq!(shown(&videos, folder, "all.ts", time(index)), index % 50);
    }
    for index in [120, 60, 30, 149] {
        let videos = Videos::default();
        assert_eq!(shown(&videos, folder, "all.ts", time(index)), index % 50);
    }
    for (index, expected) in [(149, 49), (151, 1), (150 * 7 + 60, 10)] {
        let moment = Moment {
            is_loop: true,
            ..after(time(index))
        };
        let found = at(&Videos::default(), folder, "all.ts", moment);
        assert_eq!(found, (expected, None), "{index}");
    }
}

/// Programs that cut videos often only write in the file where it ends.
#[test]
#[ignore = "needs FFmpeg"]
fn a_loop_ends_where_the_file_says_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    make_numbers(folder, "a.mp4", 30, 120, &["-bf", "3"]);
    let mut file = std::fs::read(folder.join("a.mp4")).unwrap();
    let list = file.windows(4).position(|name| name == b"elst").unwrap();
    // After the version and the number of entries comes the length, in milliseconds.
    let length = &mut file[list + 12..list + 16];
    assert_eq!(length, 4000_u32.to_be_bytes());
    length.copy_from_slice(&2500_u32.to_be_bytes());
    std::fs::write(folder.join("a.mp4"), file).unwrap();
    let videos = Videos::default();
    for (frame, expected) in [(0, 0), (74, 74), (75, 0), (80, 5), (150, 0)] {
        let moment = Moment {
            is_loop: true,
            ..after(f64::from(frame) / 30.0)
        };
        let found = at(&videos, folder, "a.mp4", moment);
        assert_eq!(found, (expected, None), "{frame}");
    }
}

/// Some videos never have a whole new picture. After a seek, FFmpeg needs a while until all of
/// it is right.
#[test]
#[ignore = "needs FFmpeg"]
fn pictures_that_come_in_strips_have_no_mistakes() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    let source = ["-f", "lavfi", "-i", "testsrc2=s=320x180:r=30:d=8"];
    let strips = [
        "-c:v",
        "libx264",
        "-x264-params",
        "intra-refresh=1:keyint=30",
    ];
    make(folder, "a.mp4", &[&source[..], &strips].concat());
    let pixels = |videos: &Videos, frame: u32| {
        let moment = after(f64::from(frame) / 30.0);
        let picture = videos.picture(folder, "a.mp4", &moment, &GO_ON).unwrap();
        picture.image.levels()[0].prepared(|pixels| pixels)
    };
    let videos = Videos::default();
    for frame in (150..240).step_by(6) {
        let own = pixels(&Videos::default(), frame);
        assert!(own == pixels(&videos, frame), "{frame}");
    }
}

/// The times in WebM and Matroska files are rounded to milliseconds.
#[test]
#[ignore = "needs FFmpeg"]
fn rounded_times_do_not_make_a_video_stutter() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    make_numbers(folder, "a.mkv", "30000/1001", 1020, &["-g", "100"]);
    let videos = Videos::default();
    let numbers = (0..1015).map(|frame| shown(&videos, folder, "a.mkv", f64::from(frame) / 30.0));
    let numbers: Vec<u32> = numbers.collect();
    let steps = numbers.windows(2).map(|pair| pair[1] - pair[0]);
    // One picture is on twice in 1001 frames.
    assert_eq!(steps.clone().filter(|step| *step == 0).count(), 1);
    assert_eq!(steps.filter(|step| *step == 1).count(), 1013);
}

#[test]
#[ignore = "needs FFmpeg"]
fn nobody_waits_after_it_was_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    make_numbers(folder, "a.mp4", 30, 30, &[]);
    let videos = Videos::default();
    let stop = AtomicBool::new(true);
    let looped = Moment {
        is_loop: true,
        ..after(1.5)
    };
    for moment in [after(0.5), looped] {
        let stopped = videos.picture(folder, "a.mp4", &moment, &stop);
        assert_eq!(stopped.unwrap_err(), VideoError::Cancelled);
        // That says nothing about the file.
        assert_eq!(at(&videos, folder, "a.mp4", moment), (15, None));
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_file_can_be_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    std::fs::write(folder.join("a.mp4"), "no video").unwrap();
    let videos = Videos::default();
    assert!(
        videos
            .picture(folder, "a.mp4", &after(0.0), &GO_ON)
            .is_err()
    );
    make_numbers(folder, "a.mp4", 30, 60, &[]);
    // It is looked at again only when the project is loaded again.
    assert!(
        videos
            .picture(folder, "a.mp4", &after(0.0), &GO_ON)
            .is_err()
    );
    videos.recheck();
    assert_eq!(shown(&videos, folder, "a.mp4", 1.0), 30);
    // Slower, so another picture is there at that time. The FFmpeg of the old file may still
    // wait, so on Windows this takes the time until it gives up.
    make_numbers(folder, "b.mp4", 15, 60, &[]);
    let since = Instant::now();
    while let Err(error) = std::fs::copy(folder.join("b.mp4"), folder.join("a.mp4")) {
        assert!(since.elapsed().as_secs() < 20, "{error}");
        std::thread::sleep(Duration::from_millis(100));
    }
    videos.recheck();
    assert_eq!(shown(&videos, folder, "a.mp4", 1.0), 15);
}

/// On Windows, a file can't be deleted while an FFmpeg reads it.
#[test]
#[ignore = "needs FFmpeg"]
fn decoding_ends_with_the_last_user() {
    let dir = tempfile::tempdir().unwrap();
    make_numbers(dir.path(), "a.mp4", 30, 900, &[]);
    let videos = Videos::default();
    let clone = videos.clone();
    assert_eq!(shown(&videos, dir.path(), "a.mp4", 10.0), 300);
    drop(videos);
    assert_eq!(shown(&clone, dir.path(), "a.mp4", 20.0), 600);
    drop(clone);
    let since = Instant::now();
    while std::fs::remove_file(dir.path().join("a.mp4")).is_err() {
        assert!(since.elapsed() < Duration::from_secs(2));
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_video_can_change_its_size() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    for (name, size, start) in [("1.ts", "160x32", "1"), ("2.ts", "320x64", "2")] {
        let scale = format!("scale={size}:flags=neighbor");
        let encode = ["-c:v", "libx264", "-bf", "0"];
        let arguments = [&encode[..], &["-vf", &scale, "-output_ts_offset", start]].concat();
        make_numbers(folder, name, 25, 25, &arguments);
    }
    let both = ["1.ts", "2.ts"].map(|name| std::fs::read(folder.join(name)).unwrap());
    std::fs::write(folder.join("both.ts"), both.concat()).unwrap();
    let videos = Videos::default();
    for index in 0..50 {
        let moment = after(f64::from(index) / 25.0);
        let picture = videos.picture(folder, "both.ts", &moment, &GO_ON).unwrap();
        let size = if index < 25 { (160, 32) } else { (320, 64) };
        assert_eq!((picture.width, picture.height), size, "{index}");
        assert_eq!(number(&picture), index % 25, "{index}");
    }
}

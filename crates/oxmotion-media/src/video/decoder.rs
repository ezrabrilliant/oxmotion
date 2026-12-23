//! Runs FFmpeg to decode the pictures of a video.

use std::ffi::OsString;
use std::io::{self, Read};
use std::path::Path;
use std::process::{ChildStdout, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use oxmotion_ffmpeg::{Ffmpeg, Process, ProcessError, file_argument};

use super::SECOND;
use super::colors::{Colors, Format, Tags};
use super::error::VideoError;
use super::picture::Picture;

/// The most pixels of a picture.
const MAX_PIXELS: u64 = 1 << 28;

/// How long to wait for what FFmpeg says about a picture that it has written. It says that
/// first, so this is only for an FFmpeg that says it in another way.
const SAID_WITHIN: Duration = Duration::from_secs(10);

/// What is the same for all pictures of a file.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Info {
    pub(super) colors: Colors,
    /// About how long the file is.
    pub(super) duration: Option<i64>,
    /// Whether FFmpeg can start somewhere in the file and still knows the time of each picture.
    pub(super) can_seek: bool,
    /// The decoder to use, if FFmpeg's own one leaves something out.
    decoder: Option<&'static str>,
}

/// Finds out what is in a file. `path` is for messages.
pub(super) fn probe(ffmpeg: &Ffmpeg, file: &Path, path: &str) -> Result<Info, VideoError> {
    let (line, lines) = mpsc::channel();
    let mut arguments = input(file);
    let formats = Colors::new(&Tags::default()).formats();
    arguments.extend(["-vf".into(), filters(formats).into()]);
    arguments.extend(["-frames:v", "1", "-f", "null", "-"].map(OsString::from));
    let each = move |text: &str| {
        // Nobody listens after an error.
        let _ = line.send(text.to_string());
    };
    let mut process = ffmpeg
        .start_talking(arguments, Stdio::null(), Stdio::null(), each)
        .map_err(|error| problem(&error, path))?;
    process.wait(None).map_err(|error| problem(&error, path))?;
    let lines: Vec<String> = lines.iter().collect();
    info(&lines).ok_or_else(|| VideoError::NoPictures {
        path: path.to_string(),
    })
}

/// When the pictures of a file end. All of it is read for that, but nothing is decoded.
pub(crate) fn length(ffmpeg: &Ffmpeg, file: &Path, path: &str) -> Result<i64, VideoError> {
    let mut arguments = input(file);
    arguments.extend(["-c", "copy", "-f", "framecrc", "-"].map(OsString::from));
    let mut process = ffmpeg
        .start(arguments, Stdio::null(), Stdio::piped())
        .map_err(|error| problem(&error, path))?;
    let mut packets = String::new();
    if let Some(mut stdout) = process.take_stdout() {
        let read = stdout.read_to_string(&mut packets);
        read.map_err(|error| broken(path, &error))?;
    }
    process.wait(None).map_err(|error| problem(&error, path))?;
    end(&packets).ok_or_else(|| VideoError::NoPictures {
        path: path.to_string(),
    })
}

/// An FFmpeg that decodes a file, one picture after the other.
pub(super) struct Decoder {
    process: Process,
    pixels: ChildStdout,
    /// What FFmpeg says about each picture.
    said: Receiver<Said>,
}

/// What FFmpeg says about a picture before it writes it.
#[derive(Debug, Clone, PartialEq)]
struct Said {
    /// `None` if the file doesn't say it.
    time: Option<i64>,
    duration: i64,
    format: (Format, bool),
    width: u32,
    height: u32,
    aspect: f64,
}

impl Decoder {
    /// Decodes the pictures from a time on, or all of them.
    pub(super) fn start(
        ffmpeg: &Ffmpeg,
        file: &Path,
        path: &str,
        info: &Info,
        from: Option<i64>,
        threads: usize,
    ) -> Result<Self, VideoError> {
        // The times are those of the file, wherever it starts to decode.
        let mut arguments: Vec<OsString> = vec!["-copyts".into(), "-start_at_zero".into()];
        if let Some(from) = from {
            arguments.extend(["-ss".into(), format!("{from}us").into()]);
        }
        if let Some(decoder) = info.decoder {
            arguments.extend(["-c:v".into(), decoder.into()]);
        }
        arguments.extend(["-threads".into(), threads.to_string().into()]);
        arguments.extend(input(file));
        let filters = filters(info.colors.formats());
        arguments.extend(["-vf".into(), filters.into()]);
        // Each picture once, also if the time between them changes, and as large as it is, also
        // if that changes.
        let output = ["-fps_mode", "passthrough", "-noautoscale"];
        arguments.extend(output.map(OsString::from));
        arguments.extend(["-f", "rawvideo", "-"].map(OsString::from));
        let (found, said) = mpsc::channel();
        let each = move |line: &str| {
            if let Some(said) = read(line) {
                let _ = found.send(said);
            }
        };
        let mut process = ffmpeg
            .start_talking(arguments, Stdio::null(), Stdio::piped(), each)
            .map_err(|error| problem(&error, path))?;
        let pixels = process
            .take_stdout()
            .ok_or_else(|| broken(path, &"its output is missing"))?;
        Ok(Decoder {
            process,
            pixels,
            said,
        })
    }

    /// The next picture, its time, and how long it is on. `None` after the last one.
    pub(super) fn next(
        &mut self,
        path: &str,
    ) -> Result<Option<(Option<i64>, i64, Picture)>, VideoError> {
        // Its first byte shows that there is one.
        let mut pixels = Vec::new();
        self.read(1, &mut pixels)
            .map_err(|error| broken(path, &error))?;
        if pixels.is_empty() {
            self.process
                .wait(None)
                .map_err(|error| problem(&error, path))?;
            return Ok(None);
        }
        let said = self.said.recv_timeout(SAID_WITHIN);
        let said = said.map_err(|_| broken(path, &"ffmpeg doesn't say what it decodes"))?;
        let (width, height) = (said.width, said.height);
        let limit = u32::from(u16::MAX);
        if width > limit || height > limit || u64::from(width) * u64::from(height) > MAX_PIXELS {
            let path = path.to_string();
            return Err(VideoError::TooLarge {
                path,
                width,
                height,
            });
        }
        let count = said.format.0.bytes(width as usize, height as usize);
        self.read(count - 1, &mut pixels)
            .map_err(|error| broken(path, &error))?;
        if pixels.len() < count {
            // It was stopped, or an error in the file ended it.
            self.process
                .wait(None)
                .map_err(|error| problem(&error, path))?;
            return Ok(None);
        }
        let picture = Picture::new(said.format, (width, height), said.aspect, pixels);
        Ok(Some((said.time, said.duration, picture)))
    }

    /// Appends the next `count` bytes, or fewer at the end.
    fn read(&mut self, count: usize, pixels: &mut Vec<u8>) -> io::Result<usize> {
        pixels.reserve_exact(count);
        let output = &mut self.pixels;
        output.take(count as u64).read_to_end(pixels)
    }
}

/// The first video of a file. A cover isn't one.
fn input(file: &Path) -> Vec<OsString> {
    vec![
        "-i".into(),
        file_argument(file),
        "-map".into(),
        "0:V:0".into(),
    ]
}

/// `showinfo` says the time and the size of each picture.
fn filters(formats: &str) -> String {
    format!("settb=1/{SECOND},format={formats},showinfo=checksum=0")
}

/// Reads what FFmpeg says about a picture:
///
/// ```text
/// [Parsed_showinfo_2 @ 0000018a43bdfec0] [info] n:   1 pts:  33333 pts_time:0.033333
/// duration:  33333 duration_time:0.033333 fmt:yuv420p cl:left sar:1/1 s:1280x720 i:P iskey:0 type:B
/// ```
fn read(line: &str) -> Option<Said> {
    if !line.contains(" iskey:") {
        return None;
    }
    let (width, height) = value(line, "s")?.split_once('x')?;
    let (wide, high) = value(line, "sar")?.split_once('/')?;
    let aspect = wide.parse::<f64>().ok()? / high.parse::<f64>().ok()?;
    Some(Said {
        time: value(line, "pts")?.parse().ok(),
        duration: value(line, "duration")
            .and_then(|d| d.parse().ok())
            .unwrap_or(0),
        format: Format::from_name(value(line, "fmt")?)?,
        width: width.parse().ok()?,
        height: height.parse().ok()?,
        // 0/1 if the file doesn't say it.
        aspect: if aspect.is_normal() { aspect } else { 1.0 },
    })
}

/// The value after a name and a colon, which can have spaces before it.
fn value<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = line.split_once(&format!(" {name}:"))?;
    rest.split_whitespace().next()
}

/// What the lines say about a file, or `None` if no picture was decoded.
fn info(lines: &[String]) -> Option<Info> {
    let height = lines.iter().find_map(|line| read(line))?.height;
    let find = |name: &str| lines.iter().find_map(|line| value(line, name));
    let tag = |name| find(name).unwrap_or_default();
    let colors = Colors::new(&Tags {
        height,
        range: tag("color_range"),
        space: tag("color_space"),
        primaries: tag("color_primaries"),
        transfer: tag("color_trc"),
    });
    // `Stream #0:0: Video: vp8, yuv420p(tv, progressive), 64x64, …`
    let codec = find("Video").unwrap_or_default().trim_end_matches(',');
    // `alpha_mode      : 1`
    let has_alpha = |line: &String| {
        let (name, value) = line.rsplit_once(':')?;
        let is_alpha = name.to_lowercase().contains(" alpha_mode ") && value.trim() == "1";
        is_alpha.then_some(())
    };
    let decoder = match codec {
        "vp8" => Some("libvpx"),
        "vp9" => Some("libvpx-vp9"),
        _ => None,
    };
    // `Input #0, mpeg, from 'a.mpg':`. In these, not every picture has a time. FFmpeg counts on
    // from the one before, and after a seek it counts wrong for a while.
    let input = lines.iter().find_map(|line| {
        let (_, input) = line.split_once("Input #0, ")?;
        input.split(", from ").next()
    });
    Some(Info {
        colors,
        duration: find("Duration").and_then(clock),
        can_seek: !matches!(input, Some("mpeg" | "mpegvideo")),
        decoder: decoder.filter(|_| lines.iter().find_map(has_alpha).is_some()),
    })
}

/// Reads `00:01:02.50,`.
fn clock(text: &str) -> Option<i64> {
    let mut seconds = 0.0;
    for part in text.trim_end_matches(',').split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    Some((seconds * SECOND as f64).round() as i64)
}

/// The end of the last picture in the list of FFmpeg's `framecrc`:
///
/// ```text
/// #tb 0: 1/15360
/// 0,      -1024,          0,      512,     3203, 0x2d6cb52b
/// ```
fn end(packets: &str) -> Option<i64> {
    let unit = packets
        .lines()
        .find_map(|line| line.strip_prefix("#tb 0: "))?;
    let (count, whole) = unit.split_once('/')?;
    let unit =
        SECOND as f64 * count.trim().parse::<f64>().ok()? / whole.trim().parse::<f64>().ok()?;
    let ends = packets.lines().filter(|line| !line.starts_with('#'));
    let ends = ends.filter_map(|line| {
        let mut values = line
            .split(',')
            .skip(2)
            .map(|value| value.trim().parse::<i64>().ok());
        Some(values.next()?? + values.next()??)
    });
    Some((ends.max()? as f64 * unit).round() as i64).filter(|end| *end > 0)
}

fn problem(error: &ProcessError, path: &str) -> VideoError {
    if error.is_no_stream() {
        return VideoError::NoPictures {
            path: path.to_string(),
        };
    }
    match error.reason() {
        Some(reason) => broken(path, &reason),
        None => broken(path, error),
    }
}

fn broken(path: &str, message: &dyn std::fmt::Display) -> VideoError {
    VideoError::Broken {
        path: path.to_string(),
        message: message.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: &str = "[Parsed_showinfo_2 @ 0000018a43bdfec0] [info] n:   1 pts:  33333 pts_time:0.033333 duration:  33333 duration_time:0.033333 fmt:yuv420p cl:left sar:1/1 s:1280x720 i:P iskey:0 type:B ";

    #[test]
    fn what_ffmpeg_says_about_a_picture_is_read() {
        let said = read(PICTURE).unwrap();
        let format = Format::from_name("yuv420p").unwrap();
        let expected = Said {
            time: Some(33_333),
            duration: 33_333,
            format,
            width: 1280,
            height: 720,
            aspect: 1.0,
        };
        assert_eq!(said, expected);
        let time = |line: &str| read(line).unwrap().time;
        assert_eq!(time(&PICTURE.replace("pts:  33333", "pts:NOPTS")), None);
        assert_eq!(
            time(&PICTURE.replace("pts:  33333", "pts:1000000")),
            Some(SECOND)
        );
        assert_eq!(
            time(&PICTURE.replace("pts:  33333", "pts: -80000")),
            Some(-80_000)
        );
        let aspect = |sar: &str| read(&PICTURE.replace("1/1", sar)).unwrap().aspect;
        assert_eq!(["64/45", "0/1", "1/0"].map(aspect), [64.0 / 45.0, 1.0, 1.0]);
        let other = "[Parsed_showinfo_2 @ 0000018a43bdfec0] [info] config in time_base: 1/1000000, frame_rate: 30/1";
        assert_eq!(read(other), None);
    }

    /// The lines that FFmpeg writes about a file.
    fn lines(input: &str, video: &str, more: &[&str]) -> Vec<String> {
        let mut lines = vec![
            format!("[info] Input #0, {input}, from 'public/a.webm':"),
            "[info]   Duration: 00:01:02.50, start: -0.007000, bitrate: 43 kb/s".to_string(),
            format!("[info]   Stream #0:0: Video: {video}, 1280x720, 30 fps"),
        ];
        lines.extend(more.iter().map(ToString::to_string));
        lines.push(PICTURE.to_string());
        lines
    }

    #[test]
    fn what_ffmpeg_says_about_a_file_is_read() {
        let color = "[Parsed_showinfo_2 @ 0000018a43bdfec0] [info] color_range:tv color_space:bt709 color_primaries:bt709 color_trc:bt709";
        let mp4 = "mov,mp4,m4a,3gp,3g2,mj2";
        let found = info(&lines(
            mp4,
            "h264 (High) (avc1 / 0x31637661), yuv420p",
            &[color],
        ));
        let expected = Info {
            colors: Colors::new(&Tags {
                range: "tv",
                space: "bt709",
                primaries: "bt709",
                ..Tags::default()
            }),
            duration: Some(62_500_000),
            can_seek: true,
            decoder: None,
        };
        assert_eq!(found, Some(expected));
        let no_picture = &lines(mp4, "h264", &[])[..3];
        assert_eq!(info(no_picture), None);

        let input = |input| info(&lines(input, "mpeg2video (Main)", &[])).unwrap();
        assert!(!input("mpeg").can_seek && !input("mpegvideo").can_seek);
        assert!(input("mpegts").can_seek);

        let decoder = |video: &str, alpha: &str| {
            let alpha = format!("[info]       {alpha}");
            info(&lines("matroska,webm", video, &[&alpha]))
                .unwrap()
                .decoder
        };
        let is_transparent = "alpha_mode      : 1";
        assert_eq!(decoder("vp8, yuv420p", is_transparent), Some("libvpx"));
        assert_eq!(
            decoder("vp9 (Profile 0), yuv420p", is_transparent),
            Some("libvpx-vp9")
        );
        assert_eq!(
            decoder("vp9 (Profile 0), yuv420p", "ALPHA_MODE      : 1"),
            Some("libvpx-vp9")
        );
        assert_eq!(
            decoder("vp9 (Profile 0), yuv420p", "title           : 1"),
            None
        );
        assert_eq!(decoder("av1 (Main), yuv420p", is_transparent), None);
    }

    #[test]
    fn a_duration_is_read() {
        assert_eq!(clock("00:00:03.04,"), Some(3_040_000));
        assert_eq!(clock("10:00:00.00,"), Some(36_000 * SECOND));
        assert_eq!(clock("N/A,"), None);
    }

    #[test]
    fn the_end_is_that_of_the_last_picture() {
        let packets = "#software: Lavf62\n#tb 0: 1/15360\n#media_type 0: video\n\
                       0,      -1024,          0,      512,     3203, 0x2d6cb52b\n\
                       0,       -512,       2048,      512,      123, 0x1, F=0x0\n\
                       0,          0,       1024,      512,      123, 0x1, F=0x0\n";
        assert_eq!(end(packets), Some(166_667));
        assert_eq!(end("#tb 0: 1/15360\n"), None);
        assert_eq!(end(""), None);
    }
}

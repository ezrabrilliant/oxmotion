//! Runs FFmpeg to decode the pictures of a video.

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::process::{ChildStdout, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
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

/// A jump of the clock forward that FFmpeg doesn't take for a pause.
const JUMP: i64 = 10 * SECOND;

/// What is the same for all pictures of a file.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Info {
    pub(super) colors: Colors,
    /// About how long the file is.
    pub(super) duration: Option<i64>,
    /// Whether FFmpeg can start somewhere in the file and still knows the time of each picture.
    pub(super) can_seek: bool,
    /// What the clock of the file shows at its start. Its streams can begin at other times.
    start: i64,
    /// When the first picture comes, after the start of the file.
    first: i64,
    /// Whether the clock of the file starts again somewhere, or jumps. Several recordings that
    /// were put together do that.
    has_jumps: bool,
    /// How many pictures a second has, if their times are rounded to thousandths of a second.
    rate: Option<f64>,
    /// The decoder to use, if FFmpeg's own one leaves something out.
    decoder: Option<&'static str>,
    /// What FFmpeg calls this kind of file.
    format: String,
}

/// Finds out what is in a file. `path` is for messages.
pub(super) fn probe(
    ffmpeg: &Ffmpeg,
    file: &Path,
    path: &str,
    cancelled: &AtomicBool,
) -> Result<Info, VideoError> {
    let (line, lines) = mpsc::channel();
    let mut arguments: Vec<OsString> = vec!["-copyts".into()];
    arguments.extend(input(file));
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
    process
        .wait(Some(cancelled))
        .map_err(|error| problem(&error, path))?;
    let lines: Vec<String> = lines.iter().collect();
    let info = info(&lines).ok_or_else(|| VideoError::NoPictures {
        path: path.to_string(),
    })?;
    // Only the clocks of these can start again.
    if !matches!(info.format.as_str(), "mpegts" | "mpeg") {
        return Ok(info);
    }
    let has_jumps = packets(ffmpeg, file, path, true, cancelled)?.has_jumps;
    Ok(Info {
        can_seek: info.can_seek && !has_jumps,
        // It is counted from the first time to the last one.
        duration: info.duration.filter(|_| !has_jumps),
        has_jumps,
        ..info
    })
}

/// When the pictures of a file end. All of it is read for that, but nothing is decoded.
pub(super) fn length(
    ffmpeg: &Ffmpeg,
    file: &Path,
    path: &str,
    info: &Info,
    cancelled: &AtomicBool,
) -> Result<i64, VideoError> {
    let packets = packets(ffmpeg, file, path, !info.has_jumps, cancelled)?;
    let start = if info.has_jumps {
        packets.first.map(|first| first - info.first)
    } else {
        Some(info.start)
    };
    let end = packets.end.zip(start).map(|(end, start)| end - start);
    end.filter(|end| *end > 0)
        .ok_or_else(|| VideoError::NoPictures {
            path: path.to_string(),
        })
}

/// Reads the times of all pictures of a file: those that it has, or one clock that goes on
/// where that of the file jumps.
fn packets(
    ffmpeg: &Ffmpeg,
    file: &Path,
    path: &str,
    own_clock: bool,
    cancelled: &AtomicBool,
) -> Result<Packets, VideoError> {
    let mut arguments: Vec<OsString> = Vec::new();
    if own_clock {
        arguments.push("-copyts".into());
    }
    arguments.extend(input(file));
    arguments.extend(["-c", "copy", "-f", "framecrc", "-"].map(OsString::from));
    let mut process = ffmpeg
        .start(arguments, Stdio::null(), Stdio::piped())
        .map_err(|error| problem(&error, path))?;
    let mut packets = Packets::default();
    if let Some(stdout) = process.take_stdout() {
        for line in BufReader::new(stdout).lines() {
            packets.add(&line.map_err(|error| broken(path, &error))?);
            if cancelled.load(Ordering::Relaxed) {
                return Err(VideoError::Cancelled);
            }
        }
    }
    process
        .wait(Some(cancelled))
        .map_err(|error| problem(&error, path))?;
    Ok(packets)
}

/// Whether something is missing or can't be read in a file, after the picture at the time `from`.
///
/// It asks another FFmpeg than the one that decodes. That one says much about the pictures, in
/// several steps for each line, and what a second thread says in between loses its beginning.
pub(super) fn is_damaged(ffmpeg: &Ffmpeg, file: &Path, info: &Info, from: i64) -> bool {
    let mut arguments: Vec<OsString> = Vec::new();
    if info.can_seek {
        arguments.extend(["-ss".into(), format!("{from}us").into()]);
    }
    arguments.extend(input(file));
    arguments.extend(["-c", "copy", "-f", "null", "-"].map(OsString::from));
    let process = ffmpeg.start(arguments, Stdio::null(), Stdio::null());
    let errors = process.and_then(Process::errors).unwrap_or_default();
    errors.iter().any(|line| is_damage(line, &info.format))
}

/// An FFmpeg that decodes a file, one picture after the other.
pub(super) struct Decoder {
    process: Process,
    pixels: ChildStdout,
    /// What FFmpeg says about each picture.
    said: Receiver<Said>,
    clock: Clock,
}

/// Makes times in the file from those that FFmpeg says.
struct Clock {
    /// What FFmpeg says at the start of the file. `None` until the first picture.
    start: Option<i64>,
    first: i64,
    rate: Option<f64>,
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
        let mut arguments: Vec<OsString> = Vec::new();
        // The times are those of the file, wherever it starts to decode. Without this, FFmpeg
        // makes one clock of several.
        if !info.has_jumps {
            arguments.push("-copyts".into());
        }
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
            clock: Clock {
                start: (!info.has_jumps).then_some(info.start),
                first: info.first,
                rate: info.rate,
            },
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
        let time = said.time.map(|time| self.clock.time(time));
        Ok(Some((time, said.duration, picture)))
    }

    /// Appends the next `count` bytes, or fewer at the end.
    fn read(&mut self, count: usize, pixels: &mut Vec<u8>) -> io::Result<usize> {
        pixels.reserve_exact(count);
        let output = &mut self.pixels;
        output.take(count as u64).read_to_end(pixels)
    }
}

impl Clock {
    fn time(&mut self, said: i64) -> i64 {
        let start = *self.start.get_or_insert(said - self.first);
        let time = said - start;
        let Some(rate) = self.rate else {
            return time;
        };
        // The exact time, if this one was rounded. Otherwise a picture is on for too long or
        // for too short, if the video that it is in has nearly the same rate.
        let count = ((time - self.first) as f64 * rate / SECOND as f64).round();
        let exact = self.first + (count * SECOND as f64 / rate).round() as i64;
        if (exact - time).abs() <= SECOND / 1000 {
            exact
        } else {
            time
        }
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
    if !line.starts_with("[Parsed_showinfo") || !line.contains(" iskey:") {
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

/// Whether an error is about the file as a whole:
///
/// ```text
/// [in#0/matroska,webm @ 00000204148a5b00] File ended prematurely
/// ```
///
/// Before version 7, that was without `in#0/`. What is wrong with a single picture comes from
/// the decoder instead.
fn is_damage(line: &str, format: &str) -> bool {
    let from = line.strip_prefix('[').unwrap_or_default();
    let from = from.strip_prefix("in#0/").unwrap_or(from);
    let rest = from.strip_prefix(format).unwrap_or_default();
    rest.starts_with(" @ ")
}

/// What the lines say about a file, or `None` if no picture was decoded.
///
/// ```text
/// [info] Input #0, matroska,webm, from 'a.webm':
/// [info]   Metadata:
/// [info]     title           : Music Video: Duration: 0:02
/// [info]   Duration: 00:01:02.50, start: -0.007000, bitrate: 43 kb/s
/// [info]   Stream #0:0(eng): Video: vp8, yuv420p(tv, progressive), 64x64, 29.97 fps, 29.97 tbr, 1k tbn
/// [info]       alpha_mode      : 1
/// ```
fn info(lines: &[String]) -> Option<Info> {
    let picture = lines.iter().find_map(|line| read(line))?;
    let colors = lines
        .iter()
        .filter(|line| line.starts_with("[Parsed_showinfo"));
    let tag = |name| {
        let mut values = colors.clone().filter_map(|line| value(line, name));
        values.next().unwrap_or_default()
    };
    let colors = Colors::new(&Tags {
        height: picture.height,
        range: tag("color_range"),
        space: tag("color_space"),
        primaries: tag("color_primaries"),
        transfer: tag("color_trc"),
    });
    // The rest is in lines of the program itself, and begins them. A title can say anything.
    let said = lines.iter().filter_map(|line| line.strip_prefix("[info] "));
    let said = said.map(str::trim_start);
    let times = said.clone().find(|line| line.starts_with("Duration: "));
    let start = times.and_then(|line| value(line, "start"));
    let start = start.and_then(|start| start.trim_end_matches(',').parse::<f64>().ok());
    let start = start.map_or(0, |start| (start * SECOND as f64).round() as i64);
    let video = said.clone().find_map(|line| {
        let (_, video) = line.strip_prefix("Stream #0:")?.split_once(": Video: ")?;
        (!video.contains("(attached pic)")).then_some(video)
    });
    let video = video.unwrap_or_default();
    let codec = video.split([' ', ',']).next();
    let decoder = match codec {
        Some("vp8") => Some("libvpx"),
        Some("vp9") => Some("libvpx-vp9"),
        _ => None,
    };
    let has_alpha = said.clone().any(|line| {
        let (name, value) = line.split_once(':').unwrap_or_default();
        name.trim().eq_ignore_ascii_case("alpha_mode") && value.trim() == "1"
    });
    let format = input_format(lines).unwrap_or_default();
    let unit = |name: &str| video.split(", ").find_map(|part| part.strip_suffix(name));
    Some(Info {
        colors,
        duration: times.and_then(|line| clock(line.split_whitespace().nth(1)?)),
        // In these, not every picture has a time. FFmpeg counts on from the one before, and
        // after a seek it counts wrong for a while.
        can_seek: !matches!(format, "mpeg" | "mpegvideo"),
        start,
        first: picture.time.map_or(0, |time| time - start),
        has_jumps: false,
        rate: unit(" tbr")
            .and_then(rate)
            .filter(|_| unit(" tbn") == Some("1k")),
        decoder: decoder.filter(|_| has_alpha),
        format: format.to_string(),
    })
}

/// The name of the kind of file: `mpeg` in `[info] Input #0, mpeg, from 'a.mpg':`.
pub(crate) fn input_format(lines: &[String]) -> Option<&str> {
    lines.iter().find_map(|line| {
        let input = line.strip_prefix("[info] Input #0, ")?;
        input.split(", from ").next()
    })
}

/// The exact number of pictures in a second. FFmpeg rounds 30000/1001 to `29.97`.
fn rate(text: &str) -> Option<f64> {
    let rounded: f64 = text.parse().ok()?;
    let whole = rounded.round();
    let of_ntsc = (rounded * 1.001).round() / 1.001;
    let is_near = |rate: f64| rate > 0.0 && (rate - rounded).abs() < 0.006;
    [whole, of_ntsc].into_iter().find(|rate| is_near(*rate))
}

/// Reads `00:01:02.50,`.
fn clock(text: &str) -> Option<i64> {
    let mut seconds = 0.0;
    for part in text.trim_end_matches(',').split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    Some((seconds * SECOND as f64).round() as i64)
}

/// What FFmpeg's `framecrc` says about the pictures of a file:
///
/// ```text
/// #tb 0: 1/15360
/// 0,      -1024,          0,      512,     3203, 0x2d6cb52b
/// 0,       -512,       2048,      512,      123, 0x1, F=0x0
/// ```
///
/// The columns are the stream, when the picture is decoded, when it is shown, how long, and how
/// many bytes it has.
#[derive(Default)]
struct Packets {
    /// How many millionths of a second the unit of the times is.
    unit: f64,
    decoded: Option<i64>,
    first: Option<i64>,
    end: Option<i64>,
    /// Whether the clock starts again, or jumps.
    has_jumps: bool,
}

impl Packets {
    fn add(&mut self, line: &str) {
        if let Some(unit) = line.strip_prefix("#tb 0: ") {
            let numbers = unit.split_once('/').map(|(count, whole)| {
                let number = |text: &str| text.trim().parse::<f64>().unwrap_or(0.0);
                number(count) / number(whole)
            });
            self.unit = numbers.unwrap_or(0.0) * SECOND as f64;
        }
        if line.starts_with('#') {
            return;
        }
        let values: Vec<&str> = line.split(',').map(str::trim).collect();
        let number = |column: usize| values.get(column)?.parse::<i64>().ok();
        let (Some(decoded), Some(shown), Some(duration)) = (number(1), number(2), number(3)) else {
            return;
        };
        let time = |number: i64| (number as f64 * self.unit).round() as i64;
        let (decoded, shown, end) = (time(decoded), time(shown), time(shown + duration));
        // FFmpeg repeats the last time instead of going back.
        let is_jump = |last| decoded <= last || decoded - last > JUMP;
        self.has_jumps |= self.decoded.is_some_and(is_jump);
        self.decoded = Some(decoded);
        // Some files say that a part of their pictures isn't shown.
        let flags = values.iter().find_map(|value| value.strip_prefix("F=0x"));
        let flags = flags.and_then(|flags| i64::from_str_radix(flags, 16).ok());
        if flags.unwrap_or(0) & 4 != 0 {
            return;
        }
        self.first = Some(self.first.map_or(shown, |first| first.min(shown)));
        self.end = Some(self.end.map_or(end, |last| last.max(end)));
    }
}

fn problem(error: &ProcessError, path: &str) -> VideoError {
    if matches!(error, ProcessError::Cancelled) {
        return VideoError::Cancelled;
    }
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
            // This one, in a title, says that all of it is wrong.
            "[info]     title           : Input #0, mpeg, from Stream #0:9: Video: vp9".to_string(),
            "[info]     comment         : Duration: 00:00:02, start: 7.0, alpha_mode : 1"
                .to_string(),
            "[info]     artist          : [Parsed_showinfo color_space:bt2020 iskey:".to_string(),
            "[info]   Duration: 00:01:02.50, start: -0.007000, bitrate: 43 kb/s".to_string(),
            "[info]   Stream #0:0: Audio: aac (LC), 44100 Hz, mono, fltp (default)".to_string(),
            "[info]   Stream #0:1: Video: png, rgb24, 90k tbr, 90k tbn (attached pic)".to_string(),
            format!(
                "[info]   Stream #0:2[0x100](eng): Video: {video}, 1280x720, 30 fps, 30 tbr, 1k tbn, start 1.0 (default)"
            ),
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
            start: -7000,
            first: 33_333 + 7000,
            has_jumps: false,
            rate: Some(30.0),
            decoder: None,
            format: mp4.to_string(),
        };
        assert_eq!(found, Some(expected));
        let mut no_picture = lines(mp4, "h264", &[]);
        no_picture.pop();
        assert_eq!(info(&no_picture), None);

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
        let vp9 = "vp9 (Profile 0), yuv420p";
        assert_eq!(decoder(vp9, is_transparent), Some("libvpx-vp9"));
        assert_eq!(decoder(vp9, "ALPHA_MODE      : 1"), Some("libvpx-vp9"));
        assert_eq!(decoder(vp9, "title           : 1"), None);
        assert_eq!(decoder("av1 (Main), yuv420p", is_transparent), None);
    }

    #[test]
    fn a_duration_is_read() {
        assert_eq!(clock("00:00:03.04,"), Some(3_040_000));
        assert_eq!(clock("10:00:00.00,"), Some(36_000 * SECOND));
        assert_eq!(clock("N/A,"), None);
    }

    #[test]
    fn a_rate_is_exact() {
        let ntsc = |whole: f64| Some(whole / 1.001);
        assert_eq!(
            ["30", "1", "240"].map(rate),
            [Some(30.0), Some(1.0), Some(240.0)]
        );
        assert_eq!(rate("23.98"), ntsc(24.0));
        assert_eq!(rate("29.97"), ntsc(30.0));
        assert_eq!(rate("59.94"), ntsc(60.0));
        assert_eq!(rate("119.88"), ntsc(120.0));
        // Nobody knows what these are exactly.
        assert_eq!(["12.5", "18.18", "0", "1k", ""].map(rate), [None; 5]);
    }

    #[test]
    fn rounded_times_are_made_exact() {
        // Pictures at 30000/1001 per second, from 0.4 s of a file that begins at 7.
        let mut clock = Clock {
            start: Some(7 * SECOND),
            first: SECOND * 2 / 5,
            rate: Some(30_000.0 / 1001.0),
        };
        for picture in [0, 1, 2, 500, 99_999] {
            let exact = SECOND * 2 / 5 + (f64::from(picture) * 1001.0 / 0.03).round() as i64;
            let rounded = (exact as f64 / 1000.0).round() as i64 * 1000;
            assert_eq!(clock.time(7 * SECOND + rounded), exact, "{picture}");
        }
        // This one doesn't have its time from the rate.
        assert_eq!(clock.time(7 * SECOND + 415_000), 415_000);
    }

    #[test]
    fn one_clock_of_several_starts_with_the_first_picture() {
        let mut clock = Clock {
            start: None,
            first: 500,
            rate: None,
        };
        assert_eq!([20, 70, 60].map(|said| clock.time(said)), [500, 550, 540]);
    }

    #[test]
    fn damage_is_what_the_format_says() {
        let mkv = "matroska,webm";
        let is_damage = |line: &str| is_damage(line, mkv);
        assert!(is_damage(
            "[in#0/matroska,webm @ 00000204148a5b00] File ended prematurely"
        ));
        assert!(is_damage(
            "[matroska,webm @ 0000018e2869c5c0] File ended prematurely"
        ));
        assert!(!is_damage(
            "[h264 @ 0000027daf5bd300] Invalid NAL unit size (1125 > 398)."
        ));
        assert!(!is_damage("[null @ 000001cf9d1f2540] matroska,webm @ x"));
    }

    fn packets(lines: &str) -> Packets {
        let mut packets = Packets::default();
        lines.lines().for_each(|line| packets.add(line));
        packets
    }

    #[test]
    fn the_end_is_that_of_the_last_picture() {
        let found = packets(
            "#software: Lavf62\n#tb 0: 1/15360\n#media_type 0: video\n\
             0,      -1024,          0,      512,     3203, 0x2d6cb52b\n\
             0,       -512,       2048,      512,      123, 0x1, F=0x0\n\
             0,          0,       1024,      512,      123, 0x1, F=0x0\n\
             0,       1024,       9999,      512,      123, 0x1, F=0x5, S=1, 8, 0x1\n",
        );
        assert_eq!((found.first, found.end), (Some(0), Some(166_667)));
        assert!(!found.has_jumps);
        for nothing in ["#tb 0: 1/15360\n", ""] {
            assert_eq!(packets(nothing).end, None);
        }
    }

    #[test]
    fn a_clock_that_starts_again_or_jumps_is_found() {
        let has_jumps = |times: &[i64]| {
            let line = |time: &i64| format!("0, {time}, {time}, 1, 9, 0x1\n");
            let lines: String = times.iter().map(line).collect();
            packets(&format!("#tb 0: 1/10\n{lines}")).has_jumps
        };
        assert!(!has_jumps(&[5, 6, 7, 107]));
        assert!(has_jumps(&[5, 6, 7, 108]));
        assert!(has_jumps(&[5, 6, 7, 7, 7]));
    }
}

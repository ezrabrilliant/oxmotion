//! Runs FFmpeg to decode the sound of a file.

use std::ffi::OsString;
use std::io::Read;
use std::ops::Range;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;

use oxmotion_core::SAMPLE_RATE;
use oxmotion_ffmpeg::{Ffmpeg, ProcessError, file_argument};

use super::error::SoundProblem;
use super::recording::Recording;
use crate::video::input_format;

/// What has to be known about the sound of a file to decode it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Format {
    channels: u16,
    /// How many seconds it starts after the file, if FFmpeg leaves that out.
    late: f64,
}

/// Finds out what the sound of a file is like. `path` is for messages.
pub(super) fn probe(ffmpeg: &Ffmpeg, file: &Path, path: &str) -> Result<Format, SoundProblem> {
    let mut arguments: Vec<OsString> = vec!["-copyts".into()];
    arguments.extend(input(file));
    // The first bit of the sound as a WAV file, which has the number of channels at a fixed
    // place.
    let output = "-af ashowinfo -frames:a 1 -c:a pcm_s16le -f wav -";
    arguments.extend(output.split(' ').map(OsString::from));
    let (line, lines) = mpsc::channel();
    let each = move |text: &str| {
        // Nobody listens after an error.
        let _ = line.send(text.to_string());
    };
    let mut process = ffmpeg
        .start_talking(arguments, Stdio::null(), Stdio::piped(), each)
        .map_err(SoundProblem::Ffmpeg)?;
    let mut wav = Vec::new();
    if let Some(mut stdout) = process.take_stdout() {
        stdout.read_to_end(&mut wav)?;
    }
    process.wait(None).map_err(|error| problem(error, path))?;
    let lines: Vec<String> = lines.iter().collect();
    match wav.get(22..24) {
        Some(&[low, high]) => Ok(Format {
            channels: u16::from_le_bytes([low, high]),
            late: late(&lines),
        }),
        // A stream without any samples.
        _ => Err(SoundProblem::Silent {
            path: path.to_string(),
        }),
    }
}

/// Decodes the samples `range` of a file.
pub(super) fn decode(
    ffmpeg: &Ffmpeg,
    file: &Path,
    path: &str,
    format: Format,
    range: &Range<u64>,
    cancelled: &AtomicBool,
) -> Result<Recording, SoundProblem> {
    let mut arguments = input(file);
    let output = [
        "-af",
        &filters(format, range),
        "-ac",
        "2",
        "-f",
        "f32le",
        "-",
    ];
    arguments.extend(output.map(OsString::from));
    let file = tempfile::tempfile()?;
    let mut process = ffmpeg
        .start(arguments, Stdio::null(), file.try_clone()?.into())
        .map_err(SoundProblem::Ffmpeg)?;
    process
        .wait(Some(cancelled))
        .map_err(|error| problem(error, path))?;
    Ok(Recording::from_file(file)?)
}

/// The first sound of a file.
fn input(file: &Path) -> Vec<OsString> {
    vec![
        "-i".into(),
        file_argument(file),
        "-map".into(),
        "0:a:0".into(),
    ]
}

/// How many seconds the sound starts after its file. In these formats, FFmpeg takes the start of
/// the streams that it reads for that of the file.
///
/// ```text
/// [info] Input #0, mpegts, from 'a.ts':
/// [info]   Duration: 00:00:09.52, start: 1.400000, bitrate: 340 kb/s
/// [Parsed_ashowinfo_0 @ 000002300ba1f300] [info] n:0 pts:61740 pts_time:1.4 fmt:fltp …
/// ```
fn late(lines: &[String]) -> f64 {
    if !matches!(input_format(lines), Some("mpegts" | "mpeg")) {
        return 0.0;
    }
    let value = |line: &str, name: &str| -> Option<f64> {
        let (_, value) = line.split_once(name)?;
        value.split([',', ' ']).next()?.parse().ok()
    };
    let start = lines.iter().find_map(|line| {
        let times = line.strip_prefix("[info]   Duration: ")?;
        value(times, ", start: ")
    });
    let first = lines.iter().find_map(|line| {
        let frame = line.strip_prefix("[Parsed_ashowinfo")?;
        value(frame, " pts_time:")
    });
    first.zip(start).map_or(0.0, |(first, start)| first - start)
}

fn filters(format: Format, range: &Range<u64>) -> String {
    let mut filters = vec![
        // Silence fills the time before a sound that starts later than the file. The sound of a
        // video often does.
        format!("aresample={SAMPLE_RATE}:async=1:first_pts=0"),
        // Cut by counting samples. To seek with `-ss` would be faster, but after it, an MP3
        // starts with noise, and an M4A about 20 ms too early.
        format!(
            "atrim=start_sample={}:end_sample={}",
            range.start, range.end
        ),
    ];
    if format.late != 0.0 {
        filters.insert(0, format!("asetpts=PTS+{:.6}/TB", format.late));
    }
    if format.channels == 1 {
        // FFmpeg would make it 3 dB quieter than browsers and players do.
        filters.push("pan=stereo|c0=c0|c1=c0".into());
    }
    filters.join(",")
}

/// What went wrong with a file.
fn problem(error: ProcessError, path: &str) -> SoundProblem {
    let path = path.to_string();
    match error.reason() {
        Some(_) if error.is_no_stream() => SoundProblem::Silent { path },
        Some(message) => SoundProblem::Broken { path, message },
        None => SoundProblem::Ffmpeg(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_cut_the_sound() {
        let cut = "aresample=48000:async=1:first_pts=0,atrim=start_sample=0:end_sample=480";
        let filters = |channels, late| filters(Format { channels, late }, &(0..480));
        assert_eq!(filters(2, 0.0), cut);
        assert_eq!(filters(1, 0.0), format!("{cut},pan=stereo|c0=c0|c1=c0"));
        assert_eq!(filters(2, 1.5), format!("asetpts=PTS+1.500000/TB,{cut}"));
    }

    #[test]
    fn a_sound_can_start_after_its_file() {
        let lines = |format: &str| {
            [
                format!("[info] Input #0, {format}, from 'a.ts':"),
                "[info]     title           : Duration: 1, start: 7,".to_string(),
                "[info]   Duration: 00:00:09.52, start: 1.400000, bitrate: 340 kb/s".to_string(),
                "[Parsed_ashowinfo_0 @ 000002300ba1f300] [info] n:0 pts:61740 pts_time:1.65 fmt:fltp".to_string(),
                "[Parsed_ashowinfo_0 @ 000002300ba1f300] [info] n:1 pts:62764 pts_time:1.7 fmt:fltp".to_string(),
            ]
        };
        assert_eq!(late(&lines("mpegts")), 0.25);
        assert_eq!(late(&lines("matroska,webm")), 0.0);
        assert_eq!(late(&lines("mpegts")[..3]), 0.0);
    }
}

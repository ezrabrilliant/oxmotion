//! Runs FFmpeg to decode the sound of a file.

use std::ffi::OsString;
use std::io::Read;
use std::ops::Range;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::AtomicBool;

use oxmotion_core::SAMPLE_RATE;
use oxmotion_ffmpeg::{Ffmpeg, ProcessError, file_argument};

use super::error::SoundProblem;
use super::recording::Recording;

/// How many channels the sound of a file has. `path` is for messages.
pub(super) fn channels(ffmpeg: &Ffmpeg, file: &Path, path: &str) -> Result<u16, SoundProblem> {
    let mut arguments = input(file);
    // The first bit of the sound as a WAV file, which says it at a fixed place.
    let output = ["-frames:a", "1", "-c:a", "pcm_s16le", "-f", "wav", "-"];
    arguments.extend(output.map(OsString::from));
    let mut process = ffmpeg
        .start(arguments, Stdio::null(), Stdio::piped())
        .map_err(SoundProblem::Ffmpeg)?;
    let mut wav = Vec::new();
    if let Some(mut stdout) = process.take_stdout() {
        stdout.read_to_end(&mut wav)?;
    }
    process.wait(None).map_err(|error| problem(error, path))?;
    match wav.get(22..24) {
        Some(&[low, high]) => Ok(u16::from_le_bytes([low, high])),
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
    channels: u16,
    range: &Range<u64>,
    cancelled: &AtomicBool,
) -> Result<Recording, SoundProblem> {
    let mut arguments = input(file);
    let output = [
        "-af",
        &filters(channels, range),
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

fn filters(channels: u16, range: &Range<u64>) -> String {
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
    if channels == 1 {
        // FFmpeg would make it 3 dB quieter than browsers and players do.
        filters.push("pan=stereo|c0=c0|c1=c0".into());
    }
    filters.join(",")
}

/// What went wrong with a file.
fn problem(error: ProcessError, path: &str) -> SoundProblem {
    let path = path.to_string();
    match error {
        ProcessError::Failed { messages, .. } if messages.contains("matches no streams") => {
            SoundProblem::Silent { path }
        }
        ProcessError::Failed { messages, .. } => {
            // The first line says what is wrong, and the others what doesn't work because of it.
            let first = messages.lines().next().unwrap_or("ffmpeg failed");
            // `[in#0 @ 000001b43fb85840] Error opening input: …`
            let text = first.split_once("] ").map_or(first, |(_, text)| text);
            SoundProblem::Broken {
                path,
                message: text.to_string(),
            }
        }
        error => SoundProblem::Ffmpeg(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_cut_the_sound() {
        let cut = "aresample=48000:async=1:first_pts=0,atrim=start_sample=0:end_sample=480";
        assert_eq!(filters(2, &(0..480)), cut);
        assert_eq!(
            filters(1, &(0..480)),
            format!("{cut},pan=stereo|c0=c0|c1=c0")
        );
    }
}

//! Runs FFmpeg to decode the sound of a file.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::ops::Range;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::AtomicBool;

use oxmotion_core::SAMPLE_RATE;
use oxmotion_ffmpeg::{Ffmpeg, ProcessError, file_argument};

use super::error::SoundProblem;

/// The bytes of a sample: two channels, 32 bits each.
const SAMPLE_BYTES: u64 = 8;

/// A decoded part of a file, in a temporary file that is deleted with it. A minute takes 23 MB,
/// so an hour wouldn't fit well into memory.
#[derive(Debug)]
pub(super) struct Decoded {
    file: File,
    /// How many samples there are.
    pub(super) length: u64,
}

impl Decoded {
    /// `file` has `length` samples: left and right as 32-bit numbers, the lowest byte first.
    pub(super) fn new(file: File, length: u64) -> Self {
        Decoded { file, length }
    }

    /// Reads samples from `position` on. What comes after the end is silence.
    pub(super) fn read(&self, position: u64, samples: &mut [[f32; 2]]) -> io::Result<()> {
        let left = self.length.saturating_sub(position);
        let count = samples
            .len()
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        let (there, after) = samples.split_at_mut(count);
        after.fill([0.0; 2]);
        let mut bytes = vec![0; count * SAMPLE_BYTES as usize];
        read_exact_at(&self.file, &mut bytes, position * SAMPLE_BYTES)?;
        let (chunks, _) = bytes.as_chunks::<4>();
        let values = chunks.iter().map(|&bytes| f32::from_le_bytes(bytes));
        for (to, value) in there.as_flattened_mut().iter_mut().zip(values) {
            // A broken file can have any value.
            *to = if value.is_finite() { value } else { 0.0 };
        }
        Ok(())
    }
}

/// Reads without a position that others could change at the same time.
fn read_exact_at(file: &File, mut bytes: &mut [u8], mut position: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        #[cfg(unix)]
        let read = std::os::unix::fs::FileExt::read_at(file, bytes, position);
        #[cfg(windows)]
        let read = std::os::windows::fs::FileExt::seek_read(file, bytes, position);
        match read {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => {
                bytes = &mut bytes[count..];
                position += count as u64;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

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

/// Decodes the samples `range` of a file, and plays them `rate` times as fast without changing
/// how high they sound.
pub(super) fn decode(
    ffmpeg: &Ffmpeg,
    file: &Path,
    path: &str,
    channels: u16,
    rate: f64,
    range: &Range<u64>,
    cancelled: &AtomicBool,
) -> Result<Decoded, SoundProblem> {
    let mut arguments = input(file);
    let output = [
        "-af",
        &filters(channels, rate, range),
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
    let length = file.metadata()?.len() / SAMPLE_BYTES;
    Ok(Decoded::new(file, length))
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

fn filters(channels: u16, rate: f64, range: &Range<u64>) -> String {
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
    // One filter can't change the speed by more than this without leaving out some of the sound.
    let mut left = rate;
    while left != 1.0 {
        let step = left.clamp(0.5, 2.0);
        left /= step;
        // The filter leaves out the first 1024 samples of what it writes when the speed is 1,
        // and as much sound otherwise. Without this silence, everything would be 20 ms early.
        let delay = (1024.0 * step.min(1.0)).round();
        filters.push(format!("adelay={delay}S:all=1,atempo={step}"));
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
    fn filters_cut_and_change_the_speed() {
        assert_eq!(
            filters(2, 1.0, &(0..480)),
            "aresample=48000:async=1:first_pts=0,atrim=start_sample=0:end_sample=480"
        );
        let speed = |rate| {
            let all = filters(1, rate, &(0..1));
            all.split_once("c1=c0").unwrap().1.to_string()
        };
        assert_eq!(speed(1.0), "");
        assert_eq!(speed(1.5), ",adelay=1024S:all=1,atempo=1.5");
        assert_eq!(speed(0.75), ",adelay=768S:all=1,atempo=0.75");
        assert_eq!(
            speed(5.0),
            ",adelay=1024S:all=1,atempo=2,adelay=1024S:all=1,atempo=2,adelay=1024S:all=1,atempo=1.25"
        );
        assert_eq!(
            speed(0.25),
            ",adelay=512S:all=1,atempo=0.5,adelay=512S:all=1,atempo=0.5"
        );
    }

    #[test]
    fn samples_after_the_end_are_silence() {
        use std::io::Write;

        let mut file = tempfile::tempfile().unwrap();
        for value in [0.5f32, -0.5, f32::NAN, 0.25] {
            file.write_all(&value.to_le_bytes()).unwrap();
        }
        let decoded = Decoded::new(file, 2);
        let mut samples = [[9.0; 2]; 3];
        decoded.read(0, &mut samples).unwrap();
        assert_eq!(samples, [[0.5, -0.5], [0.0, 0.25], [0.0; 2]]);
        decoded.read(1, &mut samples).unwrap();
        assert_eq!(samples, [[0.0, 0.25], [0.0; 2], [0.0; 2]]);
        decoded.read(u64::MAX / 16, &mut samples).unwrap();
        assert_eq!(samples, [[0.0; 2]; 3]);
    }
}

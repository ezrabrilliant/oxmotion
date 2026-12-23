use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use oxmotion_ffmpeg::{Ffmpeg, Process, ProcessError};

use crate::part::{FinishedVideo, Part};

#[derive(Debug, Clone, PartialEq)]
pub struct VideoSettings {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// x264's quality: 0 is lossless, 51 the worst, and 18 looks lossless to most people.
    pub crf: u8,
}

#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    /// H.264 in its common form (yuv420p) stores colours for blocks of 2×2 pixels.
    #[error("an MP4 video needs an even width and height, but this one is {width}x{height}")]
    OddSize { width: u32, height: u32 },

    #[error("can't write {}: {error}", path.display())]
    Output { path: PathBuf, error: io::Error },

    /// The video is complete, but it can't take its name, for example because another
    /// program opened the old video during the render. Nothing is lost: it is in `part`.
    #[error("the video is complete, but it can't replace {}: {error}. It is in {}: rename that file to use it", output.display(), part.display())]
    Replace {
        output: PathBuf,
        part: PathBuf,
        error: io::Error,
    },

    /// FFmpeg stopped accepting frames.
    #[error("can't send frames to ffmpeg: {0}")]
    Pipe(io::Error),

    #[error(transparent)]
    Ffmpeg(#[from] ProcessError),
}

/// Writes an H.264 MP4 file, one frame after the other.
///
/// The video goes to `<output>.<process id>.part`, with a counter after the id if that file
/// is there already, and gets its real name in `FinishedVideo::publish`. Dropping an encoder
/// without finishing it stops FFmpeg and deletes that file, so a failed render leaves nothing
/// behind and never damages an older video.
pub struct VideoEncoder {
    // In the order in which they are dropped: FFmpeg ends without frames, also if it can't be
    // killed, and only then can its file be deleted.
    /// `None` once all frames are written.
    frames: Option<ChildStdin>,
    process: Process,
    pub(crate) part: Part,
}

impl VideoEncoder {
    /// Starts FFmpeg. Missing folders of `output` are created.
    pub fn start(
        ffmpeg: &Ffmpeg,
        settings: &VideoSettings,
        output: &Path,
    ) -> Result<Self, EncodeError> {
        let VideoSettings { width, height, .. } = *settings;
        if width % 2 != 0 || height % 2 != 0 {
            return Err(EncodeError::OddSize { width, height });
        }
        let part = Part::create(output)?;
        let mut arguments = arguments(settings);
        arguments.push(part.argument());
        let mut process = ffmpeg.start(arguments, Stdio::piped(), Stdio::null())?;
        Ok(VideoEncoder {
            frames: process.take_stdin(),
            process,
            part,
        })
    }

    /// Adds a frame: premultiplied RGBA, 8 bits per channel, as large as the settings
    /// say. Transparent areas become black.
    pub fn write(&mut self, pixels: &[u8]) -> Result<(), EncodeError> {
        write_all(&mut self.frames, &mut self.process, pixels)
    }

    /// Waits until FFmpeg has written the file. If `cancelled` is set first, the video is
    /// dropped.
    pub fn finish(mut self, cancelled: &AtomicBool) -> Result<FinishedVideo, EncodeError> {
        finish(&mut self.frames, &mut self.process, cancelled)?;
        Ok(FinishedVideo { part: self.part })
    }
}

/// Sends `bytes` to FFmpeg.
pub(crate) fn write_all(
    stdin: &mut Option<ChildStdin>,
    process: &mut Process,
    bytes: &[u8],
) -> Result<(), EncodeError> {
    let written = match stdin {
        Some(stdin) => stdin.write_all(bytes),
        None => return Err(broken_pipe()),
    };
    // FFmpeg only closes its end when it stops, and then it says why.
    written.map_err(|error| {
        *stdin = None;
        match process.wait(None) {
            Ok(()) => EncodeError::Pipe(error),
            Err(error) => error.into(),
        }
    })
}

/// Ends FFmpeg's input, and waits until it has written its file.
pub(crate) fn finish(
    stdin: &mut Option<ChildStdin>,
    process: &mut Process,
    cancelled: &AtomicBool,
) -> Result<(), EncodeError> {
    // A failed write has ended the input already: the file would be too short.
    if stdin.take().is_none() {
        return Err(broken_pipe());
    }
    process.wait(Some(cancelled))?;
    // FFmpeg may have finished just as the cancel came in. The video is complete, but the
    // render was cancelled, so it must not replace the old one.
    if cancelled.load(Ordering::Relaxed) {
        return Err(ProcessError::Cancelled.into());
    }
    Ok(())
}

/// The error for what can't be written any more.
fn broken_pipe() -> EncodeError {
    EncodeError::Pipe(io::ErrorKind::BrokenPipe.into())
}

/// Everything but the program and the output file.
fn arguments(settings: &VideoSettings) -> Vec<OsString> {
    // Without a matrix, FFmpeg converts colours the way SD video needs and doesn't say so
    // in the file. Players assume BT.709 for HD, so colours would shift.
    let colors = "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,\
        setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv";
    let size = format!("{}x{}", settings.width, settings.height);
    let rate = frame_rate(settings.fps);
    let crf = settings.crf.to_string();
    [
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &size,
        "-r",
        &rate,
        "-i",
        "-",
        "-vf",
        colors,
        "-c:v",
        "libx264",
        "-preset",
        "medium",
        "-crf",
        &crf,
        // Puts the index first, so that a video starts playing while it downloads.
        "-movflags",
        "+faststart",
        "-f",
        "mp4",
    ]
    .map(OsString::from)
    .to_vec()
}

/// 29.97 stands for 30000/1001 in video, and so do its relatives.
fn frame_rate(fps: f64) -> String {
    let nominal = fps.ceil();
    if fps != nominal && (nominal * 1000.0 / 1001.0 - fps).abs() < 0.005 {
        format!("{}/1001", nominal * 1000.0)
    } else {
        fps.to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn broadcast_frame_rates_are_exact() {
        for (fps, expected) in [
            (30.0, "30"),
            (29.97, "30000/1001"),
            (23.976, "24000/1001"),
            (59.94, "60000/1001"),
            (12.5, "12.5"),
            (29.5, "29.5"),
        ] {
            assert_eq!(frame_rate(fps), expected);
        }
    }

    #[test]
    fn describes_the_video_to_ffmpeg() {
        let arguments = arguments(&VideoSettings {
            width: 1920,
            height: 1080,
            fps: 30.0,
            crf: 20,
        });
        let arguments = arguments.join(OsStr::new(" ")).into_string().unwrap();
        assert!(arguments.contains("-f rawvideo -pix_fmt rgba -s 1920x1080 -r 30 -i -"));
        assert!(arguments.contains("-c:v libx264 -preset medium -crf 20"));
        assert!(arguments.contains(
            "out_color_matrix=bt709:out_range=tv,format=yuv420p,setparams=colorspace=bt709"
        ));
    }
}

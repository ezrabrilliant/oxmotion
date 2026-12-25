use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use oxmotion_ffmpeg::{Ffmpeg, Process, ProcessError};

use crate::codec::Encoder;
use crate::part::{FinishedVideo, Part};

#[derive(Debug, Clone, PartialEq)]
pub struct VideoSettings {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// x264's quality: 0 is lossless, 51 the worst, and 18 looks lossless to most people. The
    /// other encoders give about the same quality for the same number, in larger files.
    pub crf: u8,
    pub encoder: Encoder,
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

    #[error(
        "{0} can't encode without loss, which is what quality 0 means. The best that it can do is 1"
    )]
    NotLossless(Encoder),

    /// The encoder is a chip that this computer doesn't have, or that can't do this. Nothing is
    /// wrong with the video.
    #[error("{encoder} can't encode this video here: {reason}")]
    Hardware { encoder: Encoder, reason: String },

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
    encoder: Encoder,
}

impl VideoEncoder {
    /// Starts FFmpeg. Missing folders of `output` are created.
    pub fn start(
        ffmpeg: &Ffmpeg,
        settings: &VideoSettings,
        output: &Path,
    ) -> Result<Self, EncodeError> {
        let VideoSettings {
            width,
            height,
            encoder,
            ..
        } = *settings;
        if width % 2 != 0 || height % 2 != 0 {
            return Err(EncodeError::OddSize { width, height });
        }
        if settings.crf == 0 && !encoder.can_be_lossless() {
            return Err(EncodeError::NotLossless(encoder));
        }
        let part = Part::create(output)?;
        let mut arguments = arguments(settings);
        arguments.push(part.argument());
        let mut process = ffmpeg.start(arguments, Stdio::piped(), Stdio::null())?;
        Ok(VideoEncoder {
            frames: process.take_stdin(),
            process,
            part,
            encoder,
        })
    }

    /// Adds a frame: premultiplied RGBA, 8 bits per channel, as large as the settings
    /// say. Transparent areas become black.
    pub fn write(&mut self, pixels: &[u8]) -> Result<(), EncodeError> {
        write_all(&mut self.frames, &mut self.process, pixels).map_err(|error| self.explain(error))
    }

    /// Waits until FFmpeg has written the file. If `cancelled` is set first, the video is
    /// dropped.
    pub fn finish(mut self, cancelled: &AtomicBool) -> Result<FinishedVideo, EncodeError> {
        finish(&mut self.frames, &mut self.process, cancelled)
            .map_err(|error| self.explain(error))?;
        Ok(FinishedVideo { part: self.part })
    }

    /// FFmpeg only starts an encoder when it gets the first frame. If a chip couldn't start, the
    /// file is still empty, and FFmpeg's 20 lines about it come down to the first one.
    fn explain(&self, error: EncodeError) -> EncodeError {
        let reason = match &error {
            EncodeError::Ffmpeg(error) if self.encoder.is_hardware() => error.reason(),
            _ => None,
        };
        match reason {
            Some(reason) if self.part.is_empty() => EncodeError::Hardware {
                encoder: self.encoder,
                reason: hardware_reason(self.encoder, &reason).to_string(),
            },
            _ => error,
        }
    }
}

/// An FFmpeg built without NVENC can reject its private options before it
/// gets to the encoder name. Keep other driver and device errors intact.
fn hardware_reason(encoder: Encoder, reason: &str) -> &str {
    match (encoder, reason.trim_end_matches('.')) {
        (Encoder::Nvenc, "Unrecognized option 'rc'") => {
            "this FFmpeg lacks the NVENC rate control option (-rc). Check for h264_nvenc in `ffmpeg -encoders`"
        }
        (_, other) => other,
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
    let colors = format!(
        "scale=out_color_matrix=bt709:out_range=tv,format={},\
        setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv",
        settings.encoder.pixel_format()
    );
    let size = format!("{}x{}", settings.width, settings.height);
    let rate = frame_rate(settings.fps);
    let input = [
        "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &size, "-r", &rate, "-i", "-", "-vf",
        &colors,
    ];
    // Puts the index first, so that a video starts playing while it downloads.
    let output = ["-movflags", "+faststart", "-f", "mp4"];
    let encoder = settings.encoder.options(settings.crf);
    let input = input.into_iter().map(OsString::from);
    input
        .chain(encoder.into_iter().map(OsString::from))
        .chain(output.map(OsString::from))
        .collect()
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
    fn a_missing_nvenc_option_points_to_the_encoder() {
        let reason = "Unrecognized option 'rc'.";
        assert!(hardware_reason(Encoder::Nvenc, reason).contains("h264_nvenc"));
        assert_eq!(
            hardware_reason(Encoder::QuickSync, reason),
            "Unrecognized option 'rc'"
        );
        assert_eq!(
            hardware_reason(Encoder::Nvenc, "Device busy."),
            "Device busy"
        );
    }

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
            encoder: Encoder::X264,
        });
        let arguments = arguments.join(OsStr::new(" ")).into_string().unwrap();
        assert!(arguments.contains("-f rawvideo -pix_fmt rgba -s 1920x1080 -r 30 -i -"));
        assert!(arguments.contains("-c:v libx264 -preset medium -crf 20"));
        assert!(arguments.contains(
            "out_color_matrix=bt709:out_range=tv,format=yuv420p,setparams=colorspace=bt709"
        ));
    }
}

use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use oxmotion_encode::{Ffmpeg, VideoEncoder, VideoSettings};

use crate::{Project, RenderError, WarningLog};

/// A video to write.
#[derive(Debug, Clone)]
pub struct Video {
    pub composition: String,
    /// The MP4 file. While it isn't complete, the video is in
    /// `<output>.<process id>.part`.
    pub output: PathBuf,
    /// The frames to render; `None` means all of them.
    pub frames: Option<RangeInclusive<u32>>,
    /// How many threads render frames.
    pub concurrency: usize,
    /// H.264 quality, from 0 (lossless) to 51 (worst).
    pub crf: u8,
    /// Whether a warning ends the render as an error does.
    pub strict: bool,
}

impl Video {
    /// The whole composition in the default quality.
    pub fn new(composition: impl Into<String>, output: impl Into<PathBuf>) -> Self {
        Video {
            composition: composition.into(),
            output: output.into(),
            frames: None,
            concurrency: default_concurrency(),
            crf: 18,
            strict: false,
        }
    }
}

/// One thread for each processor core but one, which is left to FFmpeg and the system.
pub fn default_concurrency() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    (cores - 1).max(1)
}

/// How far a render is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub written: u32,
    pub total: u32,
}

impl Project {
    /// Renders a video and encodes it as H.264. `progress` is called after every frame.
    ///
    /// What is worth telling the user is added to `warnings`, also when the render fails.
    /// If it fails or is cancelled, `video.output` stays as it was. Returns the number of
    /// frames written.
    pub fn render_video(
        &self,
        video: &Video,
        ffmpeg: &Ffmpeg,
        cancelled: &AtomicBool,
        warnings: &mut WarningLog,
        mut progress: impl FnMut(Progress),
    ) -> Result<u32, RenderError> {
        let info = self.composition(&video.composition)?;
        warnings.add(self.warnings().iter().cloned());
        let check = |warnings: &WarningLog| match warnings.problems() {
            count if video.strict && count > 0 => Err(RenderError::Strict),
            _ => Ok(()),
        };
        check(warnings)?;
        let frames = match &video.frames {
            Some(frames) => frames.clone(),
            None => 0..=info.duration_in_frames.saturating_sub(1),
        };
        // Before FFmpeg starts, because a missing frame is a mistake in the command.
        self.check_range(info, &frames)?;
        let total = frames.end() - frames.start() + 1;

        let settings = VideoSettings {
            width: info.width,
            height: info.height,
            fps: info.fps,
            crf: video.crf,
        };
        let mut encoder = VideoEncoder::start(ffmpeg, &settings, &video.output)?;
        let mut written = 0;
        let rendered = self.render_frames(
            &video.composition,
            frames,
            video.concurrency,
            cancelled,
            |frame| {
                warnings.add(frame.warnings);
                let pixels = frame.pixels?;
                check(warnings)?;
                encoder.write(&pixels.pixels)?;
                written += 1;
                progress(Progress { written, total });
                Ok::<_, RenderError>(())
            },
        );
        rendered
            .and_then(|()| Ok(encoder.finish(cancelled)?))
            .map_err(|error| {
                // Ctrl+C reaches FFmpeg too, which then fails first.
                if cancelled.load(Ordering::Relaxed) {
                    RenderError::Cancelled
                } else {
                    error
                }
            })?;
        Ok(written)
    }
}

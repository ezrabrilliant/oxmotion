use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use oxmotion_core::{CompositionInfo, LogMessage};
use oxmotion_encode::{EncodeError, Encoder, VideoEncoder, VideoSettings};
use oxmotion_ffmpeg::Ffmpeg;
use oxmotion_media::Soundtrack;

use crate::sound::{SoundChecker, add_sound};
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
    /// How many threads render frames; `None` means `Project::default_concurrency`.
    pub concurrency: Option<usize>,
    /// H.264 quality, from 0 (lossless) to 51 (worst).
    pub crf: u8,
    /// What turns the frames into H.264.
    pub encoder: Encoder,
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
            concurrency: None,
            crf: 18,
            encoder: Encoder::X264,
            strict: false,
        }
    }
}

/// The most threads that render on one GPU by default. More of them wait for each other.
const MAX_GPU_THREADS: u64 = 6;

/// The pixels of a frame of 1920x1080. Each thread takes GPU memory for every pixel, so if a
/// frame has more, fewer threads render by default.
const FULL_HD: u64 = 1920 * 1080;

/// What `render_video` reports while it works.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The project printed something with `console.log`. The messages come in the order of
    /// the frames, also those of a frame that fails.
    Log(LogMessage),
    /// A frame was written.
    Progress(Progress),
    /// All frames are written, and the sound is mixed now. It doesn't come for a video that
    /// plays nothing.
    Sound,
}

/// How far a render is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub written: u32,
    pub total: u32,
}

impl Project {
    /// How many threads `render_video` uses for this composition by default: one for each
    /// processor core but one, which is left to FFmpeg and the system. With a GPU, there are
    /// at most 6, and fewer if frames have more pixels than 1920x1080.
    pub fn default_concurrency(&self, composition: &CompositionInfo) -> usize {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let size = (composition.width, composition.height);
        threads(cores, self.uses_gpu().then_some(size))
    }

    /// Renders a video and encodes it as H.264, and what it plays as AAC. `report` is called for
    /// every message and after every frame.
    ///
    /// What is worth telling the user is added to `warnings`, also when the render fails.
    /// If it fails or is cancelled, `video.output` stays as it was. A complete video that
    /// can't get that name is kept: see `EncodeError::Replace`. Returns the number of frames
    /// written.
    pub fn render_video(
        &self,
        video: &Video,
        ffmpeg: &Ffmpeg,
        cancelled: &AtomicBool,
        warnings: &mut WarningLog,
        mut report: impl FnMut(Event),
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
        let (first_frame, last_frame) = (*frames.start(), *frames.end());
        let total = last_frame - first_frame + 1;

        let settings = VideoSettings {
            width: info.width,
            height: info.height,
            fps: info.fps,
            crf: video.crf,
            encoder: video.encoder,
        };
        let mut encoder = VideoEncoder::start(ffmpeg, &settings, &video.output)?;
        let mut written = 0;
        let mut track = Soundtrack::new(info.fps);
        let concurrency = video
            .concurrency
            .unwrap_or_else(|| self.default_concurrency(info));
        let rendered = std::thread::scope(|scope| {
            let mut files = SoundChecker::start(scope, self, ffmpeg)?;
            self.render_frames(
                &video.composition,
                frames,
                concurrency,
                cancelled,
                |frame| {
                    for message in frame.logs {
                        report(Event::Log(message));
                    }
                    warnings.add(frame.warnings);
                    let pixels = frame.pixels?;
                    check(warnings)?;
                    files.check(&frame.sounds)?;
                    encoder.write(&pixels.pixels)?;
                    track.push(frame.sounds);
                    written += 1;
                    report(Event::Progress(Progress { written, total }));
                    Ok::<_, RenderError>(())
                },
            )
        });
        let finish = || {
            let mut finished = encoder.finish(cancelled)?;
            if last_frame + 1 < info.duration_in_frames {
                // If it fails, that is no problem of this video.
                let after = self.sounds(&video.composition, last_frame + 1);
                track = track.look_ahead(after.unwrap_or_default());
            }
            if !track.clips().is_empty() {
                report(Event::Sound);
                let mut mix = self.mix(ffmpeg, track, cancelled)?;
                if !mix.is_empty() {
                    finished = add_sound(finished, ffmpeg, &mut mix, cancelled)?;
                }
                warnings.add(mix.warnings(first_frame));
                check(warnings)?;
            }
            Ok(finished.publish()?)
        };
        rendered
            .and_then(|()| finish())
            .map_err(|error| match error {
                // Says where the video is, so it isn't replaced.
                RenderError::Encode(EncodeError::Replace { .. }) => error,
                // Ctrl+C reaches FFmpeg too, which then fails first.
                _ if cancelled.load(Ordering::Relaxed) => RenderError::Cancelled,
                _ => error,
            })?;
        Ok(written)
    }
}

/// `on_gpu` is the size of the frames if a GPU draws them.
fn threads(cores: usize, on_gpu: Option<(u32, u32)>) -> usize {
    let most = on_gpu.map_or(usize::MAX, |(width, height)| {
        let pixels = u64::from(width) * u64::from(height);
        (MAX_GPU_THREADS * FULL_HD).div_ceil(pixels.max(FULL_HD)) as usize
    });
    (cores - 1).clamp(1, most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gpu_gets_fewer_threads() {
        let full_hd = Some((1920, 1080));
        assert_eq!([1, 2, 16].map(|cores| threads(cores, None)), [1, 1, 15]);
        assert_eq!(
            [1, 2, 4, 16].map(|cores| threads(cores, full_hd)),
            [1, 1, 3, 6]
        );
    }

    #[test]
    fn a_gpu_gets_fewer_threads_for_large_frames() {
        let sizes = [
            (1, 1),
            (1080, 1920),
            (2560, 1440),
            (3840, 2160),
            (7680, 4320),
            (u32::MAX, u32::MAX),
        ];
        assert_eq!(
            sizes.map(|size| threads(16, Some(size))),
            [6, 6, 4, 2, 1, 1]
        );
        assert_eq!(threads(2, Some((3840, 2160))), 1);
    }
}

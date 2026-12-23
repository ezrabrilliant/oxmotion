use std::io;

use oxmotion_core::{Sound, SourceLocation};
use oxmotion_ffmpeg::ProcessError;

use crate::{AssetError, VideoError};

/// Why an `<Audio>` or the sound of a `<Video>` can't be played.
#[derive(Debug, thiserror::Error)]
#[error(
    "{}<{}>: {problem}",
    location.as_ref().map(|l| format!("{l}: ")).unwrap_or_default(),
    if *is_of_video { "Video" } else { "Audio" }
)]
pub struct SoundError {
    /// Where the element was written.
    pub location: Option<SourceLocation>,
    pub is_of_video: bool,
    pub problem: SoundProblem,
}

impl SoundError {
    pub(super) fn new(sound: &Sound, problem: SoundProblem) -> Self {
        SoundError {
            location: sound.source.clone(),
            is_of_video: sound.is_of_video,
            problem,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SoundProblem {
    #[error(transparent)]
    File(#[from] AssetError),

    #[error("there is no sound in {path}")]
    Silent { path: String },

    #[error("can't read the sound of {path}: {message}")]
    Broken { path: String, message: String },

    /// How long a loop is depends on the pictures of the video.
    #[error(transparent)]
    Pictures(#[from] VideoError),

    /// The decoded sound couldn't be written or read again.
    #[error("can't keep the decoded sound in the folder for temporary files: {0}")]
    Storage(#[from] io::Error),

    /// FFmpeg can't run, or the work was cancelled.
    #[error(transparent)]
    Ffmpeg(ProcessError),
}

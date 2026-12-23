use std::io;

use oxmotion_core::SourceLocation;
use oxmotion_ffmpeg::ProcessError;

use crate::AssetError;

/// Why an `<Audio>` can't be played.
#[derive(Debug, thiserror::Error)]
#[error("{}<Audio>: {problem}", location.as_ref().map(|l| format!("{l}: ")).unwrap_or_default())]
pub struct SoundError {
    /// Where the element was written.
    pub location: Option<SourceLocation>,
    pub problem: SoundProblem,
}

#[derive(Debug, thiserror::Error)]
pub enum SoundProblem {
    #[error(transparent)]
    File(#[from] AssetError),

    #[error("there is no sound in {path}")]
    Silent { path: String },

    #[error("can't read the sound of {path}: {message}")]
    Broken { path: String, message: String },

    /// The decoded sound couldn't be written or read again.
    #[error("can't keep the decoded sound in the folder for temporary files: {0}")]
    Storage(#[from] io::Error),

    /// FFmpeg can't run, or the work was cancelled.
    #[error(transparent)]
    Ffmpeg(ProcessError),
}

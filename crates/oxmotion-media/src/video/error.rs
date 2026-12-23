use oxmotion_ffmpeg::FfmpegError;

use crate::AssetError;

/// Why a `<Video>` can't be shown.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VideoError {
    #[error(transparent)]
    File(#[from] AssetError),

    #[error(transparent)]
    Ffmpeg(#[from] FfmpegError),

    #[error("there are no pictures in {path}; use <Audio> if it is a sound")]
    NoPictures { path: String },

    #[error(
        "{path} has pictures of {width}x{height} pixels, which is too large; a video can have 65535 on each side, and 268435456 (16384x16384) in total"
    )]
    TooLarge {
        path: String,
        width: u32,
        height: u32,
    },

    #[error("can't decode {path}: {message}")]
    Broken { path: String, message: String },

    /// Nobody needs the picture any more.
    #[error("cancelled")]
    Cancelled,
}

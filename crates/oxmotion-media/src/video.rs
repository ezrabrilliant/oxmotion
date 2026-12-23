//! The pictures of videos. FFmpeg decodes them, and keeps a bit ahead of what is needed.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use oxmotion_ffmpeg::Ffmpeg;

mod colors;
mod decoder;
mod error;
mod light;
mod picture;
mod runs;
mod videos;

pub(crate) use decoder::input_format;
pub use error::VideoError;
pub use videos::{Prepared, Videos};

/// Times in a file are in millionths of a second.
const SECOND: i64 = 1_000_000;

/// How much too late a picture can come and still be on time. Some files have times in
/// milliseconds, so those of 24 pictures in a second are 0, 42, 83, … instead of 41.67 and 83.33.
const TOLERANCE: i64 = 1000;

/// When the pictures of a file end, in seconds. `path` is for messages.
pub(crate) fn length(
    ffmpeg: &Ffmpeg,
    file: &Path,
    path: &str,
    cancelled: &AtomicBool,
) -> Result<f64, VideoError> {
    let info = decoder::probe(ffmpeg, file, path, cancelled)?;
    let length = decoder::length(ffmpeg, file, path, &info, cancelled)?;
    Ok(length as f64 / SECOND as f64)
}

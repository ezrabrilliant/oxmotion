//! The pictures of videos. FFmpeg decodes them, and keeps a bit ahead of what is needed.

mod colors;
mod decoder;
mod error;
mod light;
mod picture;
mod runs;
mod videos;

pub(crate) use decoder::length;
pub use error::VideoError;
pub use videos::Videos;

/// Times in a file are in millionths of a second.
pub(crate) const SECOND: i64 = 1_000_000;

/// How much too late a picture can come and still be on time. Some files have times in
/// milliseconds, so those of 24 pictures in a second are 0, 42, 83, … instead of 41.67 and 83.33.
const TOLERANCE: i64 = 1000;

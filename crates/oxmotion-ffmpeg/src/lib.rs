//! Finds the FFmpeg program and runs it.

mod find;
mod process;

pub use find::{Ffmpeg, FfmpegError};
pub use process::{Process, ProcessError, file_argument};

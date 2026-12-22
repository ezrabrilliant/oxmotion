//! Encodes frames as H.264 video with the FFmpeg program.

mod encoder;
mod ffmpeg;

pub use encoder::{EncodeError, VideoEncoder, VideoSettings};
pub use ffmpeg::{Ffmpeg, FfmpegError};

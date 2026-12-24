//! Encodes frames as H.264 video, and adds sound to it, with the FFmpeg program.

mod codec;
mod encoder;
mod part;
mod sound;

pub use codec::Encoder;
pub use encoder::{EncodeError, VideoEncoder, VideoSettings};
pub use part::FinishedVideo;
pub use sound::SoundWriter;

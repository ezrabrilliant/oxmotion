//! Turns display lists into pixels. It reads no files and knows nothing about layout.

mod convert;
mod cpu;

use oxmotion_core::{DisplayList, FrameBuffer};

pub use cpu::CpuRasterizer;

/// Draws display lists. A rasterizer keeps memory and glyph outlines between frames, so
/// reuse one for all the frames of a thread.
pub trait Rasterizer {
    /// Draws one frame. Where the list draws nothing, the result is transparent.
    fn render(&mut self, list: &DisplayList) -> Result<FrameBuffer, RasterError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RasterError {
    #[error(
        "a frame of {width}x{height} pixels can't be drawn; each side must be from 1 to {}",
        u16::MAX
    )]
    FrameSize { width: u32, height: u32 },

    #[error("can't draw the text {text:?}: {reason}")]
    Glyphs { text: String, reason: String },
}

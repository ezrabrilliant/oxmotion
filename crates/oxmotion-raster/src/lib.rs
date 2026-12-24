//! Turns display lists into pixels. It reads no files and knows nothing about layout.

mod backdrop;
mod canvas;
mod convert;
mod cpu;
mod gpu;
mod image;
mod painter;
mod shadow;
#[cfg(test)]
mod tests;
mod trim;
mod turns;

use oxmotion_core::{DisplayList, FrameBuffer};

pub use cpu::CpuRasterizer;
pub use gpu::{Driver, Gpu, GpuError, GpuRasterizer};

/// Draws display lists. A rasterizer keeps memory and glyph outlines between frames, so
/// reuse one for all the frames of a thread.
pub trait Rasterizer {
    /// Draws one frame. Where the list draws nothing, the result is transparent.
    ///
    /// An unbalanced list is no error: a `Pop` without a `Push` does nothing, and what is
    /// still open at the end of the list is closed there.
    fn render(&mut self, list: &DisplayList) -> Result<FrameBuffer, RasterError>;
}

/// The longest side of a frame. vello_cpu 0.5 panics when a bitmap is wider than 65408
/// or higher than 65532 pixels, and a filter needs a larger one than the frame.
const MAX_SIDE: u16 = 65_000;

/// The most pixels a frame can have: 16384x16384, which takes 1 GiB.
const MAX_AREA: u64 = 16_384 * 16_384;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RasterError {
    #[error(
        "a frame of {width}x{height} pixels can't be drawn; each side must be from 1 to {}, and the area at most {} pixels (16384x16384)",
        MAX_SIDE,
        MAX_AREA
    )]
    FrameSize { width: u32, height: u32 },

    #[error("can't draw the text {text:?}: {reason}")]
    Glyphs { text: String, reason: String },

    #[error(
        "a frame of {width}x{height} pixels is too large for {gpu}, which can draw at most {largest} pixels on each side"
    )]
    GpuFrameSize {
        width: u32,
        height: u32,
        largest: u32,
        gpu: String,
    },

    /// This `Gpu` can't be used any more. Rendering fewer frames at once needs less memory.
    #[error("{gpu} ran out of memory")]
    GpuMemory { gpu: String },

    /// The GPU couldn't draw the frame. If it was lost, this `Gpu` can't be used any more.
    #[error("{gpu} failed: {reason}")]
    Gpu { gpu: String, reason: String },
}

/// The sides of a frame as vello takes them, if a frame of this size can be drawn.
fn frame_size(width: u32, height: u32) -> Result<(u16, u16), RasterError> {
    let side = |pixels: u32| {
        let pixels = u16::try_from(pixels).ok()?;
        (1..=MAX_SIDE).contains(&pixels).then_some(pixels)
    };
    let fits = u64::from(width) * u64::from(height) <= MAX_AREA;
    match (side(width), side(height)) {
        (Some(width), Some(height)) if fits => Ok((width, height)),
        _ => Err(RasterError::FrameSize { width, height }),
    }
}

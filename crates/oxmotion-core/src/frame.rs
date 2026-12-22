/// The pixels of one frame: premultiplied RGBA, 8 bits per channel, rows top to bottom
/// with no padding between them.
#[derive(Clone, PartialEq, Eq)]
pub struct FrameBuffer {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl FrameBuffer {
    /// A fully transparent frame.
    pub fn new(width: u32, height: u32) -> Self {
        FrameBuffer {
            width,
            height,
            pixels: vec![0; width as usize * height as usize * 4],
        }
    }

    /// The premultiplied `[r, g, b, a]` at `(x, y)`. Panics outside the frame.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        assert!(x < self.width && y < self.height, "({x}, {y}) is outside");
        let start = (y as usize * self.width as usize + x as usize) * 4;
        [0, 1, 2, 3].map(|channel| self.pixels[start + channel])
    }
}

/// Prints the size only: a frame has millions of bytes.
impl std::fmt::Debug for FrameBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FrameBuffer({}x{})", self.width, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pixels_by_position() {
        let mut frame = FrameBuffer::new(3, 2);
        assert_eq!(frame.pixels.len(), 24);
        frame.pixels[4 * (3 + 2)..][..4].copy_from_slice(&[1, 2, 3, 4]);
        assert_eq!(frame.pixel(2, 1), [1, 2, 3, 4]);
        assert_eq!(frame.pixel(0, 0), [0; 4]);
    }
}

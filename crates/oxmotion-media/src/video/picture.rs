use std::sync::{Arc, Mutex, PoisonError, Weak};

use oxmotion_core::Image;

use super::colors::{Colors, Format};

/// A decoded picture, with the colours that it has in its file. That takes less memory than
/// RGBA, and it gets out of FFmpeg faster.
#[derive(Debug)]
pub(super) struct Picture {
    pub(super) format: Format,
    /// Whether black is 0, as the format says.
    pub(super) is_full: bool,
    pub(super) width: u32,
    pub(super) height: u32,
    /// How wide a pixel is, compared with its height.
    pub(super) aspect: f64,
    pub(super) pixels: Vec<u8>,
    /// Several frames can show the same picture at the same time.
    image: Mutex<Weak<Image>>,
}

impl Picture {
    pub(super) fn new(
        (format, is_full): (Format, bool),
        (width, height): (u32, u32),
        aspect: f64,
        pixels: Vec<u8>,
    ) -> Self {
        Picture {
            format,
            is_full,
            width,
            height,
            aspect,
            pixels,
            image: Mutex::default(),
        }
    }

    /// The picture as an image. `name` is that of its file.
    pub(super) fn image(&self, name: &str, colors: Colors) -> Arc<Image> {
        // Others that need it too wait here, and get the same one.
        let mut image = self.image.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(image) = image.upgrade() {
            return image;
        }
        let size = (self.width as usize, self.height as usize);
        let rgba = colors.rgba(self.format, self.is_full, size, &self.pixels);
        // The sizes were checked when it was decoded.
        let new = Image::new(name, self.width as u16, self.height as u16, rgba);
        let new = Arc::new(new);
        *image = Arc::downgrade(&new);
        new
    }

    /// The size at which it has its right shape, in whole pixels as in browsers.
    pub(super) fn size(&self) -> (u32, u32) {
        let width = f64::from(self.width) * self.aspect;
        ((width.round() as u32).max(1), self.height)
    }
}

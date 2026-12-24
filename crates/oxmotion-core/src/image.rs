use std::any::Any;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// A decoded picture, with smaller copies of itself.
///
/// Reading only a few of a large picture's pixels makes it flicker and its lines break, so a
/// rasterizer draws it from the copy that comes closest to the size it needs.
pub struct Image {
    name: String,
    is_opaque: bool,
    /// The picture, and then copies that are half as wide and high as the one before, until a
    /// single pixel is left.
    levels: Vec<Level>,
}

/// An `Image` in one size.
pub struct Level {
    width: u16,
    height: u16,
    /// Premultiplied, 4 bytes for each pixel. Empty once it is prepared.
    pixels: Mutex<Vec<u8>>,
    prepared: OnceLock<Arc<dyn Any + Send + Sync>>,
}

impl Image {
    /// `rgba` has 4 bytes for each pixel and isn't premultiplied. `name` is for messages.
    ///
    /// # Panics
    ///
    /// If the picture has no pixels, or `rgba` isn't as long as its size asks for.
    pub fn new(name: impl Into<String>, width: u16, height: u16, mut rgba: Vec<u8>) -> Self {
        premultiply(&mut rgba);
        Self::premultiplied(name, width, height, rgba)
    }

    /// Like `new`, for pixels that are premultiplied already.
    pub fn premultiplied(
        name: impl Into<String>,
        width: u16,
        height: u16,
        mut rgba: Vec<u8>,
    ) -> Self {
        let pixels = usize::from(width) * usize::from(height);
        assert!(
            pixels > 0 && rgba.len() == pixels * 4,
            "{width}x{height} pixels don't fit {} bytes",
            rgba.len()
        );
        let is_opaque = rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255);
        let mut levels = Vec::new();
        let (mut width, mut height) = (width, height);
        while width > 1 || height > 1 {
            let (half_width, half_height) = (width.div_ceil(2), height.div_ceil(2));
            let half = halved(&rgba, (width, height), (half_width, half_height));
            levels.push(Level::new(
                width,
                height,
                std::mem::replace(&mut rgba, half),
            ));
            (width, height) = (half_width, half_height);
        }
        levels.push(Level::new(width, height, rgba));
        Image {
            name: name.into(),
            is_opaque,
            levels,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn width(&self) -> u16 {
        self.levels[0].width
    }

    pub fn height(&self) -> u16 {
        self.levels[0].height
    }

    /// Whether no pixel is transparent.
    pub fn is_opaque(&self) -> bool {
        self.is_opaque
    }

    /// The picture, and then its copies, each half as wide and high as the one before.
    pub fn levels(&self) -> &[Level] {
        &self.levels
    }

    /// The memory that the pixels of all levels take.
    pub fn bytes(&self) -> usize {
        let pixels = |level: &Level| usize::from(level.width) * usize::from(level.height);
        self.levels.iter().map(pixels).sum::<usize>() * 4
    }
}

impl Level {
    fn new(width: u16, height: u16, pixels: Vec<u8>) -> Self {
        Level {
            width,
            height,
            pixels: Mutex::new(pixels),
            prepared: OnceLock::new(),
        }
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    /// The level in the form that a rasterizer draws from, which is kept. `prepare` makes it
    /// the first time, from premultiplied pixels of 4 bytes each. It takes them over, so that
    /// they aren't in memory twice.
    ///
    /// # Panics
    ///
    /// If it was prepared as another type before.
    pub fn prepared<T: Send + Sync + 'static>(&self, prepare: impl FnOnce(Vec<u8>) -> T) -> Arc<T> {
        let prepared = self.prepared.get_or_init(|| {
            let mut pixels = self.pixels.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::new(prepare(std::mem::take(&mut *pixels)))
        });
        let prepared = Arc::clone(prepared).downcast();
        prepared.unwrap_or_else(|_| panic!("the picture was prepared as another type"))
    }
}

/// Written `"public/photo.jpg" 4000x3000`.
impl fmt::Display for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} {}x{}", self.name, self.width(), self.height())
    }
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Image({self})")
    }
}

fn premultiply(rgba: &mut [u8]) {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha == 255 {
            continue;
        }
        for channel in &mut pixel[..3] {
            *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
}

/// How much of each pixel a halved row or column takes, in 256ths.
struct Share {
    first: usize,
    weights: [u32; 3],
}

/// What each of the `half` pixels covers of a row or column of `whole` ones: two of them, or up
/// to three if their number is odd.
fn shares(whole: u16, half: u16) -> Vec<Share> {
    let (whole, half) = (u32::from(whole), u32::from(half));
    let share = |index: u32| {
        // In units of 1/half of a pixel, so that everything is a whole number.
        let (start, end) = (index * whole, (index + 1) * whole);
        let first = start / half;
        // Rounding where each part ends, not how long it is, makes the sum exact.
        let until = |pixel: u32| {
            let covered = (pixel * half).clamp(start, end) - start;
            (covered * 256 + whole / 2) / whole
        };
        let part = |offset| until(first + offset + 1) - until(first + offset);
        Share {
            first: first as usize,
            weights: [part(0), part(1), part(2)],
        }
    };
    (0..half).map(share).collect()
}

/// The picture in half its size. Each pixel is the average of what it covers.
fn halved(rgba: &[u8], (width, height): (u16, u16), half: (u16, u16)) -> Vec<u8> {
    let (half_width, half_height) = half;
    let row_bytes = usize::from(width) * 4;
    let columns = shares(width, half_width);
    let mut out = Vec::with_capacity(usize::from(half_width) * usize::from(half_height) * 4);
    let mut sums = vec![0u32; row_bytes];
    for share in shares(height, half_height) {
        sums.fill(0);
        for (row, weight) in (share.first..).zip(share.weights) {
            if weight == 0 {
                continue;
            }
            let row = &rgba[row * row_bytes..][..row_bytes];
            for (sum, value) in sums.iter_mut().zip(row) {
                *sum += u32::from(*value) * weight;
            }
        }
        let pixels = sums.as_chunks::<4>().0;
        for share in &columns {
            let mut total = [1 << 15; 4];
            for (pixel, weight) in (share.first..).zip(share.weights) {
                // The last pixel of a row has no next one, and doesn't cover it either.
                let Some(pixel) = pixels.get(pixel) else {
                    break;
                };
                for (total, sum) in total.iter_mut().zip(pixel) {
                    *total += sum * weight;
                }
            }
            out.extend(total.map(|channel| (channel >> 16) as u8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(level: &Level) -> Vec<u8> {
        level.prepared(|pixels| pixels).to_vec()
    }

    fn gray(values: &[u8]) -> Vec<u8> {
        values.iter().flat_map(|v| [*v, *v, *v, 255]).collect()
    }

    #[test]
    fn levels_are_halves_down_to_one_pixel() {
        let image = Image::new("a.png", 5, 2, vec![255; 5 * 2 * 4]);
        let sizes: Vec<_> = image
            .levels()
            .iter()
            .map(|l| (l.width(), l.height()))
            .collect();
        assert_eq!(sizes, [(5, 2), (3, 1), (2, 1), (1, 1)]);
        assert_eq!(image.bytes(), (10 + 3 + 2 + 1) * 4);
        assert_eq!(image.to_string(), "\"a.png\" 5x2");
        assert!(image.is_opaque());
        // Averages of white are exactly white.
        for level in image.levels() {
            assert!(pixels(level).iter().all(|byte| *byte == 255));
        }
    }

    #[test]
    fn a_smaller_copy_is_the_average_of_what_it_covers() {
        let image = Image::new("a.png", 4, 2, gray(&[0, 10, 100, 200, 20, 30, 0, 0]));
        assert_eq!(pixels(&image.levels()[1]), gray(&[15, 75]));
        // Each of the two pixels covers one and a half.
        let image = Image::new("a.png", 3, 1, gray(&[30, 60, 90]));
        assert_eq!(pixels(&image.levels()[1]), gray(&[40, 80]));
        // The three cover 5/3 each: 1 + 2/3, 1/3 + 1 + 1/3 and 2/3 + 1.
        let image = Image::new("a.png", 1, 5, gray(&[0, 0, 150, 0, 0]));
        assert_eq!(pixels(&image.levels()[1]), gray(&[0, 90, 0]));
    }

    #[test]
    fn the_parts_of_a_share_add_up() {
        for whole in (2..200).chain([999, 4001, 65_533, 65_534, 65_535]) {
            let half = u16::div_ceil(whole, 2);
            let mut covered = 0;
            for share in shares(whole, half) {
                assert_eq!(share.weights.iter().sum::<u32>(), 256, "{whole}");
                let last = share.weights.iter().rposition(|w| *w > 0).unwrap();
                covered = share.first + last + 1;
                assert!(covered <= usize::from(whole), "{whole}");
            }
            assert_eq!(covered, usize::from(whole));
        }
    }

    #[test]
    fn transparent_pixels_have_no_colour() {
        let image = Image::new("a.png", 2, 1, vec![200, 100, 0, 128, 255, 0, 0, 0]);
        assert!(!image.is_opaque());
        assert_eq!(pixels(&image.levels()[0]), [100, 50, 0, 128, 0, 0, 0, 0]);
        assert_eq!(pixels(&image.levels()[1]), [50, 25, 0, 64]);
    }

    #[test]
    fn a_level_is_prepared_once() {
        let image = Image::new("a.png", 1, 1, vec![1, 2, 3, 255]);
        let level = &image.levels()[0];
        let first = level.prepared(|pixels| pixels);
        let second = level.prepared(|_| -> Vec<u8> { unreachable!("it is kept") });
        assert!(Arc::ptr_eq(&first, &second));
    }
}

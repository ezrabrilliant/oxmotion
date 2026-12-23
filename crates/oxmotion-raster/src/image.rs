//! Which copies of an image to draw, if it is scaled down.

use std::sync::Arc;

use oxmotion_core::{Image, Level};
use vello_common::kurbo::Affine;
use vello_common::peniko::ImageAlphaType;
use vello_common::pixmap::{PixelMetadata, Pixmap};

/// A copy of an image, and how much of it to draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Part {
    /// Its number in `Image::levels`.
    pub level: usize,
    /// From 0 to 1, in steps of 1/255.
    pub share: f32,
}

/// The one or two copies that an image with this transform is drawn from.
///
/// vello looks at the four pixels around a point. With a copy that is less than 1.2 times too
/// large, nothing is missed. (That is for an image that keeps its shape. If it is squeezed in
/// one direction, some pixels are missed in that one, and it is less sharp in the other.) Up to 1.8 times too large, it is mixed with the next copy, more and
/// more, so that a picture that slowly gets smaller never changes at once. From there on, the
/// next copy alone is sharp enough. `max_side` is the longest side a copy can have.
pub(crate) fn parts(image: &Image, transform: Affine, max_side: f64) -> (Part, Option<Part>) {
    let levels = image.levels();
    let last = levels.len() - 1;
    let fits = |level: &Level| f64::from(level.width().max(level.height())) <= max_side;
    let first = levels.iter().position(fits).unwrap_or(last);
    // How often the image has to be halved to have its size on the screen.
    let halvings = -transform.determinant().abs().log2() / 2.0;
    let whole = |level| Part { level, share: 1.0 };
    if halvings.is_nan() || halvings <= first as f64 {
        return (whole(first), None);
    }
    if halvings >= last as f64 {
        return (whole(last), None);
    }
    let level = halvings as usize;
    let share = ((halvings.fract() - 0.25) / 0.6).clamp(0.0, 1.0);
    // Both shares have to be whole steps. Else an opaque image would be a bit transparent.
    let share = (share * 255.0).round() as f32 / 255.0;
    let next = Part {
        level: level + 1,
        share,
    };
    match share {
        0.0 => (whole(level), None),
        1.0 => (next, None),
        _ => {
            let share = 1.0 - share;
            (Part { level, share }, Some(next))
        }
    }
}

/// From the pixels of a level to those of the image.
pub(crate) fn enlarged(image: &Image, level: &Level) -> Affine {
    let scale = |whole: u16, part: u16| f64::from(whole) / f64::from(part);
    Affine::scale_non_uniform(
        scale(image.width(), level.width()),
        scale(image.height(), level.height()),
    )
}

/// The pixels as vello takes them.
pub(crate) fn pixmap(image: &Image, level: &Level) -> Arc<Pixmap> {
    level.prepared(|pixels| {
        // vello wants the vector's capacity to be a multiple of 4. A box has no spare room.
        let pixels = pixels.into_boxed_slice().into_vec();
        let metadata = PixelMetadata::new(ImageAlphaType::AlphaPremultiplied, !image.is_opaque());
        Pixmap::from_parts(pixels, level.width(), level.height(), metadata)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(scale: f64, max_side: f64) -> (usize, Option<(usize, f32)>) {
        let image = Image::new("a.png", 16, 8, vec![0; 16 * 8 * 4]);
        let transform = Affine::rotate(0.3) * Affine::scale_non_uniform(scale, -scale);
        let (first, second) = parts(&image, transform, max_side);
        let total = first.share + second.map_or(0.0, |part| part.share);
        assert!((total - 1.0).abs() < 1e-6);
        (first.level, second.map(|part| (part.level, part.share)))
    }

    #[test]
    fn the_copy_fits_the_size_on_the_screen() {
        for (scale, level) in [
            (100.0, 0),
            (1.0, 0),
            (0.85, 0),
            (0.55, 1),
            (0.5, 1),
            (0.43, 1),
            (0.25, 2),
            (1.0 / 16.0, 4),
            (1e-9, 4),
            (0.0, 4),
        ] {
            assert_eq!(at(scale, 100.0), (level, None), "{scale}");
        }
        let (level, Some((next, share))) = at(0.7, 100.0) else {
            panic!("there are two")
        };
        assert_eq!((level, next), (0, 1));
        assert!((0.4..0.5).contains(&share), "{share}");
    }

    #[test]
    fn a_zoom_has_no_jumps() {
        let image = Image::new("a.png", 16, 8, vec![0; 16 * 8 * 4]);
        let shares = |scale| {
            let (first, second) = parts(&image, Affine::scale(scale), 100.0);
            let mut shares = [0.0; 5];
            for part in [Some(first), second].into_iter().flatten() {
                shares[part.level] += part.share;
            }
            shares
        };
        let mut last = shares(2.0);
        for step in 1..10_000 {
            let next = shares(2.0 * 0.9995_f64.powi(step));
            for (a, b) in last.iter().zip(&next) {
                // A step of 1/255 is as small as the step between two colours.
                assert!((a - b).abs() < 1.01 / 255.0, "{last:?} to {next:?}");
            }
            last = next;
        }
        assert_eq!(last, [0.0, 0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_level_that_is_too_large_is_left_out() {
        assert_eq!(at(1.0, 16.0), (0, None));
        assert_eq!(at(1.0, 15.0), (1, None));
        assert_eq!(at(0.7, 15.0), (1, None));
        assert_eq!(at(1.0, 0.0), (4, None));
        assert_eq!(at(f64::NAN, 15.0), (1, None));
    }
}

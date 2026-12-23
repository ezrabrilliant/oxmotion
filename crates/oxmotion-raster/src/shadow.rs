//! Blurred rounded rectangles, for box shadows.
//!
//! A blur filter works on every pixel that a shadow covers. But a blurred shape has no fine
//! detail, so a small picture of it can be stretched over the same area, and nobody sees the
//! difference. This calculates that picture directly, without drawing the shape first.

use std::f64::consts::{PI, SQRT_2};
use std::ops::Range;

use oxmotion_core::{Color, RoundedRect, Transform};
use vello_common::kurbo::{Affine, Rect, Vec2};
use vello_common::peniko::color::PremulRgba8;
use vello_common::pixmap::Pixmap;

use crate::convert::{affine, rect};

/// The picture's pixels for each standard deviation.
///
/// Between two pixels, a straight line differs from a blurred edge by at most 0.03 / DETAIL².
/// That is half of 1/255 in each direction.
const DETAIL: f64 = 4.0;

/// How far a blur reaches, in standard deviations. A straight edge has 0.1% left there.
pub(crate) const REACH: f64 = 3.0;

/// From here on, a blurred edge is 0 or 1 for a picture with 8 bits. In standard deviations.
const TAIL: f64 = 4.0;

/// Pictures with more pixels than this get less detail, but at least half of it. Only shadows
/// that fill a frame of 4K or more and have a small blur need so many. Because the deviation
/// is at least 2 pixels, a picture with half the detail has about as many pixels as the frame.
const MAX_AREA: f64 = 4096.0 * 4096.0;

/// The most parts that a round corner is cut into. Only radii of more than 100,000 standard
/// deviations would need more.
const MAX_CUTS: f64 = 4096.0;

/// Pictures of up to this many pixels show the whole shadow, even if a part isn't visible.
const WHOLE: f64 = 256.0 * 256.0;

/// Whether a picture is good for this blur. If the deviation is less than 2 pixels of the
/// frame, the picture would need many more pixels than the frame.
pub(crate) fn is_soft(std_dev: f32, transform: &Transform) -> bool {
    let [a, b, c, d, ..] = transform.0;
    // The transform stretches a circle into an ellipse. This is the short axis of that.
    let scale = ((a + d).hypot(b - c) - (a - d).hypot(b + c)).abs() / 2.0;
    let deviation = f64::from(std_dev);
    // The limits also exclude what is infinite or not a number.
    let is_normal = deviation < 1e9 && scale < 1e9 && affine(transform).is_finite();
    is_normal && deviation * scale >= 2.0
}

/// A blurred shape that a picture can be made of. It doesn't matter where the shape is, so
/// elements that look the same can share one picture.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SoftShadow {
    /// With its corner at 0, 0.
    shape: RoundedRect,
    std_dev: f64,
    /// What the picture shows, in the coordinates of the shape.
    area: Rect,
    /// The size of the picture's pixels in those coordinates.
    step: f64,
}

impl SoftShadow {
    /// The shadow of a shape, and where its corner is. `None` if nothing of the shadow is
    /// inside `visible`. `max_side` is the widest or highest picture that can be drawn.
    pub fn new(
        shape: &RoundedRect,
        std_dev: f32,
        visible: Rect,
        max_side: f64,
    ) -> Option<(Self, Vec2)> {
        let corner = Vec2::new(shape.rect.x, shape.rect.y);
        let visible = visible - corner;
        let size = oxmotion_core::Rect::new(0.0, 0.0, shape.rect.width, shape.rect.height);
        let shape = RoundedRect {
            rect: size,
            ..*shape
        };
        let std_dev = f64::from(std_dev);
        let step = std_dev / DETAIL;
        let reach = std_dev * REACH + step;
        let mut area = rect(&shape).inflate(reach, reach);
        // With a few more pixels around what is visible, for the interpolation at its edge.
        let visible = area.intersect(visible.inflate(std_dev, std_dev));
        // Equal shadows share a picture, so small ones are always made as a whole.
        if visible.is_zero_area() || area.area() > WHOLE * step * step {
            area = visible;
        }
        let is_visible = area.width() > 0.0 && area.height() > 0.0;
        if shape.rect.is_empty() || !corner.is_finite() || !is_visible {
            return None;
        }
        let step = step
            .max((area.area() / MAX_AREA).sqrt().min(step * 2.0))
            .max(area.width().max(area.height()) / (max_side - 1.0));
        let shadow = SoftShadow {
            shape,
            std_dev,
            area,
            step,
        };
        Some((shadow, corner))
    }

    /// The width and height of the picture.
    fn size(&self) -> (usize, usize) {
        let pixels = |length: f64| (length / self.step).ceil() as usize;
        (pixels(self.area.width()), pixels(self.area.height()))
    }

    /// How many pixels the picture has.
    pub fn pixels(&self) -> usize {
        let (columns, rows) = self.size();
        columns * rows
    }

    /// From the pixels of the picture to the coordinates of the shape.
    pub fn transform(&self) -> Affine {
        Affine::translate((self.area.x0, self.area.y0)) * Affine::scale(self.step)
    }

    pub fn picture(&self, color: Color) -> Pixmap {
        let (columns, rows) = self.size();
        let (area, step, std_dev) = (self.area, self.step, self.std_dev);
        let x = |column: usize| area.x0 + (column as f64 + 0.5) * step;
        let y = |row: usize| area.y0 + (row as f64 + 0.5) * step;
        let margin = std_dev * TAIL + step;
        let strips = strips(&self.shape, area.y0 - margin, area.y1 + margin, std_dev);

        // Far enough from the ends of a straight strip, all rows are the same. Only the first of
        // them is calculated.
        let row = |y: f64| ((y - area.y0) / step).clamp(0.0, rows as f64);
        let same = strips
            .iter()
            .map(|strip| row(strip.top + margin) as usize..row(strip.bottom - margin) as usize)
            .max_by_key(Range::len)
            .unwrap_or(0..0);
        let copies = same.start + 1..same.end.max(same.start + 1);
        let line_of = |row: usize| row - row.saturating_sub(same.start).min(copies.len());

        // How much of the shadow's colour each pixel has. Blurring in one direction after the other
        // gives the same as blurring in both at once.
        let mut coverage = vec![0.0_f32; columns * (rows - copies.len())];
        let mut strip_line = vec![0.0; columns];
        for strip in strips {
            for (column, value) in strip_line.iter_mut().enumerate() {
                let x = x(column);
                *value = blurred(x, strip.left, std_dev) - blurred(x, strip.right, std_dev);
            }
            let from = row(strip.top - margin) as usize;
            let to = row(strip.bottom + margin).ceil() as usize;
            for row in (from..to).filter(|row| !copies.contains(row)) {
                let y = y(row);
                let share = below((y - strip.top) / std_dev) - below((y - strip.bottom) / std_dev);
                let pixels = &mut coverage[line_of(row) * columns..][..columns];
                for (pixel, value) in pixels.iter_mut().zip(&strip_line) {
                    *pixel += (share * value) as f32;
                }
            }
        }

        let alpha = f32::from(color.a);
        let [r, g, b] = [color.r, color.g, color.b].map(|c| f32::from(c) * alpha / 255.0);
        let mut picture = Pixmap::new(columns as u16, rows as u16);
        let pixels = picture.data_mut();
        for row in (0..rows).filter(|row| !copies.contains(row)) {
            let line = &coverage[line_of(row) * columns..][..columns];
            for (pixel, coverage) in pixels[row * columns..].iter_mut().zip(line) {
                let part = |full: f32| (full * coverage.min(1.0) + 0.5) as u8;
                *pixel = PremulRgba8 {
                    r: part(r),
                    g: part(g),
                    b: part(b),
                    a: part(alpha),
                };
            }
        }
        for row in copies {
            let first = same.start * columns;
            pixels.copy_within(first..first + columns, row * columns);
        }
        picture
    }
}

/// A part of a shape between two heights, with straight sides.
struct Strip {
    top: f64,
    bottom: f64,
    /// Where the left side is at the top and at the bottom.
    left: (f64, f64),
    right: (f64, f64),
}

/// Cuts the part of a shape between two heights into strips: a tall one where the sides are
/// straight, and thin ones where a corner is round.
fn strips(shape: &RoundedRect, from: f64, to: f64, std_dev: f64) -> Vec<Strip> {
    let r = &shape.rect;
    let (top, bottom) = (r.y.clamp(from, to), r.bottom().clamp(from, to));
    let [tl, tr, br, bl] = shape.radii;
    let mut cuts = vec![top, bottom];
    for (radius, end, down) in [
        (tl, r.y, 1.0),
        (tr, r.y, 1.0),
        (br, r.bottom(), -1.0),
        (bl, r.bottom(), -1.0),
    ] {
        if radius.y <= 0.0 {
            continue;
        }
        // The angle of a point on the ellipse: 0 at the end of the shape, and 90° where the
        // straight side starts.
        let angle = |y: f64| (1.0 - (y - end) * down / radius.y).clamp(0.0, 1.0).acos();
        let (first, last) = if down > 0.0 {
            (angle(top), angle(bottom))
        } else {
            (angle(bottom), angle(top))
        };
        // A straight line then differs from the ellipse by at most 1/256 of the deviation.
        let most = (std_dev / 32.0 / radius.x.max(radius.y)).sqrt();
        let count = ((last - first) / most).ceil().clamp(1.0, MAX_CUTS);
        cuts.extend((0..=count as usize).map(|i| {
            let angle = first + (last - first) * i as f64 / count;
            (end + down * radius.y * (1.0 - angle.cos())).clamp(top, bottom)
        }));
    }
    cuts.sort_by(f64::total_cmp);

    // Corners of the same size are cut at the same heights, but for the last digits.
    let height = std_dev / DETAIL;
    cuts.dedup_by(|next, last| *next != bottom && *next - *last < height * 1e-3);
    let left = |y: f64| {
        let (above, below) = (y - r.y, r.bottom() - y);
        r.x + inset(tl.x, tl.y, above).max(inset(bl.x, bl.y, below))
    };
    let right = |y: f64| {
        let (above, below) = (y - r.y, r.bottom() - y);
        r.right() - inset(tr.x, tr.y, above).max(inset(br.x, br.y, below))
    };
    let mut strips = Vec::new();
    for cut in cuts.windows(2) {
        let (from, to) = (cut[0], cut[1]);
        let middle = (from + to) / 2.0;
        let is_straight = left(middle) == r.x && right(middle) == r.right();
        let count = if is_straight {
            1.0
        } else {
            ((to - from) / height).ceil()
        };
        let y = |i: usize| from + (to - from) * i as f64 / count;
        strips.extend((0..count as usize).map(|i| Strip {
            top: y(i),
            bottom: y(i + 1),
            left: (left(y(i)), left(y(i + 1))),
            right: (right(y(i)), right(y(i + 1))),
        }));
    }
    strips
}

/// How much a corner takes away from a row, at a distance from the end of the shape.
fn inset(radius_x: f64, radius_y: f64, distance: f64) -> f64 {
    if distance >= radius_y {
        return 0.0;
    }
    let y = 1.0 - distance / radius_y;
    radius_x * (1.0 - (1.0 - y * y).max(0.0).sqrt())
}

/// A blurred edge. It goes from 0 to 1 around `edge`, which is a range if the edge is slanted.
fn blurred(at: f64, edge: (f64, f64), std_dev: f64) -> f64 {
    let (from, to) = ((at - edge.0) / std_dev, (at - edge.1) / std_dev);
    if (from - to).abs() < 1e-3 {
        return below((from + to) / 2.0);
    }
    // The mean of `below` between the two, from its integral.
    let integral = |x: f64| match x {
        x if x >= TAIL => x,
        x if x <= -TAIL => 0.0,
        x => {
            let exp = (-x * x / 2.0).exp();
            x * below_with(x, exp) + exp / (2.0 * PI).sqrt()
        }
    };
    (integral(from) - integral(to)) / (from - to)
}

/// The share of a normal distribution below `x`.
///
/// Abramowitz and Stegun, Handbook of Mathematical Functions, 7.1.26. It is off by at most
/// 1e-7.
fn below(x: f64) -> f64 {
    match x {
        x if x >= TAIL => 1.0,
        x if x <= -TAIL => 0.0,
        x => below_with(x, (-x * x / 2.0).exp()),
    }
}

/// `below` where it isn't 0 or 1. `exp` is e^(-x²/2).
fn below_with(x: f64, exp: f64) -> f64 {
    let z = x.abs() / SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * z);
    let polynomial = [
        1.061_405_429,
        -1.453_152_027,
        1.421_413_741,
        -0.284_496_736,
        0.254_829_592,
    ];
    let sum = polynomial.iter().fold(0.0, |sum, factor| sum * t + factor) * t;
    let tail = sum * exp / 2.0;
    if x > 0.0 { 1.0 - tail } else { tail }
}

#[cfg(test)]
pub(crate) mod tests {
    use oxmotion_core::Radius;
    use vello_common::kurbo::Point;

    use super::*;

    fn shape(x: f64, y: f64, width: f64, height: f64, radii: [f64; 4]) -> RoundedRect {
        RoundedRect {
            rect: oxmotion_core::Rect::new(x, y, width, height),
            radii: radii.map(|r| Radius { x: r, y: r }),
        }
    }

    /// The blur of a shape at a point, from 0 to 1, calculated the slow way: from 1000 thin
    /// rows, with a sum for the normal distribution instead of a formula.
    pub(crate) fn exact(shape: &RoundedRect, std_dev: f64, at: Point) -> f64 {
        let density = |x: f64| (-x * x / 2.0).exp() / (2.0 * PI).sqrt();
        let below = |x: f64| {
            let x = x.clamp(-8.0, 8.0);
            let width = x / 100.0;
            let middle = |i: u32| (f64::from(i) + 0.5) * width;
            0.5 + (0..100).map(|i| density(middle(i)) * width).sum::<f64>()
        };
        let r = &shape.rect;
        let [tl, tr, br, bl] = shape.radii;
        let height = r.height / 1000.0;
        let row = |i: u32| {
            let from_top = (f64::from(i) + 0.5) * height;
            let distance = (r.y + from_top - at.y) / std_dev;
            if distance.abs() > 6.0 {
                return 0.0;
            }
            let from_bottom = r.height - from_top;
            let left = inset(tl.x, tl.y, from_top).max(inset(bl.x, bl.y, from_bottom));
            let right = inset(tr.x, tr.y, from_top).max(inset(br.x, br.y, from_bottom));
            let inside =
                below((at.x - r.x - left) / std_dev) - below((at.x - r.right() + right) / std_dev);
            density(distance) * height / std_dev * inside
        };
        (0..1000).map(row).sum()
    }

    #[test]
    fn pictures_are_exact() {
        let everywhere = Rect::new(-1e6, -1e6, 1e6, 1e6);
        for (name, shape, std_dev) in [
            ("a card", shape(0.0, 0.0, 80.0, 60.0, [16.0; 4]), 12.0),
            ("sharp corners", shape(5.0, 7.0, 80.0, 60.0, [0.0; 4]), 7.0),
            ("a circle", shape(0.0, 0.0, 80.0, 80.0, [40.0; 4]), 4.0),
            (
                "different corners",
                shape(0.0, 0.0, 100.0, 60.0, [55.0, 0.0, 30.0, 5.0]),
                6.0,
            ),
            ("a dot", shape(0.0, 0.0, 6.0, 6.0, [3.0; 4]), 20.0),
            // Its rows in the middle are copies.
            ("a tall bar", shape(0.0, 0.0, 10.0, 200.0, [5.0; 4]), 3.0),
        ] {
            let (shadow, corner) = SoftShadow::new(&shape, std_dev, everywhere, 1e4).unwrap();
            let picture = shadow.picture(Color::rgba(255, 0, 51, 255));
            let width = usize::from(picture.width());
            assert_eq!(picture.data().len(), shadow.pixels(), "{name}");
            for (i, pixel) in picture.data().iter().enumerate() {
                // Every pixel takes long, so this checks a few of each row.
                if i % 23 != 0 {
                    continue;
                }
                let center = Point::new((i % width) as f64 + 0.5, (i / width) as f64 + 0.5);
                let at = shadow.transform() * center + corner;
                let blur = exact(&shape, std_dev.into(), at);
                for (part, full) in [(pixel.r, 255.0), (pixel.g, 0.0), (pixel.b, 51.0)] {
                    let error = f64::from(part) - blur * full;
                    // Half of it is rounding.
                    assert!(error.abs() <= 0.8, "{name}: {error} at {center}");
                }
                assert_eq!(pixel.a, pixel.r, "{name}");
            }
        }
    }

    #[test]
    fn pictures_show_what_is_visible_and_are_never_too_large() {
        let huge = shape(-1e6, -1e6, 2e6, 2e6, [1e6; 4]);
        let frame = Rect::new(-707_300.0, -707_300.0, -703_300.0, -705_140.0);
        let (shadow, corner) = SoftShadow::new(&huge, 2.0, frame, 16_384.0).unwrap();
        let (width, height) = shadow.size();
        assert!(width * height <= 4097 * 4097, "{width}x{height}");
        let shown = shadow.area + corner;
        assert!(shown.contains_rect(frame), "{shown:?}");
        // The picture of an 8K frame has more pixels instead of even less detail.
        let frame = Rect::new(-707_300.0, -707_300.0, -699_620.0, -702_980.0);
        let (shadow, _) = SoftShadow::new(&huge, 2.0, frame, 16_384.0).unwrap();
        assert_eq!(shadow.step, 1.0);
        let bar = shape(0.0, 0.0, 1e5, 10.0, [0.0; 4]);
        let everywhere = Rect::new(-1e6, -1e6, 1e6, 1e6);
        let (shadow, _) = SoftShadow::new(&bar, 2.0, everywhere, 1000.0).unwrap();
        assert_eq!(shadow.size().0, 999);
        let picture = shadow.picture(Color::BLACK);
        assert_eq!(usize::from(picture.width()), 999);

        // Far away, empty, and not a place at all.
        for (shape, visible) in [
            (bar, Rect::new(0.0, 100.0, 50.0, 200.0)),
            (shape(0.0, 0.0, 0.0, 10.0, [0.0; 4]), everywhere),
            (shape(f64::NAN, 0.0, 10.0, 10.0, [0.0; 4]), everywhere),
        ] {
            assert_eq!(SoftShadow::new(&shape, 2.0, visible, 1000.0), None);
        }
    }

    #[test]
    fn corners_of_any_size_are_cut_into_a_few_strips() {
        let wide = RoundedRect {
            rect: oxmotion_core::Rect::new(0.0, 0.0, 1e15, 100.0),
            radii: [Radius { x: 5e14, y: 50.0 }; 4],
        };
        let strips = strips(&wide, -10.0, 110.0, 2.0);
        assert!(strips.len() < 20_000, "{}", strips.len());
    }

    #[test]
    fn only_wide_blurs_are_soft() {
        let turned = |x: f64, y: f64| {
            let (sin, cos) = 0.7_f64.sin_cos();
            Transform([cos * x, sin * x, -sin * y, cos * y, 5.0, 6.0])
        };
        for (std_dev, transform, soft) in [
            (2.0, Transform::IDENTITY, true),
            (1.9, Transform::IDENTITY, false),
            (0.0, Transform::IDENTITY, false),
            (-3.0, Transform::IDENTITY, false),
            (1.0, turned(2.01, 2.01), true),
            (1.0, turned(1.99, 9.0), false),
            (1.0, turned(-2.01, 2.01), true),
            (4.0, turned(1.0, 0.49), false),
            (4.0, turned(1.0, 0.51), true),
            (10.0, turned(0.0, 1.0), false),
            (f32::NAN, Transform::IDENTITY, false),
            (f32::INFINITY, Transform::IDENTITY, false),
            (10.0, turned(f64::INFINITY, 1.0), false),
            (10.0, Transform([1.0, 0.0, 0.0, 1.0, f64::NAN, 0.0]), false),
        ] {
            assert_eq!(
                is_soft(std_dev, &transform),
                soft,
                "{std_dev} {transform:?}"
            );
        }
    }
}

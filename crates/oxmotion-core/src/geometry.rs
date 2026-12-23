use std::fmt;

/// A point in frame pixels; `y` grows downwards.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Point { x, y }
    }
}

/// An axis-aligned rectangle.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// What is inside both. It is empty if there is nothing.
    pub fn intersection(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let width = self.right().min(other.right()) - x;
        let height = self.bottom().min(other.bottom()) - y;
        Rect::new(x, y, width.max(0.0), height.max(0.0))
    }

    /// Whether no edge is further than `distance` from the same edge of the other.
    pub fn is_close(&self, other: &Rect, distance: f64) -> bool {
        [
            self.x - other.x,
            self.y - other.y,
            self.right() - other.right(),
            self.bottom() - other.bottom(),
        ]
        .iter()
        .all(|d| d.abs() <= distance)
    }

    /// The rectangle with each edge moved inwards: `[top, right, bottom, left]`.
    /// Negative amounts move the edge outwards. Sizes never go below 0.
    pub fn inset(&self, [top, right, bottom, left]: [f64; 4]) -> Rect {
        Rect {
            x: self.x + left,
            y: self.y + top,
            width: (self.width - left - right).max(0.0),
            height: (self.height - top - bottom).max(0.0),
        }
    }
}

/// `x y WIDTHxHEIGHT`, rounded to 2 decimals.
impl fmt::Display for Rect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [x, y, w, h] = [self.x, self.y, self.width, self.height].map(short);
        write!(f, "{x} {y} {w}x{h}")
    }
}

/// The horizontal and vertical radius of one rounded corner.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Radius {
    pub x: f64,
    pub y: f64,
}

/// A rectangle with rounded corners: `[top-left, top-right, bottom-right, bottom-left]`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RoundedRect {
    pub rect: Rect,
    pub radii: [Radius; 4],
}

impl RoundedRect {
    pub const fn sharp(rect: Rect) -> Self {
        RoundedRect {
            rect,
            radii: [Radius { x: 0.0, y: 0.0 }; 4],
        }
    }

    /// A rectangle with these corners. Radii that don't fit are all scaled down by the same
    /// factor, as in CSS, so very large ones make a pill. A corner with only one radius is
    /// sharp.
    pub fn fitted(rect: Rect, radii: [Radius; 4]) -> Self {
        let [tl, tr, br, bl] = radii;
        let scale = [
            (rect.width, tl.x + tr.x),
            (rect.width, bl.x + br.x),
            (rect.height, tl.y + bl.y),
            (rect.height, tr.y + br.y),
        ]
        .into_iter()
        .filter(|(_, needed)| *needed > 0.0)
        .map(|(size, needed)| size / needed)
        .fold(1.0, f64::min);
        let radii = radii.map(|r| {
            let scaled = Radius {
                x: r.x * scale,
                y: r.y * scale,
            };
            // A corner needs both radii to be round.
            if scaled.x > 0.0 && scaled.y > 0.0 {
                scaled
            } else {
                Radius::default()
            }
        });
        RoundedRect { rect, radii }
    }

    /// The one circular radius all four corners share, if they do.
    fn uniform_radius(&self) -> Option<f64> {
        let first = self.radii[0];
        let same = self.radii.iter().all(|r| *r == first) && first.x == first.y;
        same.then_some(first.x)
    }
}

impl fmt::Display for RoundedRect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.rect)?;
        match self.uniform_radius() {
            Some(0.0) => Ok(()),
            Some(radius) => write!(f, " r={}", short(radius)),
            None => {
                let radii = self.radii.map(|r| format!("{}/{}", short(r.x), short(r.y)));
                write!(f, " r=[{}]", radii.join(" "))
            }
        }
    }
}

/// A 2D affine transform, with the same six numbers as CSS `matrix(a, b, c, d, e, f)`:
/// `x' = a·x + c·y + e` and `y' = b·x + d·y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform(pub [f64; 6]);

/// Written like CSS `matrix()`, with spaces.
impl fmt::Display for Transform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "matrix({})", self.0.map(short).join(" "))
    }
}

impl Transform {
    pub const IDENTITY: Transform = Transform([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub const fn translate(x: f64, y: f64) -> Self {
        Transform([1.0, 0.0, 0.0, 1.0, x, y])
    }

    pub const fn scale(x: f64, y: f64) -> Self {
        Transform([x, 0.0, 0.0, y, 0.0, 0.0])
    }

    /// Clockwise on screen, as in CSS.
    pub fn rotate(radians: f64) -> Self {
        let (sin, cos) = radians.sin_cos();
        Transform([cos, sin, -sin, cos, 0.0, 0.0])
    }

    pub fn skew(x_radians: f64, y_radians: f64) -> Self {
        Transform([1.0, y_radians.tan(), x_radians.tan(), 1.0, 0.0, 0.0])
    }

    /// The transform that applies `inner` first and `self` second, like nested elements
    /// (`parent.then_inner(child)`) and like `a b` in a CSS transform list.
    pub fn then_inner(&self, inner: &Transform) -> Transform {
        let [a, b, c, d, e, f] = self.0;
        let [ia, ib, ic, id, ie, jf] = inner.0;
        Transform([
            a * ia + c * ib,
            b * ia + d * ib,
            a * ic + c * id,
            b * ic + d * id,
            a * ie + c * jf + e,
            b * ie + d * jf + f,
        ])
    }

    /// How much longer a line can get: that of the direction that grows most.
    pub fn largest_scale(&self) -> f64 {
        let [a, b, c, d, ..] = self.0;
        ((a + d).hypot(b - c) + (a - d).hypot(b + c)) / 2.0
    }

    pub fn apply(&self, p: Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        Point::new(a * p.x + c * p.y + e, b * p.x + d * p.y + f)
    }
}

impl Default for Transform {
    fn default() -> Self {
        Transform::IDENTITY
    }
}

/// A number rounded to 2 decimals, without trailing zeros or `-0`, so that text
/// snapshots don't depend on the last bits of a platform's float maths.
pub(crate) fn short(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    format!("{}", if rounded == 0.0 { 0.0 } else { rounded })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Point, x: f64, y: f64) {
        assert!(
            (actual.x - x).abs() < 1e-9 && (actual.y - y).abs() < 1e-9,
            "{actual:?} isn't ({x}, {y})"
        );
    }

    #[test]
    fn then_inner_applies_the_inner_transform_first() {
        let outer = Transform::translate(100.0, 0.0);
        let combined = outer.then_inner(&Transform::scale(2.0, 3.0));
        assert_close(combined.apply(Point::new(10.0, 10.0)), 120.0, 30.0);
    }

    #[test]
    fn an_intersection_is_what_both_have() {
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        let corner = rect.intersection(&Rect::new(6.0, -5.0, 10.0, 8.0));
        assert_eq!(corner, Rect::new(6.0, 0.0, 4.0, 3.0));
        assert!(
            rect.intersection(&Rect::new(20.0, 0.0, 5.0, 5.0))
                .is_empty()
        );
        assert!(rect.is_close(&Rect::new(0.1, 0.0, 9.9, 10.0), 0.11));
        assert!(!rect.is_close(&Rect::new(0.0, 0.0, 10.0, 10.2), 0.11));
    }

    #[test]
    fn rotate_turns_clockwise_on_screen() {
        let quarter = Transform::rotate(std::f64::consts::FRAC_PI_2);
        // Pointing right becomes pointing down, because y grows downwards.
        assert_close(quarter.apply(Point::new(1.0, 0.0)), 0.0, 1.0);
    }

    #[test]
    fn the_largest_scale_is_that_of_the_longest_direction() {
        let scaled = Transform::scale(2.0, -3.0);
        let turned = Transform::rotate(0.7).then_inner(&scaled);
        let both = turned.then_inner(&Transform::rotate(1.1));
        for transform in [scaled, turned, both] {
            assert!((transform.largest_scale() - 3.0).abs() < 1e-12);
        }
        assert_eq!(Transform::IDENTITY.largest_scale(), 1.0);
        // skewX(45deg) stretches a diagonal by the golden ratio.
        let skewed = Transform::skew(std::f64::consts::FRAC_PI_4, 0.0);
        assert!((skewed.largest_scale() - std::f64::consts::GOLDEN_RATIO).abs() < 1e-9);
    }

    #[test]
    fn inset_moves_each_edge_and_never_goes_negative() {
        let rect = Rect::new(10.0, 20.0, 100.0, 50.0);
        assert_eq!(
            rect.inset([1.0, 2.0, 3.0, 4.0]),
            Rect::new(14.0, 21.0, 94.0, 46.0)
        );
        assert_eq!(rect.inset([-5.0; 4]), Rect::new(5.0, 15.0, 110.0, 60.0));
        assert!(rect.inset([30.0; 4]).is_empty());
    }

    #[test]
    fn displays_rounded_and_without_negative_zero() {
        let mut shape = RoundedRect::sharp(Rect::new(-0.001, 1.005, 33.3333, 4.0));
        assert_eq!(shape.to_string(), "0 1 33.33x4");
        shape.radii = [Radius { x: 8.0, y: 8.0 }; 4];
        assert_eq!(shape.to_string(), "0 1 33.33x4 r=8");
        shape.radii[1] = Radius { x: 2.0, y: 4.0 };
        assert_eq!(shape.to_string(), "0 1 33.33x4 r=[8/8 2/4 8/8 8/8]");
    }
}

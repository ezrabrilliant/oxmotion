//! Leaves out what is far away from the frame.
//!
//! An element that is zoomed in a lot can be millions of pixels large. vello works with 32-bit
//! numbers, which have steps of more than a pixel there, and it cuts a curve into more lines
//! the larger the curve is: at some point, more than fit into memory.

use std::borrow::Cow;

use vello_common::kurbo::{
    Affine, BezPath, CubicBez, ParamCurve, PathEl, PathSeg, Point, QuadBez, Rect,
};

/// How far outside of the frame outlines are left alone, in pixels.
const FAR: f64 = 65_536.0;

/// A path that has the same inside as `path` within `frame`, and stays close to it. `frame` is
/// in pixels; `transform` leads there from the coordinates of the path.
pub(crate) fn trim(path: &BezPath, transform: Affine, frame: Rect) -> Cow<'_, BezPath> {
    trim_at(path, transform, frame, FAR)
}

fn trim_at(path: &BezPath, transform: Affine, frame: Rect, far: f64) -> Cow<'_, BezPath> {
    let band = frame.inflate(far, far);
    // The box around the curves' control points has the curves in it.
    let points = path.elements().iter().flat_map(points);
    let mut inside = true;
    let mut finite = true;
    for point in points.map(|point| transform * point) {
        inside &= band.contains(point);
        finite &= point.is_finite();
    }
    if inside {
        return Cow::Borrowed(path);
    }
    let back = transform.inverse();
    if !finite || !back.is_finite() {
        // Either it is flat and has no inside, or nobody can tell where it is.
        return Cow::Owned(BezPath::new());
    }
    let mut trimmed = Trimmed {
        path: BezPath::new(),
        frame,
        band,
    };
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    for element in path.elements() {
        match transform * *element {
            PathEl::MoveTo(to) => {
                trimmed.close(last, start);
                trimmed.path.push(PathEl::MoveTo(clamp(to, band)));
                (start, last) = (to, to);
            }
            PathEl::LineTo(to) => {
                trimmed.line(last, to);
                last = to;
            }
            PathEl::QuadTo(a, to) => {
                trimmed.curve(PathSeg::Quad(QuadBez::new(last, a, to)));
                last = to;
            }
            PathEl::CurveTo(a, b, to) => {
                trimmed.curve(PathSeg::Cubic(CubicBez::new(last, a, b, to)));
                last = to;
            }
            PathEl::ClosePath => {
                trimmed.close(last, start);
                trimmed.path.push(PathEl::ClosePath);
                last = start;
            }
        }
    }
    trimmed.close(last, start);
    trimmed.path.apply_affine(back);
    Cow::Owned(trimmed.path)
}

/// The points of an element: those it goes through, and those that shape its curve.
fn points(element: &PathEl) -> impl Iterator<Item = Point> + use<> {
    let points = match *element {
        PathEl::MoveTo(to) | PathEl::LineTo(to) => [Some(to), None, None],
        PathEl::QuadTo(a, to) => [Some(a), Some(to), None],
        PathEl::CurveTo(a, b, to) => [Some(a), Some(b), Some(to)],
        PathEl::ClosePath => [None; 3],
    };
    points.into_iter().flatten()
}

struct Trimmed {
    path: BezPath,
    frame: Rect,
    band: Rect,
}

impl Trimmed {
    /// Ends a line where it started, because an open one is filled as if it was closed.
    fn close(&mut self, last: Point, start: Point) {
        if last != start {
            self.line(last, start);
        }
    }

    /// Adds a line. What is outside of the band is moved to its edge.
    ///
    /// Moving every point to the nearest one of the band never takes a line across the frame,
    /// so the frame is on the same side of it as before. The result is made of straight lines
    /// again, with corners where the line crosses one of the band's four sides.
    fn line(&mut self, from: Point, to: Point) {
        let crossing = |side: f64, from: f64, to: f64| {
            let t = (side - from) / (to - from);
            (t > 0.0 && t < 1.0).then_some(t)
        };
        let mut corners = [
            crossing(self.band.x0, from.x, to.x),
            crossing(self.band.x1, from.x, to.x),
            crossing(self.band.y0, from.y, to.y),
            crossing(self.band.y1, from.y, to.y),
        ];
        corners.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        for t in corners.into_iter().flatten() {
            let corner = clamp(from.lerp(to, t), self.band);
            self.path.push(PathEl::LineTo(corner));
        }
        self.path.push(PathEl::LineTo(clamp(to, self.band)));
    }

    /// Adds a curve. Those parts of it that can't be in the frame become lines.
    fn curve(&mut self, curve: PathSeg) {
        // Its control points are around it, and around everything between it and the line.
        let hull = points(&curve.as_path_el())
            .fold(Rect::from_points(curve.start(), curve.end()), |hull, p| {
                hull.union_pt(p)
            });
        if hull.x1 < self.frame.x0
            || hull.x0 > self.frame.x1
            || hull.y1 < self.frame.y0
            || hull.y0 > self.frame.y1
        {
            self.line(curve.start(), curve.end());
        } else if self.band.contains_rect(hull) {
            self.path.push(curve.as_path_el());
        } else {
            let (first, second) = curve.subdivide();
            self.curve(first);
            self.curve(second);
        }
    }
}

fn clamp(point: Point, band: Rect) -> Point {
    Point::new(
        point.x.clamp(band.x0, band.x1),
        point.y.clamp(band.y0, band.y1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use vello_common::kurbo::{Circle, Shape};

    const FRAME: Rect = Rect::new(0.0, 0.0, 40.0, 40.0);

    /// Points in the frame. They aren't on an edge of any of the paths here.
    fn places() -> impl Iterator<Item = Point> {
        let steps = || (0..14).map(|i| f64::from(i) * 2.9 + 0.123_456);
        steps().flat_map(move |x| steps().map(move |y| Point::new(x, y + 0.007 * x)))
    }

    /// Whether both paths go around each place in the frame as often.
    fn check(path: &BezPath, transform: Affine, far: f64) -> BezPath {
        let trimmed = trim_at(path, transform, FRAME, far).into_owned();
        let (before, after) = (transform * path, transform * &trimmed);
        // An open path is filled as if it was closed, and `winding` needs it closed.
        let mut closed = BezPath::new();
        for element in before.elements() {
            if matches!(element, PathEl::MoveTo(_)) && !closed.elements().is_empty() {
                closed.push(PathEl::ClosePath);
            }
            closed.push(*element);
        }
        closed.push(PathEl::ClosePath);
        for place in places() {
            assert_eq!(
                after.winding(place),
                closed.winding(place),
                "{place:?} in {} after {}",
                before.to_svg(),
                after.to_svg()
            );
        }
        trimmed
    }

    #[test]
    fn a_path_near_the_frame_stays_what_it_is() {
        let path = Circle::new((20.0, 20.0), 300.0).to_path(0.1);
        let scale = |by| trim(&path, Affine::scale(by), FRAME);
        assert!(matches!(scale(200.0), Cow::Borrowed(_)));
        assert!(matches!(scale(300.0), Cow::Owned(_)));
    }

    #[test]
    fn the_frame_shows_the_same() {
        // Numbers without a pattern that are the same in every run.
        let mut state = 7_u32;
        let mut number = |max: u32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from((state >> 8) % (2 * max)) - f64::from(max)
        };
        for i in 0..400 {
            let max = [60, 200, 2_000, 1_000_000][i % 4];
            let mut path = BezPath::new();
            for _ in 0..2 {
                let mut point = || Point::new(number(max), number(max));
                path.move_to(point());
                path.line_to(point());
                path.quad_to(point(), point());
                path.curve_to(point(), point(), point());
                path.line_to(point());
                if i % 3 == 0 {
                    path.close_path();
                }
            }
            let transform =
                Affine::rotate(f64::from(i as u32)) * Affine::scale_non_uniform(0.5, 1.5);
            let trimmed = check(&path, transform, 50.0);
            let band = FRAME.inflate(50.001, 50.001);
            for element in (transform * &trimmed).elements() {
                assert!(points(element).all(|p| band.contains(p)), "{element:?}");
            }
        }
    }

    #[test]
    fn enormous_curves_become_small_ones() {
        let circle = Circle::new((1e9, 20.0), 1e9).to_path(0.1);
        for scale in [1.0, 1e3, 1e6] {
            // The left end of the circle is at x = 0 of the frame.
            let transform = Affine::translate((10.0, 0.0)) * Affine::scale(scale);
            let trimmed = transform * trim(&circle, transform, FRAME).into_owned();
            assert!(trimmed.elements().len() < 200, "{scale}: {trimmed:?}");
            assert_eq!(trimmed.winding(Point::new(9.0, 20.0)), 0, "{scale}");
            assert_ne!(trimmed.winding(Point::new(11.0, 20.0)), 0, "{scale}");
        }
    }

    #[test]
    fn what_has_no_inside_is_empty() {
        let circle = Circle::new((0.0, 0.0), 1e9).to_path(0.1);
        for transform in [
            Affine::new([1.0, 1.0, 1.0, 1.0, 0.0, 0.0]),
            Affine::scale(f64::MAX),
            Affine::scale(f64::NAN),
        ] {
            let trimmed = trim(&circle, transform, FRAME);
            assert!(trimmed.elements().is_empty(), "{transform:?}");
        }
    }
}

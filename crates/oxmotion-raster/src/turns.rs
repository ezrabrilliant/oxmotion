//! Closes the holes that strokes get in tight turns.
//!
//! kurbo makes the shape of a stroke from one outline on each side of the line. If the line turns
//! so tightly that half its width reaches beyond the centre of the turn, the outline on the
//! inside runs backwards there:
//!
//! ```text
//!        outside              The area between the line and the outside counts as +1, that
//!     ____________            between the line and the centre too. What is beyond the centre
//!    /    line    \           counts as -1. Where that lies on the other side of the same
//!   /   ________   \          turn, which counts as +1, the sum is 0: a hole.
//!      \   \/   /
//!       \  /\  /  centre
//!        \/  \/
//!        beyond
//! ```
//!
//! All of it should be drawn. Adding the area beyond the centre twice makes it count as +1.

use std::f64::consts::FRAC_PI_2;

use vello_common::kurbo::{BezPath, CubicBez, Join, ParamCurve, PathEl, Point, Stroke, Vec2, dash};

/// How often a curve is cut in half at most to find its turns.
const MAX_DEPTH: u32 = 16;

/// The areas to add to what kurbo makes of this stroke. Empty for most.
pub(crate) fn beyond_turns(path: &BezPath, stroke: &Stroke, tolerance: f64) -> BezPath {
    let half = stroke.width / 2.0;
    let mut turns = Turns {
        half,
        // An arc of this angle is as far from its chord as the tolerance allows.
        step: (2.0 * (1.0 - tolerance / half).clamp(-1.0, 1.0).acos()).max(1e-3),
        // As in kurbo: a corner that is flatter than this has no join.
        flat: tolerance / half,
        miter_limit: (stroke.join == Join::Miter).then_some(stroke.miter_limit),
        grid: (tolerance / 1024.0).log2().floor().exp2(),
        areas: BezPath::new(),
    };
    let elements = path.iter();
    if stroke.dash_pattern.is_empty() {
        turns.follow(elements);
    } else {
        turns.follow(dash(elements, stroke.dash_offset, &stroke.dash_pattern));
    }
    turns.areas
}

struct Turns {
    /// Half the width of the stroke.
    half: f64,
    /// The largest angle that one area covers.
    step: f64,
    flat: f64,
    /// If corners are mitered.
    miter_limit: Option<f64>,
    /// The corners of the areas are at multiples of this. vello 0.5 can draw a few wrong pixels
    /// next to a line that is almost upright, but off by one step of a 32-bit number.
    grid: f64,
    areas: BezPath,
}

/// One end of a line or curve.
#[derive(Clone, Copy)]
struct End {
    /// Its direction, with a length of 1.
    direction: Vec2,
    /// How long the whole line or curve is, roughly.
    length: f64,
}

impl Turns {
    fn follow(&mut self, elements: impl Iterator<Item = PathEl>) {
        let (mut start, mut last) = (Point::ZERO, Point::ZERO);
        // The start of the subpath, and the end of what was drawn last.
        let mut ends: Option<(End, End)> = None;
        for element in elements {
            let curve = match element {
                PathEl::MoveTo(to) => {
                    (start, last) = (to, to);
                    ends = None;
                    continue;
                }
                PathEl::LineTo(to) => CubicBez::new(last, last, to, to),
                PathEl::QuadTo(a, to) => {
                    let third = |p: Point| p.lerp(a, 2.0 / 3.0);
                    CubicBez::new(last, third(last), third(to), to)
                }
                PathEl::CurveTo(a, b, to) => CubicBez::new(last, a, b, to),
                PathEl::ClosePath => CubicBez::new(last, last, start, start),
            };
            last = curve.p3;
            if let Some((first, end)) = self.curve(curve, ends.map(|(_, end)| end)) {
                ends = Some((ends.map_or(first, |(first, _)| first), end));
            }
            if element == PathEl::ClosePath
                && let Some((first, end)) = ends.take()
            {
                self.corner(start, end, first);
            }
        }
    }

    /// Adds what is beyond the turns of a curve, and of the corner between it and what comes
    /// before. Gives its ends, unless it is only a point.
    fn curve(&mut self, curve: CubicBez, before: Option<End>) -> Option<(End, End)> {
        let sides = Sides::new(&curve)?;
        let end = |direction| End {
            direction,
            length: sides.length,
        };
        let ends = (end(sides.first), end(sides.last));
        if let Some(before) = before {
            self.corner(curve.p0, before, ends.0);
        }
        self.bend(curve, sides, MAX_DEPTH);
        Some(ends)
    }

    fn bend(&mut self, curve: CubicBez, sides: Sides, depth: u32) {
        // In something this short, the direction is only a matter of rounding.
        let is_point = sides.length < self.flat * self.half / 16.0;
        if sides.turn > self.step && depth > 0 && !is_point {
            let (a, b) = curve.subdivide();
            if let (Some(sides_a), Some(sides_b)) = (Sides::new(&a), Sides::new(&b)) {
                self.bend(a, sides_a, depth - 1);
                self.bend(b, sides_b, depth - 1);
                return;
            }
        }
        // Once, it makes up for the -1.
        self.turn((curve.p0, sides.first), (curve.p3, sides.last), 2);
    }

    /// On the inside of a corner, kurbo's outline goes straight from one line to the next. If
    /// one of them is too short to be there, what it cuts off counts as -1.
    fn corner(&mut self, at: Point, before: End, after: End) {
        let (a, b) = (before.direction, after.direction);
        let angle = a.cross(b).atan2(a.dot(b)).abs();
        let reach = self.half * angle.min(FRAC_PI_2).sin();
        if before.length.min(after.length) >= reach {
            return;
        }
        // Next to a miter, it goes through the corner.
        let is_flat = a.dot(b) > 0.0 && a.cross(b).abs() < self.flat;
        let is_sharp = |limit: f64| 2.0 >= (1.0 + a.dot(b)) * limit * limit;
        if !is_flat && !self.miter_limit.is_none_or(is_sharp) {
            return;
        }
        self.turn((at, a), (at, b), 1);
    }

    /// Adds what is beyond the centre of a turn, from one point and direction to another.
    fn turn(&mut self, from: (Point, Vec2), to: (Point, Vec2), times: usize) {
        let angle = from.1.cross(to.1).atan2(from.1.dot(to.1));
        if angle.is_nan() || angle.abs() < 1e-9 {
            return;
        }
        // To the inside of the turn, as far as the stroke goes.
        let reach = self.half * angle.signum();
        let inwards = |direction: Vec2| direction.turn_90() * reach;
        let steps = (angle.abs() / self.step).ceil();
        let mut last = from;
        for step in 1..=steps as usize {
            let t = step as f64 / steps;
            let next = if t < 1.0 {
                let (sin, cos) = (angle * t).sin_cos();
                let direction = from.1 * cos + from.1.turn_90() * sin;
                (from.0.lerp(to.0, t), direction)
            } else {
                to
            };
            let (a, b) = (inwards(last.1), inwards(next.1));
            let forwards = last.1 + next.1;
            let (end_a, end_b) = (last.0 + a, next.0 + b);
            if (end_b - end_a).dot(forwards) < 0.0 {
                // Where the sides of this step meet.
                let share = (next.0 - last.0).dot(forwards) / (a - b).dot(forwards);
                let centre = (last.0 + a * share).midpoint(next.0 + b * share);
                for _ in 0..times {
                    self.add([centre, end_a, end_b]);
                }
            }
            last = next;
        }
    }

    /// Adds a triangle that counts as +1.
    fn add(&mut self, corners: [Point; 3]) {
        let on_grid = |x: f64| (x / self.grid).round() * self.grid;
        let [a, b, c] = corners.map(|p| Point::new(on_grid(p.x), on_grid(p.y)));
        let (b, c) = if (b - a).cross(c - a) > 0.0 {
            (b, c)
        } else {
            (c, b)
        };
        self.areas.move_to(a);
        self.areas.line_to(b);
        self.areas.line_to(c);
        self.areas.close_path();
    }
}

/// The lines between the control points of a curve. Its direction is always between theirs.
struct Sides {
    /// The directions at both ends.
    first: Vec2,
    last: Vec2,
    /// How far the lines turn, in any direction.
    turn: f64,
    length: f64,
}

impl Sides {
    /// `None` if the curve is only a point.
    fn new(curve: &CubicBez) -> Option<Self> {
        let sides = [
            curve.p1 - curve.p0,
            curve.p2 - curve.p1,
            curve.p3 - curve.p2,
        ];
        let mut sides = sides.into_iter().filter(|side| side.hypot2() > 0.0);
        let first = sides.next()?;
        let mut found = Sides {
            first: first.normalize(),
            last: first,
            turn: 0.0,
            length: first.hypot(),
        };
        for side in sides {
            let last = found.last;
            found.turn += last.cross(side).atan2(last.dot(side)).abs();
            found.length += side.hypot();
            found.last = side;
        }
        found.last = found.last.normalize();
        Some(found)
    }
}

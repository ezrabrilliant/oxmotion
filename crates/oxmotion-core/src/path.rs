use std::fmt::{self, Write as _};
use std::sync::Arc;

use kurbo::{BezPath, Cap, Join, PathEl, Point, Stroke};

use crate::geometry::short;

/// Which areas count as inside, where the lines of a path cross or overlap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum FillRule {
    /// Everything that the path goes around, unless it goes around once in each direction.
    #[default]
    NonZero,
    /// What it takes an odd number of crossings to get out of, so every second area.
    EvenOdd,
}

/// The inside of an outline of lines and curves. Copies share the outline.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub outline: Arc<BezPath>,
    pub rule: FillRule,
}

/// `path(M0 0 L10 0 L10 10 Z)`, with `evenodd` in front if that is the rule.
impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.rule == FillRule::EvenOdd {
            write!(f, "evenodd ")?;
        }
        write!(f, "path({})", outline_text(&self.outline))
    }
}

/// The path in SVG's notation, with rounded numbers.
pub(crate) fn outline_text(outline: &BezPath) -> String {
    let mut out = String::new();
    for element in outline {
        if !out.is_empty() {
            out.push(' ');
        }
        let (letter, points): (char, &[Point]) = match &element {
            PathEl::MoveTo(to) => ('M', &[*to]),
            PathEl::LineTo(to) => ('L', &[*to]),
            PathEl::QuadTo(a, to) => ('Q', &[*a, *to]),
            PathEl::CurveTo(a, b, to) => ('C', &[*a, *b, *to]),
            PathEl::ClosePath => ('Z', &[]),
        };
        out.push(letter);
        for (i, point) in points.iter().enumerate() {
            let separator = if i == 0 { "" } else { " " };
            let _ = write!(out, "{separator}{} {}", short(point.x), short(point.y));
        }
    }
    out
}

/// `width=2 cap=round join=bevel dashes=[5 3] from 1`. What SVG does by default isn't said.
pub(crate) fn stroke_text(stroke: &Stroke) -> String {
    let mut out = format!("width={}", short(stroke.width));
    match stroke.start_cap {
        Cap::Butt => {}
        Cap::Round => out.push_str(" cap=round"),
        Cap::Square => out.push_str(" cap=square"),
    }
    match stroke.join {
        Join::Miter if stroke.miter_limit == 4.0 => {}
        Join::Miter => {
            let _ = write!(out, " miter-limit={}", short(stroke.miter_limit));
        }
        Join::Round => out.push_str(" join=round"),
        Join::Bevel => out.push_str(" join=bevel"),
    }
    if !stroke.dash_pattern.is_empty() {
        let pattern: Vec<String> = stroke.dash_pattern.iter().map(|d| short(*d)).collect();
        let _ = write!(out, " dashes=[{}]", pattern.join(" "));
        if stroke.dash_offset != 0.0 {
            let _ = write!(out, " from {}", short(stroke.dash_offset));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_strokes_have_a_short_text_form() {
        let mut outline = BezPath::from_svg("M0 0 L10.123 0 Q1 2 3 4 C1 2 3 4 5 6 Z").unwrap();
        let mut path = Path {
            outline: Arc::new(outline.clone()),
            rule: FillRule::NonZero,
        };
        let expected = "path(M0 0 L10.12 0 Q1 2 3 4 C1 2 3 4 5 6 Z)";
        assert_eq!(path.to_string(), expected);
        path.rule = FillRule::EvenOdd;
        assert_eq!(path.to_string(), format!("evenodd {expected}"));
        outline.truncate(0);
        assert_eq!(outline_text(&outline), "");

        let plain = Stroke::new(2.0).with_join(Join::Miter).with_caps(Cap::Butt);
        assert_eq!(stroke_text(&plain), "width=2");
        let limited = plain.clone().with_miter_limit(1.5);
        assert_eq!(stroke_text(&limited), "width=2 miter-limit=1.5");
        let dashed = Stroke::new(0.5).with_dashes(1.0, [5.0, 3.0]);
        assert_eq!(
            stroke_text(&dashed),
            "width=0.5 cap=round join=round dashes=[5 3] from 1"
        );
    }
}

//! Outlines in the notation of SVG: the `d` of a `<Path>`, and `path("…")` in a style.

use std::sync::{Arc, OnceLock};

use kurbo::{BezPath, ParamCurveArclen, PathEl, Point, Rect, Shape, segments};
use svgtypes::{Error, PathParser, PathSegment, SimplePathSegment, SimplifyingPathParser};

use crate::css::MAX_NUMBER;

/// An outline as it was written.
#[derive(Debug)]
pub(crate) struct Outline {
    /// What could be read. Like in SVG, that is everything before the first mistake.
    pub(crate) path: Arc<BezPath>,
    /// What is wrong with the rest.
    pub(crate) problem: Option<String>,
    bounds: OnceLock<Rect>,
    lengths: OnceLock<Lengths>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Lengths {
    pub(crate) total: f64,
    /// Of the longest of the lines that the outline consists of.
    pub(crate) longest: f64,
}

impl Outline {
    pub(crate) fn read(text: &str) -> Self {
        let mut path = BezPath::new();
        let mut problem = None;
        // The parser below turns an arc into curves, the more the larger it is. A radius such
        // as 1e39 would use up the memory before anything could be said about it.
        let mut written = PathParser::from(text).map_while(Result::ok);
        let text = if written.any(|segment| has_huge_number(&segment)) {
            problem = Some(TOO_LARGE.to_string());
            ""
        } else {
            text
        };
        for segment in SimplifyingPathParser::from(text) {
            match segment.map(element) {
                Ok(element) if is_usual(&element) => path.push(element),
                Ok(_) => problem = Some(TOO_LARGE.to_string()),
                Err(error) => problem = Some(explain(text, &error)),
            }
            if problem.is_some() {
                break;
            }
        }
        Outline {
            path: Arc::new(path),
            problem,
            bounds: OnceLock::new(),
            lengths: OnceLock::new(),
        }
    }

    /// The smallest rectangle around the outline.
    pub(crate) fn bounds(&self) -> Rect {
        *self.bounds.get_or_init(|| self.path.bounding_box())
    }

    pub(crate) fn lengths(&self) -> Lengths {
        *self.lengths.get_or_init(|| {
            let bounds = self.bounds();
            let accuracy = (bounds.width() + bounds.height()) * 1e-7;
            let elements = self.path.elements();
            let starts = (0..elements.len())
                .filter(|i| matches!(elements[*i], PathEl::MoveTo(_)))
                .collect::<Vec<usize>>();
            let ends = starts.iter().skip(1).copied().chain([elements.len()]);
            let lengths = starts.iter().zip(ends).map(|(start, end)| {
                segments(elements[*start..end].iter().copied())
                    .map(|segment| segment.arclen(accuracy))
                    .sum::<f64>()
            });
            lengths.fold(
                Lengths {
                    total: 0.0,
                    longest: 0.0,
                },
                |all, length| Lengths {
                    total: all.total + length,
                    longest: all.longest.max(length),
                },
            )
        })
    }
}

const TOO_LARGE: &str = "a number is too large";

fn has_huge_number(segment: &PathSegment) -> bool {
    let numbers: &[f64] = match segment {
        PathSegment::MoveTo { x, y, .. }
        | PathSegment::LineTo { x, y, .. }
        | PathSegment::SmoothQuadratic { x, y, .. } => &[*x, *y],
        PathSegment::HorizontalLineTo { x, .. } => &[*x],
        PathSegment::VerticalLineTo { y, .. } => &[*y],
        PathSegment::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x,
            y,
            ..
        } => &[*x1, *y1, *x2, *y2, *x, *y],
        PathSegment::SmoothCurveTo { x2, y2, x, y, .. } => &[*x2, *y2, *x, *y],
        PathSegment::Quadratic { x1, y1, x, y, .. } => &[*x1, *y1, *x, *y],
        PathSegment::EllipticalArc { rx, ry, x, y, .. } => &[*rx, *ry, *x, *y],
        PathSegment::ClosePath { .. } => &[],
    };
    numbers.iter().any(|number| number.abs() > MAX_NUMBER)
}

fn element(segment: SimplePathSegment) -> PathEl {
    match segment {
        SimplePathSegment::MoveTo { x, y } => PathEl::MoveTo((x, y).into()),
        SimplePathSegment::LineTo { x, y } => PathEl::LineTo((x, y).into()),
        SimplePathSegment::Quadratic { x1, y1, x, y } => {
            PathEl::QuadTo((x1, y1).into(), (x, y).into())
        }
        SimplePathSegment::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x,
            y,
        } => PathEl::CurveTo((x1, y1).into(), (x2, y2).into(), (x, y).into()),
        SimplePathSegment::ClosePath => PathEl::ClosePath,
    }
}

/// Whether every number of the element is one that the painter can work with.
fn is_usual(element: &PathEl) -> bool {
    let points: &[Point] = match element {
        PathEl::MoveTo(to) | PathEl::LineTo(to) => &[*to],
        PathEl::QuadTo(a, to) => &[*a, *to],
        PathEl::CurveTo(a, b, to) => &[*a, *b, *to],
        PathEl::ClosePath => &[],
    };
    points
        .iter()
        .all(|p| p.x.abs() <= MAX_NUMBER && p.y.abs() <= MAX_NUMBER)
}

/// What is wrong in `text`, and where.
fn explain(text: &str, error: &Error) -> String {
    let position = match error {
        Error::UnexpectedData(position)
        | Error::InvalidNumber(position)
        | Error::InvalidChar(_, position)
        | Error::InvalidString(_, position) => *position,
        Error::UnexpectedEndOfStream | Error::InvalidValue | Error::InvalidIdent => usize::MAX,
    };
    // Positions count characters from 1.
    let rest = text.char_indices().nth(position - 1);
    let Some((start, _)) = rest else {
        return "a number is missing at the end".to_string();
    };
    if start == 0 {
        return "an outline starts with M, as in \"M0 0 L10 10\"".to_string();
    }
    let word: String = text[start..].chars().take(12).collect();
    format!("can't read {word:?} (character {position})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_command_of_svg() {
        let outline =
            Outline::read("m10 10 h20 v20 l-5,5 q1 1 2 0 t2 0 c1 1 2 2 3 3 s1 1 2 2 z l1 1");
        assert_eq!(outline.problem, None);
        assert_eq!(
            outline.path.to_svg(),
            "M10,10 L30,10 L30,30 L25,35 Q26,36 27,35 Q28,34 29,35 \
             C30,36 31,37 32,38 C33,39 33,39 34,40 Z M10,10 L11,11"
        );
        // A half circle.
        let arc = Outline::read("M0 0 A5 5 0 0 1 10 0");
        assert_eq!(arc.bounds().height().round(), 5.0);
        assert!((arc.lengths().total - 5.0 * std::f64::consts::PI).abs() < 0.01);
        assert_eq!(Outline::read("").problem, None);
    }

    #[test]
    fn what_comes_before_a_mistake_is_kept() {
        let read = |text| {
            let outline = Outline::read(text);
            (outline.path.to_svg(), outline.problem.unwrap_or_default())
        };
        for (text, kept, problem) in [
            (
                "M0 0 L1 2 X3 4 L5 6",
                "M0,0 L1,2",
                "can't read \"X3 4 L5 6\" (character 11)",
            ),
            (
                "M0 0 L1 2 L5",
                "M0,0 L1,2",
                "a number is missing at the end",
            ),
            (
                "M0 0 L1 2 L5 é6 7 8 9 10 11",
                "M0,0 L1,2",
                "can't read \"é6 7 8 9 10 \" (character 14)",
            ),
            (
                "10 10 L 3 4",
                "",
                "an outline starts with M, as in \"M0 0 L10 10\"",
            ),
            (
                "M0 0 L1e9 0 l1 0",
                "M0,0 L1000000000,0",
                "a number is too large",
            ),
            // This would become billions of curves.
            (
                "M0 0 L1 2 A1e60 1e60 0 0 0 1e60 0",
                "",
                "a number is too large",
            ),
        ] {
            assert_eq!(
                read(text),
                (kept.to_string(), problem.to_string()),
                "{text}"
            );
        }
    }

    #[test]
    fn knows_its_size_and_how_long_its_lines_are() {
        let outline = Outline::read("M10 10 h30 v40 z M100 0 v5");
        assert_eq!(outline.bounds(), Rect::new(10.0, 0.0, 100.0, 50.0));
        let lengths = outline.lengths();
        assert_eq!((lengths.total, lengths.longest), (125.0, 120.0));
        let nothing = Outline::read("M3 4");
        assert_eq!(nothing.lengths().total, 0.0);
        assert_eq!(nothing.bounds(), Rect::ZERO);
    }
}

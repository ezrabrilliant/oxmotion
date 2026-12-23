//! `stroke-dasharray`: which parts of a line are drawn.

use kurbo::{BezPath, ParamCurveArclen, PathEl, Shape, Stroke, segments};

/// The most dashes that a path can have. Each one is a shape of its own, so a pattern of tiny
/// ones could take minutes to draw.
const MAX_DASHES: f64 = 10_000.0;

/// The part of a path's length that nobody can see: 0.1 pixels of a path of 1000.
const INVISIBLE: f64 = 1e-4;

/// How long the lines of an outline are.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Lengths {
    pub total: f64,
    /// Of the longest of the lines that the outline consists of.
    pub longest: f64,
}

impl Lengths {
    pub fn of(outline: &BezPath) -> Self {
        let bounds = outline.bounding_box();
        let accuracy = (bounds.width() + bounds.height()) * 1e-7;
        let elements = outline.elements();
        let starts = (0..elements.len())
            .filter(|i| matches!(elements[*i], PathEl::MoveTo(_)))
            .collect::<Vec<usize>>();
        let ends = starts.iter().skip(1).copied().chain([elements.len()]);
        let lengths = starts.iter().zip(ends).map(|(start, end)| {
            segments(elements[*start..end].iter().copied())
                .map(|segment| segment.arclen(accuracy))
                .sum::<f64>()
        });
        lengths.fold(Lengths::default(), |all, length| Lengths {
            total: all.total + length,
            longest: all.longest.max(length),
        })
    }
}

/// What is left of a line with dashes.
#[derive(Debug, Clone, PartialEq)]
pub enum Dashed {
    /// No gap touches it.
    Solid,
    /// No dash touches it.
    Nothing,
    /// It has to be cut into pieces.
    Pieces(Stroke),
    /// Like `Pieces`, but there would be this many.
    TooMany(f64),
}

/// Applies a pattern of dashes and gaps to `stroke`. `lengths` are those of the path.
///
/// A line without a gap isn't just faster to draw: the ends of a closed path are joined, and
/// don't show two caps. And a path that isn't drawn yet, as at the start of an animation, has
/// no dot from a round cap at its start.
pub fn dashed(stroke: Stroke, pattern: &[f64], offset: f64, lengths: Lengths) -> Dashed {
    // As in SVG, a list with an odd number of values is repeated.
    let repeats = 1 + pattern.len() % 2;
    let period = pattern.iter().sum::<f64>() * repeats as f64;
    if period <= 0.0 || lengths.longest <= 0.0 {
        return Dashed::Solid;
    }
    let pieces = lengths.total / period * (pattern.len() * repeats) as f64 / 2.0;
    if pieces > MAX_DASHES {
        return Dashed::TooMany(pieces);
    }
    let invisible = lengths.longest * INVISIBLE;
    let mut start = offset.rem_euclid(period);
    let mut before = 0.0;
    let parts = pattern.iter().cycle().enumerate();
    // The dash or gap that the path starts in. The last one ends the list, and after it, the
    // first one comes again.
    for (index, length) in parts.take(pattern.len() * repeats + 1) {
        let left = length - start;
        // A dash that is over at once isn't there, unless it is a dot on purpose.
        let is_over = left <= invisible && *length > invisible;
        if left < 0.0 || is_over || (left == 0.0 && index % 2 == 1) {
            start = (start - length).max(0.0);
            before += length;
            continue;
        }
        if left >= lengths.longest - invisible {
            return if index % 2 == 0 {
                Dashed::Solid
            } else {
                Dashed::Nothing
            };
        }
        break;
    }
    Dashed::Pieces(stroke.with_dashes(before + start, pattern))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(pattern: &[f64], offset: f64, longest: f64) -> &'static str {
        let lengths = Lengths {
            total: 2.0 * longest,
            longest,
        };
        match dashed(Stroke::new(1.0), pattern, offset, lengths) {
            Dashed::Solid => "solid",
            Dashed::Nothing => "nothing",
            Dashed::Pieces(_) => "pieces",
            Dashed::TooMany(_) => "too many",
        }
    }

    #[test]
    fn a_line_that_is_drawn_from_start_to_end_has_no_leftovers() {
        // strokeDasharray={100} strokeDashoffset={100 * (1 - progress)}
        for (progress, expected) in [
            (0.0, "nothing"),
            (1e-9, "nothing"),
            (0.001, "pieces"),
            (0.5, "pieces"),
            (0.999, "pieces"),
            (1.0 - 1e-9, "solid"),
            (1.0, "solid"),
        ] {
            let offset = 100.0 * (1.0 - progress);
            assert_eq!(kind(&[100.0], offset, 100.0), expected, "{progress}");
            // The other way round: from the end to the start.
            assert_eq!(kind(&[100.0], -offset, 100.0), expected, "-{progress}");
        }
    }

    #[test]
    fn dashes_that_nothing_interrupts_are_a_solid_line() {
        assert_eq!(kind(&[], 0.0, 100.0), "solid");
        assert_eq!(kind(&[0.0, 0.0], 0.0, 100.0), "solid");
        assert_eq!(kind(&[150.0, 10.0], 0.0, 100.0), "solid");
        assert_eq!(kind(&[150.0, 10.0], 50.0, 100.0), "solid");
        assert_eq!(kind(&[150.0, 10.0], 51.0, 100.0), "pieces");
        assert_eq!(kind(&[10.0, 150.0], 10.0, 100.0), "nothing");
        assert_eq!(kind(&[10.0, 150.0], 70.0, 100.0), "pieces");
        // The third value is a gap the second time: 5 on, 200 off, 5 on, 5 off, 200 on, 5 off.
        assert_eq!(kind(&[5.0, 200.0, 5.0], 5.0, 100.0), "nothing");
        assert_eq!(kind(&[5.0, 200.0, 5.0], 215.0, 100.0), "solid");
    }

    #[test]
    fn dots_are_dashes_without_a_length() {
        assert_eq!(kind(&[0.0, 10.0], 0.0, 100.0), "pieces");
        // One dot at the start.
        assert_eq!(kind(&[0.0, 1000.0], 0.0, 100.0), "pieces");
        assert_eq!(kind(&[0.0, 1000.0], 500.0, 100.0), "nothing");
        // A path without a length is a dot itself.
        assert_eq!(kind(&[1.0, 1.0], 0.0, 0.0), "solid");
    }

    #[test]
    fn there_is_a_limit() {
        assert_eq!(kind(&[0.01], 0.0, 100.0), "pieces");
        assert_eq!(kind(&[0.009], 0.0, 100.0), "too many");
    }
}

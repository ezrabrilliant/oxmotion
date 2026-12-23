//! `<clipPath>`: what hides everything outside of some shapes.

use std::sync::Arc;

use oxmotion_core::kurbo::{Affine, BezPath, PathEl, Shape as _};
use oxmotion_core::{FillRule, Layer, Path, Rect, Shape, Transform};
use usvg::{ClipPath, Group, Node};

use super::reader::{Reader, around, contains, is_straight, outline, rule, transform};

impl Reader<'_> {
    /// Clips what was added from `start` on, which is inside of `bounds`. Returns what is left
    /// of `bounds`, unless that is nothing.
    pub(super) fn clip(
        &mut self,
        clip: &ClipPath,
        outer: &Transform,
        start: usize,
        mut bounds: Rect,
    ) -> Option<Rect> {
        if let Some(clip) = clip.clip_path() {
            bounds = self.clip(clip, outer, start, bounds)?;
        }
        let mut shapes = Shapes::default();
        shapes.add(clip.root(), &transform(clip.transform()));
        let shape = match <[Path; 1]>::try_from(shapes.shapes) {
            Ok([shape]) => {
                // Both have to be true: being inside of the shape and of its own clip.
                for (clip, transform) in shapes.clips {
                    bounds = self.clip(clip, &outer.then_inner(&transform), start, bounds)?;
                }
                shape
            }
            Err(several) => {
                let is_clipped = !shapes.clips.is_empty();
                if is_clipped
                    || several
                        .iter()
                        .any(|s| s.rule == FillRule::EvenOdd && has_holes(s))
                {
                    self.problem(
                        "contains a clip path with several complicated shapes, which may look wrong",
                    );
                }
                all(&several)
            }
        };
        self.clip_to(shape, outer, start, bounds)
    }

    /// Like `clip`, with one shape.
    pub(super) fn clip_to(
        &mut self,
        shape: Path,
        outer: &Transform,
        start: usize,
        bounds: Rect,
    ) -> Option<Rect> {
        let area = shape.outline.bounding_box();
        let area = Rect::new(area.x0, area.y0, area.width(), area.height());
        let area = around(outer, &area);
        // Most programs clip the whole drawing to its edges. Nobody would see that, except that
        // the edges of a shape that ends there would get thinner.
        if is_rect(&shape.outline) && is_straight(outer) && contains(&area, &bounds) {
            return Some(bounds);
        }
        let visible = bounds.intersection(&area);
        if visible.is_empty() {
            self.items.truncate(start);
            return None;
        }
        self.wrap(start, Layer::Clip(Shape::Path(shape)), *outer);
        Some(visible)
    }
}

/// The shapes in a clip path. What is inside of one of them stays visible.
#[derive(Default)]
struct Shapes<'a> {
    shapes: Vec<Path>,
    /// Clip paths that the shapes have themselves.
    clips: Vec<(&'a ClipPath, Transform)>,
}

impl<'a> Shapes<'a> {
    fn add(&mut self, group: &'a Group, outer: &Transform) {
        let transform = outer.then_inner(&transform(group.transform()));
        if let Some(clip) = group.clip_path() {
            self.clips.push((clip, transform));
        }
        for child in group.children() {
            match child {
                Node::Group(group) => self.add(group, &transform),
                Node::Path(path) if path.is_visible() => {
                    let mut outline = outline(path.data());
                    outline.apply_affine(Affine::new(transform.0));
                    self.shapes.push(Path {
                        outline: Arc::new(outline),
                        rule: path.fill().map(|f| rule(f.rule())).unwrap_or_default(),
                    });
                }
                _ => {}
            }
        }
    }
}

/// One shape with everything that is inside of one of these.
///
/// All of them go around in the same direction. Otherwise, places inside of two of them would
/// count as outside.
fn all(shapes: &[Path]) -> Path {
    let mut outline = BezPath::new();
    for shape in shapes {
        if shape.outline.area() < 0.0 {
            outline.extend(shape.outline.reverse_subpaths());
        } else {
            outline.extend(shape.outline.iter());
        }
    }
    Path {
        outline: Arc::new(outline),
        rule: FillRule::NonZero,
    }
}

fn has_holes(shape: &Path) -> bool {
    let starts = shape.outline.iter();
    starts.filter(|e| matches!(e, PathEl::MoveTo(_))).count() > 1
}

/// Whether this is a rectangle with horizontal and vertical sides.
fn is_rect(outline: &BezPath) -> bool {
    let mut corners = Vec::with_capacity(5);
    for element in outline {
        match element {
            PathEl::MoveTo(to) if corners.is_empty() => corners.push(to),
            PathEl::LineTo(to) => corners.push(to),
            PathEl::ClosePath => {}
            _ => return false,
        }
    }
    if corners.len() == 5 && corners[4] == corners[0] {
        corners.pop();
    }
    let [a, b, c, d] = corners[..] else {
        return false;
    };
    (a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x)
        || (a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y)
}

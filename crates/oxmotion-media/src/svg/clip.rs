//! `<clipPath>`: what hides everything outside of some shapes.

use std::sync::Arc;

use oxmotion_core::kurbo::{self, Affine, BezPath, PathEl, Point, Shape as _};
use oxmotion_core::{
    BlendMode, Color, DisplayItem, FillRule, Layer, Paint, Path, Rect, Shape, Transform,
};
use usvg::{ClipPath, Group, Node};

use super::reader::{
    Reader, around, contains, group_layer, is_straight, outline, rule, transform, union, wrap,
};

impl Reader<'_> {
    /// Clips what was added from `start` on, which is inside of `bounds`. Returns what is left
    /// of `bounds`, unless that is nothing, and whether that needs a group.
    pub(super) fn clip(
        &mut self,
        clip: &ClipPath,
        outer: &Transform,
        start: usize,
        mut bounds: Rect,
    ) -> Option<(Rect, bool)> {
        let mut needs_group = false;
        if let Some(clip) = clip.clip_path() {
            (bounds, needs_group) = self.clip(clip, outer, start, bounds)?;
        }
        let mut shapes = Shapes::default();
        shapes.add(clip.root(), &transform(clip.transform()));
        let points = shapes.shapes.iter().map(|s| s.outline.elements().len());
        self.count(shapes.shapes.len(), points.sum());
        if let [shape] = &shapes.shapes[..] {
            // Both have to be true: being inside of the shape and of its own clip.
            for (clip, transform) in &shapes.clips {
                let transform = outer.then_inner(transform);
                let (inside, is_group) = self.clip(clip, &transform, start, bounds)?;
                (bounds, needs_group) = (inside, needs_group || is_group);
            }
            let bounds = self.clip_to(shape.clone(), outer, start, bounds)?;
            return Some((bounds, needs_group));
        }
        if shapes.clips.is_empty() && can_be_one(&shapes.shapes) {
            let bounds = self.clip_to(all(&shapes.shapes), outer, start, bounds)?;
            return Some((bounds, needs_group));
        }

        // The places inside of any of the shapes, each by its own rule and in its own clip.
        let items = std::mem::take(&mut self.items);
        let visible =
            self.clipped_shapes(clip.root(), &outer.then_inner(&transform(clip.transform())));
        let mut mask = std::mem::replace(&mut self.items, items);
        let bounds = visible.map(|visible| bounds.intersection(&visible));
        let Some(bounds) = bounds.filter(|bounds| !bounds.is_empty()) else {
            self.items.truncate(start);
            return None;
        };
        wrap(&mut mask, 0, Layer::Mask, Transform::IDENTITY);
        self.items.append(&mut mask);
        Some((bounds, true))
    }

    /// Adds what a clip path leaves visible as white shapes, and returns where they are.
    fn clipped_shapes(&mut self, group: &Group, outer: &Transform) -> Option<Rect> {
        let transform = outer.then_inner(&transform(group.transform()));
        let start = self.items.len();
        let mut bounds = None;
        for child in group.children() {
            let child = match child {
                Node::Group(group) => self.clipped_shapes(group, &transform),
                Node::Path(path) if path.is_visible() => {
                    let outline = outline(path.data());
                    let area = outline.bounding_box();
                    self.items.push(DisplayItem::Fill {
                        shape: Shape::Path(Path {
                            outline: Arc::new(outline),
                            rule: path.fill().map(|f| rule(f.rule())).unwrap_or_default(),
                        }),
                        paint: Paint::Solid(Color::rgba(255, 255, 255, 255)),
                        transform,
                    });
                    let area = Rect::new(area.x0, area.y0, area.width(), area.height());
                    Some(around(&transform, &area))
                }
                _ => None,
            };
            bounds = union(bounds, child);
        }
        let mut bounds = bounds?;
        if let Some(clip) = group.clip_path() {
            let needs_group;
            (bounds, needs_group) = self.clip(clip, &transform, start, bounds)?;
            if needs_group {
                let layer = group_layer(1.0, BlendMode::Normal);
                self.wrap(start, layer, Transform::IDENTITY);
            }
        }
        Some(bounds)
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

/// Whether `all` can put these into one shape.
fn can_be_one(shapes: &[Path]) -> bool {
    if shapes.iter().any(|shape| shape.rule != FillRule::NonZero) {
        return false;
    }
    if shapes.iter().all(|shape| turns_one_way(&shape.outline)) {
        return true;
    }
    // Then they must not overlap. Few have more shapes than that.
    let bounds: Vec<_> = shapes.iter().map(|s| s.outline.bounding_box()).collect();
    let overlaps = |(index, a): (usize, &kurbo::Rect)| {
        bounds[index + 1..]
            .iter()
            .any(|b| a.intersect(*b).area() > 0.0)
    };
    bounds.len() <= 100 && !bounds.iter().enumerate().any(overlaps)
}

/// Whether an outline goes around everything inside of it in the same direction.
fn turns_one_way(outline: &BezPath) -> bool {
    let mut points: Vec<Point> = Vec::new();
    for element in outline {
        match element {
            PathEl::MoveTo(to) if points.is_empty() => points.push(to),
            PathEl::MoveTo(_) => return false,
            PathEl::LineTo(to) => points.push(to),
            PathEl::QuadTo(a, to) => points.extend([a, to]),
            PathEl::CurveTo(a, b, to) => points.extend([a, b, to]),
            PathEl::ClosePath => {}
        }
    }
    let count = points.len();
    let sides = (0..count).map(|n| points[(n + 1) % count] - points[n]);
    let sides: Vec<_> = sides.filter(|side| side.hypot2() > 0.0).collect();
    let count = sides.len();
    let turns = (0..count).map(|n| sides[n].cross(sides[(n + 1) % count]));
    let (mut left, mut right) = (false, false);
    for turn in turns {
        left |= turn < 0.0;
        right |= turn > 0.0;
    }
    !(left && right)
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

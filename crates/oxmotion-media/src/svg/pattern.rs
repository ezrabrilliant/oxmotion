//! `<pattern>`: a drawing that repeats in all directions.

use std::sync::Arc;

use oxmotion_core::kurbo::{self, BezPath, PathEl, Point, Shape as _};
use oxmotion_core::{
    BlendMode, Color, DisplayItem, FillRule, Layer, Paint, Path, Rect, RoundedRect, Shape,
    Transform,
};

use super::paint::faded;
use super::reader::{ROUNDING, Reader, around, contains, group_layer, outlined, rect, wrap};

/// How exact a curve is that a repeat cuts, in relation to the size of the pattern.
const TOLERANCE: f64 = 1e-4;

/// What one repeat consists of. They don't overlap, so what the first part draws in all of them
/// can come before the second part.
enum Part {
    /// Shapes of one colour.
    Solid(Path, Color),
    /// Anything else.
    Items(Vec<DisplayItem>),
}

/// The repeats that touch a shape, by their numbers.
struct Repeats {
    columns: (f64, f64),
    rows: (f64, f64),
}

impl Repeats {
    fn count(&self) -> f64 {
        (self.columns.1 - self.columns.0) * (self.rows.1 - self.rows.0)
    }

    /// Where they are, if the first one is at this place.
    fn places(&self, area: Rect) -> impl Iterator<Item = (f64, f64)> {
        let numbers = |range: (f64, f64)| (range.0 as i64..range.1 as i64).map(|n| n as f64);
        let columns = numbers(self.columns);
        numbers(self.rows).flat_map(move |row| {
            let y = area.y + row * area.height;
            columns
                .clone()
                .map(move |column| (area.x + column * area.width, y))
        })
    }
}

impl Reader<'_> {
    /// Fills a shape with the repeats of a pattern.
    pub(super) fn pattern(
        &mut self,
        pattern: &usvg::Pattern,
        shape: Path,
        opacity: f32,
        transform: &Transform,
    ) {
        let to_shape = super::reader::transform(pattern.transform());
        let to_pattern = Transform(kurbo::Affine::new(to_shape.0).inverse().as_coeffs());
        let (tile, bounds) = self.part(pattern.root(), &Transform::IDENTITY);
        let Some(bounds) = bounds else {
            return;
        };
        // Its content starts at the corner of the first repeat.
        let area = rect(pattern.rect().to_rect());
        let content = Rect::new(0.0, 0.0, area.width, area.height);
        let is_cut = !contains(&content, &bounds);

        let filled = shape.outline.bounding_box();
        let filled = Rect::new(filled.x0, filled.y0, filled.width(), filled.height());
        let filled = around(&to_pattern, &filled);
        // The first and last repeat that touch the shape.
        let first = |edge: f64, size: f64| (edge / size + ROUNDING).floor();
        let last = |edge: f64, size: f64| (edge / size - ROUNDING).ceil();
        let repeats = Repeats {
            columns: (
                first(filled.x - area.x, area.width),
                last(filled.right() - area.x, area.width),
            ),
            rows: (
                first(filled.y - area.y, area.height),
                last(filled.bottom() - area.y, area.height),
            ),
        };
        let parts = parts(tile, is_cut.then_some(content));
        let points: usize = parts.iter().map(points).sum();
        let items: usize = parts.iter().map(items).sum();
        let bytes = points * size_of::<PathEl>() + items * size_of::<DisplayItem>();
        // Other shapes need something, too.
        let bytes = repeats.count() * bytes as f64;
        if bytes.is_nan() || bytes > self.left() as f64 / 4.0 {
            self.problem("contains a pattern with too many repeats, which isn't drawn");
            return;
        }
        let count = repeats.count() as usize;
        self.count(items * count + 4, points * count);

        let start = self.items.len();
        let to_drawing = transform.then_inner(&to_shape);
        // One solid part can have the opacity itself, which is faster to draw.
        let is_single = matches!(parts[..], [Part::Solid(..)]);
        for part in &parts {
            match part {
                Part::Solid(path, color) => {
                    let mut all = BezPath::with_capacity(count * path.outline.elements().len());
                    for place in repeats.places(area) {
                        let offset = kurbo::Affine::translate(place);
                        all.extend(path.outline.iter().map(|element| offset * element));
                    }
                    let color = if is_single {
                        faded(*color, opacity)
                    } else {
                        *color
                    };
                    self.items.push(DisplayItem::Fill {
                        shape: Shape::Path(Path {
                            outline: Arc::new(all),
                            rule: path.rule,
                        }),
                        paint: Paint::Solid(color),
                        transform: to_drawing,
                    });
                }
                Part::Items(part) => {
                    for (x, y) in repeats.places(area) {
                        let place = to_drawing.then_inner(&Transform::translate(x, y));
                        let items = part.iter().map(|item| item.inside(&place));
                        self.items.extend(items);
                    }
                }
            }
        }
        self.wrap(start, Layer::Clip(Shape::Path(shape)), *transform);
        if opacity < 1.0 && !is_single {
            let layer = group_layer(opacity, BlendMode::Normal);
            self.wrap(start, layer, Transform::IDENTITY);
        }
    }
}

fn points(part: &Part) -> usize {
    match part {
        Part::Solid(path, _) => path.outline.elements().len(),
        Part::Items(_) => 0,
    }
}

fn items(part: &Part) -> usize {
    match part {
        Part::Solid(..) => 0,
        Part::Items(items) => items.len(),
    }
}

/// Splits a repeat into its parts. If it is larger than `cut`, only what is inside of that
/// stays.
fn parts(tile: Vec<DisplayItem>, cut: Option<Rect>) -> Vec<Part> {
    // What blends has to be drawn in its order.
    if super::reader::blends(&tile) {
        return vec![Part::Items(clipped(tile, cut))];
    }
    let mut parts = Vec::new();
    let mut open = Vec::new();
    let mut depth = 0;
    for item in tile {
        match &item {
            DisplayItem::Push { .. } => depth += 1,
            DisplayItem::Pop => depth -= 1,
            _ if depth == 0 => {
                if let Some((path, color)) = solid(&item) {
                    let path = match cut {
                        Some(area) => inside(&path, area),
                        None => path,
                    };
                    parts.push(Part::Solid(path, color));
                    continue;
                }
            }
            _ => {}
        }
        open.push(item);
        if depth == 0 {
            parts.push(Part::Items(clipped(std::mem::take(&mut open), cut)));
        }
    }
    parts
}

fn clipped(mut items: Vec<DisplayItem>, area: Option<Rect>) -> Vec<DisplayItem> {
    if let Some(area) = area {
        let layer = Layer::Clip(Shape::Rounded(RoundedRect::sharp(area)));
        wrap(&mut items, 0, layer, Transform::IDENTITY);
    }
    items
}

/// A shape or line of one colour as a shape in the coordinates of the pattern.
///
/// The repeats of such a shape become one shape. As shapes of their own, their smooth edges
/// would let some of the background through, and a pattern would look like a grid.
fn solid(item: &DisplayItem) -> Option<(Path, Color)> {
    let (path, color, transform) = match item {
        DisplayItem::Fill {
            shape: Shape::Path(path),
            paint: Paint::Solid(color),
            transform,
        } => (path.clone(), *color, transform),
        DisplayItem::Stroke {
            outline,
            stroke,
            paint: Paint::Solid(color),
            transform,
        } => {
            let path = Path {
                outline: Arc::new(outlined(outline, stroke)),
                rule: FillRule::NonZero,
            };
            (path, *color, transform)
        }
        _ => return None,
    };
    if *transform == Transform::IDENTITY {
        return Some((path, color));
    }
    let mut outline = BezPath::clone(&path.outline);
    outline.apply_affine(kurbo::Affine::new(transform.0));
    let path = Path {
        outline: Arc::new(outline),
        rule: path.rule,
    };
    Some((path, color))
}

/// What of a shape is inside of a rectangle at (0, 0).
///
/// It is cut at one edge after the other. Where it leaves and comes back, that adds lines along
/// the edge, back and forth, which have no effect on what is filled.
fn inside(path: &Path, area: Rect) -> Path {
    let bounds = path.outline.bounding_box();
    let bounds = Rect::new(bounds.x0, bounds.y0, bounds.width(), bounds.height());
    if contains(&area, &bounds) {
        return path.clone();
    }
    // Straight lines are enough, as nobody sees the difference.
    let mut lines: Vec<Vec<Point>> = Vec::new();
    let tolerance = (area.width + area.height) * TOLERANCE;
    kurbo::flatten(path.outline.iter(), tolerance, |element| match element {
        PathEl::MoveTo(to) => lines.push(vec![to]),
        PathEl::LineTo(to) => lines.last_mut().expect("it starts with a move").push(to),
        _ => {}
    });
    let mut outline = BezPath::new();
    for mut line in lines {
        // One edge after the other: how far a point is inside of it.
        let edges: [&dyn Fn(Point) -> f64; 4] = [&|p| p.x, &|p| area.width - p.x, &|p| p.y, &|p| {
            area.height - p.y
        }];
        for edge in edges {
            line = cut(&line, edge);
        }
        let mut points = line.into_iter();
        if let Some(first) = points.next() {
            outline.move_to(first);
            points.for_each(|point| outline.line_to(point));
            outline.close_path();
        }
    }
    Path {
        outline: Arc::new(outline),
        rule: path.rule,
    }
}

/// The part of a closed line on the side of an edge where `inside` isn't negative.
fn cut(line: &[Point], inside: impl Fn(Point) -> f64) -> Vec<Point> {
    let mut out = Vec::with_capacity(line.len() + 2);
    let Some(mut from) = line.last().copied() else {
        return out;
    };
    for &to in line {
        let (a, b) = (inside(from), inside(to));
        if (a < 0.0) != (b < 0.0) {
            out.push(from.lerp(to, a / (a - b)));
        }
        if b >= 0.0 {
            out.push(to);
        }
        from = to;
    }
    out
}

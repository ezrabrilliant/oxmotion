//! Turns what an SVG file consists of into drawing commands.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use oxmotion_core::kurbo::{self, BezPath};
use oxmotion_core::{
    BlendMode, Color, Dashed, DisplayItem, Drawing, FillRule, ImagePaint, Layer, Lengths, Paint,
    Path, Rect, RoundedRect, Shape, Transform, dashed,
};
use usvg::roxmltree::Document;
use usvg::tiny_skia_path::PathSegment;
use usvg::{ImageHrefResolver, ImageKind, Node, Resolvers, Tree};

use super::paint::{gradient, with_opacity};
use crate::decode::decode;

/// The largest number in a drawing. The painter can't work with much larger ones.
pub(super) const MAX_NUMBER: f64 = 1e9;

/// The most items that the repeats of one pattern can consist of.
const MAX_PATTERN_ITEMS: f64 = 20_000.0;

/// What counts as the same place, in relation to the size of the drawing or pattern.
const ROUNDING: f64 = 1e-4;

/// Reads the drawing in an SVG document from the file `path`.
pub(super) fn read(path: &str, document: &Document<'_>) -> Result<Drawing, String> {
    let options = usvg::Options::default();
    let missing = Mutex::new(BTreeSet::new());
    let resolvers = Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: ImageHrefResolver::default_data_resolver(),
            // As in browsers, an SVG file that is used as a picture is a file on its own.
            resolve_string: Box::new(|href, _, _| {
                let mut missing = missing.lock().unwrap_or_else(PoisonError::into_inner);
                missing.insert(href.to_string());
                None
            }),
        },
    };
    let tree = Tree::from_xmltree(document, &options, &resolvers);
    let tree = tree.map_err(|error| match error {
        usvg::Error::ParsingFailed(usvg::roxmltree::Error::NodesLimitReached) => {
            "it has too many elements, or too many inside of each other".to_string()
        }
        error => error.to_string(),
    })?;
    drop(resolvers);
    let mut reader = Reader {
        path,
        items: Vec::new(),
        problems: Vec::new(),
    };
    reader.viewport(&tree, &Transform::IDENTITY);
    if reader.blends_since(0) {
        // It must not blend with what is behind the drawing.
        reader.wrap(0, group_layer(1.0, BlendMode::Normal), Transform::IDENTITY);
    }
    let missing = missing.into_inner().unwrap_or_else(PoisonError::into_inner);
    for file in missing {
        reader.problem(&format!(
            "refers to another file ({file}), which isn't drawn; embed it instead"
        ));
    }
    Ok(Drawing {
        width: tree.size().width().into(),
        height: tree.size().height().into(),
        items: reader.items,
        problems: reader.problems,
    })
}

pub(super) struct Reader<'a> {
    /// Of the file, for messages.
    path: &'a str,
    pub(super) items: Vec<DisplayItem>,
    problems: Vec<String>,
}

impl Reader<'_> {
    pub(super) fn problem(&mut self, problem: &str) {
        if !self.problems.iter().any(|p| p == problem) {
            self.problems.push(problem.to_string());
        }
    }

    /// Puts everything from `start` on into a layer.
    pub(super) fn wrap(&mut self, start: usize, layer: Layer, transform: Transform) {
        wrap(&mut self.items, start, layer, transform);
    }

    /// Reads a group that isn't drawn as it is, and returns what it consists of and where that
    /// is.
    pub(super) fn part(
        &mut self,
        group: &usvg::Group,
        outer: &Transform,
    ) -> (Vec<DisplayItem>, Option<Rect>) {
        let items = std::mem::take(&mut self.items);
        let bounds = self.group(group, outer);
        (std::mem::replace(&mut self.items, items), bounds)
    }

    fn blends_since(&self, start: usize) -> bool {
        self.items[start..].iter().any(|item| {
            matches!(item, DisplayItem::Push { layer: Layer::Group { blend, .. }, .. }
                if *blend != BlendMode::Normal)
        })
    }

    /// Adds a whole document. All coordinates that `add` functions return are those of the
    /// drawing, and `outer` leads to them.
    fn viewport(&mut self, tree: &Tree, outer: &Transform) -> Option<Rect> {
        let start = self.items.len();
        let area = Rect::new(
            0.0,
            0.0,
            tree.size().width().into(),
            tree.size().height().into(),
        );
        let bounds = self.group(tree.root(), outer)?;
        let visible = around(outer, &area);
        if contains(&visible, &bounds) && is_straight(outer) {
            return Some(bounds);
        }
        let layer = Layer::Clip(Shape::Rounded(RoundedRect::sharp(area)));
        self.wrap(start, layer, *outer);
        Some(bounds.intersection(&visible))
    }

    /// Adds a group, and returns where it is, unless there is nothing to see.
    fn group(&mut self, group: &usvg::Group, outer: &Transform) -> Option<Rect> {
        let transform = outer.then_inner(&transform(group.transform()));
        let start = self.items.len();
        let mut bounds = None;
        for child in group.children() {
            let child = match child {
                Node::Group(group) => self.group(group, &transform),
                Node::Path(path) => self.path(path, &transform),
                Node::Image(image) => self.image(image, &transform),
                Node::Text(_) => None,
            };
            bounds = union(bounds, child);
        }
        let mut bounds = bounds?;
        for filter in group.filters() {
            bounds = self.filter(filter, &transform, start, bounds)?;
        }
        if let Some(clip) = group.clip_path() {
            bounds = self.clip(clip, &transform, start, bounds)?;
        }
        let mut is_masked = false;
        if let Some(mask) = group.mask() {
            (bounds, is_masked) = self.mask(mask, &transform, start, bounds)?;
        }
        let blend = self.blend(group.blend_mode());
        let opacity = group.opacity().get();
        if blend == BlendMode::Normal && opacity == 1.0 {
            if is_masked || (group.isolate() && self.blends_since(start)) {
                self.wrap(start, group_layer(1.0, blend), Transform::IDENTITY);
            }
            return Some(bounds);
        }
        // A single shape can have the opacity itself, which is faster to draw.
        if let [DisplayItem::Fill { paint, .. } | DisplayItem::Stroke { paint, .. }] =
            &mut self.items[start..]
            && blend == BlendMode::Normal
            && with_opacity(paint, opacity)
        {
            return Some(bounds);
        }
        self.wrap(start, group_layer(opacity, blend), Transform::IDENTITY);
        Some(bounds)
    }

    fn blend(&mut self, mode: usvg::BlendMode) -> BlendMode {
        match mode {
            usvg::BlendMode::Normal => BlendMode::Normal,
            usvg::BlendMode::Multiply => BlendMode::Multiply,
            usvg::BlendMode::Screen => BlendMode::Screen,
            usvg::BlendMode::Overlay => BlendMode::Overlay,
            usvg::BlendMode::Darken => BlendMode::Darken,
            usvg::BlendMode::Lighten => BlendMode::Lighten,
            usvg::BlendMode::ColorDodge => BlendMode::ColorDodge,
            usvg::BlendMode::ColorBurn => BlendMode::ColorBurn,
            usvg::BlendMode::HardLight => BlendMode::HardLight,
            usvg::BlendMode::SoftLight => BlendMode::SoftLight,
            usvg::BlendMode::Difference => BlendMode::Difference,
            usvg::BlendMode::Exclusion => BlendMode::Exclusion,
            usvg::BlendMode::Hue => BlendMode::Hue,
            usvg::BlendMode::Saturation => BlendMode::Saturation,
            usvg::BlendMode::Color => BlendMode::Color,
            usvg::BlendMode::Luminosity => BlendMode::Luminosity,
            usvg::BlendMode::PlusLighter => {
                self.problem("uses mix-blend-mode: plus-lighter, which has no effect");
                BlendMode::Normal
            }
        }
    }

    fn path(&mut self, path: &usvg::Path, transform: &Transform) -> Option<Rect> {
        let bounds = rect(path.stroke_bounding_box()?);
        if !path.is_visible() {
            return None;
        }
        let place = around(transform, &bounds);
        if [place.x, place.y, place.right(), place.bottom()]
            .iter()
            .any(|n| n.is_nan() || n.abs() > MAX_NUMBER)
        {
            self.problem("contains a shape that is too large, which isn't drawn");
            return None;
        }
        let outline = Arc::new(outline(path.data()));
        let start = self.items.len();
        let fill = |reader: &mut Self| {
            if let Some(fill) = path.fill() {
                let shape = Path {
                    outline: Arc::clone(&outline),
                    rule: rule(fill.rule()),
                };
                reader.fill(shape, fill.paint(), fill.opacity().get(), transform);
            }
        };
        let stroke = |reader: &mut Self| {
            if let Some(stroke) = path.stroke() {
                reader.stroke(&outline, stroke, transform);
            }
        };
        match path.paint_order() {
            usvg::PaintOrder::FillAndStroke => {
                fill(self);
                stroke(self);
            }
            usvg::PaintOrder::StrokeAndFill => {
                stroke(self);
                fill(self);
            }
        }
        (self.items.len() > start).then_some(place)
    }

    fn fill(&mut self, shape: Path, paint: &usvg::Paint, opacity: f32, transform: &Transform) {
        let paint = match paint {
            usvg::Paint::Pattern(pattern) => {
                self.pattern(pattern, shape, opacity, transform);
                return;
            }
            other => plain(other, opacity),
        };
        if let Some(paint) = paint {
            self.items.push(DisplayItem::Fill {
                shape: Shape::Path(shape),
                paint,
                transform: *transform,
            });
        }
    }

    fn stroke(&mut self, outline: &Arc<BezPath>, stroke: &usvg::Stroke, transform: &Transform) {
        let line = self.line(stroke, outline);
        let Some(line) = line else {
            return;
        };
        let opacity = stroke.opacity().get();
        if let usvg::Paint::Pattern(_) = stroke.paint() {
            // The line as a shape of its own.
            let bounds = kurbo::Shape::bounding_box(&**outline);
            let error = (bounds.width() + bounds.height() + line.width) * 1e-5;
            let shape = kurbo::stroke(outline.iter(), &line, &kurbo::StrokeOpts::default(), error);
            let shape = Path {
                outline: Arc::new(shape),
                rule: FillRule::NonZero,
            };
            self.fill(shape, stroke.paint(), opacity, transform);
        } else if let Some(paint) = plain(stroke.paint(), opacity) {
            self.items.push(DisplayItem::Stroke {
                outline: Arc::clone(outline),
                stroke: line,
                paint,
                transform: *transform,
            });
        }
    }

    /// What the line along an outline looks like, or `None` if there is none to see.
    fn line(&mut self, stroke: &usvg::Stroke, outline: &BezPath) -> Option<kurbo::Stroke> {
        let cap = match stroke.linecap() {
            usvg::LineCap::Butt => kurbo::Cap::Butt,
            usvg::LineCap::Round => kurbo::Cap::Round,
            usvg::LineCap::Square => kurbo::Cap::Square,
        };
        let line = kurbo::Stroke {
            width: stroke.width().get().into(),
            join: match stroke.linejoin() {
                usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => kurbo::Join::Miter,
                usvg::LineJoin::Round => kurbo::Join::Round,
                usvg::LineJoin::Bevel => kurbo::Join::Bevel,
            },
            miter_limit: stroke.miterlimit().get().into(),
            start_cap: cap,
            end_cap: cap,
            ..kurbo::Stroke::default()
        };
        let Some(pattern) = stroke.dasharray() else {
            return Some(line);
        };
        let pattern: Vec<f64> = pattern.iter().map(|length| (*length).into()).collect();
        let offset = stroke.dashoffset().into();
        match dashed(line.clone(), &pattern, offset, Lengths::of(outline)) {
            Dashed::Solid => Some(line),
            Dashed::Nothing => None,
            Dashed::Pieces(line) => Some(line),
            Dashed::TooMany(_) => {
                self.problem("contains a line with too many dashes, which is drawn without them");
                Some(line)
            }
        }
    }

    /// Fills a shape with the repeats of a pattern.
    fn pattern(
        &mut self,
        pattern: &usvg::Pattern,
        shape: Path,
        opacity: f32,
        transform: &Transform,
    ) {
        let to_shape = self::transform(pattern.transform());
        let to_pattern = Transform(kurbo::Affine::new(to_shape.0).inverse().as_coeffs());
        let (mut tile, bounds) = self.part(pattern.root(), &Transform::IDENTITY);
        let Some(bounds) = bounds else {
            return;
        };
        // Its content starts at the corner of the first repeat.
        let area = rect(pattern.rect().to_rect());
        let content = Rect::new(0.0, 0.0, area.width, area.height);
        if !contains(&content, &bounds) {
            let layer = Layer::Clip(Shape::Rounded(RoundedRect::sharp(content)));
            wrap(&mut tile, 0, layer, Transform::IDENTITY);
        }

        let filled = kurbo::Shape::bounding_box(&*shape.outline);
        let filled = Rect::new(filled.x0, filled.y0, filled.width(), filled.height());
        let filled = around(&to_pattern, &filled);
        // The first and last repeat that touch the shape.
        let first = |edge: f64, size: f64| (edge / size + ROUNDING).floor();
        let last = |edge: f64, size: f64| (edge / size - ROUNDING).ceil();
        let columns = (
            first(filled.x - area.x, area.width),
            last(filled.right() - area.x, area.width),
        );
        let rows = (
            first(filled.y - area.y, area.height),
            last(filled.bottom() - area.y, area.height),
        );
        let count = (columns.1 - columns.0) * (rows.1 - rows.0);
        let items = count * tile.len() as f64;
        if items.is_nan() || items > MAX_PATTERN_ITEMS {
            self.problem("contains a pattern with too many repeats, which isn't drawn");
            return;
        }
        let start = self.items.len();
        let to_drawing = transform.then_inner(&to_shape);
        let repeats = |range: (f64, f64)| (range.0 as i64..range.1 as i64).map(|n| n as f64);
        for row in repeats(rows) {
            for column in repeats(columns) {
                let offset =
                    Transform::translate(area.x + column * area.width, area.y + row * area.height);
                let place = to_drawing.then_inner(&offset);
                let items = tile.iter().map(|item| item.inside(&place));
                self.items.extend(items);
            }
        }
        self.wrap(start, Layer::Clip(Shape::Path(shape)), *transform);
        if opacity < 1.0 {
            let layer = group_layer(opacity, BlendMode::Normal);
            self.wrap(start, layer, Transform::IDENTITY);
        }
    }

    fn image(&mut self, image: &usvg::Image, transform: &Transform) -> Option<Rect> {
        if !image.is_visible() {
            return None;
        }
        let file = match image.kind() {
            ImageKind::SVG(tree) => return self.viewport(tree, transform),
            ImageKind::JPEG(file)
            | ImageKind::PNG(file)
            | ImageKind::GIF(file)
            | ImageKind::WEBP(file) => file,
        };
        let decoded = match decode(&format!("an image in {}", self.path), file) {
            Ok(image) => image,
            Err(error) => {
                self.problem(&format!("can't be drawn completely: {error}"));
                return None;
            }
        };
        let (width, height) = (image.size().width().into(), image.size().height().into());
        let area = Rect::new(0.0, 0.0, width, height);
        let place = Transform::scale(
            width / f64::from(decoded.width()),
            height / f64::from(decoded.height()),
        );
        self.items.push(DisplayItem::Fill {
            shape: Shape::Rounded(RoundedRect::sharp(area)),
            paint: Paint::Image(ImagePaint {
                image: Arc::new(decoded),
                place,
            }),
            transform: *transform,
        });
        Some(around(transform, &area))
    }
}

/// A colour or gradient, or `None` if there is nothing to see of it.
fn plain(paint: &usvg::Paint, opacity: f32) -> Option<Paint> {
    let mut paint = match paint {
        usvg::Paint::Color(c) => Paint::Solid(Color::rgba(c.red, c.green, c.blue, 255)),
        usvg::Paint::LinearGradient(_) | usvg::Paint::RadialGradient(_) => gradient(paint)?,
        usvg::Paint::Pattern(_) => return None,
    };
    with_opacity(&mut paint, opacity);
    let is_visible = match &paint {
        Paint::Solid(color) => color.a > 0,
        Paint::Gradient(gradient) => gradient.stops.iter().any(|stop| stop.color.a > 0),
        Paint::Image(_) => true,
    };
    is_visible.then_some(paint)
}

/// Puts everything from `start` on into a layer.
pub(super) fn wrap(items: &mut Vec<DisplayItem>, start: usize, layer: Layer, transform: Transform) {
    items.insert(start, DisplayItem::Push { layer, transform });
    items.push(DisplayItem::Pop);
}

pub(super) fn group_layer(opacity: f32, blend: BlendMode) -> Layer {
    Layer::Group { opacity, blend }
}

pub(super) fn transform(t: usvg::Transform) -> Transform {
    Transform([t.sx, t.ky, t.kx, t.sy, t.tx, t.ty].map(f64::from))
}

pub(super) fn rect(r: usvg::Rect) -> Rect {
    let [x, y, right, bottom] = [r.left(), r.top(), r.right(), r.bottom()].map(f64::from);
    Rect::new(x, y, right - x, bottom - y)
}

pub(super) fn rule(rule: usvg::FillRule) -> FillRule {
    match rule {
        usvg::FillRule::NonZero => FillRule::NonZero,
        usvg::FillRule::EvenOdd => FillRule::EvenOdd,
    }
}

pub(super) fn outline(path: &usvg::tiny_skia_path::Path) -> BezPath {
    let point = |p: usvg::tiny_skia_path::Point| (f64::from(p.x), f64::from(p.y));
    let mut outline = BezPath::with_capacity(path.verbs().len());
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(to) => outline.move_to(point(to)),
            PathSegment::LineTo(to) => outline.line_to(point(to)),
            PathSegment::QuadTo(a, to) => outline.quad_to(point(a), point(to)),
            PathSegment::CubicTo(a, b, to) => outline.curve_to(point(a), point(b), point(to)),
            PathSegment::Close => outline.close_path(),
        }
    }
    outline
}

/// The smallest rectangle around `area` with this transform.
pub(super) fn around(transform: &Transform, area: &Rect) -> Rect {
    let affine = kurbo::Affine::new(transform.0);
    let area = kurbo::Rect::new(area.x, area.y, area.right(), area.bottom());
    let area = affine.transform_rect_bbox(area);
    Rect::new(area.x0, area.y0, area.width(), area.height())
}

/// Whether nothing of `inner` is outside of `outer`, except for rounding.
pub(super) fn contains(outer: &Rect, inner: &Rect) -> bool {
    let error = (outer.width + outer.height) * ROUNDING;
    inner.x >= outer.x - error
        && inner.y >= outer.y - error
        && inner.right() <= outer.right() + error
        && inner.bottom() <= outer.bottom() + error
}

/// Whether the sides of a rectangle stay horizontal and vertical.
pub(super) fn is_straight(transform: &Transform) -> bool {
    let [a, b, c, d, ..] = transform.0;
    (b == 0.0 && c == 0.0) || (a == 0.0 && d == 0.0)
}

fn union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    let (Some(a), Some(b)) = (a, b) else {
        return a.or(b);
    };
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let (right, bottom) = (a.right().max(b.right()), a.bottom().max(b.bottom()));
    Some(Rect::new(x, y, right - x, bottom - y))
}

use oxmotion_core::{
    BlendMode, Color, DisplayItem, ElementTree, Layer, Paint, Point, Radius, Rect, RoundedRect,
    Shape, Transform, Warning,
};

use crate::css::BoxShadow;
use crate::layout::LayoutBox;
use crate::picture::Picture;
use crate::style::Style;
use crate::text::{Paragraph, quoted};

/// Writes the display items of a laid-out tree, in paint order.
pub(crate) fn paint(
    tree: &ElementTree,
    styles: &[Style],
    boxes: &[LayoutBox],
    paragraphs: &[Option<Paragraph>],
    pictures: &[Option<Picture>],
    warnings: &mut Vec<Warning>,
) -> Vec<DisplayItem> {
    let mut painter = Painter { items: Vec::new() };
    let blends_inside = blends_inside(tree, styles);
    // What each node passes on to its children; `None` when nothing in it is visible.
    let mut transforms: Vec<Option<Transform>> = Vec::with_capacity(tree.nodes.len());
    // The elements around the current one, with the layers each of them has to close.
    let mut open: Vec<(usize, usize)> = Vec::new();
    for (index, node) in tree.nodes.iter().enumerate() {
        let parent = node.parent.map(|parent| parent as usize);
        let inherited = parent.map_or(Some(Transform::IDENTITY), |parent| transforms[parent]);
        let style = &styles[index];
        let clip = style.clip.as_ref().as_ref();
        let clip = clip.map(|clip| clip.shape(boxes[index].rect));
        let transform = inherited
            .filter(|_| clip != Some(None))
            .and_then(|t| element_transform(style, &boxes[index], &t));
        transforms.push(transform);
        // `<Span>` and text nodes are drawn with their `<Text>`.
        let Some(transform) = transform.filter(|_| !node.kind.is_inline()) else {
            continue;
        };
        while open.last().is_some_and(|(o, _)| Some(*o) != parent) {
            painter.pop(open.pop().map_or(0, |(_, layers)| layers));
        }
        let layers = painter.element(
            style,
            &boxes[index],
            clip.flatten(),
            transform,
            blends_inside[index],
        );
        let content = boxes[index].content_box();
        if let Some(picture) = &pictures[index] {
            let area = content_area(style, &boxes[index]);
            picture.draw(area, &transform, style, &mut painter.items);
        }
        if let Some(paragraph) = &paragraphs[index] {
            let runs = paragraph.glyph_runs(Point::new(content.x, content.y));
            let glyphs = runs
                .into_iter()
                .map(|run| DisplayItem::Glyphs { run, transform });
            painter.items.extend(glyphs);
            let warning = |group: &str, message: String| Warning {
                message: format!("<Text>: {message}"),
                group: Some(group.to_string()),
                hint: false,
                source: node.source.clone(),
            };
            if paragraph.monochrome_emoji {
                warnings.push(warning("emoji presentation",
                    "no colour emoji font was found for Inter. The symbols may appear in the text colour".into()));
            }
            let missing = &paragraph.missing;
            if !missing.is_empty() {
                // Only one fallback font per script is tried, so an installed font may
                // still have them.
                let message = format!(
                    "no font that was tried has a glyph for {}; add a font that has it to fontFamily",
                    quoted(missing)
                );
                warnings.push(warning("missing characters", message));
            }
            for borrowed in &paragraph.borrowed {
                let group = format!(
                    "characters from {} for fontFamily {}",
                    borrowed.font, borrowed.family
                );
                warnings.push(warning(&group, borrowed.to_string()));
            }
        }
        open.push((index, layers));
    }
    while let Some((_, layers)) = open.pop() {
        painter.pop(layers);
    }
    painter.items
}

/// For each node, whether an element inside it uses `mixBlendMode`.
fn blends_inside(tree: &ElementTree, styles: &[Style]) -> Vec<bool> {
    let mut inside = vec![false; tree.nodes.len()];
    // Children come after their parents, so going backwards sees them first.
    for index in (0..tree.nodes.len()).rev() {
        if let Some(parent) = tree.nodes[index].parent {
            inside[parent as usize] |= inside[index] || styles[index].blend != BlendMode::Normal;
        }
    }
    inside
}

/// The transform for an element's own drawing and its children, or `None` when they
/// can't be seen at all.
fn element_transform(
    style: &Style,
    layout: &LayoutBox,
    inherited: &Transform,
) -> Option<Transform> {
    if style.layout.display == taffy::Display::None || style.opacity == 0.0 {
        return None;
    }
    let own = style.transform.resolve(layout.rect, style.transform_origin);
    let [a, b, c, d, ..] = own.0;
    // `scale(0)` squashes everything into a line or a point. Springs often start there.
    let area = a * d - b * c;
    (area.abs() > 1e-12).then(|| inherited.then_inner(&own))
}

struct Painter {
    items: Vec<DisplayItem>,
}

impl Painter {
    fn push(&mut self, layer: Layer, transform: Transform) {
        self.items.push(DisplayItem::Push { layer, transform });
    }

    fn pop(&mut self, layers: usize) {
        self.items
            .extend(std::iter::repeat_n(DisplayItem::Pop, layers));
    }

    fn fill(&mut self, shape: Shape, paint: Paint, transform: Transform) {
        self.items.push(DisplayItem::Fill {
            shape,
            paint,
            transform,
        });
    }

    /// Draws an element without its content. `clip` is the shape of its `clipPath`. Returns
    /// how many layers it left open for the content.
    fn element(
        &mut self,
        style: &Style,
        layout: &LayoutBox,
        clip: Option<Shape>,
        transform: Transform,
        blends_inside: bool,
    ) -> usize {
        let mut layers = 0;
        // As in CSS, blend modes don't reach out of a transformed or clipped element, or of glass.
        let has_backdrop = style.backdrop_blur > 0.0;
        let isolates =
            blends_inside && (!style.transform.is_empty() || clip.is_some() || has_backdrop);
        if style.opacity < 1.0 || style.blend != BlendMode::Normal || isolates {
            let layer = Layer::Group {
                opacity: style.opacity,
                blend: style.blend,
            };
            self.push(layer, transform);
            layers += 1;
        }
        if let Some(clip) = clip {
            self.push(Layer::Clip(clip), transform);
            layers += 1;
        }
        let border_box = border_box(style, layout.rect);
        // As in browsers, the element's own `filter` doesn't apply to what is behind it.
        if has_backdrop && !border_box.rect.is_empty() {
            self.items.push(DisplayItem::Backdrop {
                shape: border_box,
                std_dev: style.backdrop_blur,
                own_layers: layers,
                transform,
            });
        }
        // The first filter applies first, so it is the innermost layer.
        for filter in style.filters.iter().rev() {
            self.push(Layer::Filter(*filter), transform);
            layers += 1;
        }

        let padding_box = shrink(&border_box, layout.border);
        // The first shadow and the first gradient are on top.
        for shadow in style.shadows.iter().rev() {
            self.shadow(shadow, border_box, transform);
        }
        if !border_box.rect.is_empty() {
            if let Some(color) = style.background_color
                && color.a > 0
            {
                self.fill(Shape::Rounded(border_box), Paint::Solid(color), transform);
            }
            // A gradient spans the padding box; without one it has no length.
            if !padding_box.rect.is_empty() {
                for image in style.background.images.iter().rev() {
                    let paint = image.resolve(padding_box.rect);
                    self.fill(Shape::Rounded(border_box), paint, transform);
                }
            }
            self.border(style, layout, border_box, padding_box, transform);
        }

        if style.layout.overflow.x != taffy::Overflow::Visible {
            self.push(Layer::Clip(Shape::Rounded(padding_box)), transform);
            layers += 1;
        }
        layers
    }

    fn shadow(&mut self, shadow: &BoxShadow, caster: RoundedRect, transform: Transform) {
        let mut shape = grow(&caster, f64::from(shadow.spread));
        shape.rect.x += f64::from(shadow.x);
        shape.rect.y += f64::from(shadow.y);
        if shadow.color.a == 0 || shape.rect.is_empty() {
            return;
        }
        self.items.push(DisplayItem::Shadow {
            shape,
            std_dev: shadow.blur / 2.0,
            color: shadow.color,
            cutout: caster,
            transform,
        });
    }

    fn border(
        &mut self,
        style: &Style,
        layout: &LayoutBox,
        outer: RoundedRect,
        inner: RoundedRect,
        transform: Transform,
    ) {
        let ring = Shape::Ring { outer, inner };
        let visible: Vec<usize> = (0..4)
            .filter(|side| layout.border[*side] > 0.0 && style.border_colors[*side].a > 0)
            .collect();
        let Some(first) = visible.first() else {
            return;
        };
        let color = style.border_colors[*first];
        let drawn = (0..4).filter(|side| layout.border[*side] > 0.0);
        if drawn
            .map(|side| style.border_colors[side])
            .all(|c: Color| c == color)
        {
            self.fill(ring, Paint::Solid(color), transform);
            return;
        }
        // Sides of different colours meet on a line through each corner, so each side
        // is the part of the ring between two of these lines.
        for side in visible {
            let area = border_side(layout, &outer, &inner, side);
            self.push(Layer::Clip(Shape::Polygon(area)), transform);
            let color = style.border_colors[side];
            self.fill(ring.clone(), Paint::Solid(color), transform);
            self.pop(1);
        }
    }
}

/// The part of the box that belongs to the border on `side`, which must have a width.
///
/// A dividing line leaves each outer corner in the direction of the two border widths
/// there. It goes as far as the larger of width and corner radius on either axis, but
/// never past the middle of the padding box. A side lies between its own line, the line
/// at its far end and that middle. It also takes the sides of no width that follow it.
fn border_side(
    layout: &LayoutBox,
    outer: &RoundedRect,
    inner: &RoundedRect,
    side: usize,
) -> Vec<Point> {
    let rect = outer.rect;
    let [top, right, bottom, left] = layout.border;
    let middle = Point::new(
        inner.rect.x + inner.rect.width / 2.0,
        inner.rect.y + inner.rect.height / 2.0,
    );
    // Corners count clockwise from the top left, like the sides that start at them.
    let corner = |index: usize| {
        let x = [rect.x, rect.right(), rect.right(), rect.x][index];
        let y = [rect.y, rect.y, rect.bottom(), rect.bottom()][index];
        Point::new(x, y)
    };
    let line_end = |index: usize| {
        let start = corner(index);
        let radius = outer.radii[index];
        let width = [left, right, right, left][index];
        let height = [top, top, bottom, bottom][index];
        let (across, down) = (middle.x - start.x, middle.y - start.y);
        // In multiples of the widths. A width of 0 sets no limit.
        let steps = (width.max(radius.x).min(across.abs()) / width)
            .min(height.max(radius.y).min(down.abs()) / height);
        Point::new(
            start.x + across.signum() * width * steps,
            start.y + down.signum() * height * steps,
        )
    };

    let mut last = (side + 1) % 4;
    let mut area = vec![corner(side), corner(last)];
    while layout.border[last] <= 0.0 {
        last = (last + 1) % 4;
        area.push(corner(last));
    }
    area.extend([line_end(last), middle, line_end(side)]);
    area
}

/// The border box, with its rounded corners.
fn border_box(style: &Style, rect: Rect) -> RoundedRect {
    let radii = style.radii.map(|[x, y]| Radius {
        x: x.resolve(rect.width),
        y: y.resolve(rect.height),
    });
    RoundedRect::fitted(rect, radii)
}

/// The content box, with what is left of the rounded corners.
fn content_area(style: &Style, layout: &LayoutBox) -> RoundedRect {
    let padding_box = shrink(&border_box(style, layout.rect), layout.border);
    shrink(&padding_box, layout.padding)
}

/// The rounded rectangle inside a border with these widths.
fn shrink(outer: &RoundedRect, border: [f64; 4]) -> RoundedRect {
    let [top, right, bottom, left] = border;
    let [tl, tr, br, bl] = outer.radii;
    let radius = |r: Radius, x: f64, y: f64| Radius {
        x: (r.x - x).max(0.0),
        y: (r.y - y).max(0.0),
    };
    let rect = outer.rect.inset(border);
    let radii = [
        radius(tl, left, top),
        radius(tr, right, top),
        radius(br, right, bottom),
        radius(bl, left, bottom),
    ];
    RoundedRect::fitted(rect, radii)
}

/// The shape of a shadow with this spread.
fn grow(caster: &RoundedRect, spread: f64) -> RoundedRect {
    // As in CSS, a radius smaller than the spread grows by less than the spread, so
    // that sharp corners stay sharp and nearly sharp ones stay nearly sharp.
    let radius = |r: f64| {
        if r < spread {
            r + spread * (1.0 - (1.0 - r / spread).powi(3))
        } else {
            (r + spread).max(0.0)
        }
    };
    let rect = caster.rect.inset([-spread; 4]);
    let radii = caster.radii.map(|r| Radius {
        x: radius(r.x),
        y: radius(r.y),
    });
    // A negative spread can leave less room than the corners need.
    RoundedRect::fitted(rect, radii)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the point is inside the polygon, by counting the edges to its right.
    fn in_polygon(polygon: &[Point], x: f64, y: f64) -> bool {
        let next = polygon.iter().cycle().skip(1);
        polygon
            .iter()
            .zip(next)
            .filter(|(a, b)| {
                (a.y > y) != (b.y > y) && x < a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x)
            })
            .count()
            % 2
            == 1
    }

    /// Whether the point is inside the rounded rectangle or on its edge.
    fn contains(shape: &RoundedRect, point: Point) -> bool {
        let rect = shape.rect;
        if point.x < rect.x || point.x > rect.right() || point.y < rect.y || point.y > rect.bottom()
        {
            return false;
        }
        let [tl, tr, br, bl] = shape.radii;
        [
            (tl, rect.x + tl.x, rect.y + tl.y, -1.0, -1.0),
            (tr, rect.right() - tr.x, rect.y + tr.y, 1.0, -1.0),
            (br, rect.right() - br.x, rect.bottom() - br.y, 1.0, 1.0),
            (bl, rect.x + bl.x, rect.bottom() - bl.y, -1.0, 1.0),
        ]
        .into_iter()
        .all(|(r, cx, cy, sx, sy)| {
            // How far the point is past the corner's centre, towards the corner.
            let (dx, dy) = ((point.x - cx) * sx, (point.y - cy) * sy);
            dx <= 0.0 || dy <= 0.0 || (dx / r.x).powi(2) + (dy / r.y).powi(2) <= 1.0
        })
    }

    #[test]
    fn the_sides_of_a_border_share_the_ring_without_overlapping() {
        let rect = Rect::new(0.0, 0.0, 100.0, 50.0);
        let round = |r: f64| Radius { x: r, y: r };
        let borders = [
            [2.0, 0.0, 0.0, 20.0],
            [2.0, 30.0, 5.0, 20.0],
            [20.0, 1.0, 1.0, 1.0],
            [25.0, 50.0, 25.0, 50.0],
            [2.0, 2.0, 30.0, 2.0],
            [30.0, 1.0, 2.0, 1.0],
            [1.0, 78.0, 3.0, 0.0],
            [0.0, 2.0, 49.0, 4.0],
        ];
        // The last two have large radii in opposite corners only.
        let radii = [
            [0.0; 4],
            [25.0; 4],
            [8.0, 25.0, 0.0, 12.0],
            [50.0, 0.0, 50.0, 0.0],
            [0.0, 50.0, 0.0, 50.0],
            [0.0, 35.0, 14.0, 36.0],
            [40.0, 1.0, 0.0, 0.0],
        ];
        for border in borders {
            for radius in radii {
                let outer = RoundedRect {
                    rect,
                    radii: radius.map(round),
                };
                let inner = shrink(&outer, border);
                let layout = LayoutBox {
                    rect,
                    border,
                    padding: [0.0; 4],
                };
                let sides = [0, 1, 2, 3].map(|side| {
                    (border[side] > 0.0).then(|| border_side(&layout, &outer, &inner, side))
                });
                for (column, row) in (0..200).flat_map(|c| (0..100).map(move |r| (c, r))) {
                    // Off the half-pixel grid, so that no sample lies on a dividing line.
                    let x = f64::from(column) * 0.5 + 0.2371;
                    let y = f64::from(row) * 0.5 + 0.1618;
                    let point = Point::new(x, y);
                    if !contains(&outer, point) || contains(&inner, point) {
                        continue;
                    }
                    let owners = sides
                        .iter()
                        .flatten()
                        .filter(|polygon| in_polygon(polygon, x, y))
                        .count();
                    assert_eq!(owners, 1, "border {border:?} radius {radius:?} at {x} {y}");
                }
            }
        }
    }
}

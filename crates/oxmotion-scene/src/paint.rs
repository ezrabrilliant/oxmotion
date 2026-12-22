use oxmotion_core::{
    BlendMode, Color, DisplayItem, ElementTree, Layer, Paint, Point, Radius, Rect, RoundedRect,
    Shape, Transform, Warning,
};

use crate::css::BoxShadow;
use crate::layout::LayoutBox;
use crate::style::Style;
use crate::text::Paragraph;

/// Writes the display items of a laid-out tree, in paint order.
pub(crate) fn paint(
    tree: &ElementTree,
    styles: &[Style],
    boxes: &[LayoutBox],
    paragraphs: &[Option<Paragraph>],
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
        let transform = inherited.and_then(|t| element_transform(style, &boxes[index], &t));
        transforms.push(transform);
        // `<Span>` and text nodes are drawn with their `<Text>`.
        let Some(transform) = transform.filter(|_| !node.kind.is_inline()) else {
            continue;
        };
        while open.last().is_some_and(|(o, _)| Some(*o) != parent) {
            painter.pop(open.pop().map_or(0, |(_, layers)| layers));
        }
        let layers = painter.element(style, &boxes[index], transform, blends_inside[index]);
        if let Some(paragraph) = &paragraphs[index] {
            let content = boxes[index].content_box();
            let (runs, missing) = paragraph.glyph_runs(Point::new(content.x, content.y));
            let glyphs = runs
                .into_iter()
                .map(|run| DisplayItem::Glyphs { run, transform });
            painter.items.extend(glyphs);
            if !missing.is_empty() {
                warnings.push(Warning {
                    message: format!("<Text>: no available font has a glyph for {missing:?}"),
                    source: node.source.clone(),
                });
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

    /// Draws an element without its content. Returns how many layers it left open for
    /// the content.
    fn element(
        &mut self,
        style: &Style,
        layout: &LayoutBox,
        transform: Transform,
        blends_inside: bool,
    ) -> usize {
        let mut layers = 0;
        // As in CSS, blend modes don't reach out of a transformed element.
        let isolates = blends_inside && !style.transform.is_empty();
        if style.opacity < 1.0 || style.blend != BlendMode::Normal || isolates {
            let layer = Layer::Group {
                opacity: style.opacity,
                blend: style.blend,
            };
            self.push(layer, transform);
            layers += 1;
        }
        // The first filter applies first, so it is the innermost layer.
        for filter in style.filters.iter().rev() {
            self.push(Layer::Filter(*filter), transform);
            layers += 1;
        }

        let border_box = RoundedRect {
            rect: layout.rect,
            radii: corner_radii(style, layout.rect),
        };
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

/// The part of the box that belongs to the border on `side`.
///
/// A dividing line leaves each outer corner towards the inner corner. It stops at the
/// edge of that corner's own area, which is as large as the border width or the corner
/// radius, whichever is larger on each axis. The rest of the ring is straight and
/// belongs to one side.
///
/// Large radii in opposite corners can make two such areas reach past each other, so
/// they are made smaller. Between the ends of the four lines a middle part is left.
/// It is normally inside the inner edge of the ring; if it isn't, the first border
/// takes it too, along with the edges of the sides that have no border.
fn border_side(
    layout: &LayoutBox,
    outer: &RoundedRect,
    inner: &RoundedRect,
    side: usize,
) -> Vec<Point> {
    let rect = outer.rect;
    let [top, right, bottom, left] = layout.border;
    let [tl, tr, br, bl] = outer.radii;
    // Clockwise from the top left: the corner, the way inwards, the widths of the two
    // borders that meet there, the widths of the borders opposite, and the radius.
    let corners = [
        (rect.x, rect.y, [1.0, 1.0], [left, top], [right, bottom], tl),
        (
            rect.right(),
            rect.y,
            [-1.0, 1.0],
            [right, top],
            [left, bottom],
            tr,
        ),
        (
            rect.right(),
            rect.bottom(),
            [-1.0, -1.0],
            [right, bottom],
            [left, top],
            br,
        ),
        (
            rect.x,
            rect.bottom(),
            [1.0, -1.0],
            [left, bottom],
            [right, top],
            bl,
        ),
    ];
    // The area never reaches into the border on the far side.
    let mut areas = corners.map(|(.., [width, height], [across, down], radius)| {
        [
            radius.x.min(rect.width - across).max(width),
            radius.y.min(rect.height - down).max(height),
        ]
    });
    // Opposite areas that reach past each other could make the sides overlap.
    for (a, b) in [(0, 2), (1, 3)] {
        for (axis, size) in [rect.width, rect.height].into_iter().enumerate() {
            let excess = areas[a][axis] + areas[b][axis] - size;
            let (width_a, width_b) = (corners[a].3[axis], corners[b].3[axis]);
            let beyond = areas[a][axis] - width_a + (areas[b][axis] - width_b);
            if excess > 0.0 && beyond > 0.0 {
                // The areas stay at least as large as the borders.
                let keep = (1.0 - excess / beyond).max(0.0);
                areas[a][axis] = width_a + (areas[a][axis] - width_a) * keep;
                areas[b][axis] = width_b + (areas[b][axis] - width_b) * keep;
            }
        }
    }
    // How far a line goes, in multiples of the border widths.
    let steps = |size: f64, widths: f64| {
        if widths > 0.0 {
            size / widths
        } else {
            f64::INFINITY
        }
    };
    let end = |index: usize| {
        let (x, y, [dx, dy], [width, height], ..) = corners[index];
        let [across, down] = areas[index];
        let t = steps(across, width).min(steps(down, height));
        // Two borders of no width give no direction; the far side of the area will do.
        if t.is_finite() {
            Point::new(x + dx * width * t, y + dy * height * t)
        } else {
            Point::new(x + dx * across, y + dy * down)
        }
    };
    let corner = |index: usize| Point::new(corners[index].0, corners[index].1);
    let next = (side + 1) % 4;
    let mut area = vec![corner(side), corner(next), end(next)];
    // The inner edge is convex: if it holds all four ends, it holds what is between.
    let takes_middle = layout.border.iter().position(|width| *width > 0.0) == Some(side)
        && !(0..4).all(|index| contains(inner, end(index)));
    if takes_middle {
        for other in (1..4).map(|step| (side + step) % 4) {
            let after = (other + 1) % 4;
            if layout.border[other] <= 0.0 {
                area.extend([corner(other), corner(after)]);
            }
            area.push(end(after));
        }
        // The last of these is this side's own end, which follows anyway.
        area.pop();
    }
    area.push(end(side));
    area
}

/// Whether the point is inside the rounded rectangle or on its edge.
fn contains(shape: &RoundedRect, point: Point) -> bool {
    // Allows for rounding errors in a point that was computed to lie on the edge.
    const SLACK: f64 = 1e-6;
    let rect = shape.rect;
    if point.x < rect.x - SLACK
        || point.x > rect.right() + SLACK
        || point.y < rect.y - SLACK
        || point.y > rect.bottom() + SLACK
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
        dx <= 0.0 || dy <= 0.0 || (dx / r.x).powi(2) + (dy / r.y).powi(2) <= 1.0 + SLACK
    })
}

/// The corner radii in pixels. Radii that don't fit are all scaled down by the same
/// factor, as in CSS, so `borderRadius: 999` makes a pill.
fn corner_radii(style: &Style, rect: Rect) -> [Radius; 4] {
    let radii = style.radii.map(|[x, y]| Radius {
        x: x.resolve(rect.width),
        y: y.resolve(rect.height),
    });
    let [tl, tr, br, bl] = radii;
    let scale = [
        (rect.width, tl.x + tr.x),
        (rect.width, bl.x + br.x),
        (rect.height, tl.y + bl.y),
        (rect.height, tr.y + br.y),
    ]
    .into_iter()
    .filter(|(_, needed)| *needed > 0.0)
    .map(|(size, needed)| size / needed)
    .fold(1.0, f64::min);
    radii.map(|r| {
        let scaled = Radius {
            x: r.x * scale,
            y: r.y * scale,
        };
        // A corner needs both radii to be round.
        if scaled.x > 0.0 && scaled.y > 0.0 {
            scaled
        } else {
            Radius::default()
        }
    })
}

/// The rounded rectangle inside a border with these widths.
fn shrink(outer: &RoundedRect, border: [f64; 4]) -> RoundedRect {
    let [top, right, bottom, left] = border;
    let [tl, tr, br, bl] = outer.radii;
    let radius = |r: Radius, x: f64, y: f64| Radius {
        x: (r.x - x).max(0.0),
        y: (r.y - y).max(0.0),
    };
    RoundedRect {
        rect: outer.rect.inset(border),
        radii: [
            radius(tl, left, top),
            radius(tr, right, top),
            radius(br, right, bottom),
            radius(bl, left, bottom),
        ],
    }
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
    RoundedRect {
        rect: caster.rect.inset([-spread; 4]),
        radii: caster.radii.map(|r| Radius {
            x: radius(r.x),
            y: radius(r.y),
        }),
    }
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

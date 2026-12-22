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
            for image in style.background.images.iter().rev() {
                let paint = image.resolve(padding_box.rect);
                self.fill(Shape::Rounded(border_box), paint, transform);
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
        // Sides of different colours meet along the lines from the outer to the inner
        // corners, so each side is the part of the ring between two of these lines.
        for side in visible {
            let area = border_side(layout, side);
            self.push(Layer::Clip(Shape::Polygon(area)), transform);
            let color = style.border_colors[side];
            self.fill(ring.clone(), Paint::Solid(color), transform);
            self.pop(1);
        }
    }
}

/// The part of the box that belongs to the border on `side`.
fn border_side(layout: &LayoutBox, side: usize) -> Vec<Point> {
    let rect = layout.rect;
    let [top, right, bottom, left] = layout.border;
    // Rounded corners reach past the inner corners, so the lines go on until two meet.
    let steps = |size: f64, widths: f64| {
        if widths > 0.0 {
            size / widths
        } else {
            f64::INFINITY
        }
    };
    let t = steps(rect.width, left + right).min(steps(rect.height, top + bottom));
    let outer = [
        Point::new(rect.x, rect.y),
        Point::new(rect.right(), rect.y),
        Point::new(rect.right(), rect.bottom()),
        Point::new(rect.x, rect.bottom()),
    ];
    let inner = [
        Point::new(rect.x + left * t, rect.y + top * t),
        Point::new(rect.right() - right * t, rect.y + top * t),
        Point::new(rect.right() - right * t, rect.bottom() - bottom * t),
        Point::new(rect.x + left * t, rect.bottom() - bottom * t),
    ];
    let next = (side + 1) % 4;
    vec![outer[side], outer[next], inner[next], inner[side]]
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

/// The shape of a shadow with this spread. Sharp corners stay sharp.
fn grow(caster: &RoundedRect, spread: f64) -> RoundedRect {
    RoundedRect {
        rect: caster.rect.inset([-spread; 4]),
        radii: caster.radii.map(|r| {
            if r.x > 0.0 {
                Radius {
                    x: (r.x + spread).max(0.0),
                    y: (r.y + spread).max(0.0),
                }
            } else {
                r
            }
        }),
    }
}

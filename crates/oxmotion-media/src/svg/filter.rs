//! `<filter>`: blurs and shadows.
//!
//! A filter is a small program: each step takes the results of earlier ones. Drawing programs
//! write a shadow as up to seven steps. So this follows what the steps do, without any pixels,
//! and then looks whether the result is one that oxmotion can draw.

use oxmotion_core::{
    BlendMode, Color, DisplayItem, Filter as Effect, Layer, Paint, Rect, RoundedRect, Shape,
    Transform,
};
use usvg::filter::Filter;
use usvg::filtra_types::{
    BlendMode as Mode, Color as FilterColor, ColorInterpolation, ColorMatrix, CompositeOperator,
    Input, Primitive, Subregion, TransferFunction,
};

use super::mask::linear;
use super::paint::faded;
use super::reader::{Reader, around, blends, contains, group_layer, is_straight, rect, wrap};

/// How far a blur can be seen, in standard deviations.
const REACH: f32 = 3.0;

/// From which factor on, multiplying the opacity makes everything opaque that can be seen.
/// Figma writes 127.
const HARD: f32 = 50.0;

/// How many items the copies of an element for its shadows can have together. Groups with
/// shadows inside of each other could otherwise make a small file fill the memory.
const MAX_ITEMS: usize = 100_000;

/// A part of what a step produces.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    /// The element, blurred.
    Element { std_dev: f32 },
    /// The shape of the element in one colour, moved and blurred.
    Shadow(Shadow),
    /// One colour everywhere.
    Flood(Color),
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Shadow {
    x: f32,
    y: f32,
    std_dev: f32,
    color: Color,
    /// Whether the element throws it as if it were opaque.
    is_hard: bool,
    /// Whether it is only visible outside of the element.
    is_outside: bool,
}

impl Shadow {
    /// The shape of the element, where it is.
    fn of_element(std_dev: f32) -> Self {
        Shadow {
            x: 0.0,
            y: 0.0,
            std_dev,
            color: Color::BLACK,
            is_hard: false,
            is_outside: false,
        }
    }

    /// Whether it is just the shape of the element, opaque.
    fn is_shape(&self) -> bool {
        let shape = Shadow {
            color: self.color,
            is_hard: true,
            ..Shadow::of_element(0.0)
        };
        *self == shape && self.color.a == 255
    }
}

/// The parts on top of each other, the lowest first.
type Stack = Vec<Part>;

impl Reader<'_> {
    /// Applies a filter to what was added from `start` on, which is inside of `bounds`. Returns
    /// where the result is, unless there is nothing to see.
    pub(super) fn filter(
        &mut self,
        filter: &Filter,
        outer: &Transform,
        start: usize,
        bounds: Rect,
    ) -> Option<Rect> {
        let Some(stack) = result(filter) else {
            self.problem(
                "contains a filter that isn't a usual blur or shadow, which has no effect",
            );
            return Some(bounds);
        };
        if stack.is_empty() {
            self.items.truncate(start);
            return None;
        }
        let region = rect(filter.rect().to_rect());
        let Some((items, is_exact)) = applied(&stack, &self.items[start..], outer, region) else {
            self.problem("contains a complicated shadow, which isn't drawn");
            return Some(bounds);
        };
        if !is_exact {
            self.problem("contains the shadow of something transparent, which may look wrong");
        }
        self.count(items.len(), 0);
        self.items.truncate(start);
        self.items.extend(items);

        // Nothing outside of its region is visible.
        let reach = stack.iter().map(|part| match part {
            Part::Element { std_dev } => std_dev * REACH,
            Part::Shadow(s) => s.std_dev * REACH + s.x.abs().max(s.y.abs()),
            Part::Flood(_) => 0.0,
        });
        let reach = f64::from(reach.fold(0.0, f32::max)) * outer.largest_scale();
        let mut grown = bounds.inset([-reach; 4]);
        let visible = around(outer, &region);
        if stack.iter().any(|part| matches!(part, Part::Flood(_))) {
            grown = visible;
        }
        if is_straight(outer) && contains(&visible, &grown) {
            return Some(grown);
        }
        let layer = Layer::Clip(Shape::Rounded(RoundedRect::sharp(region)));
        self.wrap(start, layer, *outer);
        Some(grown.intersection(&visible)).filter(|bounds| !bounds.is_empty())
    }
}

/// The element with these parts instead of itself, and whether that is exactly what the filter
/// does. `None` if it isn't possible at all. `region` is where the filter can draw.
fn applied(
    stack: &[Part],
    element: &[DisplayItem],
    transform: &Transform,
    region: Rect,
) -> Option<(Vec<DisplayItem>, bool)> {
    let filtered = |effect: Effect| {
        let mut items = element.to_vec();
        wrap(&mut items, 0, Layer::Filter(effect), *transform);
        items
    };
    // Most elements are opaque, and nobody sees what is below them.
    let is_opaque = is_opaque(element);
    let hard = if is_opaque { None } else { hardened(element) };
    let needs_hard = stack
        .iter()
        .any(|part| matches!(part, Part::Shadow(s) if s.is_hard || s.is_outside));
    let is_exact = is_opaque || hard.is_some() || !needs_hard;
    if let [Part::Shadow(shadow), Part::Element { std_dev: 0.0 }] = stack
        && (hard.is_none() || !(shadow.is_hard || shadow.is_outside))
    {
        let shadow = filtered(Effect::DropShadow {
            x: shadow.x,
            y: shadow.y,
            std_dev: shadow.std_dev,
            color: shadow.color,
        });
        return Some((shadow, is_exact));
    }
    if stack.len() > 1 && stack.len() * element.len() > MAX_ITEMS {
        return None;
    }
    let mut out = Vec::new();
    for part in stack {
        match part {
            Part::Element { std_dev } if *std_dev > 0.0 => {
                out.extend(filtered(Effect::Blur { std_dev: *std_dev }));
            }
            Part::Element { .. } => {
                let start = out.len();
                out.extend_from_slice(element);
                if start > 0 && blends(element) {
                    // It must not blend with its own shadow.
                    let layer = group_layer(1.0, BlendMode::Normal);
                    wrap(&mut out, start, layer, Transform::IDENTITY);
                }
            }
            Part::Shadow(shadow) => {
                // The element in the colour of the shadow.
                let offset = Transform::translate(shadow.x.into(), shadow.y.into());
                let offset = moved(transform, &offset);
                let opaque = Color {
                    a: 255,
                    ..shadow.color
                };
                let shape = match &hard {
                    Some(hard) if shadow.is_hard => hard,
                    _ => element,
                };
                let mut items = Vec::with_capacity(shape.len() + 4);
                for item in shape {
                    items.push(silhouette(&item.inside(&offset), opaque)?);
                }
                if shadow.std_dev > 0.0 {
                    let blur = Layer::Filter(Effect::Blur {
                        std_dev: shadow.std_dev,
                    });
                    wrap(&mut items, 0, blur, *transform);
                }
                let hidden = hard.as_ref().filter(|_| shadow.is_outside);
                if let Some(hidden) = hidden {
                    let start = items.len();
                    items.extend_from_slice(hidden);
                    wrap(&mut items, start, Layer::Erase, Transform::IDENTITY);
                }
                if shadow.color.a < 255 || hidden.is_some() {
                    let opacity = f32::from(shadow.color.a) / 255.0;
                    let layer = group_layer(opacity, BlendMode::Normal);
                    wrap(&mut items, 0, layer, Transform::IDENTITY);
                }
                out.append(&mut items);
            }
            Part::Flood(color) => out.push(DisplayItem::Fill {
                shape: Shape::Rounded(RoundedRect::sharp(region)),
                paint: Paint::Solid(*color),
                transform: *transform,
            }),
        }
    }
    Some((out, is_exact))
}

/// `offset` in the coordinates outside of `transform`.
fn moved(transform: &Transform, offset: &Transform) -> Transform {
    let [a, b, c, d, ..] = transform.0;
    let [.., x, y] = offset.0;
    Transform::translate(a * x + c * y, b * x + d * y)
}

/// The item in one colour, as transparent as it was.
fn silhouette(item: &DisplayItem, color: Color) -> Option<DisplayItem> {
    let mut item = item.clone();
    match &mut item {
        DisplayItem::Fill { paint, .. } | DisplayItem::Stroke { paint, .. } => match paint {
            Paint::Solid(c) => *c = Color { a: c.a, ..color },
            Paint::Gradient(gradient) => {
                for stop in &mut gradient.stops {
                    stop.color = Color {
                        a: stop.color.a,
                        ..color
                    };
                }
            }
            Paint::Image(image) if image.image.is_opaque() => *paint = Paint::Solid(color),
            Paint::Image(_) => return None,
        },
        DisplayItem::Push { layer, .. } => match layer {
            Layer::Filter(Effect::DropShadow { .. }) => return None,
            // Colours blend, but not their opacity.
            Layer::Group { blend, .. } => *blend = BlendMode::Normal,
            Layer::Filter(Effect::Blur { .. }) | Layer::Clip(_) | Layer::Mask | Layer::Erase => {}
        },
        DisplayItem::Pop => {}
        DisplayItem::Shadow { .. } | DisplayItem::Glyphs { .. } | DisplayItem::Backdrop { .. } => {
            return None;
        }
    }
    Some(item)
}

/// Whether nothing shines through the element, except at its edges.
fn is_opaque(element: &[DisplayItem]) -> bool {
    element.iter().all(|item| match item {
        DisplayItem::Fill { paint, .. } | DisplayItem::Stroke { paint, .. } => match paint {
            Paint::Solid(color) => color.a == 255,
            Paint::Gradient(gradient) => gradient.stops.iter().all(|stop| stop.color.a == 255),
            Paint::Image(image) => image.image.is_opaque(),
        },
        DisplayItem::Push { layer, .. } => match layer {
            Layer::Group { opacity, .. } => *opacity == 1.0,
            Layer::Clip(_) => true,
            Layer::Filter(_) | Layer::Mask | Layer::Erase => false,
        },
        DisplayItem::Pop => true,
        DisplayItem::Shadow { .. } | DisplayItem::Glyphs { .. } | DisplayItem::Backdrop { .. } => {
            false
        }
    })
}

/// The element, opaque wherever it can be seen at all, or `None` if that isn't possible.
fn hardened(element: &[DisplayItem]) -> Option<Vec<DisplayItem>> {
    let mut items = element.to_vec();
    for item in &mut items {
        match item {
            DisplayItem::Fill { paint, .. } | DisplayItem::Stroke { paint, .. } => match paint {
                Paint::Solid(color) => color.a = 255,
                Paint::Gradient(gradient) => {
                    for stop in &mut gradient.stops {
                        // It isn't visible everywhere.
                        if stop.color.a == 0 {
                            return None;
                        }
                        stop.color.a = 255;
                    }
                }
                Paint::Image(image) if image.image.is_opaque() => {}
                Paint::Image(_) => return None,
            },
            DisplayItem::Push { layer, .. } => match layer {
                Layer::Group { opacity, blend } => {
                    (*opacity, *blend) = (1.0, BlendMode::Normal);
                }
                Layer::Clip(_) => {}
                Layer::Filter(_) | Layer::Mask | Layer::Erase => return None,
            },
            DisplayItem::Pop => {}
            DisplayItem::Shadow { .. }
            | DisplayItem::Glyphs { .. }
            | DisplayItem::Backdrop { .. } => return None,
        }
    }
    Some(items)
}

/// What a filter does, or `None` if it does something else than blurs and shadows.
fn result(filter: &Filter) -> Option<Stack> {
    let mut results: Vec<Option<Stack>> = Vec::new();
    for node in filter.nodes() {
        // A step can fail as long as nothing uses it.
        let inputs: Option<Vec<Stack>> = node
            .inputs
            .iter()
            .map(|input| match input {
                Input::SourceGraphic => Some(vec![Part::Element { std_dev: 0.0 }]),
                Input::SourceAlpha => Some(vec![Part::Shadow(Shadow::of_element(0.0))]),
                Input::Result(index) => results.get(*index)?.clone(),
            })
            .collect();
        // Only the filter as a whole can have a region here.
        let inputs = inputs.filter(|_| node.subregion == Subregion::default());
        let is_linear = node.color_interpolation != ColorInterpolation::Srgb;
        results.push(inputs.and_then(|inputs| step(&node.primitive, &inputs, is_linear)));
    }
    results.pop()?
}

/// The result of one step.
fn step<I>(primitive: &Primitive<I>, inputs: &[Stack], is_linear: bool) -> Option<Stack> {
    let over = |upper: &Stack, lower: &Stack| [lower.as_slice(), upper].concat();
    match (primitive, inputs) {
        (Primitive::Flood(flood), _) => {
            let color = to_color(flood.color.with_opacity(flood.opacity));
            Some(if color.a > 0 {
                vec![Part::Flood(color)]
            } else {
                Vec::new()
            })
        }
        (Primitive::Merge(_), layers) => Some(layers.concat()),
        (Primitive::Blend(blend), [upper, lower])
            if blend.mode == Mode::Normal && !blend.no_composite =>
        {
            Some(over(upper, lower))
        }
        (Primitive::Composite(composite), [first, second]) => match composite.operator {
            CompositeOperator::Over => Some(over(first, second)),
            // A colour in the shape of the element.
            CompositeOperator::In => {
                let ([Part::Flood(color)], [shape]) = (&first[..], &second[..]) else {
                    return None;
                };
                let shape = match *shape {
                    Part::Element { std_dev } => Shadow::of_element(std_dev),
                    Part::Shadow(shadow) => shadow,
                    Part::Flood(_) => return None,
                };
                Some(vec![Part::Shadow(Shadow {
                    color: faded(*color, f32::from(shape.color.a) / 255.0),
                    ..shape
                })])
            }
            // Figma cuts the element out of its shadow.
            CompositeOperator::Out => match (&first[..], &second[..]) {
                ([Part::Shadow(shadow)], [Part::Shadow(element)]) if element.is_shape() => {
                    Some(vec![Part::Shadow(Shadow {
                        is_outside: true,
                        ..*shadow
                    })])
                }
                _ => None,
            },
            _ => None,
        },
        (Primitive::Offset(offset), [input]) => {
            let is_still = offset.dx == 0.0 && offset.dy == 0.0;
            let moved = input.iter().map(|part| match part {
                Part::Shadow(s) if !s.is_outside => Some(Part::Shadow(Shadow {
                    x: s.x + offset.dx,
                    y: s.y + offset.dy,
                    ..*s
                })),
                other => is_still.then_some(*other),
            });
            moved.collect()
        }
        (Primitive::GaussianBlur(blur), [input]) => {
            blurred(input, even(blur.std_dev_x, blur.std_dev_y)?)
        }
        (Primitive::ColorMatrix(ColorMatrix::Matrix(matrix)), [input]) => match &input[..] {
            _ if *matrix == ColorMatrix::IDENTITY => Some(input.clone()),
            [] => Some(Vec::new()),
            [Part::Shadow(shadow)] => {
                let factor = matrix[18];
                let color = recolored(shadow.color, matrix, is_linear)?;
                // More than opaque isn't possible. That changes the shape of a smooth edge.
                if factor * f32::from(shadow.color.a) > 255.5 {
                    let is_hard = shadow.is_hard || factor >= HARD;
                    if !is_hard || shadow.std_dev > 0.0 {
                        return None;
                    }
                }
                Some(vec![Part::Shadow(Shadow {
                    color,
                    is_hard: shadow.is_hard || factor >= HARD,
                    ..*shadow
                })])
            }
            _ => None,
        },
        // The shadow of most tutorials: `<feFuncA type="linear" slope="0.5"/>`.
        (Primitive::ComponentTransfer(transfer), [input]) => {
            let others = [&transfer.red, &transfer.green, &transfer.blue];
            let is_alpha = others.iter().all(|f| **f == TransferFunction::Identity);
            let factor = match &transfer.alpha {
                TransferFunction::Identity => 1.0,
                TransferFunction::Linear { slope, intercept } if *intercept == 0.0 => *slope,
                TransferFunction::Table(table) if table.len() == 2 && table[0] == 0.0 => table[1],
                _ => return None,
            };
            let [Part::Shadow(shadow)] = input[..] else {
                return None;
            };
            (is_alpha && (0.0..=1.0).contains(&factor)).then(|| {
                vec![Part::Shadow(Shadow {
                    color: faded(shadow.color, factor),
                    ..shadow
                })]
            })
        }
        (Primitive::DropShadow(shadow), [input]) => {
            let [Part::Element { std_dev }] = input[..] else {
                return None;
            };
            let blur = even(shadow.std_dev_x, shadow.std_dev_y)?;
            let part = Shadow {
                x: shadow.dx,
                y: shadow.dy,
                std_dev: std_dev.hypot(blur),
                color: to_color(shadow.color.with_opacity(shadow.opacity)),
                is_hard: false,
                is_outside: false,
            };
            Some(vec![Part::Shadow(part), Part::Element { std_dev }])
        }
        _ => None,
    }
}

fn blurred(input: &Stack, blur: f32) -> Option<Stack> {
    if blur == 0.0 || input.is_empty() {
        return Some(input.clone());
    }
    match input[..] {
        [Part::Element { std_dev }] => Some(vec![Part::Element {
            std_dev: std_dev.hypot(blur),
        }]),
        [Part::Shadow(shadow)] if !shadow.is_outside => Some(vec![Part::Shadow(Shadow {
            std_dev: shadow.std_dev.hypot(blur),
            ..shadow
        })]),
        _ => None,
    }
}

/// The deviation on both axes, if it is about the same.
fn even(x: f32, y: f32) -> Option<f32> {
    let difference = (x - y).abs();
    (difference <= 0.05 * x.max(y)).then_some((x + y) / 2.0)
}

/// The colour of a shadow after a colour matrix, or `None` if that isn't one colour any more.
fn recolored(color: Color, matrix: &[f32; 20], is_linear: bool) -> Option<Color> {
    let [r, g, b, a] = [color.r, color.g, color.b, color.a].map(|c| f32::from(c) / 255.0);
    let curve = |value: f32| if is_linear { linear(value) } else { value };
    let known = [curve(r), curve(g), curve(b)];
    let row = |index: usize| {
        let row = &matrix[index * 5..][..5];
        let sum = row[0] * known[0] + row[1] * known[1] + row[2] * known[2] + row[4];
        (sum, row[3])
    };
    let mut channels = [0.0; 3];
    for (index, channel) in channels.iter_mut().enumerate() {
        let (value, from_alpha) = row(index);
        if from_alpha != 0.0 {
            return None;
        }
        let value = value.clamp(0.0, 1.0);
        *channel = if is_linear { encoded(value) } else { value };
    }
    let (everywhere, factor) = row(3);
    // Otherwise, there would be something outside of the shape, too.
    if everywhere != 0.0 {
        return None;
    }
    let [r, g, b] = channels;
    Some(to_color(FilterColor::new(
        r,
        g,
        b,
        (a * factor).clamp(0.0, 1.0),
    )))
}

/// The gamma curve of sRGB.
fn encoded(value: f32) -> f32 {
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

fn to_color(color: FilterColor) -> Color {
    let [r, g, b, a] =
        [color.r, color.g, color.b, color.a].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color::rgba(r, g, b, a)
}

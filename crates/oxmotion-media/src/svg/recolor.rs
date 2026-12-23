//! Drawings that differ only in their colour.

use oxmotion_core::{Color, DisplayItem, Drawing, Filter, Layer, Paint};

/// Two colours that hardly any file has. Neither is as bright as the other.
const COLORS: [Color; 2] = [
    Color::rgba(17, 203, 94, 255),
    Color::rgba(201, 38, 155, 255),
];

/// A drawing whose `currentColor` can be exchanged. Reading the file again takes much longer.
pub(super) struct Template {
    /// With the first of `COLORS`.
    drawing: Drawing,
    /// Whether the colour can be transparent, too. That can change what a shadow consists of.
    is_simple: bool,
}

impl Template {
    /// Draws with two colours. If that makes another difference than the colours, `None`.
    pub(super) fn new(draw: impl Fn(Color) -> Result<Drawing, String>) -> Option<Self> {
        let [first, second] = COLORS;
        let drawing = draw(first).ok()?;
        if recolored(&drawing, second) != draw(second).ok()? {
            return None;
        }
        let is_simple = |item: &DisplayItem| {
            let DisplayItem::Push { layer, .. } = item else {
                return true;
            };
            !matches!(layer, Layer::Filter(_) | Layer::Erase)
        };
        Some(Template {
            is_simple: drawing.items.iter().all(is_simple),
            drawing,
        })
    }

    pub(super) fn colored(&self, color: Color) -> Option<Drawing> {
        let is_possible = color.a == 255 || self.is_simple;
        is_possible.then(|| recolored(&self.drawing, color))
    }
}

/// The drawing with another colour in the place of the first of `COLORS`.
fn recolored(drawing: &Drawing, color: Color) -> Drawing {
    let change = |old: &mut Color| {
        if (Color { a: 255, ..*old }) == COLORS[0] {
            let opacity = f32::from(old.a) * f32::from(color.a) / 255.0;
            *old = Color {
                a: opacity.round() as u8,
                ..color
            };
        }
    };
    let mut drawing = drawing.clone();
    for item in &mut drawing.items {
        match item {
            DisplayItem::Fill { paint, .. } | DisplayItem::Stroke { paint, .. } => match paint {
                Paint::Solid(color) => change(color),
                Paint::Gradient(gradient) => {
                    gradient.stops.iter_mut().for_each(|s| change(&mut s.color));
                }
                Paint::Image(_) => {}
            },
            DisplayItem::Push {
                layer: Layer::Filter(Filter::DropShadow { color, .. }),
                ..
            } => change(color),
            _ => {}
        }
    }
    drawing
}

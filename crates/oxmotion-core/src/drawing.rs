use crate::{DisplayItem, Image, Paint};

/// A drawing made of shapes, such as an SVG file. It is sharp at any size.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawing {
    pub width: f64,
    pub height: f64,
    /// What it consists of, in a rectangle of this size at (0, 0). Nothing is drawn outside of
    /// it, and it blends only with itself.
    pub items: Vec<DisplayItem>,
    /// What of its file is missing in it, for the user: `contains text, which isn't drawn`.
    pub problems: Vec<String>,
}

impl Drawing {
    /// About how much memory it takes.
    pub fn bytes(&self) -> usize {
        let items = self.items.iter().map(|item| {
            let (points, paint) = match item {
                DisplayItem::Fill { shape, paint, .. } => (shape.elements(), Some(paint)),
                DisplayItem::Stroke { outline, paint, .. } => {
                    (outline.elements().len(), Some(paint))
                }
                DisplayItem::Push {
                    layer: crate::Layer::Clip(shape),
                    ..
                } => (shape.elements(), None),
                _ => (0, None),
            };
            let image = match paint {
                Some(Paint::Image(paint)) => Image::bytes(&paint.image),
                _ => 0,
            };
            size_of::<DisplayItem>() + points * size_of::<kurbo::PathEl>() + image
        });
        items.sum()
    }
}

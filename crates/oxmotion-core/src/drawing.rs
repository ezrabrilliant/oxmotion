use crate::{DisplayItem, Layer};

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
    /// About how much memory it takes, without its images. Drawings can share those.
    pub fn bytes(&self) -> usize {
        let items = self.items.iter().map(|item| {
            let points = match item {
                DisplayItem::Fill { shape, .. }
                | DisplayItem::Push {
                    layer: Layer::Clip(shape),
                    ..
                } => shape.elements(),
                DisplayItem::Stroke { outline, .. } => outline.elements().len(),
                _ => 0,
            };
            size_of::<DisplayItem>() + points * size_of::<kurbo::PathEl>()
        });
        items.sum()
    }
}

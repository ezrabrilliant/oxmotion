//! `<Svg>`: a drawing in an SVG file.

use std::sync::Arc;

use oxmotion_core::{DisplayItem, Drawing, Layer, Rect, RoundedRect, Shape, Transform};
use taffy::Size;

use super::{Content, Fit, Picture, Props};

/// How far a drawing can stick out of its box because of rounding, in pixels.
const ROUNDING: f64 = 1e-6;

pub(super) fn picture(drawing: Arc<Drawing>, props: &mut Props<'_>) -> Picture {
    if !drawing.problems.is_empty() {
        let src = props.text("src").unwrap_or_default();
        for problem in &drawing.problems {
            props.note("src", &format!("{src} {problem}"));
        }
    }
    Picture {
        size: Size {
            width: drawing.width as f32,
            height: drawing.height as f32,
        },
        fit: Some(Fit::Contain),
        content: Content::Drawing(drawing),
    }
}

/// Draws the part of a drawing that is inside of `area`. `place` says where the drawing is, in
/// the coordinates of `area`; it doesn't turn it.
pub(super) fn draw(
    drawing: &Drawing,
    place: Transform,
    area: RoundedRect,
    transform: &Transform,
    items: &mut Vec<DisplayItem>,
) {
    let [scale_x, _, _, scale_y, x, y] = place.0;
    let whole = Rect::new(x, y, drawing.width * scale_x, drawing.height * scale_y);
    let visible = whole.intersection(&area.rect);
    if visible.is_empty() || drawing.items.is_empty() {
        return;
    }
    let is_rounded = area.radii.iter().any(|r| r.x > 0.0 && r.y > 0.0);
    let is_clipped = is_rounded || !visible.is_close(&whole, ROUNDING);
    if is_clipped {
        items.push(DisplayItem::Push {
            layer: Layer::Clip(Shape::Rounded(area)),
            transform: *transform,
        });
    }
    let transform = transform.then_inner(&place);
    items.extend(drawing.items.iter().map(|item| item.inside(&transform)));
    if is_clipped {
        items.push(DisplayItem::Pop);
    }
}

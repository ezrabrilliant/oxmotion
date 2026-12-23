//! `<mask>`: a drawing that says how visible another one is.
//!
//! By default its brightness counts: white shows, black hides. oxmotion's layers only know
//! opacity. So white stays white, a grey becomes a white that is as transparent as the grey is
//! dark, and black erases what is below it in the mask.

use std::sync::Arc;

use oxmotion_core::kurbo::{Rect as Bounds, Shape as _};
use oxmotion_core::{
    BlendMode, Color, DisplayItem, Gradient, Layer, Paint, Path, Rect, RoundedRect, Shape,
    Transform,
};
use usvg::{Mask, MaskType};

use super::paint::faded;
use super::reader::{Reader, around, contains, is_straight, rect, wrap};

impl Reader<'_> {
    /// Applies a mask to what was added from `start` on, which is inside of `bounds`. Returns
    /// what is left of `bounds`, unless that is nothing, and whether that needs a group.
    pub(super) fn mask(
        &mut self,
        mask: &Mask,
        outer: &Transform,
        start: usize,
        mut bounds: Rect,
    ) -> Option<(Rect, bool)> {
        let mut needs_group = false;
        if let Some(mask) = mask.mask() {
            (bounds, needs_group) = self.mask(mask, outer, start, bounds)?;
        }
        let (mut items, visible) = self.part(mask.root(), outer);
        if mask.kind() == MaskType::Luminance {
            let is_linear = mask.color_interpolation() == usvg::ColorInterpolation::LinearRGB;
            let Some(light) = Light { is_linear }.items(items) else {
                self.problem("contains a complicated mask, which has no effect");
                return Some((bounds, needs_group));
            };
            items = light;
        }
        let Some(visible) = visible.filter(|_| !items.is_empty()) else {
            self.items.truncate(start);
            return None;
        };

        // Nothing outside of its region is visible.
        let region = rect(mask.rect().to_rect());
        let edge = around(outer, &region);
        let is_whole = is_straight(outer) && contains(&edge, &visible);
        // Most masks are a single white shape, which is the same as a clip.
        if let [
            DisplayItem::Fill {
                shape: Shape::Path(shape),
                paint: Paint::Solid(color),
                transform,
            },
        ] = &items[..]
            && color.a == 255
        {
            if !is_whole {
                let region = Bounds::new(region.x, region.y, region.right(), region.bottom());
                let region = Path {
                    outline: Arc::new(region.to_path(0.0)),
                    rule: Default::default(),
                };
                bounds = self.clip_to(region, outer, start, bounds)?;
            }
            bounds = self.clip_to(shape.clone(), transform, start, bounds)?;
            return Some((bounds, needs_group));
        }
        if !is_whole {
            let layer = Layer::Clip(Shape::Rounded(RoundedRect::sharp(region)));
            wrap(&mut items, 0, layer, *outer);
        }
        wrap(&mut items, 0, Layer::Mask, Transform::IDENTITY);
        self.items.append(&mut items);
        let bounds = bounds.intersection(&visible).intersection(&edge);
        if bounds.is_empty() {
            self.items.truncate(start);
            return None;
        }
        Some((bounds, true))
    }
}

/// Turns brightness into opacity.
struct Light {
    is_linear: bool,
}

impl Light {
    /// White shapes that are as opaque as these are bright, or `None` if that isn't possible.
    fn items(&self, items: Vec<DisplayItem>) -> Option<Vec<DisplayItem>> {
        let mut out: Vec<DisplayItem> = Vec::with_capacity(items.len());
        // For each open layer, whether it is a group. Erasing in it doesn't reach what is below.
        let mut open = Vec::new();
        for item in items {
            match &item {
                DisplayItem::Fill { paint, .. } | DisplayItem::Stroke { paint, .. } => {
                    let (light, shade) = self.paints(paint)?;
                    let has_content = out
                        .iter()
                        .any(|item| !matches!(item, DisplayItem::Push { .. } | DisplayItem::Pop));
                    if let Some(shade) = shade
                        && has_content
                    {
                        if open.contains(&true) {
                            return None;
                        }
                        out.push(DisplayItem::Push {
                            layer: Layer::Erase,
                            transform: Transform::IDENTITY,
                        });
                        out.push(painted(&item, shade));
                        out.push(DisplayItem::Pop);
                    }
                    if let Some(light) = light {
                        out.push(painted(&item, light));
                    }
                }
                DisplayItem::Push { layer, .. } => {
                    match layer {
                        Layer::Clip(_) => open.push(false),
                        Layer::Filter(_) => open.push(true),
                        Layer::Group { blend, .. } if *blend == BlendMode::Normal => {
                            open.push(true);
                        }
                        // Mixing colours, and masks in masks.
                        Layer::Group { .. } | Layer::Mask | Layer::Erase => return None,
                    }
                    out.push(item);
                }
                DisplayItem::Pop => {
                    open.pop();
                    out.push(item);
                }
                DisplayItem::Shadow { .. } | DisplayItem::Glyphs { .. } => return None,
            }
        }
        let is_empty = out
            .iter()
            .all(|item| matches!(item, DisplayItem::Push { .. } | DisplayItem::Pop));
        Some(if is_empty { Vec::new() } else { out })
    }

    /// What to add for this paint, and what to erase before, unless it is nothing.
    fn paints(&self, paint: &Paint) -> Option<(Option<Paint>, Option<Paint>)> {
        let light = |color: Color| {
            let white = Color::rgba(255, 255, 255, color.a);
            faded(white, self.brightness(color))
        };
        match paint {
            Paint::Solid(color) => {
                let light = light(*color);
                Some((
                    (light.a > 0).then_some(Paint::Solid(light)),
                    (light.a < color.a).then_some(Paint::Solid(*color)),
                ))
            }
            Paint::Gradient(gradient) => {
                let mut bright = gradient.clone();
                for stop in &mut bright.stops {
                    stop.color = light(stop.color);
                }
                let alpha = |g: &Gradient| g.stops.iter().map(|s| s.color.a).collect::<Vec<u8>>();
                let (after, before) = (alpha(&bright), alpha(gradient));
                Some((
                    after
                        .iter()
                        .any(|a| *a > 0)
                        .then(|| Paint::Gradient(bright)),
                    (after != before).then(|| Paint::Gradient(gradient.clone())),
                ))
            }
            Paint::Image(_) => None,
        }
    }

    /// From 0 to 1.
    fn brightness(&self, color: Color) -> f32 {
        let [r, g, b] = [color.r, color.g, color.b].map(|channel| {
            let value = f32::from(channel) / 255.0;
            if self.is_linear { linear(value) } else { value }
        });
        (0.2126 * r + 0.7152 * g + 0.0722 * b).min(1.0)
    }
}

fn painted(item: &DisplayItem, new: Paint) -> DisplayItem {
    let mut item = item.clone();
    if let DisplayItem::Fill { paint, .. } | DisplayItem::Stroke { paint, .. } = &mut item {
        *paint = new;
    }
    item
}

/// Undoes the gamma curve of sRGB.
pub(super) fn linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

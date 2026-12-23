//! `<mask>`: a drawing that says how visible another one is.
//!
//! By default its brightness counts: white shows, black hides. oxmotion's layers only know
//! opacity. So white stays white, a grey becomes a white that is as transparent as the grey is
//! dark, and black erases what is below it in the mask.

use std::sync::Arc;

use oxmotion_core::kurbo::{Rect as Bounds, Shape as _};
use oxmotion_core::{
    BlendMode, Color, DisplayItem, Filter, Gradient, GradientStop, Layer, Paint, Path, Rect,
    RoundedRect, Shape, Transform,
};
use usvg::{Mask, MaskType};

use super::paint::faded;
use super::reader::{Reader, around, contains, is_straight, rect, wrap};

/// How many items the copies of dark groups can have, which hide what is below them.
const MAX_ITEMS: usize = 100_000;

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
            let mut light = Light {
                is_linear: mask.color_interpolation() == usvg::ColorInterpolation::LinearRGB,
                is_inverted: false,
                left: MAX_ITEMS,
            };
            let mut lit = Lit::default();
            if light.items(&items, &mut Vec::new(), &mut lit).is_none() {
                self.problem("contains a complicated mask, which has no effect");
                return Some((bounds, needs_group));
            }
            items = if lit.has_content {
                lit.items
            } else {
                Vec::new()
            };
            self.count(items.len(), 0);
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
    /// Whether darkness becomes opacity instead.
    is_inverted: bool,
    /// How many items it can still add.
    left: usize,
}

/// White shapes that are as opaque as some others are bright.
#[derive(Default)]
struct Lit {
    items: Vec<DisplayItem>,
    /// Whether there is anything to see.
    has_content: bool,
    /// Whether the others are darker than white somewhere, so that they hide what is below.
    is_dark: bool,
    /// Whether any of the others is neither black nor white.
    is_gray: bool,
}

impl Light {
    /// Converts items, or returns `None` if that isn't possible. `clips` are the open ones
    /// around them.
    fn items(
        &mut self,
        mut items: &[DisplayItem],
        clips: &mut Vec<DisplayItem>,
        out: &mut Lit,
    ) -> Option<()> {
        while let Some((item, rest)) = items.split_first() {
            let DisplayItem::Push { layer, .. } = item else {
                let (DisplayItem::Fill { paint, .. } | DisplayItem::Stroke { paint, .. }) = item
                else {
                    return None;
                };
                let (light, shade) = self.paints(paint)?;
                out.is_gray |= self.is_gray(paint);
                if let Some(shade) = shade {
                    out.is_dark = true;
                    if out.has_content {
                        self.erase(&[painted(item, shade)], clips, out)?;
                    }
                }
                if let Some(light) = light {
                    out.items.push(painted(item, light));
                    out.has_content = true;
                }
                items = rest;
                continue;
            };
            let content = &rest[..inside(rest)];
            let (whole, rest) = items.split_at(content.len() + 2);
            items = rest;
            match layer {
                Layer::Clip(_) => {
                    clips.push(item.clone());
                    out.items.push(item.clone());
                    self.items(content, clips, out)?;
                    out.items.push(DisplayItem::Pop);
                    clips.pop();
                }
                // Such a group is drawn on its own, and then hides what is below as a whole.
                Layer::Filter(Filter::Blur { .. })
                | Layer::Group {
                    blend: BlendMode::Normal,
                    ..
                } => {
                    let mut group = Lit::default();
                    self.items(content, &mut Vec::new(), &mut group)?;
                    out.is_gray |= group.is_gray;
                    if group.is_dark {
                        out.is_dark = true;
                        if out.has_content && group.is_gray {
                            // That is exact where the group is opaque.
                            self.erase(whole, clips, out)?;
                        } else if out.has_content {
                            let mut dark = Lit::default();
                            self.is_inverted = !self.is_inverted;
                            let result = self.items(whole, &mut Vec::new(), &mut dark);
                            self.is_inverted = !self.is_inverted;
                            result?;
                            self.erase(&dark.items, clips, out)?;
                        }
                    }
                    if group.has_content {
                        out.items.push(item.clone());
                        out.items.append(&mut group.items);
                        out.items.push(DisplayItem::Pop);
                        out.has_content = true;
                    }
                }
                // Mixing colours, shadows, and masks in masks.
                Layer::Group { .. } | Layer::Filter(_) | Layer::Mask | Layer::Erase => return None,
            }
        }
        Some(())
    }

    /// Hides what is below these items.
    fn erase(&mut self, items: &[DisplayItem], clips: &[DisplayItem], out: &mut Lit) -> Option<()> {
        self.left = self.left.checked_sub(items.len() + 2 * clips.len() + 2)?;
        out.items.push(DisplayItem::Push {
            layer: Layer::Erase,
            transform: Transform::IDENTITY,
        });
        // The clips around it don't reach into this layer.
        out.items.extend_from_slice(clips);
        out.items.extend_from_slice(items);
        out.items.extend(clips.iter().map(|_| DisplayItem::Pop));
        out.items.push(DisplayItem::Pop);
        Some(())
    }

    /// What to add for this paint, and what to erase before, unless it is nothing.
    fn paints(&self, paint: &Paint) -> Option<(Option<Paint>, Option<Paint>)> {
        match paint {
            Paint::Solid(color) => {
                let (light, shade) = (self.light(*color), self.shade(*color));
                Some((
                    (light.a > 0).then_some(Paint::Solid(light)),
                    (light.a < color.a).then_some(Paint::Solid(shade)),
                ))
            }
            Paint::Gradient(gradient) => {
                let stops = self.stops(&gradient.stops);
                let is_dark = stops.iter().any(|s| self.light(s.color).a < s.color.a);
                let with = |change: &dyn Fn(Color) -> Color| {
                    let stops = stops.iter().map(|stop| GradientStop {
                        color: change(stop.color),
                        ..*stop
                    });
                    Gradient {
                        stops: stops.collect(),
                        ..gradient.clone()
                    }
                };
                let light = with(&|color| self.light(color));
                let is_bright = light.stops.iter().any(|stop| stop.color.a > 0);
                let shade = is_dark.then(|| with(&|color| self.shade(color)));
                Some((
                    is_bright.then_some(Paint::Gradient(light)),
                    shade.map(Paint::Gradient),
                ))
            }
            Paint::Image(_) => None,
        }
    }

    /// White that is as opaque as the colour is bright.
    fn light(&self, color: Color) -> Color {
        let white = Color::rgba(255, 255, 255, color.a);
        faded(white, self.brightness(color))
    }

    /// What to erase so that the light on top of it hides as much as the colour does.
    fn shade(&self, color: Color) -> Color {
        let [all, light] = [color.a, self.light(color).a].map(|a| f32::from(a) / 255.0);
        let a = if color.a == 255 {
            1.0
        } else {
            (all - light) / (1.0 - light)
        };
        Color {
            a: (a * 255.0).round() as u8,
            ..color
        }
    }

    /// The stops with others between those that differ in more than one way. Between them, the
    /// light isn't a straight line.
    fn stops(&self, stops: &[GradientStop]) -> Vec<GradientStop> {
        const STEPS: u8 = 8;
        let mut out = Vec::with_capacity(stops.len());
        for (index, stop) in stops.iter().enumerate() {
            out.push(*stop);
            let Some(next) = stops.get(index + 1) else {
                break;
            };
            let (from, to) = (stop.color, next.color);
            let is_curve = (from.a != to.a || self.is_linear)
                && (from.r, from.g, from.b) != (to.r, to.g, to.b);
            if !is_curve || next.offset <= stop.offset {
                continue;
            }
            for step in 1..STEPS {
                let t = f32::from(step) / f32::from(STEPS);
                let mix =
                    |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
                out.push(GradientStop {
                    offset: stop.offset + (next.offset - stop.offset) * t,
                    color: Color::rgba(
                        mix(from.r, to.r),
                        mix(from.g, to.g),
                        mix(from.b, to.b),
                        mix(from.a, to.a),
                    ),
                });
            }
        }
        out
    }

    fn is_gray(&self, paint: &Paint) -> bool {
        let is_gray = |color: Color| !matches!(self.brightness(color), 0.0 | 1.0);
        match paint {
            Paint::Solid(color) => is_gray(*color),
            Paint::Gradient(gradient) => gradient.stops.iter().any(|stop| is_gray(stop.color)),
            Paint::Image(_) => true,
        }
    }

    /// From 0 to 1.
    fn brightness(&self, color: Color) -> f32 {
        let [r, g, b] = [color.r, color.g, color.b].map(|channel| {
            let value = f32::from(channel) / 255.0;
            if self.is_linear { linear(value) } else { value }
        });
        let brightness = (0.2126 * r + 0.7152 * g + 0.0722 * b).min(1.0);
        if self.is_inverted {
            1.0 - brightness
        } else {
            brightness
        }
    }
}

/// How many items there are before the end of the layer that they are in.
fn inside(items: &[DisplayItem]) -> usize {
    let mut depth = 0u32;
    let end = items.iter().position(|item| {
        match item {
            DisplayItem::Push { .. } => depth += 1,
            DisplayItem::Pop if depth == 0 => return true,
            DisplayItem::Pop => depth -= 1,
            _ => {}
        }
        false
    });
    end.expect("each layer ends")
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

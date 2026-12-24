use std::borrow::Cow;

use glifo::{FontEmbolden, Glyph, GlyphSkipReason};
use oxmotion_core::{
    Color, DisplayItem, DisplayList, Filter, GlyphRun, ImagePaint, Layer, Paint, RoundedRect,
    Shape, Transform,
};
use vello_common::kurbo::{
    self, Affine, BezPath, Diagonal2, Rect, Shape as _, Size, StrokeCtx, StrokeOpts,
};
use vello_common::paint::{Image, ImageSource};
use vello_common::peniko::{BlendMode, Compose, Fill, ImageQuality, ImageSampler, Mix};

use crate::RasterError;
use crate::canvas::Canvas;
use crate::convert::{
    affine, blend, color, fill_rule, filter, font, gradient, outline, rect, rounded, without,
};
use crate::image::{Part, enlarged, parts, pixmap};
use crate::shadow::{REACH, SoftShadow, is_soft};
use crate::trim::trim;
use crate::turns::beyond_turns;

/// Limits the area of vello's bitmap for a filter to that of the bitmap around it, with
/// this many pixels added to both the width and the height.
///
/// Zooming in scales blurs too, without a limit, until the bitmap needs gigabytes or vello
/// panics. A blur adds 3 standard deviations on each side. If it is as large on both axes,
/// its deviation is capped at 600 pixels of the frame, or at 424 if it is turned by 45°.
///
/// It is the area that counts, because a shadow can be far away from what casts it: a
/// filter that adds little on one axis may add more on the other.
///
/// In a frame of 1920x1080, a release build then takes up to 0.7 seconds for a blur or drop
/// shadow that is zoomed in. The slowest filter is a far drop shadow that is only blurred by
/// a pixel or two, with 1.2 seconds. These times are for a single filter; those of nested
/// filters add up. Box shadows rarely need a filter: see `SoftShadow`.
const MAX_FILTER_REACH: f64 = 3600.0;

/// How far the edge of a stroke can be from where it belongs, in pixels.
const STROKE_ERROR: f64 = 0.05;

/// The longest side that bitmaps can have, in pixels.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    /// Of those that vello draws into, for filters.
    pub layer: f64,
    pub image: f64,
}

/// Draws a list on an empty canvas.
pub(crate) fn paint<C: Canvas>(
    list: &DisplayList,
    canvas: &mut C,
    limits: Limits,
) -> Result<(), RasterError> {
    let size = Size::new(list.width.into(), list.height.into());
    let mut painter = Painter {
        canvas,
        open: Vec::new(),
        clips: Vec::new(),
        shadows: Vec::new(),
        strokes: StrokeCtx::default(),
        frame: size,
        size,
        limits,
    };
    for item in &list.items {
        painter.draw(item)?;
    }
    while !painter.open.is_empty() {
        painter.pop();
    }
    Ok(())
}

/// How much of its reach a filter can keep on each axis, from 0 to 1, if the bitmap around
/// it has this size. `max_side` is the widest or highest bitmap vello can draw.
fn kept_reach(size: Size, reach: Size, max_side: f64) -> (f64, f64) {
    let area = (size.width + MAX_FILTER_REACH) * (size.height + MAX_FILTER_REACH);
    let kept = |side: f64, reach: f64, other_side: f64, other_reach: f64| {
        let longest = area / (other_side + other_reach.min(MAX_FILTER_REACH));
        // vello rounds up what it adds on each side, to a multiple of 4 pixels.
        let room = longest.min(max_side - 8.0) - side;
        (room.max(0.0) / reach).min(1.0)
    };
    (
        kept(size.width, reach.width, size.height, reach.height),
        kept(size.height, reach.height, size.width, reach.width),
    )
}

/// What a `Pop` has to undo.
enum Open<'a> {
    Clip,
    Group,
    /// With the clips that don't apply to it.
    Mask(Vec<Clip<'a>>),
    /// With the clips that became layers when the filter started, and the size before it.
    Filter(Vec<Clip<'a>>, Size),
}

/// The shape of a clip and its transform.
type Clip<'a> = (&'a Shape, &'a Transform);

struct Painter<'a, 'list, C> {
    canvas: &'a mut C,
    open: Vec<Open<'list>>,
    /// The clip paths in effect, outermost first.
    clips: Vec<Clip<'list>>,
    /// The pictures of the shadows so far. Elements that look the same share one.
    shadows: Vec<(SoftShadow, Color, ImageSource)>,
    /// Memory for turning strokes into shapes.
    strokes: StrokeCtx,
    frame: Size,
    /// The size of the bitmap vello draws into: the frame's, or that of the open filter.
    size: Size,
    limits: Limits,
}

impl<'list, C: Canvas> Painter<'_, 'list, C> {
    fn draw(&mut self, item: &'list DisplayItem) -> Result<(), RasterError> {
        match item {
            DisplayItem::Fill {
                shape,
                paint,
                transform,
            } => {
                if let Shape::Path(path) = shape
                    && self.outside(&path.outline, transform, 0.0)
                {
                    return Ok(());
                }
                self.with_paint(paint, transform, |painter| {
                    painter.with_outline(shape, transform, C::fill_path);
                });
            }
            DisplayItem::Stroke {
                outline,
                stroke,
                paint,
                transform,
            } => {
                // Square caps can reach beyond the radius on a diagonal. A miter
                // can reach farther still, up to the miter limit times the radius.
                let reach = 0.5 * stroke.width.abs() * stroke.miter_limit.abs().max(2.0);
                if self.outside(outline, transform, reach) {
                    return Ok(());
                }
                self.with_paint(paint, transform, |painter| {
                    painter.stroke(outline, stroke, transform);
                });
            }
            DisplayItem::Shadow {
                shape,
                std_dev,
                color: c,
                cutout,
                transform,
            } => {
                self.canvas.set_transform(affine(transform));
                self.shadow(shape, *std_dev, *c, cutout, transform);
            }
            DisplayItem::Glyphs { run, transform } => self.glyphs(run, transform)?,
            // Before a list gets here, `Backdrops` has replaced them.
            DisplayItem::Backdrop { .. } => {}
            DisplayItem::Push { layer, transform } => self.push(layer, transform),
            DisplayItem::Pop => self.pop(),
        }
        Ok(())
    }

    /// A curve stays inside the box of its control points. This matters most
    /// when drawing the whole scene behind a small piece of frosted glass.
    fn outside(&self, path: &BezPath, transform: &Transform, reach: f64) -> bool {
        let visible = self.bitmap();
        let transform = affine(transform);
        // Avoid scanning long paths when we already know they touch the bitmap.
        if let Some(kurbo::PathEl::MoveTo(start)) = path.elements().first()
            && visible.contains(transform * *start)
        {
            return false;
        }
        let bounds = path.control_box().inflate(reach, reach);
        let bounds = transform.transform_rect_bbox(bounds);
        bounds.x1 < visible.x0
            || bounds.x0 > visible.x1
            || bounds.y1 < visible.y0
            || bounds.y0 > visible.y1
    }

    /// Calls `draw` with this transform and paint, which may take several rounds.
    fn with_paint(&mut self, paint: &Paint, transform: &Transform, draw: impl Fn(&mut Self)) {
        self.canvas.set_transform(affine(transform));
        match paint {
            Paint::Solid(c) => {
                self.canvas.set_paint(color(*c));
                draw(self);
            }
            Paint::Gradient(g) => {
                let (gradient, place) = gradient(g);
                self.canvas.set_paint(gradient);
                self.canvas.set_paint_transform(place);
                draw(self);
                self.canvas.reset_paint_transform();
            }
            Paint::Image(image) => {
                self.with_image(image, transform, draw);
                self.canvas.reset_paint_transform();
            }
        }
    }

    fn with_image(&mut self, paint: &ImagePaint, transform: &Transform, draw: impl Fn(&mut Self)) {
        let place = affine(&transform.then_inner(&paint.place));
        let (first, second) = parts(&paint.image, place, self.limits.image);
        let Some(second) = second else {
            self.set_image(paint, first, transform);
            draw(self);
            return;
        };
        // The sum of both, in a group of its own. Drawing the second over the first would make
        // the edges of the shape thicker.
        self.canvas.push_group(BlendMode::default(), 1.0);
        self.set_image(paint, first, transform);
        draw(self);
        let sum = BlendMode::new(Mix::Normal, Compose::Plus);
        self.canvas.set_blend_mode(sum);
        self.set_image(paint, second, transform);
        draw(self);
        self.canvas.set_blend_mode(BlendMode::default());
        self.canvas.pop_layer();
    }

    /// Paints with one of the copies of an image.
    fn set_image(&mut self, paint: &ImagePaint, part: Part, transform: &Transform) {
        let ImagePaint { image, place } = paint;
        let level = &image.levels()[part.level];
        let place = affine(place) * enlarged(image, level);
        let sampler = ImageSampler {
            quality: self.quality(affine(transform) * place),
            alpha: part.share,
            ..ImageSampler::default()
        };
        let image = self.canvas.add_shared_picture(pixmap(image, level));
        self.canvas.set_paint(Image { image, sampler });
        self.canvas.set_paint_transform(place);
    }

    /// Gives the canvas the outline of `shape`, while it uses the shape's fill rule.
    fn with_outline(
        &mut self,
        shape: &Shape,
        transform: &Transform,
        use_outline: impl FnOnce(&mut C, &BezPath),
    ) {
        self.canvas.set_fill_rule(fill_rule(shape));
        let outline = outline(shape);
        use_outline(self.canvas, &self.trimmed(&outline, transform));
        self.canvas.set_fill_rule(Fill::NonZero);
    }

    /// The path without what is too far away to be drawn.
    fn trimmed<'p>(&self, path: &'p BezPath, transform: &Transform) -> Cow<'p, BezPath> {
        trim(path, affine(transform), self.bitmap())
    }

    /// Draws along an outline.
    ///
    /// vello can do this too, but it doesn't look at the transform when it chooses how exact
    /// the curves are: a small drawing that is scaled up would get corners.
    fn stroke(&mut self, outline: &BezPath, stroke: &kurbo::Stroke, transform: &Transform) {
        let tolerance = STROKE_ERROR / transform.largest_scale();
        let options = StrokeOpts::default();
        kurbo::stroke_with(outline, stroke, &options, tolerance, &mut self.strokes);
        let mut line = Cow::Borrowed(self.strokes.output());
        let more = beyond_turns(outline, stroke, tolerance);
        if !more.is_empty() {
            line.to_mut().extend(more);
        }
        self.canvas.fill_path(&self.trimmed(&line, transform));
    }

    /// Draws a blurred shape, except inside `cutout`.
    ///
    /// vello can also draw a blurred rounded rectangle directly. That isn't faster than a
    /// filter, and its falloff differs visibly from the Gaussian CSS asks for.
    fn shadow(
        &mut self,
        shape: &RoundedRect,
        std_dev: f32,
        c: Color,
        cutout: &RoundedRect,
        transform: &Transform,
    ) {
        let reach = f64::from(std_dev.max(0.0)) * REACH + 1.0;
        let area = rect(shape).inflate(reach, reach);
        let outside = without(area.union(rect(cutout)).to_path(0.1), cutout);
        let outside = self.trimmed(&outside, transform);
        if is_soft(std_dev, transform) {
            let visible = self.visible(transform);
            let shadow = SoftShadow::new(shape, std_dev, visible, self.limits.layer);
            let Some((shadow, corner)) = shadow else {
                return;
            };
            if shadow.pixels() <= C::MAX_SHADOW_PIXELS {
                let place = Affine::translate(corner) * shadow.transform();
                let quality = self.quality(affine(transform) * place);
                self.soft_shadow(shadow, c, place, quality, &outside);
                return;
            }
        }
        let path = rounded(shape);
        self.canvas.set_paint(color(c));
        if std_dev > 0.0 {
            let clips = self.clips_to_layers();
            self.canvas.set_transform(affine(transform));
            self.canvas.push_clip_layer(&outside);
            let size = self.push_filter(Filter::Blur { std_dev }, transform);
            self.canvas.fill_path(&self.trimmed(&path, transform));
            self.pop_filter(size);
            self.canvas.pop_layer();
            self.layers_to_clips(clips);
        } else {
            self.canvas.push_clip_path(&outside);
            self.canvas.fill_path(&self.trimmed(&path, transform));
            self.canvas.pop_clip();
        }
    }

    /// How vello has to interpolate a picture with this transform.
    ///
    /// Straight lines between the pixels are good enough. But if a turn is ignored, the picture
    /// can be off by half a pixel at the other end of a wide frame.
    fn quality(&self, transform: Affine) -> ImageQuality {
        let [_, down, across, ..] = transform.inverse().as_coeffs();
        let slope = down.abs().max(across.abs());
        let moved = slope * self.size.width.max(self.size.height);
        // From here on, it could change a colour by 1/255.
        if C::IGNORES_SMALL_TURNS && slope <= 1.0 / 4096.0 && moved > 0.1 {
            ImageQuality::High
        } else {
            ImageQuality::Medium
        }
    }

    /// Fills `path` with the picture of a shadow. `place` is the picture's own transform.
    fn soft_shadow(
        &mut self,
        shadow: SoftShadow,
        c: Color,
        place: Affine,
        quality: ImageQuality,
        path: &BezPath,
    ) {
        let made = self
            .shadows
            .iter()
            .find(|(s, of, _)| *s == shadow && *of == c);
        let image = if let Some((.., image)) = made {
            image.clone()
        } else {
            let image = self.canvas.add_picture(shadow.picture(c));
            self.shadows.push((shadow, c, image.clone()));
            image
        };
        let sampler = ImageSampler {
            quality,
            ..ImageSampler::default()
        };
        self.canvas.set_paint(Image { image, sampler });
        self.canvas.set_paint_transform(place);
        self.canvas.fill_path(path);
        self.canvas.reset_paint_transform();
    }

    /// The part of an element with this transform that can be seen, in its coordinates.
    fn visible(&self, transform: &Transform) -> Rect {
        affine(transform)
            .inverse()
            .transform_rect_bbox(self.bitmap())
    }

    /// Where something can be seen, in pixels of the frame.
    fn bitmap(&self) -> Rect {
        // Filters also see what is outside of the frame. It doesn't matter on which side.
        let around = self.size - self.frame + Size::new(2.0, 2.0);
        self.frame.to_rect().inflate(around.width, around.height)
    }

    fn glyphs(&mut self, run: &GlyphRun, transform: &Transform) -> Result<(), RasterError> {
        self.canvas.set_transform(affine(transform));
        self.canvas.set_paint(color(run.color));
        let font = font(&run.font);
        // Of the glyphs a call can't draw, vello only reports the first. One call for each
        // glyph finds them all.
        for g in &run.glyphs {
            let mut builder = self
                .canvas
                .glyph_run(&font, affine(transform))
                .font_size(run.size)
                // Hinting moves outlines to whole pixels, so text would wobble while it
                // scales or moves.
                .hint(false)
                .normalized_coords(&run.variations);
            if run.synthetic_bold {
                // Both sides of every stem together get 1/24 of the font size.
                let amount = f64::from(run.size) / 48.0;
                builder = builder.font_embolden(FontEmbolden::new(Diagonal2::new(amount, amount)));
            }
            if let Some(degrees) = run.synthetic_slant {
                let slant = f64::from(degrees).to_radians().tan();
                builder = builder.glyph_transform(Affine::skew(-slant, 0.0));
            }
            let glyph = Glyph {
                id: g.id,
                x: g.x,
                y: g.y,
            };
            if let Err(error) = builder.fill_glyphs(std::iter::once(glyph))
                // Fonts made of pictures have none for spaces and joiners. Those stay blank.
                && error.first_skipped.reason != GlyphSkipReason::NoRenderableRepresentation
            {
                return Err(RasterError::Glyphs {
                    text: run.text.clone(),
                    reason: error.to_string(),
                });
            }
        }
        Ok(())
    }

    fn push(&mut self, layer: &'list Layer, transform: &'list Transform) {
        self.canvas.set_transform(affine(transform));
        let open = match layer {
            Layer::Group {
                opacity,
                blend: mode,
            } => {
                self.canvas.push_group(blend(*mode), *opacity);
                Open::Group
            }
            Layer::Filter(f) => {
                let clips = self.clips_to_layers();
                Open::Filter(clips, self.push_filter(*f, transform))
            }
            Layer::Clip(shape) => {
                self.push_clip((shape, transform));
                Open::Clip
            }
            Layer::Mask | Layer::Erase => {
                // What is masked was clipped before. Twice would make the clip's edge thinner.
                let clips = std::mem::take(&mut self.clips);
                for _ in &clips {
                    self.canvas.pop_clip();
                }
                let compose = if *layer == Layer::Mask {
                    Compose::DestIn
                } else {
                    Compose::DestOut
                };
                let blend = BlendMode::new(Mix::Normal, compose);
                self.canvas.push_group(blend, 1.0);
                Open::Mask(clips)
            }
        };
        self.open.push(open);
    }

    fn pop(&mut self) {
        match self.open.pop() {
            Some(Open::Clip) => {
                self.canvas.pop_clip();
                self.clips.pop();
            }
            Some(Open::Group) => self.canvas.pop_layer(),
            Some(Open::Mask(clips)) => {
                self.canvas.pop_layer();
                for clip in clips {
                    self.push_clip(clip);
                }
            }
            Some(Open::Filter(clips, size)) => {
                self.pop_filter(size);
                self.layers_to_clips(clips);
            }
            None => {}
        }
    }

    /// Opens a filter layer and returns the size to give to `pop_filter`.
    ///
    /// vello's bitmap for the layer is larger than the one around it, by as much as the
    /// filter reaches. A filter that reaches too far is scaled down as a whole, so the
    /// offset of a shadow still fits its blur.
    fn push_filter(&mut self, f: Filter, transform: &Transform) -> Size {
        let transform = affine(transform);
        let reach = filter(f, transform).source_expansion(&transform).size();
        let size = self.size;
        let (scale_x, scale_y) = kept_reach(size, reach, self.limits.layer);
        let kept = transform.then_scale_non_uniform(scale_x, scale_y);
        self.canvas.set_transform(kept);
        self.canvas.push_filter_layer(filter(f, kept));
        self.canvas.set_transform(transform);
        self.size += Size::new(reach.width * scale_x + 8.0, reach.height * scale_y + 8.0);
        size
    }

    fn pop_filter(&mut self, size: Size) {
        self.canvas.pop_layer();
        self.size = size;
    }

    /// Replaces the clip paths in effect with clip layers, and returns them.
    ///
    /// vello applies a clip path to each shape when it is drawn, which is before a
    /// filter: a blur would then spill over the clip's edge. A clip layer applies to the
    /// filtered result. It can't be used everywhere, because blend modes inside it don't
    /// see what is below.
    fn clips_to_layers(&mut self) -> Vec<Clip<'list>> {
        let clips = std::mem::take(&mut self.clips);
        for _ in &clips {
            self.canvas.pop_clip();
        }
        for (shape, transform) in &clips {
            self.canvas.set_transform(affine(transform));
            self.with_outline(shape, transform, C::push_clip_layer);
        }
        clips
    }

    /// Undoes `clips_to_layers`, once the filter's own layer is closed.
    fn layers_to_clips(&mut self, clips: Vec<Clip<'list>>) {
        for _ in &clips {
            self.canvas.pop_layer();
        }
        for clip in clips {
            self.push_clip(clip);
        }
    }

    fn push_clip(&mut self, (shape, transform): Clip<'list>) {
        self.canvas.set_transform(affine(transform));
        self.with_outline(shape, transform, C::push_clip_path);
        self.clips.push((shape, transform));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmaps_stay_below_a_limit() {
        let reaches = [0.0, 100.0, 3_600.0, 3_601.0, 20_000.0, 1e9, f64::INFINITY];
        let frames = [
            (1920.0, 1080.0, 65_408.0),
            (40.0, 40.0, 65_408.0),
            (65_000.0, 1.0, 65_408.0),
            (1920.0, 1080.0, 16_384.0),
            (15_000.0, 1.0, 16_384.0),
        ];
        for (width, height, max_side) in frames {
            let size = Size::new(width, height);
            let area = (width + 3_600.0) * (height + 3_600.0);
            for (x, y) in reaches.iter().flat_map(|x| reaches.map(|y| (*x, y))) {
                let (kept_x, kept_y) = kept_reach(size, Size::new(x, y), max_side);
                let grown = |side: f64, reach: f64, kept: f64| {
                    // An infinite reach keeps nothing of itself.
                    side + if kept > 0.0 { reach * kept } else { 0.0 }
                };
                let (w, h) = (grown(width, x, kept_x), grown(height, y, kept_y));
                let case = format!("{width}x{height} and {x}, {y}: {w}x{h}");
                assert!(w * h <= area * 1.000_001, "{case}");
                assert!(w <= max_side - 8.0 && h <= max_side - 8.0, "{case}");
                let has_room = width + 3_600.0 <= max_side - 8.0;
                if has_room && x <= 3_600.0 && y <= 3_600.0 {
                    assert_eq!((kept_x, kept_y), (1.0, 1.0), "{case}");
                }
            }
        }
    }
}

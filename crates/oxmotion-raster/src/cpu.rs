use glifo::{FontEmbolden, GlyphSkipReason};
use oxmotion_core::{
    DisplayItem, DisplayList, Filter, FrameBuffer, GlyphRun, Layer, Paint, RoundedRect, Shape,
    Transform,
};
use vello_cpu::kurbo::{Affine, Diagonal2, Shape as _, Size};
use vello_cpu::{Glyph, PixmapMut, RenderContext, RenderSettings, Resources};

use crate::convert::{
    affine, blend, color, filter, font, gradient, outline, rect, rounded, without,
};
use crate::{MAX_AREA, MAX_SIDE, RasterError, Rasterizer};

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
/// In a frame of 1920x1080, a release build then takes up to 0.7 seconds for a blur or
/// shadow that is zoomed in. The slowest filter is a far shadow that is only blurred by a
/// pixel or two, with 1.2 seconds. These times are for a single filter; those of nested
/// filters add up.
const MAX_FILTER_REACH: f64 = 3600.0;

/// The widest bitmap vello_cpu 0.5 can draw. It could be a little higher than wide.
const MAX_BITMAP_SIDE: f64 = 65_408.0;

/// Draws with vello_cpu.
pub struct CpuRasterizer {
    threads: u16,
    /// Reused while the frame size and the number of threads stay the same.
    context: Option<RenderContext>,
    resources: Resources,
}

impl CpuRasterizer {
    /// `threads` extra threads share the work of one frame; 0 draws on the calling
    /// thread. Frames with blurs or blurred shadows always use the calling thread only,
    /// because vello_cpu 0.5 can't filter on several.
    pub fn new(threads: u16) -> Self {
        CpuRasterizer {
            threads,
            context: None,
            resources: Resources::new(),
        }
    }

    /// An empty context for this frame.
    fn context(&mut self, width: u16, height: u16, threads: u16) -> RenderContext {
        if let Some(mut context) = self.context.take()
            && (context.width(), context.height()) == (width, height)
            && context.render_settings().num_threads == threads
        {
            context.reset();
            return context;
        }
        let settings = RenderSettings {
            num_threads: threads,
            ..RenderSettings::default()
        };
        RenderContext::new_with(width, height, settings)
    }
}

impl Rasterizer for CpuRasterizer {
    fn render(&mut self, list: &DisplayList) -> Result<FrameBuffer, RasterError> {
        let (width, height) = frame_size(list.width, list.height)?;
        let threads = if list.items.iter().any(needs_filter) {
            0
        } else {
            self.threads
        };
        let mut context = self.context(width, height, threads);
        let mut painter = Painter {
            context: &mut context,
            resources: &mut self.resources,
            open: Vec::new(),
            clips: Vec::new(),
            size: Size::new(width.into(), height.into()),
        };
        for item in &list.items {
            painter.draw(item)?;
        }
        while !painter.open.is_empty() {
            painter.pop();
        }
        context.flush();
        let mut frame = FrameBuffer::new(list.width, list.height);
        let target = PixmapMut::new(width, height, &mut frame.pixels)
            .expect("the buffer holds 4 bytes for each pixel");
        context.render(target, &mut self.resources);
        self.context = Some(context);
        Ok(frame)
    }
}

/// The sides of a frame as vello takes them, if a frame of this size can be drawn.
fn frame_size(width: u32, height: u32) -> Result<(u16, u16), RasterError> {
    let side = |pixels: u32| {
        let pixels = u16::try_from(pixels).ok()?;
        (1..=MAX_SIDE).contains(&pixels).then_some(pixels)
    };
    let fits = u64::from(width) * u64::from(height) <= MAX_AREA;
    match (side(width), side(height)) {
        (Some(width), Some(height)) if fits => Ok((width, height)),
        _ => Err(RasterError::FrameSize { width, height }),
    }
}

/// Whether drawing this item needs one of vello's filter layers.
fn needs_filter(item: &DisplayItem) -> bool {
    match item {
        DisplayItem::Push { layer, .. } => matches!(layer, Layer::Filter(_)),
        DisplayItem::Shadow { std_dev, .. } => *std_dev > 0.0,
        _ => false,
    }
}

/// How much of its reach a filter can keep on each axis, from 0 to 1, if the bitmap around
/// it has this size.
fn kept_reach(size: Size, reach: Size) -> (f64, f64) {
    let area = (size.width + MAX_FILTER_REACH) * (size.height + MAX_FILTER_REACH);
    let kept = |side: f64, reach: f64, other_side: f64, other_reach: f64| {
        let longest = area / (other_side + other_reach.min(MAX_FILTER_REACH));
        // vello rounds up what it adds on each side, to a multiple of 4 pixels.
        let room = longest.min(MAX_BITMAP_SIDE - 8.0) - side;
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
    /// With the clips that became layers when the filter started, and the size before it.
    Filter(Vec<Clip<'a>>, Size),
}

/// The shape of a clip and its transform.
type Clip<'a> = (&'a Shape, &'a Transform);

struct Painter<'a, 'list> {
    context: &'a mut RenderContext,
    resources: &'a mut Resources,
    open: Vec<Open<'list>>,
    /// The clip paths in effect, outermost first.
    clips: Vec<Clip<'list>>,
    /// The size of the bitmap vello draws into: the frame's, or that of the open filter.
    size: Size,
}

impl<'list> Painter<'_, 'list> {
    fn draw(&mut self, item: &'list DisplayItem) -> Result<(), RasterError> {
        match item {
            DisplayItem::Fill {
                shape,
                paint,
                transform,
            } => {
                self.context.set_transform(affine(transform));
                self.set_paint(paint);
                self.fill(shape);
            }
            DisplayItem::Shadow {
                shape,
                std_dev,
                color: c,
                cutout,
                transform,
            } => {
                self.context.set_transform(affine(transform));
                self.context.set_paint(color(*c));
                self.shadow(shape, *std_dev, cutout, transform);
            }
            DisplayItem::Glyphs { run, transform } => self.glyphs(run, transform)?,
            DisplayItem::Push { layer, transform } => self.push(layer, transform),
            DisplayItem::Pop => self.pop(),
        }
        Ok(())
    }

    fn set_paint(&mut self, paint: &Paint) {
        match paint {
            Paint::Solid(c) => self.context.set_paint(color(*c)),
            Paint::Gradient(g) => {
                let (gradient, transform) = gradient(g);
                self.context.set_paint(gradient);
                self.context.set_paint_transform(transform);
            }
        }
    }

    fn fill(&mut self, shape: &Shape) {
        self.context.fill_path(&outline(shape));
        self.context.reset_paint_transform();
    }

    /// Draws a blurred shape with the current paint, except inside `cutout`.
    ///
    /// vello can also draw a blurred rounded rectangle directly, without a filter. That
    /// isn't faster, and its falloff differs visibly from the Gaussian CSS asks for.
    fn shadow(
        &mut self,
        shape: &RoundedRect,
        std_dev: f32,
        cutout: &RoundedRect,
        transform: &Transform,
    ) {
        // A Gaussian is close to 0 after 3 standard deviations.
        let reach = f64::from(std_dev.max(0.0)) * 3.0 + 1.0;
        let area = rect(shape).inflate(reach, reach);
        let outside = without(area.union(rect(cutout)).to_path(0.1), cutout);
        let path = rounded(shape);
        if std_dev > 0.0 {
            let clips = self.clips_to_layers();
            self.context.set_transform(affine(transform));
            self.context.push_clip_layer(&outside);
            let size = self.push_filter(Filter::Blur { std_dev }, transform);
            self.context.fill_path(&path);
            self.pop_filter(size);
            self.context.pop_layer();
            self.layers_to_clips(clips);
        } else {
            self.context.push_clip_path(&outside);
            self.context.fill_path(&path);
            self.context.pop_clip();
        }
    }

    fn glyphs(&mut self, run: &GlyphRun, transform: &Transform) -> Result<(), RasterError> {
        self.context.set_transform(affine(transform));
        self.context.set_paint(color(run.color));
        let font = font(&run.font);
        // Of the glyphs a call can't draw, vello only reports the first. One call for each
        // glyph finds them all.
        for g in &run.glyphs {
            let mut builder = self
                .context
                .glyph_run(self.resources, &font)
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
        self.context.set_transform(affine(transform));
        let open = match layer {
            Layer::Group {
                opacity,
                blend: mode,
            } => {
                self.context
                    .push_layer(None, Some(blend(*mode)), Some(*opacity), None, None);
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
        };
        self.open.push(open);
    }

    fn pop(&mut self) {
        match self.open.pop() {
            Some(Open::Clip) => {
                self.context.pop_clip();
                self.clips.pop();
            }
            Some(Open::Group) => self.context.pop_layer(),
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
        let filter = filter(f, transform);
        let reach = filter.source_expansion(&transform).size();
        let size = self.size;
        let (scale_x, scale_y) = kept_reach(size, reach);
        self.context
            .set_transform(transform.then_scale_non_uniform(scale_x, scale_y));
        self.context.push_filter_layer(filter);
        self.context.set_transform(transform);
        self.size += Size::new(reach.width * scale_x + 8.0, reach.height * scale_y + 8.0);
        size
    }

    fn pop_filter(&mut self, size: Size) {
        self.context.pop_layer();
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
            self.context.pop_clip();
        }
        for (shape, transform) in &clips {
            self.context.set_transform(affine(transform));
            self.context.push_clip_layer(&outline(shape));
        }
        clips
    }

    /// Undoes `clips_to_layers`, once the filter's own layer is closed.
    fn layers_to_clips(&mut self, clips: Vec<Clip<'list>>) {
        for _ in &clips {
            self.context.pop_layer();
        }
        for clip in clips {
            self.push_clip(clip);
        }
    }

    fn push_clip(&mut self, (shape, transform): Clip<'list>) {
        self.context.set_transform(affine(transform));
        self.context.push_clip_path(&outline(shape));
        self.clips.push((shape, transform));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxmotion_core::{
        BlendMode, Color, FontData, Gradient, GradientKind, GradientStop, Point, Radius, Rect,
    };
    use std::sync::Arc;

    const RED: Color = Color::rgba(255, 0, 0, 255);
    const BLUE: Color = Color::rgba(0, 0, 255, 255);
    const WHITE: Color = Color::rgba(255, 255, 255, 255);

    fn sharp(x: f64, y: f64, width: f64, height: f64) -> RoundedRect {
        RoundedRect::sharp(Rect::new(x, y, width, height))
    }

    fn round(shape: RoundedRect, radii: [f64; 4]) -> RoundedRect {
        RoundedRect {
            radii: radii.map(|r| Radius { x: r, y: r }),
            ..shape
        }
    }

    fn fill(shape: Shape, paint: Paint) -> DisplayItem {
        DisplayItem::Fill {
            shape,
            paint,
            transform: Transform::IDENTITY,
        }
    }

    fn solid(shape: RoundedRect, color: Color) -> DisplayItem {
        fill(Shape::Rounded(shape), Paint::Solid(color))
    }

    fn push(layer: Layer) -> DisplayItem {
        DisplayItem::Push {
            layer,
            transform: Transform::IDENTITY,
        }
    }

    fn list(items: Vec<DisplayItem>) -> DisplayList {
        DisplayList {
            width: 40,
            height: 40,
            items,
        }
    }

    /// Draws a 40×40 frame.
    fn draw(items: Vec<DisplayItem>) -> FrameBuffer {
        CpuRasterizer::new(0).render(&list(items)).unwrap()
    }

    fn assert_close(actual: [u8; 4], expected: [u8; 4]) {
        let close = actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 2);
        assert!(close, "{actual:?} isn't close to {expected:?}");
    }

    #[test]
    fn empty_areas_are_transparent_and_pixels_are_premultiplied() {
        let frame = draw(vec![solid(
            sharp(10.0, 10.0, 10.0, 10.0),
            Color::rgba(255, 0, 0, 128),
        )]);
        assert_eq!(frame.pixel(9, 10), [0; 4]);
        assert_eq!(frame.pixel(10, 10), [128, 0, 0, 128]);
        assert_eq!(frame.pixel(19, 19), [128, 0, 0, 128]);
        assert_eq!(frame.pixel(20, 19), [0; 4]);
    }

    #[test]
    fn frames_must_fit_vello() {
        for (width, height) in [(0, 10), (10, 65_536), (65_001, 1), (1, 65_001)] {
            let list = DisplayList {
                width,
                height,
                items: Vec::new(),
            };
            let error = CpuRasterizer::new(0).render(&list).unwrap_err();
            assert_eq!(error, RasterError::FrameSize { width, height });
            assert_eq!(
                error.to_string(),
                format!(
                    "a frame of {width}x{height} pixels can't be drawn; each side must be from 1 to 65000, and the area at most 268435456 pixels (16384x16384)"
                )
            );
        }
    }

    #[test]
    fn the_area_of_a_frame_is_limited_too() {
        // The check alone, because a frame this large takes a gigabyte.
        for (width, height) in [(16_384, 16_384), (65_000, 1), (65_000, 4_129)] {
            assert!(frame_size(width, height).is_ok(), "{width}x{height}");
        }
        for (width, height) in [(16_384, 16_385), (20_000, 20_000), (65_000, 65_000)] {
            assert_eq!(
                frame_size(width, height),
                Err(RasterError::FrameSize { width, height })
            );
        }
    }

    #[test]
    fn the_largest_frames_can_be_drawn_and_filtered() {
        for (width, height) in [(65_000, 1), (1, 65_000)] {
            let whole = || {
                solid(
                    sharp(0.0, 0.0, f64::from(width), f64::from(height)),
                    Color::BLACK,
                )
            };
            // Blurs reach far along the long side, where vello has little room left.
            let stretched = if width > height {
                Transform::scale(100.0, 1.0)
            } else {
                Transform::scale(1.0, 100.0)
            };
            let blur = |std_dev| DisplayItem::Push {
                layer: Layer::Filter(Filter::Blur { std_dev }),
                transform: stretched,
            };
            let nested = vec![
                blur(3.0),
                blur(3.0),
                whole(),
                DisplayItem::Pop,
                DisplayItem::Pop,
            ];
            for (threads, items) in [(0, vec![whole()]), (2, vec![whole()]), (0, nested)] {
                let blurred = items.len() > 1;
                let list = DisplayList {
                    width,
                    height,
                    items,
                };
                let frame = CpuRasterizer::new(threads).render(&list).unwrap();
                let last = frame.pixel(width - 1, height - 1)[3];
                assert!(last == 255 || blurred && last > 0, "{width}x{height}");
                assert!(frame.pixel(width / 2, height / 2)[3] > 0);
            }
        }
    }

    #[test]
    fn each_corner_has_its_own_radius() {
        let shape = round(sharp(0.0, 0.0, 40.0, 40.0), [20.0, 0.0, 20.0, 0.0]);
        let frame = draw(vec![solid(shape, RED)]);
        assert_eq!(frame.pixel(0, 0), [0; 4]);
        assert_eq!(frame.pixel(39, 0), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(39, 39), [0; 4]);
        assert_eq!(frame.pixel(0, 39), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(20, 20), [255, 0, 0, 255]);
    }

    #[test]
    fn a_ring_leaves_its_inside_empty() {
        let ring = |inner| Shape::Ring {
            outer: sharp(0.0, 0.0, 40.0, 40.0),
            inner,
        };
        let frame = draw(vec![fill(
            ring(sharp(5.0, 5.0, 30.0, 30.0)),
            Paint::Solid(RED),
        )]);
        assert_eq!(frame.pixel(4, 20), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(5, 20), [0; 4]);
        // Where a side has no border, both outlines are the same: nothing may show there.
        let one_sided = draw(vec![fill(
            Shape::Ring {
                outer: round(sharp(0.0, 0.0, 40.0, 40.0), [15.0; 4]),
                inner: RoundedRect {
                    rect: Rect::new(5.0, 0.0, 35.0, 40.0),
                    radii: [(10.0, 15.0), (15.0, 15.0), (15.0, 15.0), (10.0, 15.0)]
                        .map(|(x, y)| Radius { x, y }),
                },
            },
            Paint::Solid(RED),
        )]);
        assert_eq!(one_sided.pixel(2, 20), [255, 0, 0, 255]);
        let right_half = (0..40).flat_map(|y| (20..40).map(move |x| (x, y)));
        for (x, y) in right_half {
            assert!(one_sided.pixel(x, y)[3] <= 1, "({x}, {y})");
        }
        // Borders thicker than the box leave no inside.
        let full = draw(vec![fill(
            ring(sharp(30.0, 30.0, 0.0, 0.0)),
            Paint::Solid(RED),
        )]);
        assert_eq!(full.pixel(20, 20), [255, 0, 0, 255]);
    }

    fn two_stops(kind: GradientKind) -> Paint {
        let stop = |offset, color| GradientStop { offset, color };
        Paint::Gradient(Gradient {
            kind,
            stops: vec![stop(0.0, RED), stop(1.0, BLUE)],
        })
    }

    #[test]
    fn gradients_run_between_their_ends() {
        let linear = two_stops(GradientKind::Linear {
            start: Point::new(0.0, 0.0),
            end: Point::new(40.0, 0.0),
        });
        let frame = draw(vec![fill(
            Shape::Rounded(sharp(0.0, 0.0, 40.0, 40.0)),
            linear,
        )]);
        assert_close(frame.pixel(0, 20), [252, 0, 3, 255]);
        assert_close(frame.pixel(20, 20), [126, 0, 129, 255]);

        let radial = two_stops(GradientKind::Radial {
            center: Point::new(20.0, 20.0),
            radius_x: 20.0,
            radius_y: 10.0,
        });
        // The paint transform of the ellipse must not leak into the next item.
        let frame = draw(vec![
            fill(Shape::Rounded(sharp(0.0, 0.0, 40.0, 40.0)), radial),
            solid(sharp(0.0, 0.0, 2.0, 2.0), WHITE),
        ]);
        let along_x = frame.pixel(30, 20);
        let along_y = frame.pixel(20, 25);
        assert_close(along_x, [121, 0, 134, 255]);
        assert!(along_y[0].abs_diff(along_x[0]) < 12, "{along_y:?}");
        assert_eq!(frame.pixel(20, 32), [0, 0, 255, 255]);
        assert_eq!(frame.pixel(1, 1), [255; 4]);
    }

    fn shadow(shape: RoundedRect, std_dev: f32) -> DisplayItem {
        DisplayItem::Shadow {
            shape,
            std_dev,
            color: Color::BLACK,
            cutout: sharp(10.0, 10.0, 20.0, 20.0),
            transform: Transform::IDENTITY,
        }
    }

    #[test]
    fn shadows_are_blurred_and_never_drawn_under_the_box() {
        let shape = sharp(10.0, 10.0, 20.0, 20.0);
        let blurred = draw(vec![shadow(shape, 3.0)]);
        assert_eq!(blurred.pixel(20, 20), [0; 4]);
        // Pixel centres 0.5 and 4.5 pixels from the edge: a Gaussian with a standard
        // deviation of 3 has 43% and 7% of its weight beyond them.
        assert_close(blurred.pixel(9, 20), [0, 0, 0, 111]);
        assert_close(blurred.pixel(5, 20), [0, 0, 0, 17]);

        let mut moved = shape;
        moved.rect.x += 5.0;
        let sharp_shadow = draw(vec![shadow(moved, 0.0)]);
        assert_eq!(sharp_shadow.pixel(32, 20), [0, 0, 0, 255]);
        assert_eq!(sharp_shadow.pixel(20, 20), [0; 4]);
        assert_eq!(sharp_shadow.pixel(36, 20), [0; 4]);
    }

    #[test]
    fn a_deviation_below_zero_does_not_blur() {
        let shape = sharp(15.0, 15.0, 20.0, 20.0);
        let filtered = |filter| {
            vec![
                push(Layer::Filter(filter)),
                solid(shape, RED),
                DisplayItem::Pop,
            ]
        };
        let blur = |std_dev| filtered(Filter::Blur { std_dev });
        let drop_shadow = |std_dev| {
            filtered(Filter::DropShadow {
                x: 3.0,
                y: 3.0,
                std_dev,
                color: BLUE,
            })
        };
        // Several threads: vello_cpu panics if something is blurred after all.
        let render = |items| CpuRasterizer::new(3).render(&list(items)).unwrap();
        for std_dev in [-0.1, -50.0, f32::NAN] {
            let negative = render(vec![shadow(shape, std_dev)]);
            assert!(negative == render(vec![shadow(shape, 0.0)]), "{std_dev}");
            assert!(render(blur(std_dev)) == render(blur(0.0)), "{std_dev}");
            assert!(
                render(drop_shadow(std_dev)) == render(drop_shadow(0.0)),
                "{std_dev}"
            );
        }
    }

    /// The alpha of the pixels at `at` in a 700 pixels wide frame, whose left half is
    /// black and blurred by `std_dev` pixels sideways.
    fn blurred_edge(std_dev: f64, at: [u32; 3]) -> [u8; 3] {
        let scale = std_dev / 3.0;
        let transform = Transform::scale(scale, 1.0);
        let list = DisplayList {
            width: 700,
            height: 4,
            items: vec![
                DisplayItem::Push {
                    layer: Layer::Filter(Filter::Blur { std_dev: 3.0 }),
                    transform,
                },
                solid(sharp(-1e6, -50.0, 1e6 + 350.0, 100.0), Color::BLACK),
                DisplayItem::Pop,
            ],
        };
        let frame = CpuRasterizer::new(0).render(&list).unwrap();
        at.map(|x| frame.pixel(x, 2)[3])
    }

    #[test]
    fn wide_blurs_are_exact_and_extreme_ones_do_not_panic() {
        // A Gaussian has 84.1% of its weight up to 1 standard deviation.
        let [before, middle, after] = blurred_edge(300.0, [50, 350, 650]);
        assert!(before.abs_diff(215) <= 3, "{before}");
        assert!(middle.abs_diff(128) <= 2, "{middle}");
        assert!(after.abs_diff(40) <= 3, "{after}");
        for std_dev in [3_000.0, 12_000.0, 1e6, 1e12] {
            let [before, middle, after] = blurred_edge(std_dev, [0, 350, 699]);
            assert!(
                before > middle && middle > after,
                "{before} {middle} {after}"
            );
            assert!(middle.abs_diff(128) <= 4, "{middle}");
        }
    }

    #[test]
    fn bitmaps_stay_below_a_limit() {
        let reaches = [0.0, 100.0, 3_600.0, 3_601.0, 20_000.0, 1e9, f64::INFINITY];
        for (width, height) in [(1920.0, 1080.0), (40.0, 40.0), (65_000.0, 1.0)] {
            let size = Size::new(width, height);
            let area = (width + 3_600.0) * (height + 3_600.0);
            for (x, y) in reaches.iter().flat_map(|x| reaches.map(|y| (*x, y))) {
                let (kept_x, kept_y) = kept_reach(size, Size::new(x, y));
                let grown = |side: f64, reach: f64, kept: f64| {
                    // An infinite reach keeps nothing of itself.
                    side + if kept > 0.0 { reach * kept } else { 0.0 }
                };
                let (w, h) = (grown(width, x, kept_x), grown(height, y, kept_y));
                let case = format!("{width}x{height} and {x}, {y}: {w}x{h}");
                assert!(w * h <= area * 1.000_001, "{case}");
                assert!(w <= 65_400.0 && h <= 65_400.0, "{case}");
                if width < 60_000.0 && x <= 3_600.0 && y <= 3_600.0 {
                    assert_eq!((kept_x, kept_y), (1.0, 1.0), "{case}");
                }
            }
        }
    }

    #[test]
    fn a_closed_filter_takes_no_room_from_the_next_one() {
        // So wide that vello has only room for one of these blurs.
        let blurred = |content: Option<DisplayItem>| {
            let blur = DisplayItem::Push {
                layer: Layer::Filter(Filter::Blur { std_dev: 3.0 }),
                transform: Transform::scale(100.0, 1.0),
            };
            [Some(blur), content, Some(DisplayItem::Pop)]
                .into_iter()
                .flatten()
        };
        let half = || Some(solid(sharp(0.0, 0.0, 32_500.0, 1.0), Color::BLACK));
        let render = |items| {
            let list = DisplayList {
                width: 65_000,
                height: 1,
                items,
            };
            CpuRasterizer::new(0).render(&list).unwrap()
        };
        let alone = render(blurred(half()).collect());
        assert!((1..100).contains(&alone.pixel(32_550, 0)[3]));
        assert!(render(blurred(None).chain(blurred(half())).collect()) == alone);
    }

    #[test]
    fn a_deviation_can_be_any_number() {
        // The square of these is no finite `f32`.
        for std_dev in [1e20, f32::INFINITY] {
            let frame = draw(vec![
                DisplayItem::Push {
                    layer: Layer::Filter(Filter::Blur { std_dev }),
                    // Keeps the bitmap low, and the test fast.
                    transform: Transform::scale(1.0, 1e-12),
                },
                solid(sharp(-1e6, 0.0, 1e6 + 20.0, 40.0), RED),
                DisplayItem::Pop,
            ]);
            let edge = frame.pixel(20, 20)[3];
            assert!(edge.abs_diff(128) <= 4, "{std_dev}: {edge}");
        }
    }

    #[test]
    fn extreme_shadows_do_not_panic() {
        let frame = draw(vec![
            DisplayItem::Shadow {
                shape: sharp(-50.0, -50.0, 100.0, 100.0),
                std_dev: 30.0,
                color: Color::BLACK,
                cutout: sharp(0.0, 0.0, 1e-12, 1e-12),
                transform: Transform::scale(1e9, 1.0),
            },
            DisplayItem::Push {
                layer: Layer::Filter(Filter::DropShadow {
                    x: 20.0,
                    y: 20.0,
                    std_dev: 5.0,
                    color: BLUE,
                }),
                transform: Transform::scale(1.0, 1e9),
            },
            solid(sharp(0.0, 0.0, 10.0, 10.0), RED),
            DisplayItem::Pop,
        ]);
        assert_eq!(frame.pixel(5, 5), [255, 0, 0, 255]);
        // 10.5 of 30 pixels before the edge of the first shadow: 64% of a Gaussian.
        assert!((150..180).contains(&frame.pixel(39, 39)[3]));
    }

    #[test]
    fn a_group_fades_as_a_whole() {
        let square = || solid(sharp(0.0, 0.0, 40.0, 40.0), RED);
        let frame = draw(vec![
            push(Layer::Group {
                opacity: 0.5,
                blend: BlendMode::Normal,
            }),
            square(),
            square(),
            DisplayItem::Pop,
        ]);
        assert_close(frame.pixel(20, 20), [128, 0, 0, 128]);
    }

    #[test]
    fn blend_modes_see_through_clips_but_not_through_groups() {
        let blended = |around: Layer| {
            draw(vec![
                solid(sharp(0.0, 0.0, 40.0, 40.0), RED),
                push(around),
                push(Layer::Group {
                    opacity: 1.0,
                    blend: BlendMode::Multiply,
                }),
                solid(sharp(0.0, 0.0, 40.0, 40.0), BLUE),
                DisplayItem::Pop,
                DisplayItem::Pop,
            ])
            .pixel(20, 20)
        };
        // Red times blue is black.
        let clip = Layer::Clip(Shape::Rounded(sharp(0.0, 0.0, 30.0, 30.0)));
        assert_eq!(blended(clip), [0, 0, 0, 255]);
        let group = Layer::Group {
            opacity: 1.0,
            blend: BlendMode::Normal,
        };
        assert_eq!(blended(group), [0, 0, 255, 255]);
    }

    #[test]
    fn clips_hide_what_is_outside_and_end_with_their_pop() {
        let frame = draw(vec![
            push(Layer::Clip(Shape::Rounded(round(
                sharp(0.0, 0.0, 20.0, 20.0),
                [10.0; 4],
            )))),
            solid(sharp(0.0, 0.0, 40.0, 40.0), RED),
            DisplayItem::Pop,
            solid(sharp(30.0, 30.0, 10.0, 10.0), BLUE),
        ]);
        assert_eq!(frame.pixel(0, 0), [0; 4]);
        assert_eq!(frame.pixel(10, 10), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(25, 10), [0; 4]);
        assert_eq!(frame.pixel(35, 35), [0, 0, 255, 255]);
    }

    #[test]
    fn a_missing_pop_and_an_extra_pop_are_tolerated() {
        let items = || {
            vec![
                push(Layer::Clip(Shape::Rounded(sharp(5.0, 5.0, 30.0, 30.0)))),
                push(Layer::Group {
                    opacity: 0.5,
                    blend: BlendMode::Normal,
                }),
                push(Layer::Filter(Filter::Blur { std_dev: 2.0 })),
                push(Layer::Clip(Shape::Rounded(sharp(10.0, 10.0, 20.0, 20.0)))),
                solid(sharp(0.0, 0.0, 40.0, 40.0), RED),
            ]
        };
        let with_pops = |count| {
            let mut items = items();
            items.extend(std::iter::repeat_n(DisplayItem::Pop, count));
            draw(items)
        };
        let balanced = with_pops(4);
        assert!(balanced.pixel(20, 20)[3] > 100);
        for count in [0, 1, 2, 3, 6] {
            assert!(with_pops(count) == balanced, "{count} pops");
        }
    }

    #[test]
    fn filters_blur_and_cast_shadows() {
        let filtered = |filter, threads| {
            CpuRasterizer::new(threads)
                .render(&list(vec![
                    push(Layer::Filter(filter)),
                    solid(sharp(10.0, 10.0, 10.0, 10.0), RED),
                    DisplayItem::Pop,
                ]))
                .unwrap()
        };
        let blur = filtered(Filter::Blur { std_dev: 2.0 }, 0);
        assert!((90..160).contains(&blur.pixel(10, 15)[3]));
        assert!(blur.pixel(8, 15)[3] > 0);
        // vello_cpu panics when it has to filter on several threads.
        assert_eq!(filtered(Filter::Blur { std_dev: 2.0 }, 4), blur);

        let shadow = filtered(
            Filter::DropShadow {
                x: 12.0,
                y: 12.0,
                std_dev: 0.0,
                color: BLUE,
            },
            0,
        );
        assert_eq!(shadow.pixel(15, 15), [255, 0, 0, 255]);
        assert_eq!(shadow.pixel(30, 30), [0, 0, 255, 255]);
    }

    #[test]
    fn drop_shadows_do_not_change_at_the_frame_edge() {
        // Half transparent, to see what is below.
        let half = Color::rgba(255, 0, 0, 128);
        let near_the_edges = sharp(4.0, 4.0, 32.0, 32.0);
        let offsets = [
            (12.0, 12.0),
            (-12.0, -12.0),
            (12.0, -30.0),
            // Further than the frame is wide.
            (-45.0, 0.0),
            (60.0, 60.0),
        ];
        let turns = [0.0, std::f64::consts::FRAC_PI_2, 2.5];
        for ((x, y), turn) in offsets.iter().flat_map(|o| turns.map(|t| (*o, t))) {
            for std_dev in [0.0, 1.0, 3.0] {
                // The same content in a frame with `margin` more pixels on each side.
                let render = |margin: u32| {
                    let place = Transform::translate(f64::from(margin), f64::from(margin));
                    let shadow = DisplayItem::Push {
                        layer: Layer::Filter(Filter::DropShadow {
                            x,
                            y,
                            std_dev,
                            color: BLUE,
                        }),
                        transform: place.then_inner(&Transform::rotate(turn)),
                    };
                    let content = DisplayItem::Fill {
                        shape: Shape::Rounded(near_the_edges),
                        paint: Paint::Solid(half),
                        transform: place,
                    };
                    let list = DisplayList {
                        width: 40 + 2 * margin,
                        height: 40 + 2 * margin,
                        items: vec![shadow, content, DisplayItem::Pop],
                    };
                    CpuRasterizer::new(0).render(&list).unwrap()
                };
                let (frame, larger) = (render(0), render(100));
                for (px, py) in (0..40).flat_map(|py| (0..40).map(move |px| (px, py))) {
                    let actual = frame.pixel(px, py);
                    let expected = larger.pixel(px + 100, py + 100);
                    let close = actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 2);
                    assert!(
                        close,
                        "({px}, {py}) is {actual:?} instead of {expected:?}; \
                         offset {x} {y}, turned by {turn}, deviation {std_dev}"
                    );
                }
            }
        }
    }

    #[test]
    fn far_drop_shadows_land_where_css_puts_them() {
        // Where the box starts, the offset of its shadow, and the deviation. Boxes left of
        // the frame that only show their shadow are a common way to recolour a picture.
        let cases = [
            (1_600.0, -1_500.0, 0.0),
            (100.0, 1_500.0, 6.0),
            (-1_900.0, 2_000.0, 4.0),
            (-9_899.0, 9_999.0, 0.0),
        ];
        for ((start, offset, std_dev), down) in cases
            .iter()
            .flat_map(|case| [(*case, false), (*case, true)])
        {
            // The same along the other axis, in a frame turned by a quarter.
            let (width, height) = if down { (1080, 1920) } else { (1920, 1080) };
            let along = |v: f64| if down { (0.0, v) } else { (v, 0.0) };
            let (x, y) = along(start);
            let (dx, dy) = along(offset);
            let transform = Transform::translate(x, y);
            let list = DisplayList {
                width,
                height,
                items: vec![
                    DisplayItem::Push {
                        layer: Layer::Filter(Filter::DropShadow {
                            x: dx as f32,
                            y: dy as f32,
                            std_dev,
                            color: BLUE,
                        }),
                        transform,
                    },
                    DisplayItem::Fill {
                        shape: Shape::Rounded(sharp(0.0, 0.0, 200.0, 200.0)),
                        paint: Paint::Solid(RED),
                        transform,
                    },
                    DisplayItem::Pop,
                ],
            };
            let frame = CpuRasterizer::new(0).render(&list).unwrap();
            let blue = |i| if down { frame.pixel(100, i) } else { frame.pixel(i, 100) }[2];
            let shadow: Vec<u32> = (0..1920).filter(|i| blue(*i) > 127).collect();
            let expected = (start + offset) as u32;
            let ends = (shadow.first().copied(), shadow.last().copied());
            assert_eq!(
                ends,
                (Some(expected), Some(expected + 199)),
                "a box at {start} with an offset of {offset}, down: {down}"
            );
            assert_eq!(shadow.len(), 200);
        }
    }

    #[test]
    fn a_blur_stays_inside_the_clips_around_it() {
        let clip = || push(Layer::Clip(Shape::Rounded(sharp(10.0, 10.0, 20.0, 20.0))));
        let multiply = Layer::Group {
            opacity: 1.0,
            blend: BlendMode::Multiply,
        };
        let frame = draw(vec![
            solid(sharp(0.0, 0.0, 40.0, 40.0), RED),
            clip(),
            push(Layer::Filter(Filter::Blur { std_dev: 3.0 })),
            solid(sharp(10.0, 10.0, 20.0, 10.0), WHITE),
            DisplayItem::Pop,
            // The clip still works after the filter, and still doesn't make a group.
            push(multiply),
            solid(sharp(0.0, 25.0, 40.0, 15.0), BLUE),
            DisplayItem::Pop,
            DisplayItem::Pop,
        ]);
        assert_eq!(frame.pixel(9, 15), [255, 0, 0, 255]);
        // Blurred: the white is only about half as strong at its edge.
        assert!((90..165).contains(&frame.pixel(10, 15)[1]));
        assert!(frame.pixel(20, 22)[1] > 20);
        assert_eq!(frame.pixel(9, 35), [255, 0, 0, 255]);
        assert!(frame.pixel(20, 28)[0] < 10, "{:?}", frame.pixel(20, 28));
    }

    #[test]
    fn a_blurred_shadow_stays_inside_the_clips_around_it() {
        let clip = Layer::Clip(Shape::Rounded(sharp(0.0, 0.0, 40.0, 5.0)));
        let frame = draw(vec![
            push(clip),
            shadow(sharp(10.0, 10.0, 20.0, 20.0), 4.0),
            // The clip still works after the shadow.
            solid(sharp(0.0, 0.0, 3.0, 40.0), BLUE),
            DisplayItem::Pop,
            solid(sharp(37.0, 37.0, 3.0, 3.0), RED),
        ]);
        // 5.5 pixels from the edge: 8.5% of a Gaussian with a deviation of 4.
        assert_close(frame.pixel(20, 4), [0, 0, 0, 22]);
        assert_eq!(frame.pixel(20, 5), [0; 4]);
        assert_eq!(frame.pixel(1, 4), [0, 0, 255, 255]);
        assert_eq!(frame.pixel(1, 5), [0; 4]);
        assert_eq!(frame.pixel(38, 38), [255, 0, 0, 255]);
    }

    #[test]
    fn a_filter_inside_a_clip_inside_a_filter() {
        let frame = draw(vec![
            push(Layer::Filter(Filter::DropShadow {
                x: 20.0,
                y: 0.0,
                std_dev: 0.0,
                color: BLUE,
            })),
            push(Layer::Clip(Shape::Rounded(sharp(0.0, 0.0, 10.0, 40.0)))),
            push(Layer::Filter(Filter::Blur { std_dev: 2.0 })),
            solid(sharp(-20.0, 10.0, 60.0, 20.0), RED),
            DisplayItem::Pop,
            DisplayItem::Pop,
            DisplayItem::Pop,
        ]);
        assert_eq!(frame.pixel(9, 20), [255, 0, 0, 255]);
        // Blurred above, but cut off at the side.
        let above = frame.pixel(5, 9)[3];
        assert!((90..120).contains(&above), "{above}");
        assert_eq!(frame.pixel(10, 20), [0; 4]);
        // The shadow is the one of the clipped and blurred content.
        assert_eq!(frame.pixel(19, 20), [0; 4]);
        assert_eq!(frame.pixel(20, 20), [0, 0, 255, 255]);
        assert_eq!(frame.pixel(29, 20), [0, 0, 255, 255]);
        assert_eq!(frame.pixel(30, 20), [0; 4]);
        assert!(frame.pixel(25, 9)[3].abs_diff(above) <= 1);
    }

    #[test]
    fn transforms_move_shapes() {
        let frame = draw(vec![DisplayItem::Fill {
            shape: Shape::Rounded(sharp(0.0, 0.0, 10.0, 10.0)),
            paint: Paint::Solid(RED),
            transform: Transform::translate(20.0, 5.0),
        }]);
        assert_eq!(frame.pixel(5, 6), [0; 4]);
        assert_eq!(frame.pixel(25, 6), [255, 0, 0, 255]);
    }

    /// The glyph of the letter `l` in the test font.
    const LETTER_L: u32 = 351;

    /// An `l`: a single vertical stem.
    fn letter(bold: bool, slant: Option<f32>) -> DisplayItem {
        varied_letter(bold, slant, &[])
    }

    fn varied_letter(bold: bool, slant: Option<f32>, variations: &[i16]) -> DisplayItem {
        let bytes = include_bytes!("../../../tests/fonts/Quicksand.ttf");
        DisplayItem::Glyphs {
            run: GlyphRun {
                font: FontData {
                    bytes: Arc::new(bytes.as_slice()),
                    id: u64::MAX,
                    index: 0,
                },
                size: 40.0,
                variations: Arc::from(variations),
                synthetic_bold: bold,
                synthetic_slant: slant,
                color: Color::BLACK,
                glyphs: vec![oxmotion_core::Glyph {
                    id: LETTER_L,
                    x: 15.0,
                    y: 35.0,
                }],
                text: "l".into(),
            },
            transform: Transform::IDENTITY,
        }
    }

    /// The painted columns of row `y`.
    fn columns(frame: &FrameBuffer, y: u32) -> Vec<u32> {
        (0..frame.width)
            .filter(|x| frame.pixel(*x, y)[3] > 127)
            .collect()
    }

    #[test]
    fn glyphs_can_be_drawn_bold_and_slanted() {
        let plain = draw(vec![letter(false, None)]);
        let stem = columns(&plain, 20);
        assert!(!stem.is_empty() && stem.len() < 8, "{stem:?}");
        let bold = draw(vec![letter(true, None)]);
        assert!(columns(&bold, 20).len() > stem.len());
        let italic = draw(vec![letter(false, Some(14.0))]);
        // The top leans right, and the baseline stays where it was.
        assert!(columns(&italic, 10)[0] > columns(&plain, 10)[0]);
        assert_eq!(columns(&italic, 34)[0], columns(&plain, 34)[0]);
    }

    #[test]
    fn variations_change_the_weight() {
        let stem = |variations| {
            let frame = draw(vec![varied_letter(false, None, variations)]);
            columns(&frame, 20).len()
        };
        // The font's only axis is its weight; 1.0 as F2Dot14 is the boldest.
        assert_eq!(stem(&[]), stem(&[0]));
        assert!(stem(&[1 << 14]) > stem(&[0]));
    }

    const BLANK: u32 = 0;
    const PICTURE: u32 = 1;
    const BROKEN: u32 = 2;

    /// Glyphs of a font without outlines, which only has pictures (an `sbix` table):
    /// none for `BLANK`, a red pixel for `PICTURE` and a damaged file for `BROKEN`.
    fn pictures(glyphs: &[u32]) -> DisplayItem {
        let red = vello_cpu::Pixmap::from_parts(vec![255, 0, 0, 255], 1, 1, Default::default());
        let picture = |png: &[u8]| [&[0; 4], b"png ".as_slice(), png].concat();
        let files = [vec![], picture(&red.into_png().unwrap()), picture(&[0; 24])];
        // One strike of 1 pixel per em; its offsets count from its own start.
        let mut strike = vec![0, 1, 0, 72];
        let mut offset = 4 + 4 * (files.len() as u32 + 1);
        strike.extend(offset.to_be_bytes());
        for file in &files {
            offset += file.len() as u32;
            strike.extend(offset.to_be_bytes());
        }
        strike.extend(files.concat());
        let sbix = [&[0, 1, 0, 1, 0, 0, 0, 1, 0, 0, 0, 12], strike.as_slice()].concat();
        let mut head = vec![0; 54];
        head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // units per em
        let maxp = vec![0, 0, 0x50, 0, 0, files.len() as u8];

        let tables = [(b"head", head), (b"maxp", maxp), (b"sbix", sbix)];
        let mut bytes = vec![0, 1, 0, 0, 0, tables.len() as u8, 0, 0, 0, 0, 0, 0];
        let mut offset = 12 + 16 * tables.len() as u32;
        for (tag, table) in &tables {
            bytes.extend(*tag);
            bytes.extend([0; 4]); // checksum
            bytes.extend(offset.to_be_bytes());
            bytes.extend((table.len() as u32).to_be_bytes());
            offset += table.len() as u32;
        }
        bytes.extend(tables.into_iter().flat_map(|(_, table)| table));

        let place = |(i, id): (usize, &u32)| oxmotion_core::Glyph {
            id: *id,
            x: 10.0 * i as f32,
            y: 10.0,
        };
        DisplayItem::Glyphs {
            run: GlyphRun {
                font: FontData {
                    bytes: Arc::new(bytes),
                    id: u64::MAX - 1,
                    index: 0,
                },
                size: 10.0,
                variations: Arc::from([]),
                synthetic_bold: false,
                synthetic_slant: None,
                color: Color::BLACK,
                glyphs: glyphs.iter().enumerate().map(place).collect(),
                text: "abc".into(),
            },
            transform: Transform::IDENTITY,
        }
    }

    #[test]
    fn glyphs_without_a_picture_are_blank() {
        let frame = draw(vec![pictures(&[BLANK, PICTURE, BLANK])]);
        assert_eq!(frame.pixel(5, 5), [0; 4]);
        assert_eq!(frame.pixel(15, 5), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(25, 5), [0; 4]);
    }

    #[test]
    fn a_damaged_picture_is_an_error_even_after_a_blank_glyph() {
        for glyphs in [&[BROKEN][..], &[BLANK, PICTURE, BROKEN]] {
            let mut rasterizer = CpuRasterizer::new(0);
            let error = rasterizer.render(&list(vec![pictures(glyphs)]));
            let Err(RasterError::Glyphs { text, reason }) = error else {
                panic!("{glyphs:?} gives {error:?}");
            };
            assert_eq!(text, "abc");
            assert!(reason.contains("BitmapDecodeFailed"), "{reason}");
            // The next frame doesn't contain anything of the failed one.
            let empty = rasterizer.render(&list(Vec::new())).unwrap();
            assert!(empty == draw(Vec::new()));
        }
    }

    #[test]
    fn several_threads_draw_the_same_pixels_as_one() {
        let items = || {
            vec![
                solid(sharp(0.0, 0.0, 40.0, 40.0), WHITE),
                solid(round(sharp(3.3, 4.7, 30.0, 30.0), [9.0; 4]), RED),
                letter(false, None),
                push(Layer::Clip(Shape::Rounded(round(
                    sharp(8.5, 8.5, 20.0, 25.0),
                    [7.0; 4],
                )))),
                push(Layer::Group {
                    opacity: 0.6,
                    blend: BlendMode::Multiply,
                }),
                solid(sharp(0.0, 0.0, 40.0, 20.2), BLUE),
                push(Layer::Clip(Shape::Rounded(sharp(12.0, 0.0, 9.0, 40.0)))),
                solid(sharp(0.0, 10.0, 40.0, 30.0), WHITE),
                DisplayItem::Pop,
                DisplayItem::Pop,
                solid(sharp(0.0, 25.0, 40.0, 5.0), BLUE),
                DisplayItem::Pop,
                solid(sharp(0.0, 38.0, 40.0, 2.0), BLUE),
            ]
        };
        let single = draw(items());
        let mut threaded = CpuRasterizer::new(3);
        // Twice, to cover the reused context.
        for _ in 0..2 {
            assert!(threaded.render(&list(items())).unwrap() == single);
        }
    }
}

use glifo::FontEmbolden;
use oxmotion_core::{
    DisplayItem, DisplayList, Filter, FrameBuffer, GlyphRun, Layer, Paint, RoundedRect, Shape,
    Transform,
};
use vello_cpu::kurbo::{Affine, Diagonal2, Shape as _};
use vello_cpu::{Glyph, PixmapMut, RenderContext, RenderSettings, Resources};

use crate::convert::{
    affine, blend, color, filter, font, gradient, outline, rect, rounded, without,
};
use crate::{RasterError, Rasterizer};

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
        let side = |pixels: u32| u16::try_from(pixels).ok().filter(|pixels| *pixels > 0);
        let (Some(width), Some(height)) = (side(list.width), side(list.height)) else {
            return Err(RasterError::FrameSize {
                width: list.width,
                height: list.height,
            });
        };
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
        };
        for item in &list.items {
            painter.draw(item)?;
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

/// Whether drawing this item needs one of vello's filter layers.
fn needs_filter(item: &DisplayItem) -> bool {
    match item {
        DisplayItem::Push { layer, .. } => matches!(layer, Layer::Filter(_)),
        DisplayItem::Shadow { std_dev, .. } => *std_dev > 0.0,
        _ => false,
    }
}

/// What a `Pop` has to undo.
enum Open<'a> {
    Clip,
    Group,
    /// With the clips that became layers when the filter started.
    Filter(Vec<Clip<'a>>),
}

/// The shape of a clip and its transform.
type Clip<'a> = (&'a Shape, &'a Transform);

struct Painter<'a, 'list> {
    context: &'a mut RenderContext,
    resources: &'a mut Resources,
    open: Vec<Open<'list>>,
    /// The clip paths in effect, outermost first.
    clips: Vec<Clip<'list>>,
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
        let reach = f64::from(std_dev) * 3.0 + 1.0;
        let area = rect(shape).inflate(reach, reach);
        let outside = without(area.union(rect(cutout)).to_path(0.1), cutout);
        let path = rounded(shape);
        if std_dev == 0.0 {
            self.context.push_clip_path(&outside);
            self.context.fill_path(&path);
            self.context.pop_clip();
            return;
        }
        let clips = self.clips_to_layers();
        self.context.set_transform(affine(transform));
        self.context.push_clip_layer(&outside);
        self.context
            .push_filter_layer(filter(Filter::Blur { std_dev }));
        self.context.fill_path(&path);
        self.context.pop_layer();
        self.context.pop_layer();
        self.layers_to_clips(clips);
    }

    fn glyphs(&mut self, run: &GlyphRun, transform: &Transform) -> Result<(), RasterError> {
        self.context.set_transform(affine(transform));
        self.context.set_paint(color(run.color));
        let mut builder = self
            .context
            .glyph_run(self.resources, &font(&run.font))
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
        let glyphs = run.glyphs.iter().map(|g| Glyph {
            id: g.id,
            x: g.x,
            y: g.y,
        });
        builder
            .fill_glyphs(glyphs)
            .map_err(|error| RasterError::Glyphs {
                text: run.text.clone(),
                reason: error.to_string(),
            })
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
                self.context.set_transform(affine(transform));
                self.context.push_filter_layer(filter(*f));
                Open::Filter(clips)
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
            Some(Open::Filter(clips)) => {
                self.context.pop_layer();
                self.layers_to_clips(clips);
            }
            None => {}
        }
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
        for (width, height) in [(0, 10), (10, 65_536)] {
            let list = DisplayList {
                width,
                height,
                items: Vec::new(),
            };
            assert_eq!(
                CpuRasterizer::new(0).render(&list),
                Err(RasterError::FrameSize { width, height })
            );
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
        let bytes = include_bytes!("../../../tests/fonts/Quicksand.ttf");
        DisplayItem::Glyphs {
            run: GlyphRun {
                font: FontData {
                    bytes: Arc::new(bytes.as_slice()),
                    id: u64::MAX,
                    index: 0,
                },
                size: 40.0,
                variations: Arc::from([]),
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
    fn several_threads_draw_the_same_pixels_as_one() {
        let items = || {
            vec![
                solid(sharp(0.0, 0.0, 40.0, 40.0), WHITE),
                solid(round(sharp(3.3, 4.7, 30.0, 30.0), [9.0; 4]), RED),
                letter(false, None),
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

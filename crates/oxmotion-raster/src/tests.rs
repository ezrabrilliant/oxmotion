//! Tests of what both rasterizers draw. They always check the CPU. With `OXMOTION_GPU` set to
//! `hardware` or `software`, each frame is also drawn on the GPU, and must look the same.

use std::f64::consts::TAU;
use std::sync::{Arc, OnceLock};

use oxmotion_core::{
    BlendMode, Color, DisplayItem, DisplayList, Filter, FontData, FrameBuffer, GlyphRun, Gradient,
    GradientKind, GradientStop, Image, ImagePaint, Layer, Mixing, Paint, Point, Radius, Rect,
    RoundedRect, Shape, Spread, Transform,
};
use vello_common::kurbo::{self, BezPath, Cap, Join, ParamCurveNearest, Shape as _, Stroke};
use vello_common::pixmap::Pixmap;

use crate::convert::affine;
use crate::shadow::tests::exact;
use crate::{CpuRasterizer, Driver, Gpu, GpuRasterizer, RasterError, Rasterizer, frame_size};

mod glass;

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

/// The GPU to test, if `OXMOTION_GPU` is set.
pub(crate) fn gpu() -> Option<Gpu> {
    static GPU: OnceLock<Option<Gpu>> = OnceLock::new();
    let open = || {
        Driver::from_env()
            .unwrap()
            .map(|driver| Gpu::open(driver).unwrap())
    };
    GPU.get_or_init(open).clone()
}

/// The largest difference between the CPU's and the GPU's pixels, of 255. Both calculate in
/// their own way, and blurs differ the most.
const GPU_TOLERANCE: u8 = 4;

/// Draws a frame on the CPU, and checks that the GPU draws the same.
fn render(list: &DisplayList) -> FrameBuffer {
    let frame = CpuRasterizer::new(0).render(list).unwrap();
    if let Some(gpu) = gpu() {
        let on_gpu = GpuRasterizer::new(gpu).render(list).unwrap();
        for (i, (cpu, gpu)) in frame.pixels.iter().zip(&on_gpu.pixels).enumerate() {
            assert!(
                cpu.abs_diff(*gpu) <= GPU_TOLERANCE,
                "the pixel at ({}, {}) is {:?} on the CPU and {:?} on the GPU",
                i as u32 / 4 % list.width,
                i as u32 / 4 / list.width,
                &frame.pixels[i / 4 * 4..][..4],
                &on_gpu.pixels[i / 4 * 4..][..4],
            );
        }
    }
    frame
}

/// Every rasterizer to test, and the longest side of the frames it can draw. For tests of
/// their limits, where they don't draw the same.
fn rasterizers() -> Vec<(Box<dyn Rasterizer>, u32)> {
    let mut all: Vec<(Box<dyn Rasterizer>, u32)> = vec![(Box::new(CpuRasterizer::new(0)), 65_000)];
    if let Some(gpu) = gpu() {
        let largest = gpu.largest_frame_side();
        all.push((Box::new(GpuRasterizer::new(gpu)), largest));
    }
    all
}

/// Draws a 40×40 frame.
fn draw(items: Vec<DisplayItem>) -> FrameBuffer {
    render(&list(items))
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
    let mut all = rasterizers();
    all.push((Box::new(CpuRasterizer::new(2)), 65_000));
    for (rasterizer, side) in &mut all {
        for (width, height) in [(*side, 1), (1, *side)] {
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
            let blur = || DisplayItem::Push {
                layer: Layer::Filter(Filter::Blur { std_dev: 3.0 }),
                transform: stretched,
            };
            let nested = vec![blur(), blur(), whole(), DisplayItem::Pop, DisplayItem::Pop];
            for items in [vec![whole()], nested] {
                let blurred = items.len() > 1;
                let list = DisplayList {
                    width,
                    height,
                    items,
                };
                let frame = rasterizer.render(&list).unwrap();
                let last = frame.pixel(width - 1, height - 1)[3];
                assert!(last == 255 || blurred && last > 0, "{width}x{height}");
                assert!(frame.pixel(width / 2, height / 2)[3] > 0);
            }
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
        spread: Spread::Pad,
        mixing: Mixing::Premultiplied,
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

#[test]
fn gradients_can_go_on_after_their_end() {
    let pixel = |spread, x| {
        let Paint::Gradient(gradient) = two_stops(GradientKind::Linear {
            start: Point::new(0.0, 0.0),
            end: Point::new(10.0, 0.0),
        }) else {
            unreachable!()
        };
        let paint = Paint::Gradient(Gradient { spread, ..gradient });
        let area = Shape::Rounded(sharp(0.0, 0.0, 40.0, 40.0));
        draw(vec![fill(area, paint)]).pixel(x, 20)
    };
    let [near_start, near_end] = [[242, 0, 13, 255], [13, 0, 242, 255]];
    for (spread, after) in [
        (Spread::Pad, [0, 0, 255, 255]),
        (Spread::Reflect, near_end),
        (Spread::Repeat, near_start),
    ] {
        assert_close(pixel(spread, 0), near_start);
        assert_close(pixel(spread, 9), near_end);
        assert_close(pixel(spread, 10), after);
    }
}

#[test]
fn gradients_can_go_from_one_circle_to_another() {
    let paint = two_stops(GradientKind::Circles {
        from: (Point::new(15.0, 0.0), 0.0),
        to: (Point::new(20.0, 0.0), 20.0),
        place: Transform([1.0, 0.0, 0.0, 0.5, 0.0, 20.0]),
    });
    let area = Shape::Rounded(sharp(0.0, 0.0, 40.0, 40.0));
    let frame = draw(vec![fill(area, paint)]);
    // Halfway, the circle has a radius of 10 around 17.5, and half of that vertically.
    assert_close(frame.pixel(27, 20), [128, 0, 127, 255]);
    assert_close(frame.pixel(7, 20), [128, 0, 127, 255]);
    assert_close(frame.pixel(17, 25), [115, 0, 140, 255]);
    assert_eq!(frame.pixel(20, 38), [0, 0, 255, 255]);
}

#[test]
fn transparent_stops_can_keep_their_color() {
    let middle = |mixing| {
        let transparent = Color { a: 0, ..BLUE };
        let stop = |offset, color| GradientStop { offset, color };
        let paint = Paint::Gradient(Gradient {
            kind: GradientKind::Linear {
                start: Point::new(0.5, 0.0),
                end: Point::new(40.5, 0.0),
            },
            stops: vec![stop(0.0, RED), stop(1.0, transparent)],
            spread: Spread::Pad,
            mixing,
        });
        let area = Shape::Rounded(sharp(0.0, 0.0, 40.0, 40.0));
        draw(vec![fill(area, paint)]).pixel(20, 20)
    };
    assert_close(middle(Mixing::Premultiplied), [128, 0, 0, 128]);
    assert_close(middle(Mixing::Separate), [64, 0, 64, 128]);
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
fn blurred_edge(rasterizer: &mut dyn Rasterizer, std_dev: f64, at: [u32; 3]) -> [u8; 3] {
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
    let frame = rasterizer.render(&list).unwrap();
    at.map(|x| frame.pixel(x, 2)[3])
}

#[test]
fn wide_blurs_are_exact_and_extreme_ones_do_not_panic() {
    for (mut rasterizer, _) in rasterizers() {
        // A Gaussian has 84.1% of its weight up to 1 standard deviation.
        let [before, middle, after] = blurred_edge(&mut *rasterizer, 300.0, [50, 350, 650]);
        assert!(before.abs_diff(215) <= 3, "{before}");
        assert!(middle.abs_diff(128) <= 2, "{middle}");
        assert!(after.abs_diff(40) <= 3, "{after}");
        for std_dev in [3_000.0, 12_000.0, 1e6, 1e12] {
            let [before, middle, after] = blurred_edge(&mut *rasterizer, std_dev, [0, 350, 699]);
            assert!(
                before > middle && middle > after,
                "{before} {middle} {after}"
            );
            assert!(middle.abs_diff(128) <= 4, "{middle}");
        }
    }
}

#[test]
fn a_closed_filter_takes_no_room_from_the_next_one() {
    for (mut rasterizer, width) in rasterizers() {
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
        let middle = width / 2;
        let half = || Some(solid(sharp(0.0, 0.0, middle.into(), 1.0), Color::BLACK));
        let mut render = |items| {
            let list = DisplayList {
                width,
                height: 1,
                items,
            };
            rasterizer.render(&list).unwrap()
        };
        let alone = render(blurred(half()).collect());
        assert!((1..100).contains(&alone.pixel(middle + 50, 0)[3]));
        assert!(render(blurred(None).chain(blurred(half())).collect()) == alone);
    }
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
    // The first shadow is 90% there in one direction, between two edges that are 50 of 30 away.
    // In the other one it is 64%, 10.5 of 30 before an edge.
    assert_close(frame.pixel(39, 39), [0, 0, 0, 147]);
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
fn masks_change_only_what_is_in_their_group() {
    let half = Color { a: 128, ..WHITE };
    let everything = sharp(0.0, 0.0, 40.0, 40.0);
    let group = || {
        push(Layer::Group {
            opacity: 1.0,
            blend: BlendMode::Normal,
        })
    };
    let masked = |layer: Layer| {
        draw(vec![
            solid(everything, BLUE),
            group(),
            solid(everything, RED),
            push(layer),
            solid(sharp(10.0, 0.0, 10.0, 40.0), WHITE),
            solid(sharp(20.0, 0.0, 10.0, 40.0), half),
            DisplayItem::Pop,
            DisplayItem::Pop,
        ])
    };
    let (red, blue, mixed) = ([255, 0, 0, 255], [0, 0, 255, 255], [128, 0, 127, 255]);
    let frame = masked(Layer::Mask);
    for (x, expected) in [(5, blue), (15, red), (25, mixed), (35, blue)] {
        assert_close(frame.pixel(x, 20), expected);
    }
    let frame = masked(Layer::Erase);
    for (x, expected) in [(5, red), (15, blue), (25, mixed), (35, red)] {
        assert_close(frame.pixel(x, 20), expected);
    }
}

#[test]
fn an_empty_mask_hides_everything_and_an_empty_eraser_nothing() {
    for (layer, is_visible) in [(Layer::Mask, false), (Layer::Erase, true)] {
        let frame = draw(vec![
            push(Layer::Group {
                opacity: 1.0,
                blend: BlendMode::Normal,
            }),
            solid(sharp(0.0, 0.0, 40.0, 40.0), RED),
            push(layer),
            DisplayItem::Pop,
            DisplayItem::Pop,
        ]);
        assert_eq!(frame.pixel(20, 20)[3] == 255, is_visible);
    }
}

/// The edge of a clip must not count twice: for what is masked and for the mask.
#[test]
fn clips_around_a_mask_apply_once() {
    let frame = |has_mask: bool| {
        let everything = sharp(0.0, 0.0, 40.0, 40.0);
        let mut items = vec![
            // Its edge covers half of the pixels at 10.
            push(Layer::Clip(Shape::Rounded(sharp(10.5, 0.0, 20.0, 40.0)))),
            push(Layer::Group {
                opacity: 1.0,
                blend: BlendMode::Normal,
            }),
            solid(everything, RED),
        ];
        if has_mask {
            items.extend([
                push(Layer::Mask),
                solid(everything, WHITE),
                DisplayItem::Pop,
            ]);
        }
        items.extend([
            // The clip still works after the mask.
            solid(sharp(0.0, 20.0, 40.0, 20.0), BLUE),
            DisplayItem::Pop,
            DisplayItem::Pop,
        ]);
        draw(items)
    };
    let (with, without) = (frame(true), frame(false));
    for x in [5, 10, 20, 30, 35] {
        for y in [10, 30] {
            assert_close(with.pixel(x, y), without.pixel(x, y));
        }
    }
    assert!((100..156).contains(&with.pixel(10, 10)[3]));
}

/// A mask with a blur in it, below another clip and with one inside.
#[test]
fn masks_can_contain_every_layer() {
    let frame = draw(vec![
        push(Layer::Clip(Shape::Rounded(sharp(0.0, 0.0, 40.0, 30.0)))),
        push(Layer::Group {
            opacity: 0.5,
            blend: BlendMode::Normal,
        }),
        solid(sharp(0.0, 0.0, 40.0, 40.0), RED),
        push(Layer::Mask),
        push(Layer::Clip(Shape::Rounded(sharp(0.0, 10.0, 40.0, 30.0)))),
        push(Layer::Filter(Filter::Blur { std_dev: 2.0 })),
        solid(sharp(20.0, 0.0, 20.0, 40.0), WHITE),
        push(Layer::Erase),
        solid(sharp(30.0, 0.0, 10.0, 40.0), WHITE),
        DisplayItem::Pop,
        DisplayItem::Pop,
        DisplayItem::Pop,
        DisplayItem::Pop,
        DisplayItem::Pop,
        DisplayItem::Pop,
    ]);
    // Above of the inner clip, below of the outer one, and where it was erased.
    for (x, y) in [(25, 5), (25, 35), (38, 20)] {
        assert_close(frame.pixel(x, y), [0; 4]);
    }
    assert!((110..=128).contains(&frame.pixel(25, 20)[3]));
    assert!((40..90).contains(&frame.pixel(20, 20)[3]));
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
fn a_drop_shadow_leaves_its_element_where_it_is() {
    // vello moves by whole pixels, and its two backends round halves differently.
    for (x, y) in [
        (7.5, 0.0),
        (-7.5, 0.0),
        (0.5, 0.5),
        (-2.5, 3.5),
        (5.0, -1.0),
    ] {
        for std_dev in [0.0, 3.0] {
            for scale in [1.0, 1.5, 0.5] {
                let transform =
                    Transform::translate(10.0, 10.0).then_inner(&Transform::scale(scale, scale));
                let shadow = Layer::Filter(Filter::DropShadow {
                    x,
                    y,
                    std_dev,
                    color: BLUE,
                });
                let frame = draw(vec![
                    DisplayItem::Push {
                        layer: shadow,
                        transform,
                    },
                    solid(sharp(10.0, 10.0, 15.0, 15.0), RED),
                    DisplayItem::Pop,
                ]);
                let red = |x, y| frame.pixel(x, y) == [255, 0, 0, 255];
                let case = format!("offset {x} {y}, deviation {std_dev}, scale {scale}");
                assert!(red(10, 10) && red(24, 24), "{case}");
                assert!(!red(9, 10) && !red(10, 9), "{case}");
                assert!(!red(25, 24) && !red(24, 25), "{case}");
            }
        }
    }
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
                render(&list)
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
        let frame = render(&list);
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
fn shadows_are_exact_wherever_they_are() {
    let card = round(sharp(0.0, 0.0, 60.0, 40.0), [12.0; 4]);
    let small = (120, 120);
    // Of the shadows of this one, only the visible part of the picture is made.
    let page = round(sharp(0.0, 0.0, 1000.0, 800.0), [30.0; 4]);
    let large = (600, 400);
    let panel = round(sharp(0.0, 0.0, 1600.0, 700.0), [50.0; 4]);
    let wide = (1900, 120);
    // The deviation, and where the shape is: its angle and its corner.
    let shadows = [
        (small, card, 2.0, 0.0, (20.0, 30.0)),
        (small, card, 3.0, 30.0, (50.0, 30.0)),
        (small, card, 12.0, 0.0, (30.5, 40.25)),
        (small, card, 12.0, 77.0, (60.0, 20.0)),
        (small, card, 30.0, 0.0, (-45.0, 60.0)),
        (small, card, 30.0, 45.0, (100.0, 90.0)),
        (large, page, 2.0, 0.0, (100.0, 100.0)),
        (large, page, 2.0, 20.0, (300.0, 50.0)),
        (large, page, 6.0, 0.0, (-900.0, -700.0)),
        (large, page, 6.0, 20.0, (300.0, 50.0)),
        // So little that vello_cpu would ignore it.
        (wide, panel, 40.0, 0.13, (150.0, 40.0)),
        (wide, panel, 40.0, -0.05, (150.0, 60.0)),
    ];
    for ((width, height), shape, std_dev, angle, (x, y)) in shadows {
        let (sin, cos) = f64::to_radians(angle).sin_cos();
        let transform = Transform([cos, sin, -sin, cos, x, y]);
        let list = DisplayList {
            width,
            height,
            items: vec![DisplayItem::Shadow {
                shape,
                std_dev,
                color: BLUE,
                cutout: sharp(0.0, 0.0, 0.0, 0.0),
                transform,
            }],
        };
        let on_cpu = CpuRasterizer::new(0).render(&list).unwrap();
        let mut frames = vec![("CPU", on_cpu, 2.5)];
        if let Some(gpu) = gpu() {
            let on_gpu = GpuRasterizer::new(gpu).render(&list).unwrap();
            // Two of the pictures are too large for the GPU, so vello's filter draws them.
            let is_filtered = shape == page && std_dev == 2.0;
            frames.push(("GPU", on_gpu, if is_filtered { 6.0 } else { 2.5 }));
        }
        let back = affine(&transform).inverse();
        // Every pixel takes long, so this checks about 150 of each frame.
        let pixels = width * height;
        for at in (0..pixels).step_by((pixels / 150 + 1) as usize) {
            let (x, y) = (at % width, at / width);
            let center =
                back * vello_common::kurbo::Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
            let exact = exact(&shape, std_dev.into(), center) * 255.0;
            for (name, frame, tolerance) in &frames {
                let drawn = f64::from(frame.pixel(x, y)[3]);
                assert!(
                    (drawn - exact).abs() <= *tolerance,
                    "{name}: {drawn} instead of {exact:.2} at ({x}, {y}), with {std_dev} and {angle}°"
                );
            }
        }
    }
}

#[test]
fn equal_shadows_can_be_in_different_places() {
    let small = sharp(0.0, 0.0, 20.0, 20.0);
    // The pictures of these only show the visible part, and that is another one for each.
    let large = sharp(0.0, 0.0, 1000.0, 800.0);
    for (shape, places) in [
        (small, [(-15.0, 30.0), (60.0, 30.0), (140.0, 30.0)]),
        (large, [(-985.0, 30.0), (60.0, 60.0), (140.0, -780.0)]),
    ] {
        let shadow = |(x, y)| DisplayItem::Shadow {
            shape,
            std_dev: 4.0,
            color: BLUE,
            cutout: sharp(0.0, 0.0, 0.0, 0.0),
            transform: Transform::translate(x, y),
        };
        let draw = |items| {
            render(&DisplayList {
                width: 200,
                height: 80,
                items,
            })
        };
        let clip = |from: f64, to: f64| {
            push(Layer::Clip(Shape::Rounded(sharp(
                from,
                0.0,
                to - from,
                80.0,
            ))))
        };
        let columns = [(0, 30), (30, 110), (110, 200)];
        let mut items = Vec::new();
        for ((from, to), place) in columns.into_iter().zip(places) {
            let clip = clip(from.into(), to.into());
            items.extend([clip, shadow(place), DisplayItem::Pop]);
        }
        let together = draw(items);
        for ((from, to), place) in columns.into_iter().zip(places) {
            let alone = draw(vec![shadow(place)]);
            for (x, y) in (from..to).flat_map(|x| (0..80).map(move |y| (x, y))) {
                assert_eq!(together.pixel(x, y), alone.pixel(x, y), "({x}, {y})");
            }
        }
    }
}

#[test]
fn shadows_with_a_wide_blur_can_be_drawn_on_several_threads() {
    // vello panics if it has to use a filter then.
    let shape = sharp(10.0, 10.0, 20.0, 20.0);
    for std_dev in [1.0, 5.0] {
        let list = list(vec![shadow(shape, std_dev)]);
        let expected = CpuRasterizer::new(0).render(&list).unwrap();
        assert!(CpuRasterizer::new(3).render(&list).unwrap() == expected);
    }
}

#[test]
fn a_shadow_inside_a_filter_reaches_into_the_frame() {
    // The shadows are outside of the frame. The blur around them brings some of them back.
    // Only a part of the second one's picture is made.
    for shape in [
        sharp(-30.0, 10.0, 20.0, 20.0),
        sharp(-1010.0, -400.0, 1000.0, 800.0),
    ] {
        let frame = render(&list(vec![
            push(Layer::Filter(Filter::Blur { std_dev: 6.0 })),
            shadow(shape, 3.0),
            DisplayItem::Pop,
        ]));
        // Both blurs together have a deviation of √(6² + 3²).
        let deviation = 45_f64.sqrt();
        let exact = exact(
            &shape,
            deviation,
            vello_common::kurbo::Point::new(0.5, 20.5),
        ) * 255.0;
        let drawn = f64::from(frame.pixel(0, 20)[3]);
        assert!((drawn - exact).abs() <= 2.0, "{drawn} instead of {exact}");
    }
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
    glyphs_from_pictures(glyphs, vec![255, 0, 0, 255], 1, Transform::IDENTITY)
}

/// The same glyphs, but `PICTURE` is a square with these premultiplied pixels. `side` is
/// both its size and the font size it is made for.
fn glyphs_from_pictures(
    glyphs: &[u32],
    pixels: Vec<u8>,
    side: u8,
    transform: Transform,
) -> DisplayItem {
    let shown = Pixmap::from_parts(pixels, side.into(), side.into(), Default::default());
    let picture = |png: &[u8]| [&[0; 4], b"png ".as_slice(), png].concat();
    let files = [
        vec![],
        picture(&shown.into_png().unwrap()),
        picture(&[0; 24]),
    ];
    // One strike of `side` pixels per em; its offsets count from its own start.
    let mut strike = vec![0, side, 0, 72];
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
        transform,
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
fn pictures_can_be_turned_and_scaled() {
    // Colours that run over the picture, with see-through pixels in between.
    let pixels = (0..20u8).flat_map(|y| {
        (0..20u8).flat_map(move |x| match (x + y) % 7 {
            0 => [0; 4],
            _ => [x * 12, y * 12, 80, 255],
        })
    });
    let pixels: Vec<u8> = pixels.collect();
    for (scale, turn) in [(1.0, 0.0), (0.5, 0.0), (3.0, 0.0), (1.3, 0.5), (0.4, 2.0)] {
        let transform = Transform::translate(5.0, 5.0)
            .then_inner(&Transform::rotate(turn))
            .then_inner(&Transform::scale(scale, scale));
        let glyphs = glyphs_from_pictures(&[PICTURE, PICTURE], pixels.clone(), 20, transform);
        assert!(draw(vec![glyphs]).pixels.iter().any(|byte| *byte > 0));
    }
}

#[test]
fn every_picture_is_drawn_in_its_own_place() {
    let picture = |color: [u8; 4], x| {
        glyphs_from_pictures(&[PICTURE], color.to_vec(), 1, Transform::translate(x, 0.0))
    };
    let (red, green, blue) = ([255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]);
    for (mut rasterizer, _) in rasterizers() {
        // The second frame has other pictures than the first.
        for [left, right] in [[red, green], [blue, red]] {
            let items = vec![picture(left, 0.0), picture(right, 20.0)];
            let frame = rasterizer.render(&list(items)).unwrap();
            assert_eq!(frame.pixel(5, 5), left);
            assert_eq!(frame.pixel(25, 5), right);
        }
    }
}

#[test]
fn a_damaged_picture_is_an_error_even_after_a_blank_glyph() {
    let glyphs = [&[BROKEN][..], &[BLANK, PICTURE, BROKEN]];
    for (glyphs, (mut rasterizer, _)) in glyphs
        .iter()
        .flat_map(|glyphs| rasterizers().into_iter().map(move |r| (*glyphs, r)))
    {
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

/// An image whose pixel at (x, y) is `color(x, y)`.
fn image(width: u16, height: u16, color: impl Fn(u16, u16) -> [u8; 4]) -> Arc<Image> {
    let color = &color;
    let pixels = (0..height).flat_map(|y| (0..width).flat_map(move |x| color(x, y)));
    Arc::new(Image::new("test.png", width, height, pixels.collect()))
}

/// Fills `shape` with an image that `place` puts there.
fn picture(shape: RoundedRect, image: &Arc<Image>, place: Transform) -> DisplayItem {
    let image = Arc::clone(image);
    fill(
        Shape::Rounded(shape),
        Paint::Image(ImagePaint { image, place }),
    )
}

#[test]
fn an_image_that_is_not_scaled_keeps_its_pixels() {
    let color = |x: u16, y: u16| [x as u8 * 20, y as u8 * 20, (x * y) as u8, 255];
    let image = image(12, 10, color);
    let frame = draw(vec![picture(
        sharp(5.0, 6.0, 12.0, 10.0),
        &image,
        Transform::translate(5.0, 6.0),
    )]);
    for (x, y) in (0..12).flat_map(|x| (0..10).map(move |y| (x, y))) {
        let pixel = frame.pixel(u32::from(x) + 5, u32::from(y) + 6);
        assert_eq!(pixel, color(x, y), "({x}, {y})");
    }
    assert_eq!(frame.pixel(4, 6), [0; 4]);
    assert_eq!(frame.pixel(17, 6), [0; 4]);
}

#[test]
fn an_image_is_smooth_when_it_is_large_and_ends_at_its_shape() {
    let image = image(2, 1, |x, _| [x as u8 * 255, 0, 0, 255]);
    let place = Transform::scale(20.0, 20.0);
    let frame = draw(vec![picture(sharp(0.0, 0.0, 40.0, 20.0), &image, place)]);
    let red: Vec<u8> = (0..40).map(|x| frame.pixel(x, 5)[0]).collect();
    // The colours of the two pixels are at their centres, at 10 and 30.
    assert_eq!((red[0], red[9], red[30], red[39]), (0, 0, 255, 255));
    assert!(red.is_sorted(), "{red:?}");
    assert!(red[20].abs_diff(128) <= 7, "{red:?}");
    assert_eq!(frame.pixel(20, 20), [0; 4]);
}

#[test]
fn an_image_that_is_scaled_down_does_not_miss_pixels() {
    // Lines of one pixel, whose average is a dark red.
    let image = image(400, 400, |x, _| {
        if x % 4 == 0 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 0, 255]
        }
    });
    for scale in [0.1, 0.09, 0.07, 0.03] {
        let side = 400.0 * scale;
        let place = Transform::scale(scale, scale);
        let frame = draw(vec![picture(sharp(0.0, 0.0, side, side), &image, place)]);
        let last = side as u32 - 1;
        for x in 0..last {
            // Every pixel is opaque, also where two copies are mixed.
            assert_close(frame.pixel(x, last / 2), [64, 0, 0, 255]);
            assert_eq!(frame.pixel(x, last / 2)[3], 255, "{scale}: {x}");
        }
    }
}

/// Every GPU that is tested allows textures of this size, and most no larger ones.
#[test]
fn an_image_as_wide_as_a_texture_is_sharp() {
    let stripes = image(16_384, 4, |x, _| {
        [if x % 2 == 0 { 255 } else { 0 }, 0, 0, 255]
    });
    let item = picture(
        sharp(0.0, 0.0, 16_384.0, 4.0),
        &stripes,
        Transform::IDENTITY,
    );
    let frame = draw(vec![item]);
    assert_eq!(frame.pixel(6, 1), [255, 0, 0, 255]);
    assert_eq!(frame.pixel(7, 1), [0, 0, 0, 255]);
}

#[test]
fn an_even_image_stays_even_in_every_size() {
    let see_through = image(64, 64, |_, _| [200, 100, 50, 128]);
    for scale in [2.0, 1.0, 0.77, 0.7, 0.62, 0.5, 0.3, 0.02] {
        // It is larger than the shape, so only the shape has an edge.
        let place = Transform::scale(scale, scale);
        let shape = round(sharp(4.5, 4.0, 20.0, 20.0), [6.0; 4]);
        let frame = draw(vec![picture(shape, &see_through, place)]);
        assert_close(frame.pixel(14, 14), [100, 50, 25, 128]);
        // Half of this pixel is covered, however many copies are drawn.
        assert_close(frame.pixel(4, 14), [50, 25, 13, 64]);
        assert_eq!(frame.pixel(4, 4), [0; 4]);
    }
}

#[test]
fn images_can_be_mirrored_clipped_and_faded() {
    let image = image(20, 20, |x, _| {
        if x < 10 {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        }
    });
    let place = Transform::translate(20.0, 0.0).then_inner(&Transform::scale(-0.7, 0.7));
    let shape = sharp(6.0, 0.0, 14.0, 14.0);
    let frame = draw(vec![
        solid(sharp(0.0, 0.0, 40.0, 40.0), WHITE),
        push(Layer::Group {
            opacity: 0.5,
            blend: BlendMode::Normal,
        }),
        push(Layer::Clip(Shape::Rounded(sharp(8.0, 0.0, 10.0, 40.0)))),
        picture(shape, &image, place),
        DisplayItem::Pop,
        DisplayItem::Pop,
    ]);
    assert_close(frame.pixel(9, 5), [128, 128, 255, 255]);
    assert_close(frame.pixel(16, 5), [255, 128, 128, 255]);
    assert_eq!(frame.pixel(7, 5), [255; 4]);
    assert_eq!(frame.pixel(18, 5), [255; 4]);
    assert_eq!(frame.pixel(9, 14), [255; 4]);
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

fn filled_path(d: &str, transform: Transform) -> DisplayItem {
    DisplayItem::Fill {
        shape: Shape::Path(oxmotion_core::Path {
            outline: Arc::new(BezPath::from_svg(d).unwrap()),
            rule: Default::default(),
        }),
        paint: Paint::Solid(RED),
        transform,
    }
}

#[test]
fn a_path_with_both_ends_outside_can_still_fill_the_frame() {
    let path = filled_path("M-20 0 Q60 20 -20 40Z", Transform::IDENTITY);
    let frame = draw(vec![path]);
    assert_eq!(frame.pixel(10, 20), [255, 0, 0, 255]);
    assert_eq!(frame.pixel(30, 20), [0; 4]);
}

#[test]
fn a_path_outside_the_frame_can_cast_a_shadow_into_it() {
    let frame = draw(vec![
        push(Layer::Filter(Filter::DropShadow {
            x: 90.0,
            y: 0.0,
            std_dev: 0.0,
            color: BLUE,
        })),
        filled_path("M0 0 H20 V20 H0Z", Transform::translate(-80.0, 10.0)),
        DisplayItem::Pop,
    ]);
    assert_eq!(frame.pixel(20, 20), [0, 0, 255, 255]);
}

#[test]
fn square_caps_and_miter_joins_can_reach_into_view() {
    for (d, stroke) in [
        (
            "M-15 20 L-30 5",
            Stroke::new(24.0)
                .with_caps(Cap::Square)
                .with_miter_limit(1.0),
        ),
        (
            "M-35 10 L-12 20 L-35 30",
            Stroke::new(14.0)
                .with_join(Join::Miter)
                .with_miter_limit(4.0),
        ),
    ] {
        let frame = draw(vec![DisplayItem::Stroke {
            outline: Arc::new(BezPath::from_svg(d).unwrap()),
            stroke,
            paint: Paint::Solid(RED),
            transform: Transform::IDENTITY,
        }]);
        assert_eq!(frame.pixel(0, 20), [255, 0, 0, 255], "{d}");
    }
}

/// Draws along an outline, with round ends and corners.
fn stroke(outline: BezPath, width: f64) -> DisplayItem {
    DisplayItem::Stroke {
        outline: Arc::new(outline),
        stroke: Stroke::new(width),
        paint: Paint::Solid(RED),
        transform: Transform::IDENTITY,
    }
}

/// A stroke with round ends and corners is all that is near its line.
#[test]
fn strokes_have_no_holes() {
    let circle = |radius: f64| kurbo::Circle::new((20.0, 20.0), radius).to_path(1e-3);
    let mut cases = vec![
        ("a disc", circle(5.0), 14.0),
        ("a wide disc", circle(1.0), 30.0),
        (
            "a disc of short lines",
            {
                let mut lines = BezPath::new();
                for step in 0..40 {
                    let (sin, cos) = (f64::from(step) * TAU / 40.0).sin_cos();
                    let to = (20.0 + 4.0 * cos, 20.0 + 4.0 * sin);
                    match step {
                        0 => lines.move_to(to),
                        _ => lines.line_to(to),
                    }
                }
                lines.close_path();
                lines
            },
            12.0,
        ),
    ];
    let bends = [
        ("a bend", "M5 30C20 0 20 0 35 30", 16.0),
        ("a sharp bend", "M5 35C22 0 18 0 35 35", 12.0),
        ("a loop", "M8 32C50 0 -10 0 32 32", 9.0),
        ("a cusp", "M10 32C30 5 10 5 30 32", 10.0),
        ("a wave", "M4 20C20 -10 20 50 36 20", 14.0),
        ("a quadratic curve", "M10 30Q20 -10 30 30", 14.0),
        ("a back and forth", "M10 20C40 20 0 20 30 20", 8.0),
    ];
    cases.extend(bends.map(|(name, d, width)| (name, BezPath::from_svg(d).unwrap(), width)));
    for (name, outline, width) in cases {
        let distance = |x: u32, y: u32| {
            let point = kurbo::Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
            let squares = outline
                .segments()
                .map(|s| s.nearest(point, 1e-6).distance_sq);
            squares.fold(f64::INFINITY, f64::min).sqrt()
        };
        let frame = draw(vec![stroke(outline.clone(), width)]);
        for (x, y) in (0..40).flat_map(|y| (0..40).map(move |x| (x, y))) {
            let alpha = frame.pixel(x, y)[3];
            // The distance from the edge, for a pixel that isn't on it.
            let inside = width / 2.0 - distance(x, y);
            if inside > 1.0 {
                assert_eq!(alpha, 255, "{name} at ({x}, {y})");
            } else if inside < -1.0 {
                assert_eq!(alpha, 0, "{name} at ({x}, {y})");
            }
        }
    }
}

/// The short line in the middle doesn't reach into its corners.
#[test]
fn corners_of_short_lines_end_where_their_lines_do() {
    let step = BezPath::from_svg("M5 15H20V17H35").unwrap();
    let item = DisplayItem::Stroke {
        outline: Arc::new(step),
        stroke: Stroke::new(20.0)
            .with_caps(Cap::Butt)
            .with_join(Join::Bevel),
        paint: Paint::Solid(RED),
        transform: Transform::IDENTITY,
    };
    let frame = draw(vec![item]);
    let column = |x: u32| (0..40).filter(|y| frame.pixel(x, *y)[3] > 127).count();
    assert_eq!([4, 6, 17, 23, 34, 36].map(column), [0, 20, 20, 20, 20, 0]);
}

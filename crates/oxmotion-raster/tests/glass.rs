//! Drawing cost of frosted glass over a diagram, without JavaScript or encoding.

use std::sync::Arc;
use std::time::Instant;

use oxmotion_core::{Color, DisplayItem, DisplayList, Paint, Rect, RoundedRect, Transform};
use oxmotion_raster::{CpuRasterizer, Rasterizer};
use vello_common::kurbo::{BezPath, Stroke};

#[test]
#[ignore = "timing comparison, run in release mode"]
fn glass_over_a_diagram() {
    let mut path = BezPath::new();
    path.move_to((0.0, 0.0));
    path.curve_to((10.0, 32.0), (30.0, -12.0), (40.0, 20.0));
    let path = Arc::new(path);
    let mut list = DisplayList {
        width: 1920,
        height: 1080,
        items: Vec::new(),
    };
    for y in 0..20 {
        for x in 0..40 {
            list.items.push(DisplayItem::Stroke {
                outline: path.clone(),
                stroke: Stroke::new(4.0),
                paint: Paint::Solid(Color::rgba(30, 130, 250, 255)),
                transform: Transform::translate(f64::from(x * 48), f64::from(y * 54)),
            });
        }
    }
    for y in 0..3 {
        for x in 0..4 {
            list.items.push(DisplayItem::Backdrop {
                shape: RoundedRect::sharp(Rect::new(0.0, 0.0, 400.0, 280.0)),
                std_dev: 12.0,
                own_layers: 0,
                transform: Transform::translate(f64::from(x * 480), f64::from(y * 360)),
            });
        }
    }
    let mut renderer = CpuRasterizer::new(0);
    let frames = if cfg!(debug_assertions) { 1 } else { 30 };
    let start = Instant::now();
    for _ in 0..frames {
        let frame = renderer.render(&list).unwrap();
        assert_eq!(frame.pixel(0, 0)[3], 255);
    }
    println!(
        "{frames} frames, {:.2} ms/frame",
        start.elapsed().as_secs_f64() * 1000.0 / f64::from(frames)
    );
}

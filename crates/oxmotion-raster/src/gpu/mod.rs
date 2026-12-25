//! Draws with vello_gpu.

mod device;
mod filters;
mod glyphs;
mod target;

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::Duration;

use oxmotion_core::{DisplayList, FrameBuffer};

pub use device::{Driver, Gpu, GpuError};
pub(crate) use glyphs::{Pictures, PicturesBackend};
use target::Target;

use crate::backdrop::Backdrops;
use crate::{RasterError, Rasterizer, frame_size};

/// How long to wait for a frame. Systems usually restart a GPU that hangs much sooner.
const PATIENCE: Duration = Duration::from_secs(60);

/// Draws on a GPU. Several rasterizers can share one GPU, each on its own thread.
pub struct GpuRasterizer {
    gpu: Gpu,
    /// Reused while the frame size stays the same.
    target: Option<Target>,
    backdrops: Backdrops,
    cpu: Option<Box<crate::CpuRasterizer>>,
}

impl GpuRasterizer {
    pub fn new(gpu: Gpu) -> Self {
        GpuRasterizer {
            gpu,
            target: None,
            backdrops: Backdrops::default(),
            cpu: None,
        }
    }
}

impl Rasterizer for GpuRasterizer {
    fn render(&mut self, list: &DisplayList) -> Result<FrameBuffer, RasterError> {
        let (width, height) = frame_size(list.width, list.height)?;
        let largest = self.gpu.largest_frame_side();
        if list.width.max(list.height) > largest {
            return Err(RasterError::GpuFrameSize {
                width: list.width,
                height: list.height,
                largest,
                gpu: self.gpu.name().to_string(),
            });
        }
        self.gpu.check()?;
        let list = &*self.backdrops.resolve(list)?;
        // Release on success, error or unwind, after readback has finished.
        let Some(permit) = self.gpu.filters.acquire(list) else {
            let cpu = self
                .cpu
                .get_or_insert_with(|| Box::new(crate::CpuRasterizer::new(0)));
            let frame = cpu.render(list)?;
            self.gpu
                .cpu_frames
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return Ok(frame);
        };
        self.gpu.check()?;
        let old = self.target.take();
        // vello_gpu panics if the GPU goes away while it draws, for example because its
        // driver restarts.
        let drawn = catch_unwind(AssertUnwindSafe(|| {
            let mut target = match old {
                Some(mut target) if target.size() == (width, height) => {
                    target.prepare_for_reuse(permit.has_filters());
                    target
                }
                _ => Target::new(&self.gpu, width, height),
            };
            let frame = target.draw(&self.gpu, list)?;
            Ok((target, frame))
        }));
        if matches!(drawn, Err(_) | Ok(Err(RasterError::Gpu { .. }))) {
            self.gpu.find_failure();
        }
        // What went wrong first says more than the errors that came from it.
        self.gpu.check()?;
        let (target, frame) = drawn.unwrap_or_else(|panic| resume_unwind(panic))?;
        self.target = Some(target);
        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use oxmotion_core::{Color, DisplayItem, Paint, Rect, RoundedRect, Shape, Transform};

    use super::*;
    use crate::CpuRasterizer;
    use crate::tests::gpu;

    /// A frame of 3 rows whose columns have the colours of `color`.
    fn columns(width: u32, color: impl Fn(u32) -> Color) -> DisplayList {
        let column = |x| DisplayItem::Fill {
            shape: Shape::Rounded(RoundedRect::sharp(Rect::new(f64::from(x), 0.0, 1.0, 3.0))),
            paint: Paint::Solid(color(x)),
            transform: Transform::IDENTITY,
        };
        DisplayList {
            width,
            height: 3,
            items: (0..width).map(column).collect(),
        }
    }

    #[test]
    #[ignore = "needs OXMOTION_GPU"]
    fn a_previous_large_layer_does_not_change_a_filtered_frame() {
        use oxmotion_core::{Filter, Layer};

        let Some(gpu) = gpu() else { return };
        let layer = |layer, bounds| {
            let transform = Transform::IDENTITY;
            DisplayList {
                width: 1920,
                height: 1080,
                items: vec![
                    DisplayItem::Push { layer, transform },
                    DisplayItem::Fill {
                        shape: Shape::Rounded(RoundedRect::sharp(bounds)),
                        paint: Paint::Solid(Color::rgba(255, 255, 255, 255)),
                        transform,
                    },
                    DisplayItem::Pop,
                ],
            }
        };
        let large = layer(
            Layer::Group {
                opacity: 0.7,
                blend: Default::default(),
            },
            Rect::new(0.0, 0.0, 1920.0, 1080.0),
        );
        let small = layer(
            Layer::Filter(Filter::DropShadow {
                x: 0.0,
                y: 0.0,
                std_dev: 18.9,
                color: Color::rgba(56, 198, 220, 217),
            }),
            Rect::new(501.03, 376.43, 301.0, 245.0),
        );
        let mut rasterizer = GpuRasterizer::new(gpu);
        let expected = rasterizer.render(&small).unwrap();
        rasterizer.render(&large).unwrap();
        let actual = rasterizer.render(&small).unwrap();
        assert!(actual == expected, "the earlier frame changed the shadow");
    }

    #[test]
    #[ignore = "needs OXMOTION_GPU"]
    fn an_oversized_filter_frame_uses_the_cpu_then_returns_to_the_gpu() {
        use oxmotion_core::{Filter, Layer};

        let Some(gpu) = gpu() else { return };
        let before = gpu.cpu_frames();
        let mut rasterizer = GpuRasterizer::new(gpu.clone());
        let simple = columns(16, |_| Color::BLACK);
        let mut heavy = simple.clone();
        for _ in 0..300 {
            heavy.items.extend([
                DisplayItem::Push {
                    layer: Layer::Filter(Filter::DropShadow {
                        x: 1.0,
                        y: 1.0,
                        std_dev: 2.0,
                        color: Color::BLACK,
                    }),
                    transform: Transform::IDENTITY,
                },
                simple.items[0].clone(),
                DisplayItem::Pop,
            ]);
        }
        let expected = CpuRasterizer::new(0).render(&heavy).unwrap();
        assert!(rasterizer.render(&heavy).unwrap() == expected);
        assert!(gpu.cpu_frames() > before);
        assert!(rasterizer.target.is_none());
        rasterizer.render(&simple).unwrap();
        assert!(rasterizer.target.is_some());
    }

    #[test]
    #[ignore = "needs OXMOTION_GPU"]
    fn frames_of_any_width_are_copied_right() {
        let Some(gpu) = gpu() else { return };
        let mut rasterizer = GpuRasterizer::new(gpu);
        // GPUs copy rows in steps of 64 pixels, so most of these are padded.
        for width in [1, 7, 64, 65, 1080, 64] {
            let list = columns(width, |x| Color::rgba(x as u8, (x >> 3) as u8, 99, 255));
            let expected = CpuRasterizer::new(0).render(&list).unwrap();
            assert!(rasterizer.render(&list).unwrap() == expected, "{width}");
        }
    }

    #[test]
    #[ignore = "needs OXMOTION_GPU"]
    fn threads_that_share_a_gpu_get_their_own_frames() {
        let Some(gpu) = gpu() else { return };
        std::thread::scope(|scope| {
            for thread in 0..4 {
                let mut rasterizer = GpuRasterizer::new(gpu.clone());
                scope.spawn(move || {
                    for frame in 0..10 {
                        let color = Color::rgba(thread * 50, frame * 20, 0, 255);
                        let drawn = rasterizer.render(&columns(20, |_| color)).unwrap();
                        let expected = [thread * 50, frame * 20, 0, 255];
                        assert!(drawn.pixels.chunks(4).all(|pixel| pixel == expected));
                    }
                });
            }
        });
    }

    #[test]
    #[ignore = "needs OXMOTION_GPU"]
    fn frames_that_are_too_large_are_errors() {
        let Some(gpu) = gpu() else { return };
        let largest = gpu.largest_frame_side();
        let mut rasterizer = GpuRasterizer::new(gpu.clone());
        for (width, height) in [(largest + 1, 1), (1, largest + 1)] {
            let list = DisplayList {
                width,
                height,
                items: Vec::new(),
            };
            let error = rasterizer.render(&list).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!(
                    "a frame of {width}x{height} pixels is too large for {}, which can draw at most {largest} pixels on each side",
                    gpu.name()
                )
            );
        }
        // A size that no rasterizer can draw gives the same error as on the CPU.
        let error = rasterizer
            .render(&columns(0, |_| Color::BLACK))
            .unwrap_err();
        assert!(matches!(error, RasterError::FrameSize { .. }), "{error}");
    }

    #[test]
    fn a_lost_gpu_is_an_error_for_everyone_who_uses_it() {
        let Some(driver) = Driver::from_env().unwrap() else {
            return;
        };
        // Not the one that the other tests share.
        let gpu = Gpu::open(driver).unwrap();
        let list = columns(20, |_| Color::BLACK);
        let mut busy = GpuRasterizer::new(gpu.clone());
        busy.render(&list).unwrap();
        gpu.device.destroy();
        let expected = format!("{} failed: it stopped working", gpu.name());
        for rasterizer in [&mut busy, &mut GpuRasterizer::new(gpu)] {
            for _ in 0..2 {
                let error = rasterizer.render(&list).unwrap_err().to_string();
                assert_eq!(error, expected);
            }
        }
    }

    #[test]
    fn a_gpu_is_known_to_be_lost_before_wgpu_says_so() {
        let Some(driver) = Driver::from_env().unwrap() else {
            return;
        };
        let gpu = Gpu::open(driver).unwrap();
        gpu.find_failure();
        assert_eq!(gpu.check(), Ok(()));
        gpu.device.destroy();
        // wgpu calls back when somebody asks it, and nobody did.
        assert_eq!(gpu.check(), Ok(()));
        gpu.find_failure();
        let error = gpu.check().unwrap_err().to_string();
        assert_eq!(error, format!("{} failed: it stopped working", gpu.name()));
    }

    #[test]
    fn an_error_that_came_from_a_lost_gpu_does_not_hide_that() {
        let Some(driver) = Driver::from_env().unwrap() else {
            return;
        };
        let gpu = Gpu::open(driver).unwrap();
        // Used in a way that it wasn't made for.
        let misuse = || {
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 4,
                usage: wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            gpu.queue.write_buffer(&buffer, 0, &[0; 4]);
        };
        misuse();
        let error = gpu.check().unwrap_err().to_string();
        assert!(error.contains("COPY_DST"), "{error}");
        gpu.device.destroy();
        let error = gpu.check().unwrap_err().to_string();
        assert_eq!(error, format!("{} failed: it stopped working", gpu.name()));
    }

    #[test]
    fn a_gpu_that_is_lost_while_several_threads_draw_is_an_error_for_all() {
        let Some(driver) = Driver::from_env().unwrap() else {
            return;
        };
        for round in 0..5 {
            let gpu = Gpu::open(driver).unwrap();
            let expected = format!("{} failed: it stopped working", gpu.name());
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    let mut rasterizer = GpuRasterizer::new(gpu.clone());
                    let expected = &expected;
                    scope.spawn(move || {
                        let list = columns(600, |x| Color::rgba(x as u8, 0, 0, 255));
                        let error = loop {
                            if let Err(error) = rasterizer.render(&list) {
                                break error;
                            }
                        };
                        assert_eq!(error.to_string(), *expected);
                    });
                }
                std::thread::sleep(Duration::from_millis(100 + 20 * round));
                gpu.device.destroy();
            });
        }
    }

    #[test]
    fn drivers_have_names() {
        assert_eq!("hardware".parse(), Ok(Driver::Hardware));
        assert_eq!("software".parse(), Ok(Driver::Software));
        let error = "Software".parse::<Driver>().unwrap_err();
        assert_eq!(
            error.to_string(),
            "OXMOTION_GPU must be hardware or software (got \"Software\")"
        );
    }
}

use oxmotion_core::{DisplayItem, DisplayList, FrameBuffer, Layer};
use vello_cpu::{PixmapMut, RenderContext, RenderSettings, Resources};

use crate::backdrop::Backdrops;
use crate::canvas::CpuCanvas;
use crate::painter::{Limits, paint};
use crate::shadow::is_soft;
use crate::{RasterError, Rasterizer, frame_size};

/// The widest bitmap vello_cpu 0.5 can draw. It could be a little higher than wide.
const MAX_BITMAP_SIDE: f64 = 65_408.0;

/// Draws with vello_cpu.
pub struct CpuRasterizer {
    threads: u16,
    /// Reused while the frame size and the number of threads stay the same.
    context: Option<RenderContext>,
    resources: Resources,
    backdrops: Backdrops,
}

impl CpuRasterizer {
    /// `threads` extra threads share the work of one frame; 0 draws on the calling
    /// thread. Frames with blurs or with slightly blurred shadows always use the calling
    /// thread only, because vello_cpu 0.5 can't filter on several.
    pub fn new(threads: u16) -> Self {
        CpuRasterizer {
            threads,
            context: None,
            resources: Resources::new(),
            backdrops: Backdrops::default(),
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
        let list = &*self.backdrops.resolve(list)?;
        let threads = if list.items.iter().any(needs_filter) {
            0
        } else {
            self.threads
        };
        let mut context = self.context(width, height, threads);
        let mut canvas = CpuCanvas {
            context: &mut context,
            resources: &mut self.resources,
        };
        let limits = Limits {
            layer: MAX_BITMAP_SIDE,
            image: MAX_BITMAP_SIDE,
        };
        paint(list, &mut canvas, limits)?;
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
        DisplayItem::Shadow {
            std_dev, transform, ..
        } => *std_dev > 0.0 && !is_soft(*std_dev, transform),
        _ => false,
    }
}

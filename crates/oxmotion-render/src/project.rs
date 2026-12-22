use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use oxmotion_core::{CompositionInfo, FrameBuffer, Warning};
use oxmotion_js::{JsEngine, JsError, QuickJsEngine};
use oxmotion_scene::FontLibrary;

use crate::frame::{load_fonts, render_thread};
use crate::window::Window;
use crate::{FrameRenderer, RenderError, RenderOptions};

/// The most memory for frames that are started and not written yet.
const MAX_WINDOW_BYTES: u64 = 512 << 20;

/// A project whose compositions and fonts are known. Many threads can use it at once:
/// each gets its own `renderer`, and the font files are read only once.
pub struct Project {
    root: PathBuf,
    entry: String,
    options: RenderOptions,
    compositions: Vec<CompositionInfo>,
    warnings: Vec<Warning>,
    fonts: FontLibrary,
}

/// What became of one frame.
pub struct RenderedFrame {
    /// Its number in the composition.
    pub frame: u32,
    pub pixels: Result<FrameBuffer, RenderError>,
    /// What is worth telling the user, also when the frame failed.
    pub warnings: Vec<Warning>,
}

impl Project {
    /// Loads the project at `root`, whose compositions are registered in `entry` (such as
    /// `src/index.tsx`), and its fonts.
    pub fn load(root: &Path, entry: &str, options: RenderOptions) -> Result<Self, RenderError> {
        crate::on_render_thread(|| {
            let engine = QuickJsEngine::load(root, entry, options.js.clone())?;
            Ok(Project {
                root: root.to_path_buf(),
                entry: entry.to_string(),
                compositions: engine.compositions().to_vec(),
                warnings: engine.load_warnings().to_vec(),
                fonts: load_fonts(root, engine.fonts(), options.system_fonts)?,
                options,
            })
        })
    }

    pub fn compositions(&self) -> &[CompositionInfo] {
        &self.compositions
    }

    pub fn composition(&self, id: &str) -> Result<&CompositionInfo, RenderError> {
        let found = self.compositions.iter().find(|c| c.id == id);
        found.ok_or_else(|| {
            RenderError::Js(JsError::UnknownComposition {
                id: id.to_string(),
                available: self.compositions.iter().map(|c| c.id.clone()).collect(),
            })
        })
    }

    /// Problems found while loading that didn't stop it.
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// A renderer for this thread, which needs a large stack: see `on_render_thread`.
    pub fn renderer(&self) -> Result<FrameRenderer, RenderError> {
        FrameRenderer::with_fonts(
            &self.root,
            &self.entry,
            self.options.clone(),
            self.fonts.clone(),
        )
    }

    /// Renders `frames` on several threads, and calls `each` on this thread with every
    /// frame, in order. An error from `each` ends the work.
    ///
    /// `concurrency` threads render one frame each at a time. Once `cancelled` is true,
    /// nothing new starts, and the result is `RenderError::Cancelled`.
    pub fn render_frames<E: From<RenderError>>(
        &self,
        composition: &str,
        frames: RangeInclusive<u32>,
        concurrency: usize,
        cancelled: &AtomicBool,
        mut each: impl FnMut(RenderedFrame) -> Result<(), E>,
    ) -> Result<(), E> {
        let info = self.composition(composition)?;
        if frames.is_empty() {
            return Ok(());
        }
        let (first, last) = frames.into_inner();
        if last >= info.duration_in_frames {
            return Err(RenderError::Js(JsError::FrameOutOfRange {
                id: info.id.clone(),
                frame: last,
                duration: info.duration_in_frames,
            })
            .into());
        }
        let count = last - first + 1;
        let workers = concurrency.clamp(1, count as usize);
        let window = Window::new(count, window_size(workers, info), cancelled);
        std::thread::scope(|scope| {
            let _stop = StopOnDrop(&window);
            for _ in 0..workers {
                let work = || self.work(composition, first, &window);
                render_thread()
                    .spawn_scoped(scope, work)
                    .expect("the system can start a thread");
            }
            while let Some(frame) = window.take() {
                each(frame)?;
            }
            if cancelled.load(Ordering::Relaxed) {
                return Err(RenderError::Cancelled.into());
            }
            Ok(())
        })
    }

    /// Renders one frame after the other, until there are no more.
    fn work(&self, composition: &str, first: u32, window: &Window<'_, RenderedFrame>) {
        // If this thread panics, its frame never arrives, and the writer mustn't wait for
        // it. The scope passes the panic on.
        let stop = StopOnDrop(window);
        let mut renderer = None;
        while let Some(index) = window.claim() {
            let frame = first + index;
            let mut warnings = Vec::new();
            let loaded = match &mut renderer {
                Some(renderer) => Ok(renderer),
                None => self.renderer().map(|new| renderer.insert(new)),
            };
            let pixels =
                loaded.and_then(|renderer| renderer.render(composition, frame, &mut warnings));
            window.put(
                index,
                RenderedFrame {
                    frame,
                    pixels,
                    warnings,
                },
            );
        }
        // The other workers may still be busy with the last frames.
        std::mem::forget(stop);
    }
}

struct StopOnDrop<'a, 'b, T>(&'a Window<'b, T>);

impl<T> Drop for StopOnDrop<'_, '_, T> {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// Twice as many frames as workers, so that nobody waits for a slow frame, unless they
/// need too much memory.
fn window_size(workers: usize, info: &CompositionInfo) -> u32 {
    let frame_bytes = u64::from(info.width) * u64::from(info.height) * 4;
    let fits = MAX_WINDOW_BYTES / frame_bytes.max(1);
    u32::try_from(fits.min(2 * workers as u64)).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_limited_by_memory() {
        let info = |width, height| CompositionInfo {
            id: "Main".into(),
            width,
            height,
            fps: 30.0,
            duration_in_frames: 100,
            default_props: serde_json::Value::Null,
        };
        assert_eq!(window_size(8, &info(1920, 1080)), 16);
        // 33 MB for each frame.
        assert_eq!(window_size(15, &info(3840, 2160)), 16);
        assert_eq!(window_size(4, &info(16384, 16384)), 0);
    }
}

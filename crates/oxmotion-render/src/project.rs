use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use oxmotion_core::{CompositionInfo, FrameBuffer, LogMessage, Sound, Warning};
use oxmotion_ffmpeg::Ffmpeg;
use oxmotion_js::{JsEngine, JsError, QuickJsEngine};
use oxmotion_media::{Mix, SoundError, Soundtrack};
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
    /// What it plays. It is empty if the frame failed.
    pub sounds: Vec<Sound>,
    /// What is worth telling the user, also when the frame failed.
    pub warnings: Vec<Warning>,
    /// What the frame printed with `console.log`, also when it failed.
    pub logs: Vec<LogMessage>,
}

impl Project {
    /// Loads the project at `root`, whose compositions are registered in `entry` (such as
    /// `src/index.tsx`), and its fonts. What it prints meanwhile with `console.log` goes to
    /// `options.js.console`.
    pub fn load(root: &Path, entry: &str, options: RenderOptions) -> Result<Self, RenderError> {
        options.pictures.recheck();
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

    pub(crate) fn uses_gpu(&self) -> bool {
        self.options.gpu.is_some()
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

    /// What a composition plays in all its frames, without drawing them. A frame that fails is
    /// silent, except if it takes too long: that ends the work, because the others may do so too.
    pub fn soundtrack(
        &self,
        composition: &str,
        cancelled: &AtomicBool,
    ) -> Result<Soundtrack, RenderError> {
        let info = self.composition(composition)?;
        let mut track = Soundtrack::new(info.fps);
        crate::on_render_thread(|| {
            let mut renderer = self.renderer()?;
            for frame in 0..info.duration_in_frames {
                if cancelled.load(Ordering::Relaxed) {
                    return Err(RenderError::Cancelled);
                }
                match renderer.sounds(composition, frame) {
                    Ok(sounds) => track.push(sounds),
                    Err(RenderError::Js(error @ (JsError::Stopped | JsError::Timeout { .. }))) => {
                        return Err(RenderError::Js(error));
                    }
                    Err(_) => track.push(Vec::new()),
                }
                // Nobody reads them, and there can be a lot.
                renderer.take_logs();
            }
            Ok(track)
        })
    }

    /// What a frame plays, without drawing it.
    pub(crate) fn sounds(&self, composition: &str, frame: u32) -> Result<Vec<Sound>, RenderError> {
        crate::on_render_thread(|| self.renderer()?.sounds(composition, frame))
    }

    /// Finds out whether a sound can be played, without decoding all of it.
    pub(crate) fn check_sound(&self, ffmpeg: &Ffmpeg, sound: &Sound) -> Result<(), SoundError> {
        self.options.sounds.check(ffmpeg, &self.root, sound)
    }

    /// Decodes what a soundtrack plays, and starts to mix it.
    pub fn mix(
        &self,
        ffmpeg: &Ffmpeg,
        track: Soundtrack,
        cancelled: &AtomicBool,
    ) -> Result<Mix, RenderError> {
        let sounds = &self.options.sounds;
        Ok(sounds.mix(ffmpeg, &self.root, track, cancelled)?)
    }

    /// Renders `frames` on several threads, and calls `each` on this thread with every
    /// frame, in order. An error from `each` ends the work, and so does a thread that
    /// can't be started. An empty range is an error, like a frame that the composition
    /// doesn't have.
    ///
    /// `concurrency` threads render one frame each at a time, fewer if the window has no
    /// room for them. Once `cancelled` is true, nothing new starts, and the result is
    /// `RenderError::Cancelled`. An error from `each` wins over that, also when it comes
    /// after the cancellation.
    pub fn render_frames<E: From<RenderError>>(
        &self,
        composition: &str,
        frames: RangeInclusive<u32>,
        concurrency: usize,
        cancelled: &AtomicBool,
        mut each: impl FnMut(RenderedFrame) -> Result<(), E>,
    ) -> Result<(), E> {
        let info = self.composition(composition)?;
        self.check_range(info, &frames)?;
        let (first, last) = frames.into_inner();
        let count = last - first + 1;
        let (size, workers) = window_and_workers(concurrency.clamp(1, count as usize), info);
        let window = Window::new(count, size, cancelled);
        std::thread::scope(|scope| {
            // Returning early stops the window, so the threads started so far end too.
            let _stop = StopOnDrop(&window);
            for _ in 0..workers {
                let work = || self.work(composition, first, &window);
                render_thread()
                    .spawn_scoped(scope, work)
                    .map_err(RenderError::Threads)?;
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

    /// Checks that a range has frames, and that the composition has them all.
    pub(crate) fn check_range(
        &self,
        info: &CompositionInfo,
        frames: &RangeInclusive<u32>,
    ) -> Result<(), RenderError> {
        let (first, last) = (*frames.start(), *frames.end());
        if first <= last && last < info.duration_in_frames {
            return Ok(());
        }
        Err(RenderError::Js(JsError::FrameOutOfRange {
            id: info.id.clone(),
            frame: first.max(last),
            duration: info.duration_in_frames,
        }))
    }

    /// Renders frames until there are no more. The first frame of a worker loads its engine.
    fn work(&self, composition: &str, first: u32, window: &Window<'_, RenderedFrame>) {
        let mut renderer = None;
        work_until_done(window, |index| {
            let frame = first + index;
            let mut warnings = Vec::new();
            let loaded = match &mut renderer {
                Some(renderer) => Ok(renderer),
                None => self.renderer().map(|new| renderer.insert(new)),
            };
            let pixels =
                loaded.and_then(|renderer| renderer.render(composition, frame, &mut warnings));
            let (sounds, logs) = match &mut renderer {
                Some(renderer) => (renderer.take_sounds(), renderer.take_logs()),
                None => Default::default(),
            };
            RenderedFrame {
                frame,
                pixels,
                sounds,
                warnings,
                logs,
            }
        });
    }
}

/// Claims frames from `window` and puts what `render` makes of each one, until there are no
/// more.
///
/// If `render` panics, its frame never arrives, and the writer mustn't wait for it, so the
/// window is stopped on the way out. The scope then panics too, with its own message; the
/// original panic was already printed.
fn work_until_done<T>(window: &Window<'_, T>, mut render: impl FnMut(u32) -> T) {
    let stop = StopOnDrop(window);
    while let Some(index) = window.claim() {
        window.put(index, render(index));
    }
    // The other workers may still be busy with the last frames, so this isn't a stop.
    std::mem::forget(stop);
}

struct StopOnDrop<'a, 'b, T>(&'a Window<'b, T>);

impl<T> Drop for StopOnDrop<'_, '_, T> {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// The size of the window, and how many of the `wanted` workers can use it.
///
/// The window holds twice as many frames as workers, so that nobody waits for a slow frame,
/// unless the frames need too much memory. It is at least one frame, so a frame that is over
/// the limit still renders, one at a time. A worker without room in the window would only
/// wait, and load its engine late, so there are no more workers than frames in the window.
fn window_and_workers(wanted: usize, info: &CompositionInfo) -> (u32, usize) {
    let frame_bytes = u64::from(info.width) * u64::from(info.height) * 4;
    let fits = MAX_WINDOW_BYTES / frame_bytes.max(1);
    let size = fits.min(2 * wanted as u64).max(1);
    let workers = wanted.min(usize::try_from(size).unwrap_or(usize::MAX));
    (u32::try_from(size).unwrap_or(u32::MAX), workers)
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
        assert_eq!(window_and_workers(8, &info(1920, 1080)), (16, 8));
        // 33 MB for each frame, so 16 of them fit.
        assert_eq!(window_and_workers(15, &info(3840, 2160)), (16, 15));
        assert_eq!(window_and_workers(23, &info(3840, 2160)), (16, 16));
        // Over the limit, the window still has one frame.
        assert_eq!(window_and_workers(4, &info(16384, 16384)), (1, 1));
    }

    #[test]
    fn a_panicking_worker_stops_the_window() {
        let cancelled = AtomicBool::new(false);
        let window: Window<'_, u32> = Window::new(10, 2, &cancelled);
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| work_until_done(&window, |_| panic!("the worker panics")));
            assert!(worker.join().is_err());
            // Without the guard nobody stops the window, and this waits forever.
            assert_eq!(window.take(), None);
        });
    }
}

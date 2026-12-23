//! Loads a project, draws its frames on threads of its own, and loads it again when it
//! changed. It has no window, so tests can use it alone.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use eframe::egui::ColorImage;
use oxmotion_render::{
    CompositionInfo, Console, Driver, FrameBuffer, FrameRenderer, Gpu, LoadOptions, LogMessage,
    Project, RasterError, RenderError, RenderOptions, WarningLog, render_thread,
};

use crate::frames::{Frames, Picture, later, until};

/// The most memory for frames that were drawn: about 120 of them at 1920x1080.
const MAX_FRAME_BYTES: usize = 1 << 30;

/// How long the JS of one frame may run. A window that waits longer seems to hang.
const TIME_BUDGET: Duration = Duration::from_secs(2);

/// The longest side of an image that every GPU can show in the window.
const MAX_SIDE: u32 = 8192;

/// What to show.
#[derive(Debug, Clone)]
pub struct Source {
    /// The project's folder.
    pub root: PathBuf,
    /// The file that registers the compositions, such as `src/index.tsx`.
    pub entry: String,
    /// Props that override `defaultProps`.
    pub props: Option<serde_json::Value>,
    /// How to reach the GPU; `None` draws on the processor.
    pub driver: Option<Driver>,
}

/// A project that is open in the preview.
pub struct Session {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

struct Shared {
    source: Source,
    state: Mutex<State>,
    /// Wakes the threads: there may be something to load or to draw, or it is over.
    wake: Condvar,
    /// Called when there is something new to show.
    changed: Box<dyn Fn() + Send + Sync>,
}

struct State {
    closed: bool,
    /// The files changed since they were read last, or were never read.
    stale: bool,
    drawing: Drawing,
    gpu: Option<Gpu>,
    /// The newest version of the project that could be loaded.
    loaded: Option<Loaded>,
    /// Why the files can't be loaded as they are now.
    error: Option<Arc<str>>,
    /// Counts the projects loaded and the compositions chosen, to tell which frames are out
    /// of date.
    epoch: u64,
}

struct Loaded {
    /// The epoch in which it was loaded.
    generation: u64,
    project: Arc<Project>,
    compositions: Arc<[CompositionInfo]>,
    logs: Arc<[LogMessage]>,
    warnings: Arc<WarningLog>,
    view: Option<View>,
}

/// The composition that is on.
struct View {
    epoch: u64,
    composition: CompositionInfo,
    position: u32,
    playing: bool,
    /// How many threads draw frames of this size.
    threads: usize,
    frames: Frames,
}

impl View {
    /// How many frames to draw in advance: a second of video when it plays, but no more than
    /// half of what is kept, because a frame isn't of use if it is forgotten again.
    fn ahead(&self) -> u32 {
        if !self.playing {
            return 0;
        }
        let CompositionInfo {
            width, height, fps, ..
        } = self.composition;
        (fps.ceil() as u32).min(self.frames.room_for(width, height) / 2)
    }
}

/// What draws the frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Drawing {
    /// The GPU with this name.
    Gpu(Arc<str>),
    /// The processor, and why the GPU doesn't.
    Processor(Option<Arc<str>>),
}

/// Everything there is to show except the frames.
#[derive(Clone)]
pub struct Status {
    pub drawing: Drawing,
    /// Of the newest version of the project that could be loaded.
    pub compositions: Arc<[CompositionInfo]>,
    /// Why the files can't be loaded as they are now.
    pub error: Option<Arc<str>>,
    /// What the project printed while it was loaded.
    pub logs: Arc<[LogMessage]>,
    /// The warnings of all frames drawn since the project was loaded.
    pub warnings: Arc<WarningLog>,
}

/// A frame that is ready.
pub struct Ready {
    /// Two pictures with the same key are the same.
    pub key: (u64, u32),
    pub picture: Picture,
}

/// One frame for a thread to draw.
struct Job {
    epoch: u64,
    generation: u64,
    project: Arc<Project>,
    composition: String,
    frame: u32,
}

impl Session {
    /// Opens a project. `changed` is called on other threads whenever there is something new
    /// to show.
    ///
    /// This waits until the GPU is open, for up to half a second. The window has to be made on
    /// the same thread, because the process can crash if something else uses Vulkan while a
    /// GPU is opened: see `Gpu::open`.
    pub fn start(
        source: Source,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let (drawing, gpu) = open_gpu(source.driver);
        let shared = Arc::new(Shared {
            source,
            state: Mutex::new(State {
                closed: false,
                stale: true,
                drawing,
                gpu,
                loaded: None,
                error: None,
                epoch: 0,
            }),
            wake: Condvar::new(),
            changed: Box::new(changed),
        });
        // If a thread can't be started, dropping the session ends the others.
        let mut session = Session {
            shared,
            threads: Vec::new(),
        };
        session.spawn(|shared| shared.load())?;
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        for index in 0..(cores - 1).max(1) {
            session.spawn(move |shared| shared.draw(index))?;
        }
        Ok(session)
    }

    fn spawn(&mut self, work: impl FnOnce(&Shared) + Send + 'static) -> std::io::Result<()> {
        let shared = Arc::clone(&self.shared);
        let thread = render_thread().spawn(move || work(&shared))?;
        self.threads.push(thread);
        Ok(())
    }

    /// Reads the files again. Until that is done, and if it fails, everything stays.
    pub fn reload(&self) {
        self.shared.lock().stale = true;
        self.shared.wake.notify_all();
    }

    pub fn status(&self) -> Status {
        let state = self.shared.lock();
        let loaded = state.loaded.as_ref();
        Status {
            drawing: state.drawing.clone(),
            compositions: loaded.map(|l| l.compositions.clone()).unwrap_or_default(),
            error: state.error.clone(),
            logs: loaded.map(|l| l.logs.clone()).unwrap_or_default(),
            warnings: loaded.map(|l| l.warnings.clone()).unwrap_or_default(),
        }
    }

    /// Says what is on now, and so which frames to draw first. Returns the frame if it is
    /// ready. While the video plays, that can also be the last one before it which is ready,
    /// but not one from before `shown`, the frame that was on until now.
    pub fn show(
        &self,
        composition: &str,
        position: u32,
        playing: bool,
        shown: Option<u32>,
    ) -> Option<Ready> {
        let mut state = self.shared.lock();
        let next_epoch = state.epoch + 1;
        let loaded = state.loaded.as_mut()?;
        let chosen = loaded.view.as_ref();
        let mut wake = false;
        let mut epoch = None;
        if chosen.is_none_or(|view| view.composition.id != composition) {
            let info = loaded.compositions.iter().find(|c| c.id == composition)?;
            epoch = Some(next_epoch);
            wake = true;
            loaded.view = Some(View {
                epoch: next_epoch,
                composition: info.clone(),
                position,
                playing,
                threads: loaded.project.default_concurrency(info),
                frames: Frames::new(MAX_FRAME_BYTES),
            });
        }
        let view = loaded.view.as_mut()?;
        wake |= (view.position, view.playing) != (position, playing);
        (view.position, view.playing) = (position, playing);

        let duration = view.composition.duration_in_frames;
        let back = match shown {
            Some(shown) if playing => until(shown, position, duration),
            _ => 0,
        };
        let ready = (0..=back).find_map(|distance| {
            let frame = later(position, duration - distance % duration, duration);
            let picture = view.frames.get(frame)?.clone();
            Some(Ready {
                key: (view.epoch, frame),
                picture,
            })
        });
        if let Some(epoch) = epoch {
            state.epoch = epoch;
        }
        drop(state);
        if wake {
            self.shared.wake.notify_all();
        }
        ready
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.wake.notify_all();
        for thread in self.threads.drain(..) {
            // A thread that panicked has said so already.
            let _ = thread.join();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Nothing that can panic runs while the state is locked and half changed.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.wake
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The thread that loads the project, again and again.
    fn load(&self) {
        loop {
            let mut state = self.lock();
            while !state.stale && !state.closed {
                state = self.wait(state);
            }
            if state.closed {
                return;
            }
            // Before the files are read, so that a change in the meantime isn't missed.
            state.stale = false;
            let gpu = state.gpu.clone();
            drop(state);

            let console = Console::default();
            let options = RenderOptions {
                js: LoadOptions {
                    input_props: self.source.props.clone(),
                    time_budget: TIME_BUDGET,
                    console: console.clone(),
                    ..LoadOptions::default()
                },
                gpu,
                ..RenderOptions::default()
            };
            let project = guarded(|| {
                Project::load(&self.source.root, &self.source.entry, options)
                    .map_err(|error| error.to_string())
            });

            let mut state = self.lock();
            match project {
                Ok(project) => {
                    state.epoch += 1;
                    let mut warnings = WarningLog::default();
                    warnings.add(project.warnings().iter().cloned());
                    state.loaded = Some(Loaded {
                        generation: state.epoch,
                        compositions: project.compositions().into(),
                        project: Arc::new(project),
                        logs: console.take().into(),
                        warnings: Arc::new(warnings),
                        view: None,
                    });
                    state.error = None;
                }
                Err(error) => state.error = Some(error.into()),
            }
            drop(state);
            (self.changed)();
        }
    }

    /// One of the threads that draw frames.
    fn draw(&self, index: usize) {
        let mut renderer: Option<(u64, FrameRenderer)> = None;
        loop {
            let mut state = self.lock();
            let job = loop {
                if state.closed {
                    return;
                }
                // One that belongs to an old version only takes up memory.
                let newest = state.loaded.as_ref().map(|l| l.generation);
                if renderer.as_ref().is_some_and(|r| Some(r.0) != newest) {
                    drop(state);
                    renderer = None;
                    state = self.lock();
                    continue;
                }
                match state.next_job(index) {
                    Some(job) => break job,
                    None => state = self.wait(state),
                }
            };
            drop(state);

            let mut warnings = Vec::new();
            let mut logs = Vec::new();
            let mut gpu_error = None;
            let image = guarded(|| {
                // If it panics, the renderer is gone, and the next frame gets a new one.
                let mut current = match renderer.take() {
                    Some((_, current)) => current,
                    None => job.project.renderer().map_err(|error| error.to_string())?,
                };
                let pixels = current.render(&job.composition, job.frame, &mut warnings);
                logs = current.take_logs();
                renderer = Some((job.generation, current));
                pixels.map(image).map_err(|error| {
                    if is_gpu_error(&error) {
                        gpu_error = Some(error.to_string());
                    }
                    error.to_string()
                })
            });
            let picture = Picture {
                image: image.map(Arc::new).map_err(Arc::from),
                logs: logs.into(),
            };
            let mut state = self.lock();
            match gpu_error {
                Some(error) => state.leave_gpu(job.generation, &error),
                None => state.keep(&job, picture, warnings),
            }
            drop(state);
            // The threads wait if there was nothing more to draw, and now that may differ.
            self.wake.notify_all();
            (self.changed)();
        }
    }
}

impl State {
    /// The next frame for the thread with this number.
    fn next_job(&mut self, index: usize) -> Option<Job> {
        // A renderer reads the files itself, so if they are broken or newer than what is
        // loaded, there is nothing to draw.
        if self.error.is_some() || self.stale {
            return None;
        }
        let loaded = self.loaded.as_mut()?;
        let view = loaded.view.as_mut().filter(|view| index < view.threads)?;
        let duration = view.composition.duration_in_frames;
        let ahead = view.ahead();
        Some(Job {
            frame: view.frames.claim(view.position, ahead, duration)?,
            epoch: view.epoch,
            generation: loaded.generation,
            project: Arc::clone(&loaded.project),
            composition: view.composition.id.clone(),
        })
    }

    /// Stores a frame, unless something else is on by now.
    fn keep(&mut self, job: &Job, picture: Picture, warnings: Vec<oxmotion_render::Warning>) {
        let Some(loaded) = self.loaded.as_mut() else {
            return;
        };
        if loaded.generation == job.generation && !warnings.is_empty() {
            Arc::make_mut(&mut loaded.warnings).add(warnings);
        }
        if let Some(view) = loaded.view.as_mut().filter(|view| view.epoch == job.epoch) {
            let duration = view.composition.duration_in_frames;
            view.frames.put(job.frame, picture, view.position, duration);
        }
    }

    /// Draws on the processor from now on, because the GPU failed.
    fn leave_gpu(&mut self, generation: u64, error: &str) {
        // The threads that share the GPU all fail, and some of them later than others.
        if self
            .loaded
            .as_ref()
            .is_some_and(|l| l.generation == generation)
        {
            self.gpu = None;
            self.drawing = Drawing::Processor(Some(error.into()));
            // The renderers know their GPU from the project, so it is loaded again.
            self.stale = true;
        }
    }
}

fn open_gpu(driver: Option<Driver>) -> (Drawing, Option<Gpu>) {
    let Some(driver) = driver else {
        return (Drawing::Processor(None), None);
    };
    match guarded(|| Gpu::open(driver).map_err(|error| error.to_string())) {
        Ok(gpu) => (Drawing::Gpu(gpu.name().into()), Some(gpu)),
        Err(error) => (Drawing::Processor(Some(error.into())), None),
    }
}

fn is_gpu_error(error: &RenderError) -> bool {
    matches!(
        error,
        RenderError::Raster {
            error: RasterError::Gpu { .. }
                | RasterError::GpuMemory { .. }
                | RasterError::GpuFrameSize { .. },
            ..
        }
    )
}

/// Runs `work` and turns a panic, which is a bug in oxmotion or a library, into an error.
fn guarded<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        let text = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_string()))
            .unwrap_or_default();
        Err(format!("oxmotion crashed, which is a bug in it: {text}"))
    })
}

/// The frame as the window draws it. A frame that is too large for that loses rows and
/// columns.
fn image(frame: FrameBuffer) -> ColorImage {
    let step = frame.width.max(frame.height).div_ceil(MAX_SIDE).max(1);
    if step == 1 {
        let size = [frame.width as usize, frame.height as usize];
        return ColorImage::from_rgba_premultiplied(size, &frame.pixels);
    }
    let size = [frame.width.div_ceil(step), frame.height.div_ceil(step)];
    let mut pixels = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
    for y in 0..size[1] {
        for x in 0..size[0] {
            pixels.extend(frame.pixel(x * step, y * step));
        }
    }
    ColorImage::from_rgba_premultiplied(size.map(|side| side as usize), &pixels)
}

#[cfg(test)]
mod tests {
    use eframe::egui::Color32;
    use serde_json::json;

    use super::*;
    use crate::testing::{TWO, TestProject, wait_for};

    fn start(source: Source) -> Session {
        Session::start(source, || {}).unwrap()
    }

    fn wait_until_loaded(session: &Session) {
        wait_for("project", || session.status().error.is_none().then_some(()));
    }

    /// Waits for a frame that isn't the one with the key `old`.
    fn frame(session: &Session, id: &str, position: u32, old: Option<(u64, u32)>) -> Ready {
        wait_for("frame", || {
            let status = session.status();
            if let (true, Some(error)) = (status.compositions.is_empty(), status.error) {
                panic!("can't load the project: {error}");
            }
            let ready = session.show(id, position, false, None)?;
            (Some(ready.key) != old).then_some(ready)
        })
    }

    fn color(ready: &Ready) -> Color32 {
        ready.picture.image.as_ref().unwrap().pixels()[0]
    }

    fn error(session: &Session) -> String {
        wait_for("error", || session.status().error).to_string()
    }

    #[test]
    fn any_frame_of_any_composition_can_be_shown() {
        let project = TestProject::new(TWO);
        let session = start(project.source());
        for position in [0, 9, 3, 3] {
            let ready = frame(&session, "First", position, None);
            assert_eq!(ready.key.1, position);
            assert_eq!(color(&ready), Color32::from_rgb(position as u8 * 10, 0, 0));
            assert_eq!(ready.picture.image.unwrap().resolution(), [40, 20]);
        }
        assert_eq!(color(&frame(&session, "Second", 0, None)), Color32::BLUE);
        assert!(session.show("Third", 0, false, None).is_none());
        let status = session.status();
        let ids: Vec<_> = status.compositions.iter().map(|c| &*c.id).collect();
        assert_eq!(ids, ["First", "Second"]);
        assert_eq!(status.error, None);
        if project.source().driver.is_none() {
            assert_eq!(status.drawing, Drawing::Processor(None));
        } else {
            assert!(matches!(status.drawing, Drawing::Gpu(_)));
        }
    }

    #[test]
    fn a_saved_file_changes_the_picture_and_a_broken_one_does_not() {
        let project = TestProject::new(TWO);
        let session = start(project.source());
        let red = frame(&session, "First", 5, None);

        project.save(&TWO.replace("0, 0)`", "0, 90)`"));
        session.reload();
        let new = frame(&session, "First", 5, Some(red.key));
        assert_eq!(color(&new), Color32::from_rgb(50, 0, 90));

        project.save(&TWO.replace("export default", "export defalt"));
        session.reload();
        let text = error(&session);
        assert!(text.contains("src/index.tsx"), "{text}");
        // What was on can still be seen.
        assert_eq!(frame(&session, "First", 5, None).key, new.key);
        assert_eq!(session.status().compositions.len(), 2);

        project.save(TWO);
        session.reload();
        wait_until_loaded(&session);
        assert_eq!(
            color(&frame(&session, "First", 5, Some(new.key))),
            color(&red)
        );
    }

    #[test]
    fn a_project_that_never_loaded_only_has_an_error() {
        let project = TestProject::new("export default 1 +;");
        let session = start(project.source());
        error(&session);
        assert!(session.status().compositions.is_empty());
        assert!(session.show("First", 0, false, None).is_none());
        project.save(TWO);
        session.reload();
        wait_until_loaded(&session);
        frame(&session, "First", 0, None);
    }

    #[test]
    fn frames_come_with_their_errors_logs_and_warnings() {
        let code = TWO
            .replace(
                "  return <Fill",
                r#"
              const frame = useCurrentFrame();
              console.log("this is", frame);
              if (frame === 4) throw new Error("not four");
              return <Fill"#,
            )
            .replace(
                "export default",
                r#"console.log("loading"); export default"#,
            )
            .replace("{ background: `", "{ colour: 1, background: `");
        let project = TestProject::new(&code);
        let session = start(project.source());
        let failed = frame(&session, "First", 4, None).picture;
        let text = failed.image.unwrap_err();
        assert!(text.contains("not four"), "{text}");
        assert_eq!(failed.logs[0].text, "this is 4");
        let drawn = frame(&session, "First", 5, None);
        assert_eq!(color(&drawn), Color32::from_rgb(50, 0, 0));
        assert_eq!(drawn.picture.logs[0].text, "this is 5");
        let status = session.status();
        assert_eq!(status.logs.len(), 1);
        assert_eq!(status.logs[0].text, "loading");
        let warnings: Vec<_> = status.warnings.iter().map(|w| &*w.message).collect();
        assert!(
            warnings.iter().any(|w| w.contains("colour")),
            "{warnings:?}"
        );
    }

    #[test]
    fn a_video_that_plays_is_drawn_in_advance() {
        let project = TestProject::new(TWO);
        let session = start(project.source());
        // It starts again after frame 9.
        wait_for("frame", || session.show("First", 8, true, None));
        for later in [9, 0, 1, 7] {
            wait_for("frame in advance", || {
                let state = session.shared.lock();
                let view = state.loaded.as_ref()?.view.as_ref()?;
                view.frames.get(later).map(drop)
            });
        }
    }

    #[test]
    fn a_frame_that_is_late_is_replaced_by_the_last_one_that_is_ready() {
        let project = TestProject::new(TWO);
        let session = start(project.source());
        for position in [4, 5, 6] {
            frame(&session, "First", position, None);
        }
        {
            // Nobody draws a frame that somebody seems to draw already.
            let mut state = session.shared.lock();
            let view = state.loaded.as_mut().unwrap().view.as_mut().unwrap();
            assert_eq!(view.frames.claim(7, 0, 10), Some(7));
        }
        let shown = |playing, last| {
            let ready = session.show("First", 7, playing, last)?;
            Some(ready.key.1)
        };
        assert_eq!(shown(true, Some(4)), Some(6));
        // But the video never goes back.
        assert_eq!(shown(true, Some(6)), Some(6));
        assert_eq!(shown(true, Some(7)), None);
        assert_eq!(shown(false, Some(4)), None);
    }

    #[test]
    fn props_replace_the_default_ones() {
        let code = TWO
            .replace(
                "component={First}",
                "component={Colored} defaultProps={{ color: \"red\" }}",
            )
            .replace(
                "export default",
                r"
              const Colored = ({ color }) => <Fill style={{ background: color }} />;
              export default",
            );
        let project = TestProject::new(&code);
        let mut source = project.source();
        assert_eq!(
            color(&frame(&start(source.clone()), "First", 0, None)),
            Color32::RED
        );
        source.props = Some(json!({ "color": "lime" }));
        assert_eq!(
            color(&frame(&start(source), "First", 0, None)),
            Color32::GREEN
        );
    }

    #[test]
    fn without_its_gpu_it_draws_on_the_processor() {
        let project = TestProject::new(TWO);
        let session = start(project.source());
        let first = frame(&session, "First", 1, None);
        {
            let mut state = session.shared.lock();
            let generation = state.loaded.as_ref().unwrap().generation;
            // An older version of the project says nothing about the GPU of this one.
            state.leave_gpu(generation - 1, "too late");
            assert!(!state.stale);
            state.leave_gpu(generation, "it stopped working");
        }
        session.shared.wake.notify_all();
        assert_eq!(
            color(&frame(&session, "First", 1, Some(first.key))),
            color(&first)
        );
        let expected = Drawing::Processor(Some("it stopped working".into()));
        assert_eq!(session.status().drawing, expected);
    }

    #[test]
    fn the_window_hears_about_everything_new() {
        let (sender, news) = std::sync::mpsc::channel();
        let project = TestProject::new(TWO);
        let session = Session::start(project.source(), move || {
            let _ = sender.send(());
        })
        .unwrap();
        // Only asks again after news, as the window does.
        let mut ready = None;
        while ready.is_none() {
            news.recv_timeout(Duration::from_secs(60)).unwrap();
            ready = session.show("First", 2, false, None);
        }
    }

    #[test]
    fn frames_that_are_too_large_for_the_window_lose_rows_and_columns() {
        let mut frame = FrameBuffer::new(MAX_SIDE * 2 + 2, 3);
        // Every third column and row is kept.
        for (i, pixel) in frame.pixels.as_chunks_mut().0.iter_mut().enumerate() {
            *pixel = [0, 0, (i % 3 == 0).into(), 255];
        }
        let image = image(frame);
        assert_eq!(
            image.resolution(),
            [(MAX_SIDE as usize * 2 + 2).div_ceil(3), 1]
        );
        assert!(
            image
                .pixels()
                .iter()
                .all(|p| *p == Color32::from_rgb(0, 0, 1))
        );
    }

    #[test]
    fn a_crash_is_an_error() {
        let crashed: Result<(), String> = guarded(|| panic!("at {}", 12));
        assert_eq!(
            crashed.unwrap_err(),
            "oxmotion crashed, which is a bug in it: at 12"
        );
    }
}

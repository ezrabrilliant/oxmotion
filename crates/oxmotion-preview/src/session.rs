//! Loads a project, draws its frames and mixes its sound on threads of its own, and loads it
//! again when it changed. It has no window, so tests can use it alone.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use eframe::egui::ColorImage;
use oxmotion_render::{
    CompositionInfo, Console, Driver, Ffmpeg, FrameBuffer, FrameRenderer, Gpu, JsError,
    LoadOptions, LogMessage, Pictures, Project, RasterError, Recording, RenderError, RenderOptions,
    Sounds, Videos, Warning, WarningLog, render_thread,
};

use crate::frames::{Frames, Picture, later, until};

/// The most memory for frames that were drawn: about 120 of them at 1920x1080.
const MAX_FRAME_BYTES: usize = 1 << 30;

/// How long the JS of one frame may run. A window that waits longer seems to hang.
const TIME_BUDGET: Duration = Duration::from_secs(2);

/// How often to read the files again if one can't be read, and how long to wait each time.
/// Virus scanners and backups can lock a file for a moment after it was saved.
const RETRIES: u32 = 10;
const RETRY_AFTER: Duration = Duration::from_millis(100);

/// The longest side of an image that every GPU can show in the window.
const MAX_SIDE: u32 = 8192;

/// Reads the props that override `defaultProps`. It is called each time the project is
/// loaded, because they can be in a file.
pub type ReadProps = dyn Fn() -> Result<serde_json::Value, String> + Send + Sync;

/// What to show.
#[derive(Clone)]
pub struct Source {
    /// The project's folder.
    pub root: PathBuf,
    /// The file that registers the compositions, such as `src/index.tsx`.
    pub entry: String,
    pub props: Option<Arc<ReadProps>>,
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
    /// The sound of a composition. After a file was saved, the old one stays until the new one
    /// is mixed, so that the music doesn't stop each time.
    sound: Option<(String, MixedSound)>,
    /// Why the files can't be loaded as they are now.
    error: Option<Arc<str>>,
    /// Stops the JS of the project that is being loaded.
    loading: Arc<AtomicBool>,
    /// Counts the projects loaded and the compositions chosen, to tell which frames are out
    /// of date.
    epoch: u64,
}

/// The sound of a whole video, `None` if it plays nothing, or why it can't be played.
pub type MixedSound = Result<Option<Arc<Recording>>, Arc<str>>;

struct Loaded {
    /// The epoch in which it was loaded.
    generation: u64,
    project: Arc<Project>,
    /// Stops all JS of the project, once there is a newer version.
    stop: Arc<AtomicBool>,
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
    /// Whether its sound is mixed, or was.
    is_mixed: bool,
    /// Whether nobody needs its sound any more.
    is_over: Arc<AtomicBool>,
}

impl Drop for View {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
    }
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

/// What `Session::show` finds.
pub struct Found {
    pub ready: Option<Ready>,
    /// How many frames have passed since the last call without being ready in time.
    pub missed: u32,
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

/// The sound of a composition for a thread to mix.
struct SoundJob {
    generation: u64,
    project: Arc<Project>,
    composition: String,
    is_over: Arc<AtomicBool>,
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
                sound: None,
                error: None,
                loading: Arc::default(),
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
        session.spawn(|shared| shared.mix())?;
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

    /// The sound of a composition that is on. It is `None`, like silence, until it is mixed.
    pub fn sound(&self, composition: &str) -> MixedSound {
        match &self.shared.lock().sound {
            Some((id, sound)) if id == composition => sound.clone(),
            _ => Ok(None),
        }
    }

    /// Says what is on now, and so which frames to draw first. Finds the frame if it is ready.
    ///
    /// `played` is `None` if the video stands still. While it plays, it says how many frames
    /// were on since it started or was moved, and then the last one of those that is ready
    /// will do, unless it comes before `shown`, the picture in the window. Returns `None` if
    /// there is no such composition, or none yet.
    pub fn show(
        &self,
        composition: &str,
        position: u32,
        played: Option<u64>,
        shown: Option<u32>,
    ) -> Option<Found> {
        let playing = played.is_some();
        let mut state = self.shared.lock();
        let next_epoch = state.epoch + 1;
        let loaded = state.loaded.as_mut()?;
        // Forgetting a lot of frames takes a while, so that waits until others can go on.
        let mut old = None;
        let chosen = loaded.view.as_ref();
        let mut wake = false;
        let mut epoch = None;
        if chosen.is_none_or(|view| view.composition.id != composition) {
            let info = loaded.compositions.iter().find(|c| c.id == composition)?;
            epoch = Some(next_epoch);
            wake = true;
            old = loaded.view.replace(View {
                epoch: next_epoch,
                composition: info.clone(),
                position,
                playing,
                threads: loaded.project.default_concurrency(info),
                frames: Frames::new(MAX_FRAME_BYTES),
                is_mixed: false,
                is_over: Arc::default(),
            });
        }
        let view = loaded.view.as_mut()?;
        wake |= (view.position, view.playing) != (position, playing);
        let last = std::mem::replace(&mut view.position, position);
        view.playing = playing;

        let duration = view.composition.duration_in_frames;
        // No frame from before the start or the last move, and none from before `from`.
        let since = |from: u32| {
            let played = u32::try_from(played.unwrap_or(0)).unwrap_or(u32::MAX);
            until(from, position, duration).min(played)
        };
        let before = |distance: u32| later(position, duration - distance % duration, duration);
        let missed = (1..=since(last))
            .filter(|&distance| view.frames.get(before(distance)).is_none())
            .count() as u32;
        let ready = (0..=shown.map_or(0, since)).find_map(|distance| {
            let frame = before(distance);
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
        drop(old);
        if wake {
            self.shared.wake.notify_all();
        }
        Some(Found { ready, missed })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.closed = true;
        state.loading.store(true, Ordering::Relaxed);
        if let Some(loaded) = &state.loaded {
            loaded.stop.store(true, Ordering::Relaxed);
            if let Some(view) = &loaded.view {
                view.is_over.store(true, Ordering::Relaxed);
            }
        }
        drop(state);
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
        // Those whose files stay the same are kept when the project is loaded again.
        let pictures = Pictures::default();
        let sounds = Sounds::default();
        let videos = Videos::default();
        let mut retries = 0;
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
            let stop = Arc::<AtomicBool>::default();
            state.loading = Arc::clone(&stop);
            drop(state);

            let console = Console::default();
            let mut is_unreadable = false;
            let project = guarded(|| {
                let options = RenderOptions {
                    js: LoadOptions {
                        input_props: self.source.props.as_ref().map(|read| read()).transpose()?,
                        time_budget: TIME_BUDGET,
                        stop: Arc::clone(&stop),
                        console: console.clone(),
                        ..LoadOptions::default()
                    },
                    gpu,
                    pictures: pictures.clone(),
                    sounds: sounds.clone(),
                    videos: videos.clone(),
                    ..RenderOptions::default()
                };
                Project::load(&self.source.root, &self.source.entry, options).map_err(|error| {
                    is_unreadable = is_read_error(&error);
                    error.to_string()
                })
            });

            let mut state = self.lock();
            if is_unreadable && retries < RETRIES {
                // Until it is loaded, nothing is drawn, because the renderers read it too.
                state.stale = true;
                drop(state);
                retries += 1;
                std::thread::sleep(RETRY_AFTER);
                continue;
            }
            retries = 0;
            let mut old = None;
            match project {
                Ok(project) => {
                    state.epoch += 1;
                    let next_generation = state.epoch;
                    let mut warnings = WarningLog::default();
                    warnings.add(project.warnings().iter().cloned());
                    old = state.loaded.replace(Loaded {
                        generation: next_generation,
                        stop,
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
            if let Some(old) = old {
                // Its frames are out of date, also those that take forever.
                old.stop.store(true, Ordering::Relaxed);
            }
            (self.changed)();
        }
    }

    /// The thread that mixes the sound.
    fn mix(&self) {
        // Looking for it takes a while, so it is remembered once it is found.
        let mut ffmpeg = None;
        loop {
            let mut state = self.lock();
            let job = loop {
                if state.closed {
                    return;
                }
                match state.next_sound() {
                    Some(job) => break job,
                    None => state = self.wait(state),
                }
            };
            drop(state);

            let mut warnings = Vec::new();
            let mut is_outdated = false;
            let sound = guarded(|| {
                let text = |error: RenderError| {
                    is_outdated = is_load_error(&error);
                    error.to_string()
                };
                let track = job.project.soundtrack(&job.composition, &job.is_over);
                let track = track.map_err(text)?;
                if track.clips().is_empty() {
                    return Ok(None);
                }
                let ffmpeg = match &ffmpeg {
                    Some(ffmpeg) => ffmpeg,
                    None => ffmpeg.insert(Ffmpeg::find().map_err(|error| error.to_string())?),
                };
                let mixed = job.project.mix(ffmpeg, track, &job.is_over);
                let mut mixed = mixed.map_err(|error| error.to_string())?;
                if mixed.is_empty() {
                    return Ok(None);
                }
                let recording = mixed.record(&job.is_over);
                warnings = mixed.warnings(0);
                recording.map_err(|error| error.to_string())
            });
            let mut state = self.lock();
            if job.is_over.load(Ordering::Relaxed) {
                continue;
            }
            // Freeing it takes a while.
            let mut old = None;
            if is_outdated {
                // The thread that loads the project tries it again, and says what is wrong.
                state.stale |= state.is_newest(job.generation);
            } else {
                let sound = sound.map(|sound| sound.map(Arc::new)).map_err(Arc::from);
                old = state.sound.replace((job.composition, sound));
                state.warn(job.generation, warnings);
            }
            drop(state);
            drop(old);
            self.wake.notify_all();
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
            let mut is_outdated = false;
            let image = guarded(|| {
                // If it panics, the renderer is gone, and the next frame gets a new one.
                let mut current = match renderer.take() {
                    Some((_, current)) => current,
                    None => job.project.renderer().map_err(|error| {
                        is_outdated = is_load_error(&error);
                        error.to_string()
                    })?,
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
                // The thread that loads the project tries it again, and says what is wrong.
                None if is_outdated => state.stale |= state.is_newest(job.generation),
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

    /// The sound to mix next.
    fn next_sound(&mut self) -> Option<SoundJob> {
        // As in `next_job`, the renderer reads the files itself.
        if self.error.is_some() || self.stale {
            return None;
        }
        let loaded = self.loaded.as_mut()?;
        let view = loaded.view.as_mut().filter(|view| !view.is_mixed)?;
        view.is_mixed = true;
        Some(SoundJob {
            generation: loaded.generation,
            project: Arc::clone(&loaded.project),
            composition: view.composition.id.clone(),
            is_over: Arc::clone(&view.is_over),
        })
    }

    fn warn(&mut self, generation: u64, warnings: impl IntoIterator<Item = Warning>) {
        let mut warnings = warnings.into_iter().peekable();
        if let Some(loaded) = self.loaded.as_mut()
            && loaded.generation == generation
            && warnings.peek().is_some()
        {
            Arc::make_mut(&mut loaded.warnings).add(warnings);
        }
    }

    /// Stores a frame, unless something else is on by now.
    fn keep(&mut self, job: &Job, picture: Picture, warnings: Vec<Warning>) {
        self.warn(job.generation, warnings);
        let Some(loaded) = self.loaded.as_mut() else {
            return;
        };
        if let Some(view) = loaded.view.as_mut().filter(|view| view.epoch == job.epoch) {
            let duration = view.composition.duration_in_frames;
            view.frames.put(job.frame, picture, view.position, duration);
        }
    }

    fn is_newest(&self, generation: u64) -> bool {
        let loaded = self.loaded.as_ref();
        loaded.is_some_and(|loaded| loaded.generation == generation)
    }

    /// Draws on the processor from now on, because the GPU failed.
    fn leave_gpu(&mut self, generation: u64, error: &str) {
        // The threads that share the GPU all fail, and some of them later than others.
        if self.is_newest(generation) {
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

/// Whether a file of the project is there but can't be read.
fn is_read_error(error: &RenderError) -> bool {
    matches!(
        error,
        RenderError::Js(JsError::Io { .. }) | RenderError::FontFile { .. }
    )
}

/// Whether the project can't be loaded. If it could be loaded before, its files have changed.
fn is_load_error(error: &RenderError) -> bool {
    matches!(
        error,
        RenderError::Js(
            JsError::Io { .. }
                | JsError::Syntax { .. }
                | JsError::Import { .. }
                | JsError::Runtime { frame: None, .. }
        ) | RenderError::FontFile { .. }
            | RenderError::Font(_)
    )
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
    use crate::testing::{TWO, TestProject, wait_for, with_sound};

    fn start(source: Source) -> Session {
        Session::start(source, || {}).unwrap()
    }

    fn wait_until_loaded(session: &Session) {
        wait_for("project", || session.status().error.is_none().then_some(()));
    }

    /// The frame at `position`, or one before it if the video has played for `played` frames.
    fn show(
        session: &Session,
        id: &str,
        position: u32,
        played: Option<u64>,
        shown: Option<u32>,
    ) -> Option<Ready> {
        session.show(id, position, played, shown)?.ready
    }

    /// Waits for a frame that isn't the one with the key `old`.
    fn frame(session: &Session, id: &str, position: u32, old: Option<(u64, u32)>) -> Ready {
        wait_for("frame", || {
            let status = session.status();
            if let (true, Some(error)) = (status.compositions.is_empty(), status.error) {
                panic!("can't load the project: {error}");
            }
            let ready = show(session, id, position, None, None)?;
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
        assert!(session.show("Third", 0, None, None).is_none());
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
    fn a_saved_image_changes_the_picture() {
        let project = TestProject::new(&TWO.replace(
            "() => <Fill style={{ background: \"blue\" }} />",
            "() => <Img src=\"public/a.png\" />",
        ));
        project.save(
            &std::fs::read_to_string(project.root().join("src/index.tsx"))
                .unwrap()
                .replace("Fill,", "Fill, Img,"),
        );
        let save = |color: [u8; 4], size: u32| {
            let _ = std::fs::create_dir(project.root().join("public"));
            let image = FrameBuffer {
                width: size,
                height: size,
                pixels: color.repeat((size * size) as usize),
            };
            let file = oxmotion_render::encode_png(&image);
            std::fs::write(project.root().join("public/a.png"), file).unwrap();
        };
        save([255, 0, 0, 255], 20);
        let session = start(project.source());
        let red = frame(&session, "Second", 0, None);
        assert_eq!(color(&red), Color32::RED);
        save([0, 0, 255, 255], 30);
        session.reload();
        let blue = frame(&session, "Second", 0, Some(red.key));
        assert_eq!(color(&blue), Color32::BLUE);
    }

    /// Makes `a.mp4`, which has another colour after 10 seconds.
    fn make_video(project: &TestProject, colors: [&str; 2]) {
        let [first, second] = colors.map(|color| format!("color={color}:s=64x64:r=10:d=10"));
        let status = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", &first])
            .args(["-f", "lavfi", "-i", &second])
            .args(["-filter_complex", "concat"])
            .arg(project.root().join("new.mp4"))
            .status()
            .unwrap();
        assert!(status.success());
        // On Windows, that is only possible once no FFmpeg reads the old one any more.
        wait_for("replaced file", || {
            let root = project.root();
            std::fs::rename(root.join("new.mp4"), root.join("a.mp4")).ok()
        });
    }

    #[test]
    #[ignore = "needs FFmpeg"]
    fn a_video_can_be_moved_through_and_replaced() {
        let code = TWO
            .replace("Fill,", "Fill, Video,")
            .replace(
                "<Fill style={{ background: `rgb(${useCurrentFrame() * 10}, 0, 0)` }} />",
                "<Fill><Video src=\"a.mp4\" playbackRate={2} /></Fill>",
            )
            .replace("durationInFrames={10}", "durationInFrames={100}");
        let project = TestProject::new(&code);
        make_video(&project, ["red", "blue"]);
        let session = start(project.source());
        let is_near = |ready: &Ready, expected: Color32| {
            let pairs = color(ready).to_array().into_iter().zip(expected.to_array());
            pairs.into_iter().all(|(a, b)| a.abs_diff(b) < 4)
        };
        for (position, expected) in [
            (0, Color32::RED),
            (99, Color32::BLUE),
            (30, Color32::RED),
            (50, Color32::BLUE),
            (49, Color32::RED),
        ] {
            let ready = frame(&session, "First", position, None);
            assert!(is_near(&ready, expected), "{position}: {:?}", color(&ready));
        }
        let old = frame(&session, "First", 99, None);
        make_video(&project, ["blue", "red"]);
        session.reload();
        let new = frame(&session, "First", 99, Some(old.key));
        assert!(is_near(&new, Color32::RED), "{:?}", color(&new));

        // It closes at once, also while it waits for a picture. Then nothing reads the file.
        show(&session, "First", 60, None, None);
        let since = std::time::Instant::now();
        drop(session);
        assert!(since.elapsed() < Duration::from_secs(1));
        wait_for("deleted file", || {
            std::fs::remove_file(project.root().join("a.mp4")).ok()
        });
        assert!(since.elapsed() < Duration::from_secs(3));
    }

    /// Waits for a sound that isn't `old`, and which is on in the meantime.
    fn sound(session: &Session, old: Option<&Arc<Recording>>) -> Arc<Recording> {
        wait_for("sound", || {
            show(session, "First", 0, None, None);
            let sound = session.sound("First").unwrap();
            if let Some(old) = old {
                let sound = sound.as_ref().expect("the old sound stays");
                return (!Arc::ptr_eq(sound, old)).then(|| Arc::clone(sound));
            }
            sound
        })
    }

    /// The value of the sample after half a second, as in a file with 16 bits.
    fn middle(sound: &Recording) -> i32 {
        let mut sample = [[0.0; 2]];
        sound.read(24_000, &mut sample).unwrap();
        assert_eq!(sample[0][0], sample[0][1]);
        (sample[0][0] * 32768.0).round() as i32
    }

    #[test]
    #[ignore = "needs FFmpeg"]
    fn the_sound_is_mixed_and_follows_the_files() {
        let project = TestProject::new(&with_sound(""));
        project.save_sound(8000);
        let session = start(project.source());
        let first = sound(&session, None);
        // The whole video, which is as long as the sound.
        assert_eq!(first.length(), 48_000);
        assert_eq!(middle(&first), 8000);

        project.save(&with_sound("volume={0.5}"));
        session.reload();
        let quiet = sound(&session, Some(&first));
        assert_eq!(middle(&quiet), 4000);

        project.save_sound(6000);
        session.reload();
        assert_eq!(middle(&sound(&session, Some(&quiet))), 3000);

        wait_for("silence", || {
            show(&session, "Second", 0, None, None);
            // Once the second one is mixed, the first one is gone.
            session.sound("First").unwrap().is_none().then_some(())
        });
        assert!(session.sound("Second").unwrap().is_none());
    }

    #[test]
    #[ignore = "needs FFmpeg"]
    fn a_sound_that_cannot_be_played_does_not_stop_the_pictures() {
        let project = TestProject::new(&with_sound(""));
        std::fs::write(project.root().join("sound.wav"), "not a sound").unwrap();
        let session = start(project.source());
        frame(&session, "First", 3, None);
        let error = wait_for("error", || session.sound("First").err());
        let expected = "src/index.tsx:5:16: <Audio>: can't read the sound of sound.wav: ";
        assert!(error.starts_with(expected), "{error}");
        assert_eq!(session.status().error, None);
    }

    /// Runs itself again where there is no FFmpeg.
    #[test]
    fn without_ffmpeg_only_the_sound_is_missing() {
        const IS_INSIDE: &str = "OXMOTION_TEST_WITHOUT_FFMPEG";
        if std::env::var_os(IS_INSIDE).is_none() {
            let empty = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("session::tests::without_ffmpeg_only_the_sound_is_missing")
                .env(IS_INSIDE, "1")
                .env("PATH", empty.path())
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "{text}");
            assert!(text.contains("1 passed"), "{text}");
            return;
        }
        let project = TestProject::new(&with_sound(""));
        project.save_sound(8000);
        let session = start(project.source());
        frame(&session, "First", 0, None);
        let error = wait_for("error", || session.sound("First").err());
        assert!(error.contains("FFmpeg"), "{error}");
        assert_eq!(session.status().error, None);
    }

    /// The sound is mixed after the project was loaded, and reads its files again. They can be
    /// broken by then.
    #[test]
    fn a_file_that_breaks_before_the_sound_is_mixed_is_an_error_of_the_project() {
        let project = TestProject::new(&with_sound("muted"));
        project.save_sound(8000);
        let session = start(project.source());
        frame(&session, "First", 0, None);
        wait_for("mixed sound", || {
            session.shared.lock().sound.is_some().then_some(())
        });
        project.save("export default 1 +;");
        let error = wait_for("error", || {
            show(&session, "Second", 0, None, None);
            assert!(session.sound("Second").unwrap().is_none());
            session.status().error
        });
        assert!(error.contains("Unexpected token"), "{error}");
    }

    #[test]
    fn a_video_that_plays_nothing_is_silent() {
        let project = TestProject::new(&with_sound("muted"));
        project.save_sound(8000);
        let session = start(project.source());
        frame(&session, "First", 0, None);
        wait_for("mixed sound", || {
            session.shared.lock().sound.is_some().then_some(())
        });
        // It doesn't need FFmpeg to know that.
        assert!(session.sound("First").unwrap().is_none());
    }

    #[test]
    fn a_project_that_never_loaded_only_has_an_error() {
        let project = TestProject::new("export default 1 +;");
        let session = start(project.source());
        error(&session);
        assert!(session.status().compositions.is_empty());
        assert!(session.show("First", 0, None, None).is_none());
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
        wait_for("frame", || show(&session, "First", 8, Some(0), None));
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
        let shown = |played, last| {
            let ready = show(&session, "First", 7, played, last)?;
            Some(ready.key.1)
        };
        assert_eq!(shown(Some(5), Some(4)), Some(6));
        // But the video never goes back.
        assert_eq!(shown(Some(5), Some(6)), Some(6));
        assert_eq!(shown(Some(5), Some(7)), None);
        assert_eq!(shown(None, Some(4)), None);
        // It was moved here from frame 4, so frame 6 has nothing to do with it.
        assert_eq!(shown(Some(0), Some(4)), None);
    }

    #[test]
    fn only_frames_that_were_not_ready_in_time_are_missed() {
        let project = TestProject::new(TWO);
        let session = start(project.source());
        for position in 0..10 {
            frame(&session, "First", position, None);
        }
        let missed = |position, played| {
            let found = session.show("First", position, played, None).unwrap();
            found.missed
        };
        missed(2, None);
        {
            // Frame 4 is forgotten, and nobody draws it.
            let mut state = session.shared.lock();
            let view = state.loaded.as_mut().unwrap().view.as_mut().unwrap();
            view.frames = Frames::new(MAX_FRAME_BYTES);
            for frame in [2, 3, 5, 6, 7, 8, 9, 0, 1] {
                let image = Ok(Arc::new(ColorImage::filled([1, 1], Color32::RED)));
                let logs = Arc::default();
                view.frames.put(frame, Picture { image, logs }, 2, 10);
            }
            assert_eq!(view.frames.claim(4, 0, 10), Some(4));
        }
        // It moved from 2 to 7 without a jump.
        assert_eq!(missed(7, Some(5)), 1);
        // All others were ready, also those that a slow display leaves out.
        assert_eq!(missed(9, Some(7)), 0);
        // It was moved to 3, and is on 6 by now.
        assert_eq!(missed(6, Some(3)), 1);
        // It was moved from 2 to 5, so frame 4 never had its turn.
        missed(2, None);
        assert_eq!(missed(6, Some(1)), 0);
        assert_eq!(missed(1, Some(0)), 0);
        assert_eq!(missed(8, None), 0);
    }

    #[test]
    fn a_frame_that_takes_forever_is_an_error_but_does_not_hold_up_anything() {
        let endless = TWO.replace(
            "  return <Fill",
            "  while (useCurrentFrame() === 3) {}\n  return <Fill",
        );
        let project = TestProject::new(&endless);
        let session = start(project.source());
        let failed = frame(&session, "First", 3, None);
        let text = failed.picture.image.unwrap_err();
        assert!(text.contains("longer than 2000 ms"), "{text}");

        // The threads that draw such a frame stop as soon as there is a new version.
        let stopped = |session: &Session| {
            let state = session.shared.lock();
            Arc::clone(&state.loaded.as_ref().unwrap().stop)
        };
        let old = stopped(&session);
        project.save(TWO);
        session.reload();
        frame(&session, "First", 3, Some(failed.key));
        assert!(old.load(Ordering::Relaxed));
        let new = stopped(&session);
        assert!(!new.load(Ordering::Relaxed));
        // A version that can't be loaded has no frames, so the last good one goes on.
        project.save("export default 1 +;");
        session.reload();
        error(&session);
        assert!(!new.load(Ordering::Relaxed));
        drop(session);
        assert!(new.load(Ordering::Relaxed));
    }

    #[test]
    fn nothing_is_drawn_while_the_files_are_broken() {
        let project = TestProject::new(TWO);
        let session = start(project.source());
        frame(&session, "First", 0, None);
        project.save("export default 1 +;");
        session.reload();
        error(&session);
        // A thread that reads the broken files would put an error here.
        let ready = || show(&session, "First", 7, None, None);
        assert!(ready().is_none());
        std::thread::sleep(Duration::from_millis(200));
        assert!(ready().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_is_locked_for_a_moment_is_read_again() {
        use std::os::windows::fs::OpenOptionsExt;

        let project = TestProject::new(TWO);
        let session = start(project.source());
        let red = frame(&session, "First", 5, None);
        project.save(&TWO.replace("0, 0)`", "0, 90)`"));
        let mut options = std::fs::OpenOptions::new();
        let file = project.root().join("src/index.tsx");
        let lock = options.read(true).share_mode(0).open(file).unwrap();
        session.reload();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(session.status().error, None);
        drop(lock);
        let new = frame(&session, "First", 5, Some(red.key));
        assert_eq!(color(&new), Color32::from_rgb(50, 0, 90));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_an_error() {
        let project = TestProject::new(TWO);
        std::fs::remove_file(project.root().join("src/index.tsx")).unwrap();
        let text = error(&start(project.source()));
        assert!(text.contains("index.tsx"), "{text}");
    }

    #[test]
    fn a_frame_that_the_gpu_cannot_draw_moves_everything_to_the_processor() {
        // Wider than any texture, and still small.
        let project =
            TestProject::new(&TWO.replace("width={40} height={20}", "width={40000} height={2}"));
        let source = project.source();
        if source.driver.is_none() {
            return;
        }
        let session = start(source);
        assert!(matches!(session.status().drawing, Drawing::Gpu(_)));
        let drawn = wait_for("frame", || show(&session, "First", 5, None, None));
        assert_eq!(color(&drawn), Color32::from_rgb(50, 0, 0));
        let Drawing::Processor(Some(reason)) = session.status().drawing else {
            panic!("the GPU drew it");
        };
        assert!(reason.contains("40000x2"), "{reason}");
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
        let color_prop = Arc::new(Mutex::new(Ok(json!({ "color": "lime" }))));
        let read = Arc::clone(&color_prop);
        source.props = Some(Arc::new(move || read.lock().unwrap().clone()));
        let session = start(source);
        let lime = frame(&session, "First", 0, None);
        assert_eq!(color(&lime), Color32::GREEN);

        // They are read again with the project.
        *color_prop.lock().unwrap() = Ok(json!({ "color": "blue" }));
        session.reload();
        let blue = frame(&session, "First", 0, Some(lime.key));
        assert_eq!(color(&blue), Color32::BLUE);
        *color_prop.lock().unwrap() = Err("no props".to_string());
        session.reload();
        assert_eq!(error(&session), "no props");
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
            ready = show(&session, "First", 2, None, None);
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

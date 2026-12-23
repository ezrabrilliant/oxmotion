use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use oxmotion_core::{
    Color, CompositionInfo, DisplayList, Drawing, ElementTree, FontRegistration, FrameBuffer,
    Image, LogMessage, Moment, Sound, StyleValue, VideoPicture, Warning,
};
use oxmotion_js::{Console, JsEngine, JsError, LoadOptions, QuickJsEngine, TextMeasurer};
use oxmotion_media::{Pictures, Prepared, SoundError, Sounds, Videos, find_sound};
use oxmotion_raster::{CpuRasterizer, Gpu, GpuRasterizer, Rasterizer};
use oxmotion_scene::{FontLibrary, PictureFiles, SceneBuilder};

use crate::RenderError;

/// The stack of a render thread. The JS engine uses up to 8 MiB of it by default.
const STACK_BYTES: usize = 16 << 20;

#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub js: LoadOptions,
    /// Whether `fontFamily` can name fonts installed on this machine.
    pub system_fonts: bool,
    /// The GPU to draw on; `None` draws on the processor.
    pub gpu: Option<Gpu>,
    /// Extra threads that share the drawing of one frame; 0 draws on the calling thread.
    /// They aren't used with a GPU.
    pub raster_threads: u16,
    /// Where decoded images and drawings are kept. If you load a project again and again, give
    /// it the same one each time, so that only the files that have changed are read again.
    pub pictures: Pictures,
    /// The same for decoded sounds.
    pub sounds: Sounds,
    /// The same for the pictures of videos.
    pub videos: Videos,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            js: LoadOptions::default(),
            system_fonts: true,
            gpu: None,
            raster_threads: 0,
            pictures: Pictures::default(),
            sounds: Sounds::default(),
            videos: Videos::default(),
        }
    }
}

impl RenderOptions {
    /// Looks at each picture and video again before it is used the next time.
    pub(crate) fn recheck(&self) {
        self.pictures.recheck();
        self.videos.recheck();
    }
}

/// Renders any frame of a project, in any order. It isn't `Send`: each thread that
/// renders has its own. Use `on_render_thread` for a thread with enough stack.
pub struct FrameRenderer {
    engine: QuickJsEngine,
    console: Console,
    scenes: SharedScenes,
    rasterizer: Box<dyn Rasterizer>,
    root: PathBuf,
    /// What the last frame plays.
    sounds: Vec<Sound>,
    /// The files with sounds that are there.
    found: HashSet<String>,
}

/// The JS engine has it too, to measure text with the same fonts and caches.
type SharedScenes = Rc<RefCell<SceneBuilder>>;

impl FrameRenderer {
    /// Loads the project at `root`, whose compositions are registered in `entry` (such as
    /// `src/index.tsx`), and its fonts.
    pub fn load(root: &Path, entry: &str, options: RenderOptions) -> Result<Self, RenderError> {
        options.recheck();
        let console = options.js.console.clone();
        let rasterizer = rasterizer(&options);
        let files = Files::new(root, &options);
        let engine = QuickJsEngine::load(root, entry, options.js)?;
        let fonts = load_fonts(root, engine.fonts(), options.system_fonts)?;
        Ok(Self::new(engine, console, fonts, files, rasterizer))
    }

    /// Like `load`, with fonts that were read before. The renderer has a console of its own,
    /// and what the project logged while it loaded isn't in it: `load` had that already.
    pub(crate) fn with_fonts(
        root: &Path,
        entry: &str,
        options: RenderOptions,
        fonts: FontLibrary,
    ) -> Result<Self, RenderError> {
        let console = Console::default();
        let rasterizer = rasterizer(&options);
        let files = Files::new(root, &options);
        let js = LoadOptions {
            console: console.clone(),
            ..options.js
        };
        let engine = QuickJsEngine::load(root, entry, js)?;
        console.take();
        Ok(Self::new(engine, console, fonts, files, rasterizer))
    }

    fn new(
        mut engine: QuickJsEngine,
        console: Console,
        fonts: FontLibrary,
        files: Files,
        rasterizer: Box<dyn Rasterizer>,
    ) -> Self {
        let root = files.root.clone();
        let scenes = SceneBuilder::new(fonts).with_files(files);
        let scenes = Rc::new(RefCell::new(scenes));
        engine.set_text_measurer(Box::new(Measurer(Rc::clone(&scenes))));
        FrameRenderer {
            engine,
            console,
            scenes,
            rasterizer,
            root,
            sounds: Vec::new(),
            found: HashSet::new(),
        }
    }

    pub fn compositions(&self) -> &[CompositionInfo] {
        self.engine.compositions()
    }

    /// Problems found while loading that didn't stop it.
    pub fn load_warnings(&self) -> &[Warning] {
        self.engine.load_warnings()
    }

    /// What the project printed with `console.log` since the last call, also in frames that
    /// failed.
    pub fn take_logs(&mut self) -> Vec<LogMessage> {
        self.console.take()
    }

    /// What the last frame plays. It is empty if the frame failed.
    pub fn take_sounds(&mut self) -> Vec<Sound> {
        std::mem::take(&mut self.sounds)
    }

    /// Draws one frame. What is worth telling the user is added to `warnings`, also when
    /// the frame fails.
    pub fn render(
        &mut self,
        composition: &str,
        frame: u32,
        warnings: &mut Vec<Warning>,
    ) -> Result<FrameBuffer, RenderError> {
        let (_, list) = self.scene(composition, frame, warnings)?;
        self.rasterizer
            .render(&list)
            .map_err(|error| RenderError::Raster { frame, error })
    }

    /// A frame's elements and what they draw, without drawing it.
    pub fn scene(
        &mut self,
        composition: &str,
        frame: u32,
        warnings: &mut Vec<Warning>,
    ) -> Result<(ElementTree, DisplayList), RenderError> {
        self.sounds.clear();
        let mut output = self.engine.render_frame(composition, frame)?;
        warnings.append(&mut output.warnings);
        self.find_sounds(&output.sounds)?;
        let (width, height) = self
            .compositions()
            .iter()
            .find(|c| c.id == composition)
            .map(|c| (c.width, c.height))
            .ok_or_else(|| {
                JsError::Internal(format!("{composition} was rendered but isn't listed"))
            })?;
        let list = self
            .scenes
            .borrow_mut()
            .build(&output.tree, width, height, warnings)
            .map_err(|error| RenderError::Scene { frame, error })?;
        self.sounds = output.sounds;
        Ok((output.tree, list))
    }

    /// What a frame plays, without its layout and without drawing it.
    pub(crate) fn sounds(
        &mut self,
        composition: &str,
        frame: u32,
    ) -> Result<Vec<Sound>, RenderError> {
        Ok(self.engine.render_frame(composition, frame)?.sounds)
    }

    /// A sound whose file is missing is an error in the frame that plays it, as a picture is.
    /// Whether FFmpeg can read the file is only known once the video is written.
    fn find_sounds(&mut self, sounds: &[Sound]) -> Result<(), SoundError> {
        for sound in sounds {
            // The pictures of a video are needed anyway.
            if !sound.is_of_video && !self.found.contains(&sound.src) {
                find_sound(&self.root, sound)?;
                self.found.insert(sound.src.clone());
            }
        }
        Ok(())
    }
}

/// Answers `measureText()` and `fitText()`.
struct Measurer(SharedScenes);

impl TextMeasurer for Measurer {
    fn measure(
        &mut self,
        text: &str,
        style: &BTreeMap<String, StyleValue>,
        warnings: &mut Vec<Warning>,
    ) -> Result<(f64, f64), String> {
        let size = self.0.borrow_mut().measure_text(text, style, warnings);
        size.map_err(|error| error.to_string())
    }

    fn fit(
        &mut self,
        text: &str,
        style: &BTreeMap<String, StyleValue>,
        width: f64,
        warnings: &mut Vec<Warning>,
    ) -> Result<f64, String> {
        let mut scenes = self.0.borrow_mut();
        let size = scenes.fit_text(text, style, width, warnings);
        size.map_err(|error| error.to_string())
    }
}

/// The files of a project, for its pictures.
struct Files {
    root: PathBuf,
    pictures: Pictures,
    videos: Videos,
    /// Ends the wait for a picture.
    stop: Arc<AtomicBool>,
    /// The pictures of the videos in the current frame.
    prepared: RefCell<Prepared>,
}

impl Files {
    fn new(root: &Path, options: &RenderOptions) -> Self {
        Files {
            root: root.to_path_buf(),
            pictures: options.pictures.clone(),
            videos: options.videos.clone(),
            stop: Arc::clone(&options.js.stop),
            prepared: RefCell::default(),
        }
    }
}

impl PictureFiles for Files {
    fn image(&self, src: &str) -> Result<Arc<Image>, String> {
        let image = self.pictures.image(&self.root, src);
        image.map_err(|error| error.to_string())
    }

    fn drawing(&self, src: &str, color: Color) -> Result<Arc<Drawing>, String> {
        let drawing = self.pictures.drawing(&self.root, src, color);
        drawing.map_err(|error| error.to_string())
    }

    fn video(&self, src: &str, moment: &Moment) -> Result<VideoPicture, String> {
        let picture = self.videos.picture(&self.root, src, moment, &self.stop);
        picture.map_err(|error| error.to_string())
    }

    fn prepare_videos(&self, videos: &[(&str, Moment)]) {
        let prepared = if videos.len() > 1 {
            self.videos.prepare(&self.root, videos, &self.stop)
        } else {
            Prepared::default()
        };
        // Those of the frame before are only forgotten now.
        self.prepared.replace(prepared);
    }
}

fn rasterizer(options: &RenderOptions) -> Box<dyn Rasterizer> {
    match &options.gpu {
        Some(gpu) => Box::new(GpuRasterizer::new(gpu.clone())),
        None => Box::new(CpuRasterizer::new(options.raster_threads)),
    }
}

/// Reads the files of every `loadFont()` call.
pub(crate) fn load_fonts(
    root: &Path,
    registrations: &[FontRegistration],
    system_fonts: bool,
) -> Result<FontLibrary, RenderError> {
    let mut fonts = if system_fonts {
        FontLibrary::with_system_fonts()
    } else {
        FontLibrary::without_system_fonts()
    };
    for font in registrations {
        let bytes =
            oxmotion_media::read_asset(root, &font.src).map_err(|error| RenderError::FontFile {
                family: font.family.clone(),
                location: font.source.clone(),
                error,
            })?;
        fonts.register(font, bytes).map_err(RenderError::Font)?;
    }
    Ok(fonts)
}

/// Runs `work` on a thread whose stack is large enough for deeply nested components,
/// and waits for it.
pub fn on_render_thread<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let thread = render_thread()
            .spawn_scoped(scope, work)
            .expect("the system can start a thread");
        thread
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// A thread whose stack is large enough for a `FrameRenderer`.
pub fn render_thread() -> std::thread::Builder {
    std::thread::Builder::new()
        .name("oxmotion-render".into())
        .stack_size(STACK_BYTES)
}

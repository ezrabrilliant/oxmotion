use std::path::Path;

use oxmotion_core::{CompositionInfo, ElementTree, FontRegistration, FrameBuffer, Warning};
use oxmotion_js::{JsEngine, JsError, LoadOptions, QuickJsEngine};
use oxmotion_raster::{CpuRasterizer, Rasterizer};
use oxmotion_scene::{FontLibrary, Scene, SceneBuilder};

use crate::RenderError;

/// The stack of a render thread. The JS engine uses up to 8 MiB of it by default.
const STACK_BYTES: usize = 16 << 20;

#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub js: LoadOptions,
    /// Whether `fontFamily` can name fonts installed on this machine.
    pub system_fonts: bool,
    /// Extra threads that share the drawing of one frame; 0 draws on the calling thread.
    pub raster_threads: u16,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            js: LoadOptions::default(),
            system_fonts: true,
            raster_threads: 0,
        }
    }
}

/// One frame's pixels, and what is worth telling the user about it.
#[derive(Debug)]
pub struct RenderedFrame {
    pub pixels: FrameBuffer,
    pub warnings: Vec<Warning>,
}

/// Renders any frame of a project, in any order. It isn't `Send`: each thread that
/// renders has its own. Use `on_render_thread` for a thread with enough stack.
pub struct FrameRenderer {
    engine: QuickJsEngine,
    scenes: SceneBuilder,
    rasterizer: CpuRasterizer,
}

impl FrameRenderer {
    /// Loads the project at `root`, whose compositions are registered in `entry` (such as
    /// `src/index.tsx`), and its fonts.
    pub fn load(root: &Path, entry: &str, options: RenderOptions) -> Result<Self, RenderError> {
        let engine = QuickJsEngine::load(root, entry, options.js)?;
        let fonts = load_fonts(root, engine.fonts(), options.system_fonts)?;
        Ok(FrameRenderer {
            engine,
            scenes: SceneBuilder::new(fonts),
            rasterizer: CpuRasterizer::new(options.raster_threads),
        })
    }

    pub fn compositions(&self) -> &[CompositionInfo] {
        self.engine.compositions()
    }

    /// Problems found while loading that didn't stop it.
    pub fn load_warnings(&self) -> &[Warning] {
        self.engine.load_warnings()
    }

    pub fn render(&mut self, composition: &str, frame: u32) -> Result<RenderedFrame, RenderError> {
        let (_, scene) = self.scene(composition, frame)?;
        let pixels = self
            .rasterizer
            .render(&scene.display_list)
            .map_err(|error| RenderError::Raster { frame, error })?;
        Ok(RenderedFrame {
            pixels,
            warnings: scene.warnings,
        })
    }

    /// A frame's elements and what they draw, without drawing it. The warnings are the
    /// ones `render` returns.
    pub fn scene(
        &mut self,
        composition: &str,
        frame: u32,
    ) -> Result<(ElementTree, Scene), RenderError> {
        let output = self.engine.render_frame(composition, frame)?;
        let (width, height) = self
            .compositions()
            .iter()
            .find(|c| c.id == composition)
            .map(|c| (c.width, c.height))
            .ok_or_else(|| {
                JsError::Internal(format!("{composition} was rendered but isn't listed"))
            })?;
        let mut scene = self
            .scenes
            .build(&output.tree, width, height)
            .map_err(|error| RenderError::Scene { frame, error })?;
        let mut warnings = output.warnings;
        warnings.append(&mut scene.warnings);
        scene.warnings = warnings;
        Ok((output.tree, scene))
    }
}

/// Reads the files of every `loadFont()` call.
fn load_fonts(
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
        let thread = std::thread::Builder::new()
            .name("oxmotion-render".into())
            .stack_size(STACK_BYTES)
            .spawn_scoped(scope, work)
            .expect("the system can start a thread");
        thread
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

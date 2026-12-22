//! Renders the frames of an oxmotion project.
//!
//! ```no_run
//! use std::path::Path;
//! use oxmotion_render::{FrameRenderer, RenderOptions, encode_png, on_render_thread};
//!
//! let png = on_render_thread(|| {
//!     let mut renderer =
//!         FrameRenderer::load(Path::new("my-video"), "src/index.tsx", RenderOptions::default())?;
//!     let frame = renderer.render("Intro", 45)?;
//!     Ok::<_, oxmotion_render::RenderError>(encode_png(&frame.pixels))
//! })?;
//! # Ok::<(), oxmotion_render::RenderError>(())
//! ```

mod error;
mod frame;
mod image;
mod warnings;

pub use error::RenderError;
pub use frame::{FrameRenderer, RenderOptions, RenderedFrame, on_render_thread};
pub use image::encode_png;
pub use oxmotion_core::{CompositionInfo, ElementTree, FrameBuffer, SourceLocation, Warning};
pub use oxmotion_js::{JsError, LoadOptions};
pub use oxmotion_media::AssetError;
pub use oxmotion_raster::RasterError;
pub use oxmotion_scene::{Scene, SceneError};
pub use warnings::WarningLog;

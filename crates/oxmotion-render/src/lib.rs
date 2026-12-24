//! Renders the frames of an oxmotion project.
//!
//! ```no_run
//! use std::path::Path;
//! use oxmotion_render::{FrameRenderer, RenderOptions, encode_png, on_render_thread};
//!
//! let png = on_render_thread(|| {
//!     let mut renderer =
//!         FrameRenderer::load(Path::new("my-video"), "src/index.tsx", RenderOptions::default())?;
//!     let mut warnings = Vec::new();
//!     let frame = renderer.render("Intro", 45, &mut warnings)?;
//!     Ok::<_, oxmotion_render::RenderError>(encode_png(&frame))
//! })?;
//! # Ok::<(), oxmotion_render::RenderError>(())
//! ```

mod error;
mod frame;
mod image;
mod project;
mod sound;
mod types;
mod video;
mod warnings;
mod window;

pub use error::RenderError;
pub use frame::{FrameRenderer, RenderOptions, on_render_thread, render_thread};
pub use image::encode_png;
pub use oxmotion_core::{
    CompositionInfo, DisplayList, ElementTree, FrameBuffer, LogLevel, LogMessage, SAMPLE_RATE,
    Sound, SourceLocation, Warning,
};
pub use oxmotion_encode::{EncodeError, Encoder};
pub use oxmotion_ffmpeg::{Ffmpeg, FfmpegError, ProcessError};
pub use oxmotion_js::{Console, JsError, LoadOptions, THIRD_PARTY_LICENSES};
pub use oxmotion_media::{
    AssetError, Clip, Mix, Pictures, Recording, SoundError, SoundProblem, Sounds, Soundtrack,
    VideoError, Videos,
};
pub use oxmotion_raster::{Driver, Gpu, GpuError, RasterError};
pub use oxmotion_scene::{INTER, INTER_LICENSE, SceneError};
pub use project::{Project, RenderedFrame};
pub use types::type_declarations;
pub use video::{Event, Progress, Video};
pub use warnings::WarningLog;

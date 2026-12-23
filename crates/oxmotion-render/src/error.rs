use oxmotion_core::SourceLocation;
use oxmotion_encode::EncodeError;
use oxmotion_js::JsError;
use oxmotion_media::{AssetError, SoundError};
use oxmotion_raster::RasterError;
use oxmotion_scene::SceneError;

/// Why a project can't be loaded or a frame can't be rendered.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error(transparent)]
    Js(#[from] JsError),

    #[error("{}can't load the font \"{family}\": {error}", prefix(location.as_ref()))]
    FontFile {
        family: String,
        location: Option<SourceLocation>,
        error: AssetError,
    },

    /// A font file that isn't a font.
    #[error(transparent)]
    Font(SceneError),

    #[error("frame {frame}: {error}")]
    Scene { frame: u32, error: SceneError },

    #[error("frame {frame}: {error}")]
    Raster { frame: u32, error: RasterError },

    #[error(transparent)]
    Sound(#[from] SoundError),

    #[error(transparent)]
    Encode(#[from] EncodeError),

    /// `Video::strict` is on, and there was a warning.
    #[error("stopped because of the warnings, as --strict asks")]
    Strict,

    #[error("cancelled")]
    Cancelled,

    /// The system wouldn't start a render thread, for example because there are too many.
    #[error("can't start the render threads: {0}")]
    Threads(std::io::Error),
}

fn prefix(location: Option<&SourceLocation>) -> String {
    location.map(|l| format!("{l}: ")).unwrap_or_default()
}

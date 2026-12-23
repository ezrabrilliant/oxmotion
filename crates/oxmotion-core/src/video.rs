use std::sync::Arc;

use crate::Image;

/// Which moment of its file a `<Video>` shows. All times are seconds of the file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    /// Where in the file the part that is played begins.
    pub start: f64,
    /// Where that part ends. Without it, it goes on to the end of the file.
    pub end: Option<f64>,
    /// How far the part has played. If it isn't a loop, its last picture stays after its end.
    pub elapsed: f64,
    /// Whether the part starts again after its end.
    pub is_loop: bool,
}

/// What a video shows at one moment.
#[derive(Debug, Clone)]
pub struct VideoPicture {
    pub image: Arc<Image>,
    /// The size at which it has its right shape, in pixels. The pixels of a video can be wider
    /// than they are high, so it may differ from the size of the image.
    pub width: u32,
    pub height: u32,
    /// What isn't as it should be, for the user.
    pub problem: Option<String>,
}

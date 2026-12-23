use serde::{Deserialize, Serialize};

use crate::SourceLocation;

/// How many samples a second of sound has on its way through oxmotion. It is always stereo.
pub const SAMPLE_RATE: u32 = 48_000;

/// What an `<Audio>` or a `<Video>` plays while one frame is on. All times are seconds of its file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sound {
    /// The file, as a path in the project.
    pub src: String,
    /// Where in the file the part that is played begins.
    pub start: f64,
    /// Where that part ends. Without it, it goes on to the end of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    /// How far the part has played at the start of the frame. If it is played again and again,
    /// this goes on after its end.
    pub elapsed: f64,
    /// How many seconds of the file play in a second of the video.
    pub rate: f64,
    /// Whether the part starts again after its end.
    #[serde(default)]
    pub is_loop: bool,
    /// From 0 to 1, which is as loud as the file.
    pub volume: f32,
    /// Whether it is the sound of a `<Video>`. That doesn't need to have one, and a loop of it
    /// is as long as its pictures.
    #[serde(default)]
    pub is_of_video: bool,
    /// Where the element was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceLocation>,
}

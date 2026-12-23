//! Plain data types shared by every oxmotion crate. No I/O and no heavy dependencies,
//! so any crate can use them without depending on another crate's internals.

mod composition;
mod dash;
mod display;
mod drawing;
mod font;
mod frame;
mod geometry;
mod image;
mod location;
mod log;
mod path;
mod sound;
mod tree;
mod video;

pub use composition::CompositionInfo;
pub use dash::{Dashed, Lengths, dashed};
pub use display::{
    BlendMode, Color, DisplayItem, DisplayList, Filter, Glyph, GlyphRun, Gradient, GradientKind,
    GradientStop, ImagePaint, Layer, Mixing, Paint, Shape, Spread,
};
pub use drawing::Drawing;
pub use font::{FontData, FontRegistration, FontSlant};
pub use frame::FrameBuffer;
pub use geometry::{Point, Radius, Rect, RoundedRect, Transform};
pub use image::{Image, Level};
/// The types of outlines and strokes.
pub use kurbo;
pub use location::SourceLocation;
pub use log::{LogLevel, LogMessage};
pub use path::{FillRule, Path};
pub use sound::{SAMPLE_RATE, Sound};
pub use tree::{ElementKind, ElementTree, FrameOutput, Node, StyleValue, TreeError, Warning};
pub use video::{Moment, VideoPicture};

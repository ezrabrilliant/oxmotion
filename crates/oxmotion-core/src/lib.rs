//! Plain data types shared by every oxmotion crate. No I/O and no heavy dependencies,
//! so any crate can use them without depending on another crate's internals.

mod composition;
mod display;
mod font;
mod frame;
mod geometry;
mod image;
mod location;
mod log;
mod path;
mod tree;

pub use composition::CompositionInfo;
pub use display::{
    BlendMode, Color, DisplayItem, DisplayList, Filter, Glyph, GlyphRun, Gradient, GradientKind,
    GradientStop, ImagePaint, Layer, Paint, Shape,
};
pub use font::{FontData, FontRegistration, FontSlant};
pub use frame::FrameBuffer;
pub use geometry::{Point, Radius, Rect, RoundedRect, Transform};
pub use image::{Image, Level};
/// The types of outlines and strokes.
pub use kurbo;
pub use location::SourceLocation;
pub use log::{LogLevel, LogMessage};
pub use path::{FillRule, Path};
pub use tree::{ElementKind, ElementTree, FrameOutput, Node, StyleValue, TreeError, Warning};

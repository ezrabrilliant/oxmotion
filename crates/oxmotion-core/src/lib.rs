//! Plain data types shared by every oxmotion crate. No I/O and no heavy dependencies,
//! so any crate can use them without depending on another crate's internals.

mod composition;
mod location;
mod tree;

pub use composition::CompositionInfo;
pub use location::SourceLocation;
pub use tree::{ElementKind, ElementTree, FrameOutput, Node, StyleValue, TreeError, Warning};

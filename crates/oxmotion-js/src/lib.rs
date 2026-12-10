//! Turns oxmotion TSX into element trees: oxc compiles each file once, and QuickJS
//! runs the components for every frame. JS only describes a frame; Rust draws it.

mod error;
mod transform;

pub use error::{JsError, StackFrame};
pub use transform::{Transformed, transform};

//! Turns oxmotion TSX into element trees: oxc compiles each file once, and QuickJS
//! runs the components for every frame. JS only describes a frame; Rust draws it.

// Only tests call these until the module loader exists.
#[allow(dead_code)]
mod builtins;
mod error;
#[allow(dead_code)]
mod resolve;
mod transform;

pub use error::{JsError, StackFrame};
pub use transform::{Transformed, transform};

//! Turns oxmotion TSX into element trees: oxc compiles each file once, and QuickJS
//! runs the components for every frame. JS only describes a frame; Rust draws it.

mod builtins;
mod console;
mod engine;
mod error;
mod loader;
mod resolve;
mod stack;
mod transform;

pub use console::Console;
pub use engine::{JsEngine, LoadOptions, QuickJsEngine};
pub use error::{JsError, StackFrame};
pub use transform::{Transformed, transform};

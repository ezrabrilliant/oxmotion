//! Turns oxmotion TSX into element trees: oxc compiles each file once, and QuickJS
//! runs the components for every frame. JS only describes a frame; Rust draws it.

mod builtins;
mod console;
mod declarations;
mod engine;
mod error;
mod loader;
mod packages;
mod resolve;
mod stack;
mod text;
mod transform;

pub use console::Console;
pub use declarations::type_declarations;
pub use engine::{JsEngine, LoadOptions, QuickJsEngine};
pub use error::{JsError, StackFrame};
pub use text::TextMeasurer;
pub use transform::{Transformed, transform};

/// The licences of the projects whose code `Easing` follows.
pub const THIRD_PARTY_LICENSES: &str = include_str!("../THIRD-PARTY-LICENSES.txt");

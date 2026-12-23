//! Turns an element tree into a display list: CSS values, flexbox layout and text.
//! It draws nothing and reads no files.

mod css;
mod error;
mod fonts;
mod layout;
mod paint;
mod scene;
mod style;
#[cfg(test)]
mod testing;
mod text;

pub use error::SceneError;
pub use fonts::{FontLibrary, INTER, INTER_LICENSE};
pub use scene::SceneBuilder;
pub use style::style_declarations;

//! Parsers for the CSS values oxmotion supports. Each one turns a string into a typed
//! value, or into a `ValueError` that says what was expected and where.

mod background;
mod clip;
mod filter;
mod parser;
mod shadow;
mod transform;

pub(crate) use background::{Background, GradientImage, background, gradient_image};
pub(crate) use clip::{ClipPath, clip_path};
pub(crate) use filter::{backdrop_blur, filters};
pub(crate) use parser::{Length, MAX_NUMBER, Parser, Position, ValueError, parse};
pub(crate) use shadow::{BoxShadow, box_shadows};
pub(crate) use transform::{TransformList, transform_list};

//! Reads the files a project uses: fonts and images. Drawings and media clips will use the
//! same rules.

mod asset;
mod decode;
mod images;

pub use asset::{AssetError, read_asset};
pub use images::{ImageError, Images};

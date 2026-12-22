//! Reads the files a project uses. For now these are fonts; images, SVGs and media
//! clips will use the same rules.

mod asset;

pub use asset::{AssetError, read_asset};

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::AssetError;
use crate::asset::{locate, unreadable};

/// What differs once a file has changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Version {
    pub(crate) file: PathBuf,
    modified: Option<SystemTime>,
    bytes: u64,
}

impl Version {
    /// Finds a file of the project at `root`, and what it is now. `path` follows the rules of
    /// `read_asset`.
    pub(crate) fn find(root: &Path, path: &str) -> Result<Self, AssetError> {
        let file = locate(root, path)?;
        let metadata = fs::metadata(&file).map_err(|error| unreadable(path, &error))?;
        Ok(Version {
            modified: metadata.modified().ok(),
            bytes: metadata.len(),
            file,
        })
    }
}

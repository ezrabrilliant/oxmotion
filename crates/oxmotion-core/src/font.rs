use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::SourceLocation;

/// Whether a font is upright or slanted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontSlant {
    #[default]
    Normal,
    Italic,
}

/// One `loadFont()` call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FontRegistration {
    /// The name `fontFamily` uses for this font.
    pub family: String,
    /// The font file, relative to the project root, e.g. `public/Inter.ttf`.
    pub src: String,
    /// Overrides the weight written in the file.
    #[serde(default)]
    pub weight: Option<f32>,
    /// Overrides the slant written in the file.
    #[serde(default)]
    pub style: Option<FontSlant>,
    /// Where `loadFont()` was called.
    #[serde(default)]
    pub source: Option<SourceLocation>,
}

/// A font file's bytes, shared between threads. `id` is unique to those bytes, so a
/// renderer can use it as a cache key.
#[derive(Clone)]
pub struct FontData {
    pub bytes: Arc<dyn AsRef<[u8]> + Send + Sync>,
    pub id: u64,
    /// The font's index inside the file, for collections (`.ttc`).
    pub index: u32,
}

impl PartialEq for FontData {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.index == other.index
    }
}

impl fmt::Debug for FontData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let len = (*self.bytes).as_ref().len();
        write!(
            f,
            "FontData(#{}, index {}, {len} bytes)",
            self.id, self.index
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_data_is_compared_by_id_not_by_bytes() {
        let bytes: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(vec![1u8, 2, 3]);
        let font = |id, index| FontData {
            bytes: bytes.clone(),
            id,
            index,
        };
        assert_eq!(font(7, 0), font(7, 0));
        assert_ne!(font(7, 0), font(8, 0));
        assert_ne!(font(7, 0), font(7, 1));
        assert_eq!(
            format!("{:?}", font(7, 0)),
            "FontData(#7, index 0, 3 bytes)"
        );
    }

    #[test]
    fn registrations_read_the_js_format() {
        let font: FontRegistration = serde_json::from_str(
            r#"{"family":"Inter","src":"public/Inter.ttf","weight":800,"style":"italic"}"#,
        )
        .unwrap();
        assert_eq!(font.weight, Some(800.0));
        assert_eq!(font.style, Some(FontSlant::Italic));
        assert_eq!(font.source, None);
    }
}

//! Helpers shared by this crate's unit tests.

use oxmotion_core::{ElementTree, FontRegistration, FrameOutput};

use crate::FontLibrary;
use crate::style::{Style, StyleResolver};

/// The repository's test font under the name "Test", without any system fonts.
pub(crate) fn test_fonts() -> FontLibrary {
    let mut fonts = FontLibrary::without_system_fonts();
    fonts
        .register(&test_font("Test"), test_font_bytes())
        .unwrap();
    fonts
}

pub(crate) fn test_font(family: &str) -> FontRegistration {
    FontRegistration {
        family: family.into(),
        src: "fonts/Quicksand.ttf".into(),
        weight: None,
        style: None,
        source: None,
    }
}

pub(crate) fn test_font_bytes() -> Vec<u8> {
    include_bytes!("../../../tests/fonts/Quicksand.ttf").to_vec()
}

/// A tree from the JSON node array JS would produce.
pub(crate) fn tree(nodes: &str) -> ElementTree {
    let output: FrameOutput = serde_json::from_str(&format!("{{\"nodes\":{nodes}}}")).unwrap();
    output.tree.validate().unwrap();
    output.tree
}

/// The styles of every node. Panics if any of them causes a warning.
pub(crate) fn styles(tree: &ElementTree) -> Vec<Style> {
    let mut warnings = Vec::new();
    let styles = StyleResolver::default().resolve_tree(tree, &mut warnings);
    assert_eq!(warnings, []);
    styles
}

use oxmotion_core::{ElementKind, SourceLocation, TreeError};

/// Why a frame can't be laid out. Problems that only change how a frame looks are
/// warnings instead.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SceneError {
    #[error("invalid element tree: {0}")]
    InvalidTree(#[from] TreeError),

    #[error(
        "{}<{element:?}>: there is no font family \"{family}\"; {}",
        prefix(source_location.as_ref()),
        list_families(available)
    )]
    FontNotFound {
        family: String,
        element: ElementKind,
        /// Fonts from `loadFont()` first, then the installed ones.
        available: Vec<String>,
        source_location: Option<SourceLocation>,
    },

    #[error(
        "{}<{element:?}>: \"{list}\" isn't a valid fontFamily; write names like \"Inter\" or \"Inter, sans-serif\"",
        prefix(source_location.as_ref())
    )]
    InvalidFontFamily {
        list: String,
        element: ElementKind,
        source_location: Option<SourceLocation>,
    },

    #[error(
        "{}can't load the font \"{family}\": {src} isn't a TrueType or OpenType font (WOFF and WOFF2 files aren't supported)",
        prefix(source_location.as_ref())
    )]
    InvalidFont {
        family: String,
        src: String,
        source_location: Option<SourceLocation>,
    },
}

/// `src/Intro.tsx:12:7: `, or nothing when the location is unknown.
fn prefix(location: Option<&SourceLocation>) -> String {
    location.map(|l| format!("{l}: ")).unwrap_or_default()
}

/// How many families an error lists. A desktop can have hundreds installed.
const MAX_LISTED: usize = 30;

fn list_families(available: &[String]) -> String {
    if available.is_empty() {
        return "no fonts are available, so load one with loadFont()".to_string();
    }
    let shown = available.len().min(MAX_LISTED);
    let mut list = format!("available: {}", available[..shown].join(", "));
    if available.len() > shown {
        list.push_str(&format!(" and {} more", available.len() - shown));
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn not_found(available: &[&str]) -> String {
        SceneError::FontNotFound {
            family: "Intre".into(),
            element: ElementKind::Text,
            available: available.iter().map(|s| (*s).to_string()).collect(),
            source_location: Some(SourceLocation {
                file: "src/Intro.tsx".into(),
                line: 12,
                column: 7,
            }),
        }
        .to_string()
    }

    #[test]
    fn missing_fonts_list_what_is_available() {
        assert_eq!(
            not_found(&["Inter", "Arial"]),
            "src/Intro.tsx:12:7: <Text>: there is no font family \"Intre\"; available: Inter, Arial"
        );
        assert_eq!(
            not_found(&[]),
            "src/Intro.tsx:12:7: <Text>: there is no font family \"Intre\"; no fonts are available, so load one with loadFont()"
        );
        assert!(not_found(&["A"; 32]).ends_with("A, A and 2 more"));
    }
}

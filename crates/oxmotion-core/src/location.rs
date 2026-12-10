use std::fmt;

use serde::{Deserialize, Serialize};

/// A position in a user's source file. `line` and `column` are 1-based.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceLocation {
    /// Path relative to the project root, with `/` separators, e.g. `src/Intro.tsx`.
    pub file: String,
    pub line: u32,
    pub column: u32,
}

impl fmt::Display for SourceLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.file, self.line, self.column)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_as_file_line_column() {
        let location = SourceLocation {
            file: "src/Intro.tsx".into(),
            line: 14,
            column: 9,
        };
        assert_eq!(location.to_string(), "src/Intro.tsx:14:9");
    }
}

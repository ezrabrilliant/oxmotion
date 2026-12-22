use std::collections::HashMap;
use std::fmt;

use oxmotion_core::Warning;

/// Collects warnings so that each different one is shown once, with a count. An element
/// that warns usually does so on every frame.
#[derive(Debug, Default)]
pub struct WarningLog {
    /// In the order they first appeared.
    counted: Vec<(Warning, u64)>,
    index: HashMap<Warning, usize>,
}

impl WarningLog {
    pub fn add(&mut self, warnings: impl IntoIterator<Item = Warning>) {
        for warning in warnings {
            if let Some(index) = self.index.get(&warning) {
                self.counted[*index].1 += 1;
            } else {
                self.index.insert(warning.clone(), self.counted.len());
                self.counted.push((warning, 1));
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.counted.is_empty()
    }
}

/// One line per different warning.
impl fmt::Display for WarningLog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (warning, count) in &self.counted {
            write!(f, "warning: ")?;
            if let Some(source) = &warning.source {
                write!(f, "{source}: ")?;
            }
            write!(f, "{}", warning.message)?;
            if *count > 1 {
                write!(f, " ({count} times)")?;
            }
            writeln!(f)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxmotion_core::SourceLocation;

    #[test]
    fn repeated_warnings_are_shown_once_with_a_count() {
        let warning = |message: &str, line: Option<u32>| Warning {
            message: message.into(),
            source: line.map(|line| SourceLocation {
                file: "src/A.tsx".into(),
                line,
                column: 7,
            }),
        };
        let mut log = WarningLog::default();
        assert!(log.is_empty());
        log.add([warning("careful", Some(3)), warning("hint", None)]);
        log.add([warning("careful", Some(3)), warning("careful", Some(4))]);
        assert_eq!(
            log.to_string(),
            "\
warning: src/A.tsx:3:7: careful (2 times)
warning: hint
warning: src/A.tsx:4:7: careful
"
        );
    }
}

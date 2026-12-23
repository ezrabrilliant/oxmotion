use std::collections::HashMap;
use std::fmt;

use oxmotion_core::{SourceLocation, Warning};

/// Collects warnings so that each different one is shown once, with a count. An element
/// that warns usually does so on every frame.
#[derive(Debug, Clone, Default)]
pub struct WarningLog {
    /// In the order they first appeared.
    counted: Vec<(Warning, u64)>,
    /// By location and group, or by message for warnings without a group.
    index: HashMap<(Option<SourceLocation>, String), usize>,
}

impl WarningLog {
    pub fn add(&mut self, warnings: impl IntoIterator<Item = Warning>) {
        for warning in warnings {
            let group = warning.group.as_ref().unwrap_or(&warning.message);
            let key = (warning.source.clone(), group.clone());
            let next = self.counted.len();
            let index = *self.index.entry(key).or_insert(next);
            if index == next {
                self.counted.push((warning, 0));
            }
            self.counted[index].1 += 1;
        }
    }

    /// The different warnings, in the order in which they first appeared.
    pub fn iter(&self) -> impl Iterator<Item = &Warning> {
        self.counted.iter().map(|(warning, _)| warning)
    }

    /// Whether there is nothing to show.
    pub fn is_empty(&self) -> bool {
        self.counted.is_empty()
    }

    /// How many different warnings there are, without the hints.
    pub fn problems(&self) -> usize {
        self.counted.iter().filter(|(w, _)| !w.hint).count()
    }
}

/// One line per different warning.
impl fmt::Display for WarningLog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (warning, count) in &self.counted {
            write!(f, "{}: ", if warning.hint { "hint" } else { "warning" })?;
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

    fn warning(message: &str, group: Option<&str>, line: Option<u32>) -> Warning {
        Warning {
            message: message.into(),
            group: group.map(str::to_string),
            hint: false,
            source: line.map(|line| SourceLocation {
                file: "src/A.tsx".into(),
                line,
                column: 7,
            }),
        }
    }

    #[test]
    fn repeated_warnings_are_shown_once_with_a_count() {
        let mut log = WarningLog::default();
        assert!(log.is_empty());
        log.add([
            warning("careful", None, Some(3)),
            Warning {
                hint: true,
                ..warning("good to know", None, None)
            },
        ]);
        log.add([
            warning("careful", None, Some(3)),
            warning("careful", None, Some(4)),
        ]);
        assert_eq!(
            log.to_string(),
            "\
warning: src/A.tsx:3:7: careful (2 times)
hint: good to know
warning: src/A.tsx:4:7: careful
"
        );
        assert_eq!(log.problems(), 2);
    }

    #[test]
    fn a_group_counts_as_one_warning_whatever_values_it_quotes() {
        let mut log = WarningLog::default();
        for frame in 0..90 {
            let message = format!("style.width: found \"{frame}vw\"");
            log.add([warning(&message, Some("style.width"), Some(3))]);
        }
        log.add([warning("style.height: …", Some("style.height"), Some(3))]);
        assert_eq!(
            log.to_string(),
            "\
warning: src/A.tsx:3:7: style.width: found \"0vw\" (90 times)
warning: src/A.tsx:3:7: style.height: …
"
        );
    }
}

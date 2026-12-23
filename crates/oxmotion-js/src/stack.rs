use oxmotion_core::SourceLocation;

use crate::StackFrame;
use crate::loader::ModuleRegistry;

/// Maps a QuickJS stack trace (`    at Badge (src/Badge.tsx:5:12)`, positions in the
/// compiled JS) back to positions in the user's source files. Frames inside the
/// built-in oxmotion modules and native functions are left out.
pub(crate) fn map_stack(
    registry: &ModuleRegistry,
    stack: &str,
) -> impl Iterator<Item = StackFrame> {
    stack
        .lines()
        .filter_map(parse_line)
        .filter(|(_, file, _, _)| !crate::builtins::is_builtin(file))
        .map(|(function, file, line, column)| {
            let location = registry
                .maps
                .get(&file)
                .and_then(|map| {
                    let table = map.generate_lookup_table();
                    map.lookup_token(&table, line.saturating_sub(1), column.saturating_sub(1))
                })
                .map(|token| SourceLocation {
                    file: file.clone(),
                    line: token.get_src_line() + 1,
                    column: token.get_src_col() + 1,
                })
                .unwrap_or(SourceLocation { file, line, column });
            StackFrame { function, location }
        })
}

/// Parses `at name (file:line:column)` or `at file:line:column`.
fn parse_line(line: &str) -> Option<(String, String, u32, u32)> {
    let rest = line.trim().strip_prefix("at ")?;
    let (function, position) = match rest.strip_suffix(')').and_then(|r| r.split_once(" (")) {
        Some((function, position)) => (function.to_string(), position),
        None => ("<anonymous>".to_string(), rest),
    };
    let mut parts = position.rsplitn(3, ':');
    let column = parts.next()?.parse().ok()?;
    let line = parts.next()?.parse().ok()?;
    let file = parts.next()?.to_string();
    Some((function, file, line, column))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_named_and_anonymous_frames() {
        assert_eq!(
            parse_line("    at Badge (src/Badge.tsx:5:12)"),
            Some(("Badge".into(), "src/Badge.tsx".into(), 5, 12))
        );
        assert_eq!(
            parse_line("    at src/index.tsx:3:1"),
            Some(("<anonymous>".into(), "src/index.tsx".into(), 3, 1))
        );
        assert_eq!(parse_line("    at map (native)"), None);
    }
}

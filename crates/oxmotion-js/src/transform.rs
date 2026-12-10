use std::fmt::Write as _;
use std::path::Path;

use oxc::allocator::Allocator;
use oxc::codegen::{Codegen, CodegenOptions};
use oxc::diagnostics::OxcDiagnostic;
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;
use oxc::transformer::{JsxOptions, JsxRuntime, TransformOptions, Transformer};
use oxc_sourcemap::SourceMap;
use oxmotion_core::SourceLocation;

use crate::JsError;

/// A module compiled to plain JS, plus the source map back to the original file.
#[derive(Debug, Clone)]
pub struct Transformed {
    pub code: String,
    pub map: SourceMap<'static>,
}

/// Strips TypeScript and compiles JSX with the automatic runtime from `oxmotion`,
/// in development mode so every element records the file and line it was written on.
///
/// `module_id` is the project-relative path (`src/Intro.tsx`); its extension picks
/// the language, and it is the file name used in errors and stack traces.
pub fn transform(module_id: &str, source: &str) -> Result<Transformed, JsError> {
    let path = Path::new(module_id);
    let source_type = SourceType::from_path(path).map_err(|_| JsError::Import {
        specifier: module_id.to_string(),
        importer: module_id.to_string(),
        reason: "only .ts, .tsx, .js, .jsx and .json files can be imported".to_string(),
    })?;
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, source_type).parse();
    if let Some(error) = first_error(&parsed.diagnostics) {
        return Err(syntax_error(module_id, source, error));
    }
    let mut program = parsed.program;
    let scoping = SemanticBuilder::new()
        .build(&program)
        .semantic
        .into_scoping();
    let options = TransformOptions {
        jsx: JsxOptions {
            runtime: JsxRuntime::Automatic,
            development: true,
            import_source: Some("oxmotion".into()),
            ..JsxOptions::default()
        },
        ..TransformOptions::default()
    };
    let transformed =
        Transformer::new(&allocator, path, &options).build_with_scoping(scoping, &mut program);
    if let Some(error) = first_error(&transformed.diagnostics) {
        return Err(syntax_error(module_id, source, error));
    }
    let output = Codegen::new()
        .with_options(CodegenOptions {
            source_map_path: Some(path.to_path_buf()),
            ..CodegenOptions::default()
        })
        .build(&program);
    let map = output
        .map
        .ok_or_else(|| JsError::Internal(format!("oxc produced no source map for {module_id}")))?;
    Ok(Transformed {
        code: output.code,
        map: map.into_owned(),
    })
}

fn first_error(diagnostics: &[OxcDiagnostic]) -> Option<&OxcDiagnostic> {
    diagnostics
        .iter()
        .find(|d| d.severity == oxc::diagnostics::Severity::Error)
}

fn syntax_error(module_id: &str, source: &str, error: &OxcDiagnostic) -> JsError {
    let offset = error
        .labels
        .iter()
        .find(|label| label.primary())
        .or_else(|| error.labels.first())
        .map_or(0, |label| label.offset() as usize);
    let location = location_at(module_id, source, offset);
    JsError::Syntax {
        code_frame: code_frame(source, location.line, location.column),
        message: error.to_string(),
        location,
    }
}

/// Converts a byte offset into a 1-based line and column (counted in characters).
pub(crate) fn location_at(file: &str, source: &str, offset: usize) -> SourceLocation {
    let offset = offset.min(source.len());
    let before = &source[..offset];
    let line = before.matches('\n').count() + 1;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let column = before[line_start..].chars().count() + 1;
    SourceLocation {
        file: file.to_string(),
        line: line as u32,
        column: column as u32,
    }
}

/// The lines around `line`, with a caret under `column`:
///
/// ```text
///   1 | export const A = () => (
/// > 2 |   <Box>hi</Bx>
///     |          ^
///   3 | );
/// ```
pub(crate) fn code_frame(source: &str, line: u32, column: u32) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let target = line as usize;
    let first = target.saturating_sub(2).max(1);
    let last = (target + 1).min(lines.len());
    let width = last.to_string().len();
    let mut out = String::new();
    for number in first..=last {
        let text = lines.get(number - 1).copied().unwrap_or("");
        let marker = if number == target { '>' } else { ' ' };
        let _ = writeln!(out, "{marker} {number:>width$} | {text}");
        if number == target {
            let pad = " ".repeat(column.saturating_sub(1) as usize);
            let _ = writeln!(out, "  {:>width$} | {pad}^", "");
        }
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_jsx_with_the_oxmotion_dev_runtime_and_strips_types() {
        let source = "import { Box } from \"oxmotion\";\ntype P = { n: number };\nexport const A = (p: P) => <Box style={{ width: p.n }}>hi</Box>;\n";
        let out = transform("src/A.tsx", source).unwrap();
        assert!(
            out.code
                .contains("import { jsxDEV as _jsxDEV } from \"oxmotion/jsx-dev-runtime\"")
        );
        assert!(out.code.contains("lineNumber: 3"));
        assert!(out.code.contains("columnNumber: 28"));
        assert!(!out.code.contains("type P"));
        assert!(!out.code.contains(": P"));
    }

    #[test]
    fn reports_syntax_errors_with_line_column_and_code_frame() {
        let source = "export const A = () => (\n  <Box>hi</Bx>\n);\n";
        let error = transform("src/A.tsx", source).unwrap_err();
        let JsError::Syntax {
            location,
            message,
            code_frame,
        } = error
        else {
            panic!("expected a syntax error, got {error:?}");
        };
        assert_eq!(location.to_string(), "src/A.tsx:2:12");
        assert_eq!(message, "Expected corresponding JSX closing tag for 'Box'.");
        assert_eq!(
            code_frame,
            "  1 | export const A = () => (\n> 2 |   <Box>hi</Bx>\n    |            ^\n  3 | );"
        );
    }

    #[test]
    fn rejects_unknown_extensions() {
        assert!(matches!(
            transform("src/notes.txt", "hello"),
            Err(JsError::Import { .. })
        ));
    }

    #[test]
    fn location_at_counts_lines_and_characters() {
        let location = location_at("a.ts", "ab\ncé\nx", 6);
        assert_eq!((location.line, location.column), (2, 3));
    }
}

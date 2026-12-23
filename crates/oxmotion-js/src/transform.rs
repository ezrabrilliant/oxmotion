use std::fmt::Write as _;
use std::path::Path;

use oxc::allocator::Allocator;
use oxc::codegen::{Codegen, CodegenOptions};
use oxc::diagnostics::OxcDiagnostic;
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;
use oxc::syntax::module_record::{ExportImportName, ImportImportName};
use oxc::transformer::{JsxOptions, JsxRuntime, TransformOptions, Transformer};
use oxc::transformer_plugins::{ReplaceGlobalDefines, ReplaceGlobalDefinesConfig};
use oxc_sourcemap::SourceMap;
use oxmotion_core::SourceLocation;

use crate::JsError;

/// A module compiled to plain JS, plus the source map back to the original file.
#[derive(Debug, Clone)]
pub struct Transformed {
    pub code: String,
    pub map: SourceMap<'static>,
    /// The file is a CommonJS module, which works with `require` and `module.exports`. As an
    /// ES module, it exports nothing.
    pub is_commonjs: bool,
}

/// The names that a file uses to export and import if it is a CommonJS module.
const COMMONJS_NAMES: [&str; 3] = ["module", "exports", "require"];

/// Packages ask for this to leave out their checks. There is no `process`, so bundlers
/// replace it, and oxmotion does the same.
const NODE_ENV: &str = "process.env.NODE_ENV";

pub(crate) const NO_SCRIPT: &str =
    "only .ts, .tsx, .js, .jsx, .mjs and .json files can be imported";

/// The language of a file, by its extension. `None` if it isn't JS or TS.
pub(crate) fn source_type(module_id: &str) -> Option<SourceType> {
    SourceType::from_path(module_id).ok()
}

/// Strips TypeScript and compiles JSX with the automatic runtime from `oxmotion`,
/// in development mode so every element records the file and line it was written on.
///
/// `module_id` is the project-relative path (`src/Intro.tsx`); its extension picks
/// the language, and it is the file name used in errors and stack traces.
pub fn transform(module_id: &str, source: &str) -> Result<Transformed, JsError> {
    let path = Path::new(module_id);
    let source_type = source_type(module_id).ok_or_else(|| JsError::Import {
        specifier: module_id.to_string(),
        importer: module_id.to_string(),
        reason: NO_SCRIPT.to_string(),
    })?;
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, source_type).parse();
    if let Some(error) = first_error(&parsed.diagnostics) {
        return Err(syntax_error(module_id, source, error));
    }
    let is_es_module = parsed.module_record.has_module_syntax;
    let mut program = parsed.program;
    let scoping = SemanticBuilder::new()
        // The transformer needs the values of enum members.
        .with_enum_eval(true)
        .build(&program)
        .semantic
        .into_scoping();
    let is_commonjs = !is_es_module && {
        let globals = scoping.root_unresolved_references();
        COMMONJS_NAMES
            .iter()
            .any(|name| globals.contains_key(*name))
    };
    let scoping = if source.contains(NODE_ENV) {
        let replacement = ReplaceGlobalDefinesConfig::new(&[(NODE_ENV, r#""production""#)])
            .map_err(|errors| JsError::Internal(format!("{NODE_ENV}: {errors:?}")))?;
        ReplaceGlobalDefines::new(&allocator, replacement)
            .build(scoping, &mut program)
            .scoping
    } else {
        scoping
    };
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
        is_commonjs,
    })
}

/// Where a module imports or exports `name` from another one, which `is_from` recognizes by
/// what stands in the import. The error says that it isn't there.
pub(crate) fn missing_export(
    module_id: &str,
    source: &str,
    name: &str,
    is_from: impl Fn(&str) -> bool,
) -> Option<JsError> {
    let source_type = source_type(module_id)?;
    let allocator = Allocator::default();
    let record = Parser::new(&allocator, source, source_type)
        .parse()
        .module_record;
    let imports = record.import_entries.iter().filter_map(|import| {
        let (imported, span) = match &import.import_name {
            ImportImportName::Name(name) => (name.name.as_str(), name.span),
            ImportImportName::Default(span) => ("default", *span),
            _ => return None,
        };
        (!import.is_type).then_some((&import.module_request, imported, span))
    });
    let exports = record.indirect_export_entries.iter().filter_map(|export| {
        let ExportImportName::Name(name) = &export.import_name else {
            return None;
        };
        let module = export.module_request.as_ref()?;
        (!export.is_type).then_some((module, name.name.as_str(), name.span))
    });
    let (module, _, span) = imports
        .chain(exports)
        .find(|(module, imported, _)| *imported == name && is_from(&module.name))?;
    let mut message = match name {
        "default" => format!("\"{}\" has no default export", module.name),
        _ => format!("\"{}\" has no export \"{name}\"", module.name),
    };
    if source_type.is_typescript() && name != "default" {
        message += "; if it is a type, write `type` in front of it";
    }
    let location = location_at(module_id, source, span.start as usize);
    Some(JsError::Syntax {
        code_frame: code_frame(source, location.line, location.column),
        message,
        location,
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
    // `split`, unlike `lines`, keeps the empty line after a trailing newline: the end
    // of the file, where errors such as a missing `}` point.
    let mut lines: Vec<&str> = source
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let target = line as usize;
    if lines.len() > target && lines.last() == Some(&"") {
        lines.pop(); // not worth showing as context
    }
    let first = target.saturating_sub(2).max(1);
    let last = (target + 1).min(lines.len());
    let width = last.to_string().len();
    let mut out = String::new();
    for number in first..=last {
        let text = lines.get(number - 1).copied().unwrap_or("");
        let marker = if number == target { '>' } else { ' ' };
        let _ = writeln!(out, "{marker} {number:>width$} | {text}");
        if number == target {
            // Repeats the line's tabs so the caret lines up at any tab width.
            let pad: String = text
                .chars()
                .chain(std::iter::repeat(' '))
                .take(column.saturating_sub(1) as usize)
                .map(|c| if c == '\t' { '\t' } else { ' ' })
                .collect();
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
    fn enums_become_objects() {
        let source = "enum Kind { Small, Big = 3, Huge }\nenum Name { A = \"red\", B = A }\nexport const all = [Kind.Huge, Name.B];\n";
        let out = transform("src/kind.ts", source).unwrap();
        for member in [
            r#"Kind[Kind["Small"] = 0] = "Small""#,
            r#"Kind[Kind["Big"] = 3] = "Big""#,
            r#"Kind[Kind["Huge"] = 4] = "Huge""#,
            // Members that are strings have no way back from the value to the name.
            "\tName[\"B\"] = \"red\"",
        ] {
            assert!(out.code.contains(member), "{member} in {}", out.code);
        }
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
    fn code_frames_point_at_the_end_of_the_file() {
        // After a trailing newline the end of the file is an empty last line.
        assert_eq!(
            code_frame("a\nb\n", 3, 1),
            "  1 | a\n  2 | b\n> 3 | \n    | ^"
        );
        assert_eq!(
            code_frame("a\r\nb\r\n", 3, 1),
            "  1 | a\n  2 | b\n> 3 | \n    | ^"
        );
        // That empty line isn't shown as context for an error above it.
        assert_eq!(code_frame("a\nb\n", 2, 2), "  1 | a\n> 2 | b\n    |  ^");
    }

    #[test]
    fn code_frame_carets_line_up_after_tabs() {
        // The padding repeats the line's tabs, so the caret lines up at any tab width.
        assert_eq!(
            code_frame("\tlet x = <Bx>;\n", 1, 10),
            "> 1 | \tlet x = <Bx>;\n    | \t        ^"
        );
    }

    #[test]
    fn errors_at_the_end_of_the_file_get_a_caret() {
        let source = "export function A() {\n  return 1;\n";
        let JsError::Syntax {
            location,
            message,
            code_frame,
        } = transform("src/A.tsx", source).unwrap_err()
        else {
            panic!("expected a syntax error");
        };
        assert_eq!(location.to_string(), "src/A.tsx:3:1");
        assert_eq!(message, "Expected `}` but found `EOF`");
        assert_eq!(
            code_frame,
            "  1 | export function A() {\n  2 |   return 1;\n> 3 | \n    | ^"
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

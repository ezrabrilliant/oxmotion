//! The TypeScript types of the built-in modules, for editors.

use oxc::allocator::Allocator;
use oxc::codegen::{Codegen, CodegenOptions, CommentOptions};
use oxc::isolated_declarations::{IsolatedDeclarations, IsolatedDeclarationsOptions};
use oxc::parser::Parser;
use oxc::span::SourceType;

use crate::builtins;

/// The declaration files of the module "oxmotion" and of its JSX runtimes, as pairs of a file
/// name and its content. They are made from the source of the modules, so they can't differ
/// from what the engine runs.
///
/// `index.d.ts` is the module "oxmotion", and `jsx-runtime.d.ts` is "oxmotion/jsx-runtime".
/// They import one file that isn't in the list: `style.d.ts`, with the types of the `style`
/// prop. The crate that parses styles knows those.
pub fn type_declarations() -> Vec<(String, String)> {
    builtins::sources()
        .map(|(id, source)| {
            let name = match id {
                "oxmotion" => "index",
                id => id
                    .trim_start_matches("oxmotion/")
                    .trim_start_matches("internal/")
                    .trim_end_matches(".ts"),
            };
            (format!("{name}.d.ts"), declarations(source))
        })
        // Some modules have nothing for users.
        .filter(|(_, text)| text.trim() != "export {};")
        .collect()
}

/// The declarations of one module. `builtins` are part of this crate, and a test checks that
/// each of them has a type for everything it exports.
fn declarations(source: &str) -> String {
    let allocator = Allocator::default();
    let program = Parser::new(&allocator, source, SourceType::ts())
        .parse()
        .program;
    let options = IsolatedDeclarationsOptions {
        strip_internal: true,
    };
    let declared = IsolatedDeclarations::new(&allocator, options).build(&program);
    debug_assert!(
        declared.diagnostics.is_empty(),
        "{:?}",
        declared.diagnostics
    );
    let code = Codegen::new()
        .with_options(CodegenOptions {
            comments: CommentOptions {
                jsdoc: true,
                ..CommentOptions::disabled()
            },
            ..CodegenOptions::default()
        })
        .build(&declared.program)
        .code;
    // Imports name the source files. TypeScript finds the declarations without the extension.
    code.replace(".ts\"", "\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_module_with_something_for_users_has_types() {
        let files = type_declarations();
        let names: Vec<&str> = files.iter().map(|(name, _)| &**name).collect();
        for name in ["index.d.ts", "jsx-runtime.d.ts", "jsx-dev-runtime.d.ts"] {
            assert!(names.contains(&name), "no {name} in {names:?}");
        }
        for (name, text) in &files {
            for import in text.split("from \"").skip(1) {
                let import = import.split('"').next().unwrap();
                let file = format!("{}.d.ts", import.trim_start_matches("./"));
                assert!(
                    import.starts_with("./") && (names.contains(&&*file) || file == "style.d.ts"),
                    "{name} imports {import}, which has no types"
                );
            }
        }
    }

    #[test]
    fn declarations_have_types_and_comments_but_no_code() {
        let text = declarations(
            r#"
            import { helper } from "./helper.ts";
            export { other } from "./other.ts";
            /** Adds one. */
            export function next(value: number): number {
              // Not for users.
              return helper(value) + 1;
            }
            /** @internal */
            export const secret: number = 3;
            "#,
        );
        assert_eq!(
            text,
            "\
export { other } from \"./other\";
/** Adds one. */
export declare function next(value: number): number;
"
        );
    }
}

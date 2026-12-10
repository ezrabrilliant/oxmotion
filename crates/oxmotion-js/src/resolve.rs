use std::path::{Component, Path, PathBuf};

use crate::JsError;
use crate::builtins;

/// Built-in modules that user code may import.
const PUBLIC_BUILTINS: [&str; 3] = [
    "oxmotion",
    "oxmotion/jsx-runtime",
    "oxmotion/jsx-dev-runtime",
];

/// The first path segment of every module in Node 24's `require("module").builtinModules`
/// that works without the `node:` prefix (`fs/promises` is caught through `fs`). Modules
/// that need the prefix, such as `node:sqlite`, are caught by the prefix check.
const NODE_BUILTINS: [&str; 56] = [
    "_http_agent",
    "_http_client",
    "_http_common",
    "_http_incoming",
    "_http_outgoing",
    "_http_server",
    "_stream_duplex",
    "_stream_passthrough",
    "_stream_readable",
    "_stream_transform",
    "_stream_wrap",
    "_stream_writable",
    "_tls_common",
    "_tls_wrap",
    "assert",
    "async_hooks",
    "buffer",
    "child_process",
    "cluster",
    "console",
    "constants",
    "crypto",
    "dgram",
    "diagnostics_channel",
    "dns",
    "domain",
    "events",
    "fs",
    "http",
    "http2",
    "https",
    "inspector",
    "module",
    "net",
    "os",
    "path",
    "perf_hooks",
    "process",
    "punycode",
    "querystring",
    "readline",
    "repl",
    "stream",
    "string_decoder",
    "sys",
    "timers",
    "tls",
    "trace_events",
    "tty",
    "url",
    "util",
    "v8",
    "vm",
    "wasi",
    "worker_threads",
    "zlib",
];

const SCRIPT_EXTENSIONS: [&str; 4] = [".tsx", ".ts", ".jsx", ".js"];

/// Turns an import specifier into a module id.
///
/// Module ids are project-relative paths with `/` separators (`src/Intro.tsx`), or the
/// names of built-in modules (`oxmotion`, `oxmotion/internal/expand.ts`). An empty
/// `importer` means the import comes from Rust, which may name any module directly.
pub(crate) fn resolve(root: &Path, importer: &str, specifier: &str) -> Result<String, JsError> {
    if importer.is_empty() {
        return Ok(specifier.to_string());
    }
    if builtins::is_builtin(importer) {
        let target = match specifier.strip_prefix("./") {
            Some(file) => format!("oxmotion/internal/{file}"),
            None => specifier.to_string(),
        };
        return if builtins::is_builtin(&target) {
            Ok(target)
        } else {
            Err(JsError::Internal(format!(
                "built-in module {importer} imports unknown module {specifier}"
            )))
        };
    }
    let fail = |reason: String| JsError::Import {
        specifier: specifier.to_string(),
        importer: importer.to_string(),
        reason,
    };
    if PUBLIC_BUILTINS.contains(&specifier) {
        return Ok(specifier.to_string());
    }
    if matches!(specifier, "." | "..")
        || specifier.starts_with("./")
        || specifier.starts_with("../")
    {
        return resolve_relative(root, importer, specifier).map_err(fail);
    }
    let first_segment = specifier.split('/').next().unwrap_or(specifier);
    if specifier.starts_with("node:") || NODE_BUILTINS.contains(&first_segment) {
        return Err(fail(
            "Node.js built-in modules aren't available in oxmotion".to_string(),
        ));
    }
    if specifier.starts_with(['/', '\\']) || specifier.contains(':') {
        return Err(fail(
            "absolute paths aren't supported; use a relative import".to_string(),
        ));
    }
    if specifier.contains('\\') {
        return Err(fail(BACKSLASH.to_string()));
    }
    Err(fail(
        "npm packages aren't supported yet; only relative imports and \"oxmotion\" work"
            .to_string(),
    ))
}

const OUTSIDE: &str = "the file is outside the project folder";
const BACKSLASH: &str = "import paths must use `/` separators";

/// Rejects path segments that some OS reads as more than one plain name: `\` is a
/// separator on Windows, and `:` starts a drive or an NTFS stream name. Rejecting them
/// everywhere keeps imports portable and gives the same error on every OS.
fn check_segment(segment: &str) -> Result<(), String> {
    if segment.contains('\\') {
        Err(BACKSLASH.to_string())
    } else if segment.contains([':', '\0']) {
        Err("import paths can't contain \":\" or NUL characters".to_string())
    } else {
        Ok(())
    }
}

/// Module ids name project files and built-in modules alike, so a project file can't
/// use the id of a built-in one.
fn reserved(module_id: &str) -> String {
    format!("{module_id} has the name of a built-in oxmotion module; rename its folder")
}

/// Turns a project-relative path given from Rust (the entry file, `evaluate_module`)
/// into a module id. Either separator works and `.` segments are dropped, so
/// `src\index.tsx` and `./src/index.tsx` both become `src/index.tsx`: relative imports
/// resolve against the importer's id, so every spelling must give the same one.
pub(crate) fn project_module_id(root: &Path, path: &str) -> Result<String, JsError> {
    let fail = |message: String| JsError::Io {
        path: root.join(path),
        message,
    };
    // `C:` and `\\server` count too, whatever the OS.
    if path.starts_with(['/', '\\']) || path.get(1..2) == Some(":") {
        return Err(fail(
            "use a path relative to the project folder".to_string(),
        ));
    }
    let id = path
        .split(['/', '\\'])
        .filter(|segment| !matches!(*segment, "" | "."))
        .collect::<Vec<_>>()
        .join("/");
    project_path(root, &id).map_err(fail)?;
    if builtins::is_builtin(&id) {
        return Err(fail(reserved(&id)));
    }
    Ok(id)
}

/// The on-disk path of a project file. `module_id` must be a project-relative path of
/// plain names joined by `/`, so the result can't point outside `root` on any OS.
pub(crate) fn project_path(root: &Path, module_id: &str) -> Result<PathBuf, String> {
    module_id.split('/').try_for_each(check_segment)?;
    let mut components = Path::new(module_id).components().peekable();
    if components.peek().is_none() {
        return Err("the path is empty".to_string());
    }
    if !components.all(|c| matches!(c, Component::Normal(_))) {
        return Err(OUTSIDE.to_string());
    }
    Ok(root.join(module_id))
}

fn resolve_relative(root: &Path, importer: &str, specifier: &str) -> Result<String, String> {
    let mut parts: Vec<&str> = importer.split('/').collect();
    parts.pop(); // the importer's file name
    for segment in specifier.split('/') {
        check_segment(segment)?;
        match segment {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(OUTSIDE.to_string());
                }
            }
            name => parts.push(name),
        }
    }
    let base = parts.join("/");
    let has_extension = [".tsx", ".ts", ".jsx", ".js", ".json"]
        .iter()
        .any(|ext| base.ends_with(ext));
    let candidates: Vec<String> = if has_extension {
        vec![base.clone()]
    } else if base.is_empty() {
        // The project folder itself, e.g. `../` from `src/index.tsx`.
        SCRIPT_EXTENSIONS
            .iter()
            .map(|ext| format!("index{ext}"))
            .collect()
    } else {
        SCRIPT_EXTENSIONS
            .iter()
            .map(|ext| format!("{base}{ext}"))
            .chain(
                SCRIPT_EXTENSIONS
                    .iter()
                    .map(|ext| format!("{base}/index{ext}")),
            )
            .collect()
    };
    for candidate in &candidates {
        if project_path(root, candidate)?.is_file() {
            return if builtins::is_builtin(candidate) {
                Err(reserved(candidate))
            } else {
                Ok(candidate.clone())
            };
        }
    }
    Err(format!("file not found (tried {})", candidates.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for file in files {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        dir
    }

    fn reason(error: JsError) -> String {
        match error {
            JsError::Import { reason, .. } => reason,
            other => panic!("expected an import error, got {other:?}"),
        }
    }

    #[test]
    fn rust_imports_pass_through() {
        let dir = project(&[]);
        assert_eq!(
            resolve(dir.path(), "", "oxmotion/internal/expand.ts").unwrap(),
            "oxmotion/internal/expand.ts"
        );
    }

    #[test]
    fn resolves_relative_imports_with_extension_lookup() {
        let dir = project(&[
            "src/Intro.tsx",
            "src/parts/Badge.ts",
            "src/lib/index.js",
            "src/theme.json",
        ]);
        let root = dir.path();
        assert_eq!(
            resolve(root, "src/index.tsx", "./Intro").unwrap(),
            "src/Intro.tsx"
        );
        assert_eq!(
            resolve(root, "src/Intro.tsx", "./parts/Badge").unwrap(),
            "src/parts/Badge.ts"
        );
        assert_eq!(
            resolve(root, "src/parts/Badge.ts", "../lib").unwrap(),
            "src/lib/index.js"
        );
        assert_eq!(
            resolve(root, "src/index.tsx", "./theme.json").unwrap(),
            "src/theme.json"
        );
    }

    #[test]
    fn reports_missing_files_with_the_candidates_tried() {
        let dir = project(&[]);
        let error = resolve(dir.path(), "src/index.tsx", "./Nope").unwrap_err();
        assert_eq!(
            reason(error),
            "file not found (tried src/Nope.tsx, src/Nope.ts, src/Nope.jsx, src/Nope.js, src/Nope/index.tsx, src/Nope/index.ts, src/Nope/index.jsx, src/Nope/index.js)"
        );
    }

    #[test]
    fn refuses_to_leave_the_project_folder() {
        let dir = project(&[]);
        let error = resolve(dir.path(), "src/index.tsx", "../../secret").unwrap_err();
        assert_eq!(reason(error), "the file is outside the project folder");
    }

    #[test]
    fn rejects_backslashes_on_every_os() {
        // Windows reads `\` as a separator, so `..\..` would leave the project there.
        let dir = project(&["x.json", "src/a/x.ts"]);
        let root = dir.path();
        for specifier in ["./..\\..\\x.json", "./a\\..\\..\\x", "./a\\x", ".\\a\\x"] {
            assert_eq!(
                reason(resolve(root, "src/index.tsx", specifier).unwrap_err()),
                "import paths must use `/` separators",
                "{specifier}"
            );
        }
    }

    #[test]
    fn rejects_colons_and_nul_in_relative_imports() {
        // `a:b` names an NTFS alternate data stream on Windows.
        let dir = project(&[]);
        for specifier in ["./a:b", "./a\0b"] {
            assert_eq!(
                reason(resolve(dir.path(), "src/index.tsx", specifier).unwrap_err()),
                "import paths can't contain \":\" or NUL characters",
                "{specifier:?}"
            );
        }
    }

    #[test]
    fn project_paths_stay_inside_the_root() {
        let root = Path::new("proj");
        assert_eq!(
            project_path(root, "src/Intro.tsx").unwrap(),
            root.join("src/Intro.tsx")
        );
        for id in [
            "../x.ts",
            "src/../../x.ts",
            "/etc/x.ts",
            "C:/x.ts",
            "src\\x.ts",
            "",
        ] {
            assert!(project_path(root, id).is_err(), "{id:?}");
        }
    }

    #[test]
    fn allows_only_public_builtins_from_user_code() {
        let dir = project(&[]);
        let root = dir.path();
        assert_eq!(resolve(root, "src/a.tsx", "oxmotion").unwrap(), "oxmotion");
        assert_eq!(
            resolve(root, "src/a.tsx", "oxmotion/jsx-dev-runtime").unwrap(),
            "oxmotion/jsx-dev-runtime"
        );
        assert!(resolve(root, "src/a.tsx", "oxmotion/internal/expand.ts").is_err());
    }

    #[test]
    fn maps_relative_imports_inside_builtins_to_internal_modules() {
        let dir = project(&[]);
        assert_eq!(
            resolve(dir.path(), "oxmotion", "./element.ts").unwrap(),
            "oxmotion/internal/element.ts"
        );
        assert_eq!(
            resolve(dir.path(), "oxmotion/internal/expand.ts", "./registry.ts").unwrap(),
            "oxmotion/internal/registry.ts"
        );
    }

    #[test]
    fn knows_every_node_built_in_module() {
        let dir = project(&[]);
        for specifier in [
            "dns",
            "vm",
            "readline",
            "timers",
            "fs/promises",
            "_http_agent",
            "node:sqlite",
        ] {
            assert_eq!(
                reason(resolve(dir.path(), "src/a.tsx", specifier).unwrap_err()),
                "Node.js built-in modules aren't available in oxmotion",
                "{specifier}"
            );
        }
    }

    #[test]
    fn explains_unsupported_imports() {
        let dir = project(&[]);
        let root = dir.path();
        assert_eq!(
            reason(resolve(root, "src/a.tsx", "node:fs").unwrap_err()),
            "Node.js built-in modules aren't available in oxmotion"
        );
        assert_eq!(
            reason(resolve(root, "src/a.tsx", "path").unwrap_err()),
            "Node.js built-in modules aren't available in oxmotion"
        );
        assert_eq!(
            reason(resolve(root, "src/a.tsx", "d3-scale").unwrap_err()),
            "npm packages aren't supported yet; only relative imports and \"oxmotion\" work"
        );
        assert_eq!(
            reason(resolve(root, "src/a.tsx", "C:/x.ts").unwrap_err()),
            "absolute paths aren't supported; use a relative import"
        );
    }

    #[test]
    fn a_project_folder_named_oxmotion_is_not_built_in() {
        let dir = project(&["oxmotion/util.ts", "oxmotion/internal/registry.ts"]);
        let root = dir.path();
        assert_eq!(
            resolve(root, "oxmotion/helper.ts", "./util").unwrap(),
            "oxmotion/util.ts"
        );
        // A project file can't take a built-in module's id.
        assert_eq!(
            reason(resolve(root, "src/a.tsx", "../oxmotion/internal/registry.ts").unwrap_err()),
            "oxmotion/internal/registry.ts has the name of a built-in oxmotion module; rename its folder"
        );
    }

    #[test]
    fn built_in_modules_import_only_built_in_modules() {
        let dir = project(&[]);
        let error = resolve(dir.path(), "oxmotion/internal/expand.ts", "./nope.ts").unwrap_err();
        assert!(matches!(error, JsError::Internal(_)), "{error:?}");
    }

    #[test]
    fn the_project_folder_resolves_to_its_index_file() {
        // `../` from src/ is the project folder; it used to probe `/index.tsx`, at the
        // root of the file system.
        let dir = project(&["index.ts"]);
        assert_eq!(
            resolve(dir.path(), "src/index.tsx", "../").unwrap(),
            "index.ts"
        );
        let empty = project(&[]);
        assert_eq!(
            reason(resolve(empty.path(), "src/index.tsx", "..").unwrap_err()),
            "file not found (tried index.tsx, index.ts, index.jsx, index.js)"
        );
    }
}

//! Imports of npm packages, with small ones that show how the real ones are made.

mod common;

use std::path::Path;

use common::{ENTRY, load, project};
use oxmotion_js::{JsEngine, JsError, QuickJsEngine};
use serde_json::{Value, json};

/// What the default export of `src/value.ts` is in a project of these files.
fn value(files: &[(&str, &str)]) -> Value {
    let dir = project(files);
    evaluate(dir.path()).unwrap()
}

fn error(files: &[(&str, &str)]) -> String {
    let dir = project(files);
    evaluate(dir.path()).unwrap_err().to_string()
}

const EMPTY: &str = r#"import { Composition, Fill } from "oxmotion";
export default <Composition id="A" component={() => <Fill />} width={10} height={10} fps={30} durationInFrames={1} />;
"#;

fn evaluate(root: &Path) -> Result<Value, JsError> {
    std::fs::write(root.join("src/empty.tsx"), EMPTY).unwrap();
    QuickJsEngine::load(root, "src/empty.tsx", Default::default())?.evaluate_module("src/value.ts")
}

/// Makes `link` lead to the folder `target`, as package managers do.
fn link_folder(target: &Path, link: &Path) {
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    // A junction, because Windows doesn't let everyone make links.
    #[cfg(windows)]
    {
        let backslashes = |path: &Path| path.to_str().unwrap().replace('/', "\\");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([backslashes(link), backslashes(target)])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
}

#[test]
fn packages_say_which_file_an_import_means() {
    let files = [
        // Its `import` would load CommonJS.
        (
            "node_modules/both/package.json",
            r#"{
                "main": "./index.cjs",
                "exports": {
                    ".": {
                        "types": "./index.d.ts",
                        "node": "./nope.js",
                        "browser": "./nope.js",
                        "module": "./index.mjs",
                        "import": "./wrapper.mjs",
                        "default": "./index.cjs"
                    },
                    "./parts/*": { "import": "./lib/*.js" },
                    "./data.json": "./data.json"
                }
            }"#,
        ),
        ("node_modules/both/index.mjs", "export default 'module';"),
        ("node_modules/both/lib/a.js", "export const a = 'part';"),
        ("node_modules/both/data.json", r#"{ "n": 5 }"#),
        // From before there was `exports`, for bundlers, which also find `./part` and `./more`.
        (
            "node_modules/@old/one/package.json",
            r#"{ "main": "cjs.js", "module": "esm/index.js" }"#,
        ),
        (
            "node_modules/@old/one/esm/index.js",
            "export { part } from './part';\nexport { more } from './more';\n",
        ),
        (
            "node_modules/@old/one/esm/part.js",
            "export const part = 'old';",
        ),
        (
            "node_modules/@old/one/esm/more/index.js",
            "export const more = 'more';",
        ),
        ("node_modules/@old/one/plain.js", "export default 'plain';"),
        // Without any field, it is index.js.
        (
            "node_modules/bare/index.js",
            "import value from '#value';\nexport default value;",
        ),
        (
            "node_modules/bare/package.json",
            r##"{ "imports": { "#value": "./value.js" } }"##,
        ),
        ("node_modules/bare/value.js", "export default 'internal';"),
        (
            "src/value.ts",
            r#"
import both from "both";
import { a } from "both/parts/a";
import data from "both/data.json" with { type: "json" };
import { more, part } from "@old/one";
import plain from "@old/one/plain";
import bare from "bare";
export default [both, a, data.n, part, more, plain, bare];
"#,
        ),
    ];
    assert_eq!(
        value(&files),
        json!(["module", "part", 5, "old", "more", "plain", "internal"])
    );
}

#[test]
fn each_package_gets_its_own_version_of_another_one() {
    let files = [
        ("node_modules/color/index.js", "export default 'new';"),
        (
            "node_modules/chart/index.js",
            "import color from 'color';\nexport default color;",
        ),
        (
            "node_modules/chart/node_modules/color/index.js",
            "export default 'old';",
        ),
        // Once per file, whoever imports it.
        (
            "node_modules/state/index.js",
            "export const state = { count: 0 };\nstate.count += 1;",
        ),
        (
            "node_modules/uses-state/index.js",
            "import { state } from 'state';\nstate.count += 10;",
        ),
        (
            "src/value.ts",
            r#"
import chart from "chart";
import color from "color";
import { state } from "state";
import "uses-state";
export default [chart, color, state.count];
"#,
        ),
    ];
    assert_eq!(value(&files), json!(["old", "new", 11]));
}

#[test]
fn packages_can_be_in_a_folder_above_the_project() {
    let dir = project(&[
        (
            "node_modules/above/index.js",
            "import { deep } from './deep.js';\nexport default deep;\nexport const fail = () => {\n  throw new Error('no');\n};",
        ),
        ("node_modules/above/deep.js", "export const deep = 'above';"),
        (
            "videos/one/src/value.ts",
            "export { default } from 'above';",
        ),
        (
            "videos/one/src/index.tsx",
            "import { fail } from 'above';\nfail();\nexport default [];",
        ),
    ]);
    let root = dir.path().join("videos/one");
    assert_eq!(evaluate(&root).unwrap(), json!("above"));
    // Its files are named by the way from the project to them.
    let Err(JsError::Runtime { message, stack, .. }) = load(&root) else {
        panic!("no error");
    };
    assert_eq!(message, "Error: no");
    let places: Vec<String> = stack.iter().map(|f| f.location.to_string()).collect();
    assert_eq!(
        places,
        [
            "../../node_modules/above/index.js:4:13",
            "src/index.tsx:2:1"
        ]
    );
}

#[test]
fn linked_packages_find_what_is_next_to_their_real_folder() {
    // This is how pnpm installs packages.
    let dir = project(&[
        (
            "node_modules/.pnpm/chart@1.0.0/node_modules/chart/index.js",
            "import color from 'color';\nexport default color;",
        ),
        (
            "node_modules/.pnpm/color@2.0.0/node_modules/color/index.js",
            "export default 'red';",
        ),
        ("src/value.ts", "export { default } from 'chart';"),
    ]);
    let store = dir.path().join("node_modules/.pnpm");
    link_folder(
        &store.join("chart@1.0.0/node_modules/chart"),
        &dir.path().join("node_modules/chart"),
    );
    link_folder(
        &store.join("color@2.0.0/node_modules/color"),
        &store.join("chart@1.0.0/node_modules/color"),
    );
    assert_eq!(evaluate(dir.path()).unwrap(), json!("red"));
}

#[test]
fn a_linked_package_can_be_written_like_a_project() {
    // The packages of a workspace, which aren't compiled.
    let dir = project(&[
        (
            "packages/ui/package.json",
            r#"{ "name": "@me/ui", "exports": "./src/index.ts" }"#,
        ),
        (
            "packages/ui/src/index.ts",
            "export { Badge } from './Badge.js';\nexport type { Kind } from './Badge.js';",
        ),
        (
            "packages/ui/src/Badge.tsx",
            r#"import { Box } from "oxmotion";
import { size } from "./size";
export type Kind = "small" | "big";
export function Badge() {
  return (
    <Box style={{ width: size }} />
  );
}
"#,
        ),
        ("packages/ui/src/size.ts", "export const size: number = 7;"),
        ("video/src/index.tsx", ENTRY),
        (
            "video/src/Main.tsx",
            "import { Badge } from \"@me/ui\";\nexport const Main = () => <Badge />;",
        ),
    ]);
    link_folder(
        &dir.path().join("packages/ui"),
        &dir.path().join("video/node_modules/@me/ui"),
    );
    let mut engine = load(&dir.path().join("video")).unwrap();
    let output = engine.render_frame("Main", 0).unwrap();
    let badge = &output.tree.nodes[0];
    assert_eq!(
        badge.source.as_ref().unwrap().to_string(),
        "../packages/ui/src/Badge.tsx:6:5"
    );
}

#[test]
fn checks_that_packages_leave_out_in_production_are_off() {
    let files = [
        (
            "node_modules/checks/index.js",
            "export const mode = process.env.NODE_ENV;\nexport const isDev = process.env.NODE_ENV !== 'production';\nexport const hasProcess = typeof process !== 'undefined';",
        ),
        (
            "src/value.ts",
            "import { hasProcess, isDev, mode } from 'checks';\nexport default [mode, isDev, hasProcess];",
        ),
    ];
    assert_eq!(value(&files), json!(["production", false, false]));
}

#[test]
fn packages_can_start_timers_that_never_end() {
    // As d3-force does, although nobody needs its timer.
    let package = (
        "node_modules/clock/index.js",
        "export let ends = 0;\nclearTimeout(setTimeout(() => { ends += 1; }, 0));\nexport const start = () => setInterval(() => { ends += 1; });",
    );
    // The awaits give functions that were put off the time to run.
    let used = "import { ends, start } from 'clock';\nconst timer = typeof start();\nfor (let i = 0; i < 10; i++) await null;\nexport default [timer, ends];";
    assert_eq!(
        value(&[package, ("src/value.ts", used)]),
        json!(["number", 0])
    );
    // In a project's own code, it is a mistake.
    let own = "setTimeout(() => {}, 100);\nexport default 1;";
    assert_eq!(
        error(&[("src/value.ts", own)]),
        "Error: setTimeout() can't work in oxmotion: each frame is drawn at once, so nothing can happen later. Use useCurrentFrame() for the time\n    at <anonymous> (src/value.ts:1:1)"
    );
}

#[test]
fn an_await_that_never_ends_is_an_error_with_its_place() {
    let package = (
        "node_modules/slow/index.js",
        "export const later = async () => {\n  await null;\n};\nawait new Promise((end) => setTimeout(end, 10));",
    );
    let used = ("src/value.ts", "import 'slow';\nexport default 1;");
    assert_eq!(
        error(&[package, used]),
        "this `await` waits for something that never happens, such as the end of a timer
    at await (node_modules/slow/index.js:4:1)
    at import (src/value.ts:1:1)"
    );
    let own = "await null;\nfor await (const _ of [new Promise(() => {})]);\nexport default 1;";
    assert_eq!(
        error(&[("src/value.ts", own)]),
        "one of these `await`s waits for something that never happens, such as the end of a timer
    at await (src/value.ts:1:1)
    at await (src/value.ts:2:1)"
    );
}

#[test]
fn errors_while_a_package_loads_say_how_the_project_came_to_it() {
    let files = |inner: &'static str| {
        [
            ("node_modules/inner/lib/a.js", inner),
            (
                "node_modules/inner/index.js",
                "// This way isn't shown.\nexport * from './lib/a.js';",
            ),
            (
                "node_modules/outer/index.js",
                "\nexport { a } from 'inner';",
            ),
            // The first import of `outer`.
            ("src/theme.ts", "export const b = 1;\nimport 'outer';"),
            (
                "src/value.ts",
                "import './theme';\nimport 'outer';\nexport default 1;",
            ),
        ]
    };
    let way = "
    at import (node_modules/outer/index.js:2:1)
    at import (src/theme.ts:2:1)";
    for (inner, message) in [
        (
            "export const a = new TextEncoder();",
            "ReferenceError: TextEncoder is not defined\n    at <anonymous> (node_modules/inner/lib/a.js:1:22)",
        ),
        (
            "import 'fs';\nexport const a = 1;",
            "can't import \"fs\" from node_modules/inner/lib/a.js: Node.js built-in modules aren't available in oxmotion",
        ),
        (
            "export const a = ;",
            "node_modules/inner/lib/a.js:1:18: Unexpected token\n> 1 | export const a = ;\n    |                  ^",
        ),
        (
            "import { join } from './b.js';\nexport const a = join;",
            "can't import \"./b.js\" from node_modules/inner/lib/a.js: file not found",
        ),
    ] {
        assert_eq!(error(&files(inner)), format!("{message}{way}"));
    }
    // With import(), whose text can also be an expression.
    let dynamic = [
        ("node_modules/one/index.js", "throw new Error('no');"),
        (
            "src/value.ts",
            "const name = 'one';\nconst load = () => import(name);\nawait import(\"one\");\nexport default load;",
        ),
    ];
    assert_eq!(
        error(&dynamic),
        "Error: no\n    at <anonymous> (node_modules/one/index.js:1:11)\n    at import (src/value.ts:3:7)"
    );
}

#[test]
fn json_is_data() {
    let files = [
        (
            "node_modules/data/index.json",
            r#"{ "__proto__": 1, "a": "\u2028`${x}" }"#,
        ),
        (
            "src/value.ts",
            "import data from 'data/index.json';\nimport marked from './marked.json';\nexport default [Object.keys(data), data.a, marked];",
        ),
        // As some editors on Windows write it.
        ("src/marked.json", "\u{feff}[1]"),
    ];
    assert_eq!(
        value(&files),
        json!([["__proto__", "a"], "\u{2028}`${x}", [1]])
    );
}

#[test]
fn commonjs_packages_are_errors_that_name_them() {
    let commonjs = "module.exports = { a: 1 };";
    let import = ("src/value.ts", "import x from 'old';\nexport default x;");
    assert_eq!(
        error(&[("node_modules/old/index.js", commonjs), import]),
        "can't import \"old\" from src/value.ts: the package old is a CommonJS module, and oxmotion only loads ES modules (node_modules/old/index.js). To convert it, run `npx esbuild old --bundle --format=esm --outfile=src/old.js`, and import that file"
    );
    // Code that is only allowed outside of ES modules.
    let sloppy = "var x = 010;\nwith (x) {}\nexports.x = x;";
    let by_a_package = [
        (
            "node_modules/@a/new/index.js",
            "export { default } from 'old/lib';",
        ),
        ("node_modules/old/lib.js", sloppy),
        ("src/value.ts", "import x from '@a/new';\nexport default x;"),
    ];
    assert_eq!(
        error(&by_a_package),
        "can't import \"old/lib\" from node_modules/@a/new/index.js: the package old is a CommonJS module, and oxmotion only loads ES modules (node_modules/old/lib.js). To convert it, run `npx esbuild @a/new --bundle --format=esm --outfile=src/new.js`, and import that file\n    at import (src/value.ts:1:1)"
    );
    let only_require = [
        (
            "node_modules/old/package.json",
            r#"{ "exports": { "require": "./index.js" } }"#,
        ),
        ("node_modules/old/index.js", commonjs),
        import,
    ];
    assert_eq!(
        error(&only_require),
        "can't import \"old\" from src/value.ts: the package old is a CommonJS module, and oxmotion only loads ES modules. To convert it, run `npx esbuild old --bundle --format=esm --outfile=src/old.js`, and import that file"
    );
    let own = [
        ("src/old.js", "exports.a = require('./b');"),
        (
            "src/value.ts",
            "import { a } from './old';\nexport default a;",
        ),
    ];
    assert_eq!(
        error(&own),
        "can't import \"./old\" from src/value.ts: src/old.js is a CommonJS module, and oxmotion only loads ES modules"
    );
}

#[test]
fn imports_that_cannot_work_say_why() {
    let package = [
        (
            "node_modules/strict/package.json",
            r#"{ "exports": { ".": "./index.js" } }"#,
        ),
        ("node_modules/strict/index.js", "export default 1;"),
        ("node_modules/styles/main.css", "a {}"),
        ("node_modules/loose/index.js", "import './gone.js';"),
        ("node_modules/server/index.js", "import 'fs/promises';"),
        (
            "node_modules/component/index.js",
            "import 'react/jsx-runtime';",
        ),
        ("node_modules/broken/package.json", "{ \"main\": }"),
        (
            "node_modules/page/package.json",
            r#"{ "exports": { "browser": "./index.js" } }"#,
        ),
        ("node_modules/page/index.js", ""),
        (
            "node_modules/shapes/package.json",
            r#"{ "exports": { "types": "./index.d.ts" } }"#,
        ),
        ("node_modules/shapes/index.d.ts", ""),
        (
            "node_modules/parts/package.json",
            r#"{ "exports": { "./a": "./a.js" } }"#,
        ),
        ("secret.json", "1"),
    ];
    let cases = [
        (
            "@scope/none/deep.js",
            "can't import \"@scope/none/deep.js\" from src/value.ts: the package @scope/none isn't installed; run `npm install @scope/none` in the project's folder",
        ),
        (
            "strict/other.js",
            "can't import \"strict/other.js\" from src/value.ts: the package strict doesn't export \"./other.js\"",
        ),
        (
            "loose/other.js",
            "can't import \"loose/other.js\" from src/value.ts: the package loose has no such file",
        ),
        (
            "styles",
            "can't import \"styles\" from src/value.ts: the package styles has no JavaScript for this import",
        ),
        (
            "styles/main.css",
            "can't import \"styles/main.css\" from src/value.ts: only .ts, .tsx, .js, .jsx, .mjs and .json files can be imported",
        ),
        (
            "loose",
            "can't import \"./gone.js\" from node_modules/loose/index.js: file not found\n    at import (src/value.ts:1:1)",
        ),
        (
            "server",
            "can't import \"fs/promises\" from node_modules/server/index.js: Node.js built-in modules aren't available in oxmotion\n    at import (src/value.ts:1:1)",
        ),
        (
            "component",
            "can't import \"react/jsx-runtime\" from node_modules/component/index.js: oxmotion doesn't use React; components, hooks and types come from \"oxmotion\", and JSX works without an import\n    at import (src/value.ts:1:1)",
        ),
        (
            "page",
            "can't import \"page\" from src/value.ts: the package page only works in a browser",
        ),
        (
            "shapes",
            "can't import \"shapes\" from src/value.ts: the package shapes only has types; write `import type`",
        ),
        (
            "parts",
            "can't import \"parts\" from src/value.ts: the package parts only has parts, such as \"parts/…\"",
        ),
        (
            "loose/../../secret.json",
            "can't import \"loose/../../secret.json\" from src/value.ts: the path of a package can't contain \"..\"",
        ),
        (
            "@/components/Card",
            "can't import \"@/components/Card\" from src/value.ts: the paths in tsconfig.json are only for editors; use a relative import, or a name with `#` from the `imports` in package.json",
        ),
        (
            "strict?raw",
            "can't import \"strict?raw\" from src/value.ts: \"?raw\" isn't supported in an import",
        ),
    ];
    for (specifier, expected) in cases {
        let code = format!("import {specifier:?};\nexport default 1;");
        let files = [&package[..], &[("src/value.ts", code.as_str())]].concat();
        assert_eq!(error(&files), expected);
    }
    let yarn = [(".pnp.cjs", ""), ("src/value.ts", "import 'd3';")];
    assert!(error(&yarn).contains("Yarn's Plug'n'Play isn't supported"));
    let code = ("src/value.ts", "import 'broken';\nexport default 1;");
    let broken = error(&[&package[..], &[code]].concat());
    assert!(
        broken.starts_with("can't import \"broken\" from src/value.ts: ")
            && broken.contains("package.json"),
        "{broken}"
    );
}

#[test]
fn a_missing_export_is_an_error_at_the_import() {
    let package = ("node_modules/one/index.js", "export const a = 1;");
    let value =
        "import { a } from \"one\";\nimport { b as c } from \"one\";\nexport default [a, c];";
    assert_eq!(
        error(&[package, ("src/value.ts", value)]),
        "src/value.ts:2:10: \"one\" has no export \"b\"; if it is a type, write `type` in front of it
  1 | import { a } from \"one\";
> 2 | import { b as c } from \"one\";
    |          ^
  3 | export default [a, c];"
    );
    let default = "import one from \"one\";\nexport default one;";
    let message = error(&[package, ("src/value.ts", default)]);
    assert!(
        message.starts_with("src/value.ts:1:8: \"one\" has no default export\n"),
        "{message}"
    );
    // Neither of two packages is right about what the other one exports.
    let files = [
        package,
        ("node_modules/two/index.js", "export { b } from 'one';"),
        (
            "src/value.ts",
            "import { b } from 'two';\nexport default b;",
        ),
    ];
    let message = error(&files);
    assert!(
        message.starts_with("node_modules/two/index.js:1:10: \"one\" has no export \"b\"\n"),
        "{message}"
    );
    let typo = "import { useCurentFrame } from \"oxmotion\";\nexport default useCurentFrame;";
    let message = error(&[("src/value.ts", typo)]);
    assert!(
        message.starts_with("src/value.ts:1:10: \"oxmotion\" has no export \"useCurentFrame\""),
        "{message}"
    );
    // Names that people know from elsewhere.
    for (name, expected) in [
        (
            "useState",
            "has no export \"useState\"; each frame is drawn on its own",
        ),
        (
            "AbsoluteFill",
            "has no export \"AbsoluteFill\"; here, it is called Fill\n",
        ),
    ] {
        let code = format!("import {{ {name} }} from \"oxmotion\";\nexport default {name};");
        let message = error(&[("src/value.ts", &code)]);
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn a_missing_export_is_found_in_spite_of_long_names() {
    // QuickJS cuts both names in its message, and the first 60 characters of the modules are
    // the same.
    let folder = "node_modules/.pnpm/observables@7.8.2/node_modules/observables";
    let index = format!("{folder}/dist/index.js");
    let other = format!("{folder}/dist/other.js");
    let is_it = format!("{folder}/dist/isIt.js");
    let long = "a".repeat(80);
    let value = format!("export {{ map, {long}, isIt }} from \"observables\";\nexport default 1;");
    let exports =
        format!("export const map = 1;\nexport const {long} = 1;\nexport * from './other.js';");
    let files = [
        (index.as_str(), exports.as_str()),
        // This one is right.
        (
            &other,
            "import { isIt } from './isIt.js';\nexport const other = isIt;",
        ),
        (&is_it, "export const isIt = 1;"),
        ("src/value.ts", &value),
    ];
    let run = |files: &[(&str, &str)]| {
        let dir = project(files);
        let real = dir.path().join(folder);
        std::fs::write(real.join("package.json"), r#"{ "main": "dist/index.js" }"#).unwrap();
        link_folder(&real, &dir.path().join("node_modules/observables"));
        evaluate(dir.path()).unwrap_err().to_string()
    };
    let message = run(&files);
    let place = format!("src/value.ts:1:{}: ", 17 + long.len());
    assert!(
        message.starts_with(&format!("{place}\"observables\" has no export \"isIt\"")),
        "{message}"
    );
    let without = exports.replace(&long, "b");
    let value = value.replace(", isIt", "");
    let files = [
        (index.as_str(), without.as_str()),
        files[1],
        files[2],
        ("src/value.ts", &value),
    ];
    let message = run(&files);
    let expected = format!("src/value.ts:1:15: \"observables\" has no export \"{long}\"");
    assert!(message.starts_with(&expected), "{message}");

    // Within the package, two files import it from where it is, before the one that doesn't.
    let all = format!("{folder}/dist/all.js");
    let wrong = format!("{folder}/dist/wrong.js");
    let files = [
        (
            index.as_str(),
            "import './all.js';\nimport './other.js';\nimport './wrong.js';",
        ),
        (
            &all,
            "export * from './isIt.js';\nexport * from './all.js';",
        ),
        (
            &other,
            "import { isIt } from './all.js';\nexport const other = isIt;",
        ),
        files[2],
        (&wrong, "import { isIt } from './other.js';\nisIt();"),
        ("src/value.ts", "import 'observables';\nexport default 1;"),
    ];
    let message = run(&files);
    let expected = format!("{wrong}:1:10: \"./other.js\" has no export \"isIt\"\n");
    assert!(message.starts_with(&expected), "{message}");
}

#[test]
fn exports_that_lead_nowhere_are_errors_at_the_import() {
    let used = (
        "src/value.ts",
        "import { a } from \"one\";\nexport default a;",
    );
    let circular = [
        ("node_modules/one/index.js", "export { a } from './two.js';"),
        ("node_modules/one/two.js", "export { a } from './index.js';"),
        used,
    ];
    let message = error(&circular);
    assert!(
        message.contains("the export \"a\" of ") && message.contains(" only leads back to itself"),
        "{message}"
    );
    let ambiguous = [
        (
            "node_modules/one/index.js",
            "export * from './two.js';\nexport * from './three.js';",
        ),
        ("node_modules/one/two.js", "export const a = 2;"),
        ("node_modules/one/three.js", "export const a = 3;"),
        used,
    ];
    let message = error(&ambiguous);
    let expected =
        "src/value.ts:1:10: \"one\" has more than one export \"a\", from different files\n";
    assert!(message.starts_with(expected), "{message}");
}

#[test]
fn files_of_packages_are_found_without_their_extension() {
    let files = [
        (
            "node_modules/one/index.js",
            "import a from './a';\nimport b from './b';\nimport c from './c';\nexport default [a, b, c];",
        ),
        ("node_modules/one/a.mjs", "export default 'mjs';"),
        ("node_modules/one/b.jsx", "export default 'jsx';"),
        ("node_modules/one/c.json", "\"json\""),
        ("src/value.ts", "export { default } from 'one';"),
    ];
    assert_eq!(value(&files), json!(["mjs", "jsx", "json"]));
}

#[test]
fn a_file_that_is_not_text_is_an_error_at_its_import() {
    let dir = project(&[("src/value.ts", "import './old';\nexport default 1;")]);
    std::fs::write(dir.path().join("src/old.js"), b"// caf\xe9").unwrap();
    assert_eq!(
        evaluate(dir.path()).unwrap_err().to_string(),
        "can't import \"./old\" from src/value.ts: src/old.js isn't text in UTF-8"
    );
}

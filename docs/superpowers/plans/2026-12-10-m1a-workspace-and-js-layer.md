# oxmotion M1a: Workspace and JS Layer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn a TSX project into a checked element tree for any frame, in Rust. This covers the cargo workspace with CI, the shared data types in `oxmotion-core`, and `oxmotion-js`. `oxmotion-js` holds the oxc transform, the QuickJS engine, the JSX runtime, the expand pass, `<Composition>`, `<Sequence>`, the hooks, and helpers that match Remotion.

**Architecture:** oxc compiles every `.ts`/`.tsx` file with the automatic JSX runtime (`importSource: "oxmotion"`, development mode, so each element records its file and line) and keeps its source map. QuickJS, through rquickjs, loads modules with oxmotion's own resolver and loader. The built-in `oxmotion` modules are TypeScript files in `crates/oxmotion-js/js/`, embedded with `include_str!`. For each frame, `renderFrame` in `js/expand.ts` calls components lazily, so `<Sequence>` can shift the frame before its children read it. It returns one JSON string with a flat, pre-order node list, which Rust parses into `oxmotion_core::FrameOutput`. Errors are mapped back to TSX lines through the source maps.

**Tech Stack:**

- Rust 1.99.1 (edition 2024)
- oxc 0.162.0 and oxc_sourcemap 11
- rquickjs 0.15.0
- serde, serde_json and thiserror 2
- insta 1.49 and tempfile 3
- Node ≥ 20 with Remotion 4.0.549, only to regenerate one test fixture

**Spec:** `docs/superpowers/specs/2026-12-10-oxmotion-design.md`, sections 2, 3, 4.2–4.5, 12, 13.1, 13.2 and 15.

This is plan 1a of milestone 1. The plans after it are written once this one is built, so their code matches the real types:

| Plan | Delivers |
|---|---|
| 1b | scene and CPU raster → `oxmotion still` |
| 1c | FFmpeg and parallel export → MP4 |
| 1d | the GPU path |
| 1e | the benchmark |

## How the pieces fit

```
src/index.tsx ──oxc (transform.rs)──▶ JS module ──QuickJS──▶ registerCompositions()  (js/registry.ts)
                 imports go through resolve.rs + loader.rs            │
                                                                       ▼
                                                        Vec<CompositionInfo>  (oxmotion-core)

engine.render_frame("Intro", 45)
  └─▶ renderFrame(0, 45)  (js/expand.ts)
        <Intro> → <Fill> → <Sequence from={45}>  (children now see frame 0) → <Badge> → <Box> …
        returns '{"nodes":[{"kind":"Fill","parent":null,"style":{…},"source":{…}}, …],"warnings":[]}'
  └─▶ serde_json ──▶ FrameOutput { tree: ElementTree { nodes }, warnings }
```

Frame 45 of the test fixture, printed with `ElementTree::to_text()`. This exact text is one of Task 5's snapshots:

```text
Fill {alignItems: "center", background: "#0f172a", justifyContent: "center"}  @src/Intro.tsx:9:5
  Text {color: "white", fontSize: 96}  @src/Intro.tsx:10:7
    "Hello"
    " "
    Span {fontWeight: 800}  @src/Intro.tsx:11:17
      "frame "
      "45"
  Box {borderRadius: 999, opacity: 0, padding: "12px 24px"}  @src/Badge.tsx:6:5
    Text {fontSize: 32}  @src/Badge.tsx:7:7
      "width 1920"
      " @ "
      "0"
```

Quoted strings are `Run` nodes, the text inside a `<Text>` or `<Span>`. Styles stay raw strings and numbers here; parsing them is plan 1b's job.

## File map

```
Cargo.toml                       workspace: members, shared dependency versions, lints
rust-toolchain.toml              Rust 1.99.1 + rustfmt + clippy
.github/workflows/ci.yml         lint (fmt, clippy) and test (ubuntu, windows, macos)
crates/oxmotion-core/src/
  lib.rs                         re-exports
  location.rs                    SourceLocation: file:line:column, 1-based
  tree.rs                        ElementKind, Node, ElementTree (validate, to_text), Warning, FrameOutput
  composition.rs                 CompositionInfo
crates/oxmotion-js/
  src/lib.rs                     public API: QuickJsEngine, JsEngine, LoadOptions, JsError, transform
  src/error.rs                   JsError, StackFrame and their messages
  src/transform.rs               oxc: TS/TSX → JS + source map; syntax errors with a code frame
  src/resolve.rs                 import rules: project-relative files and the built-in modules
  src/builtins.rs                the embedded js/*.ts modules
  src/loader.rs                  rquickjs Resolver + Loader; keeps source maps; JSON modules
  src/stack.rs                   JS stack trace → TSX locations
  src/engine.rs                  QuickJsEngine: load, compositions, render_frame, limits
  js/index.ts                    the "oxmotion" module users import
  js/jsx-runtime.ts              jsx, jsxs, Fragment
  js/jsx-dev-runtime.ts          jsxDEV (what oxc's development mode calls)
  js/element.ts                  element objects, Fragment, native element names
  js/registry.ts                 <Composition> registration and validation
  js/expand.ts                   the expand pass: hooks, <Sequence>, flat node list, warnings
  js/random.ts                   seeded Math.random
  js/interpolate.ts, js/easing.ts, js/spring.ts    helpers that match Remotion
  tests/common/mod.rs            fixture(), project(), load()
  tests/project.rs               compositions, frames, props, imports (insta snapshots)
  tests/errors.rs                error messages, word for word
  tests/limits.rs                time budget and memory limit
  tests/helpers.rs               helpers vs Remotion's recorded values
  tests/purity.rs                Math.random and identical output across threads
  tests/fixtures/basic/          a project with two compositions
  tests/fixtures/remotion/       generate.mjs → helpers.json, recorded from Remotion
  tests/snapshots/               element-tree snapshots
```

## Global Constraints

- License `MIT OR Apache-2.0`. Every crate uses `license.workspace = true` (spec header).
- Rust 1.99.1 is pinned in `rust-toolchain.toml`, with edition 2024 and `rust-version = "1.99"`. oxc 0.162 needs Rust ≥ 1.98.
- Pin `oxc = "=0.162.0"` and `rquickjs = "=0.15.0"`. rquickjs's `parallel`, `rust-alloc` and `allocator` features stay off. Each runtime lives on one thread, and the memory limit only works with QuickJS's own allocator (spec 3.2).
- JSX: oxc's automatic runtime, `importSource: "oxmotion"`, development mode (spec 3.1).
- The entry point is `src/index.tsx` (spec 3.3).
- Imports allowed in this milestone:
  - relative `.ts`, `.tsx`, `.js`, `.jsx` and `.json` files inside the project
  - `oxmotion`, `oxmotion/jsx-runtime` and `oxmotion/jsx-dev-runtime`

  npm ESM packages come in milestone 3 (spec 16). Importing a Node built-in is always an error.
- JS hands each frame to Rust once, as a flat node array (spec 3.4).
- `interpolate`, `spring` and `Easing` must match Remotion within 1e-6, checked against recorded values (spec 4.5, 13.1).
  - **Never copy Remotion's source**, which isn't OSI-licensed. Compare outputs only.
  - The easing formulas follow React Native (MIT). The bezier solver follows gre/bezier-easing (MIT).
- Defaults: a JS time budget of 10 s per frame, and a memory limit of 512 MB per runtime (spec 18).
- `Math.random()` is re-seeded from the frame number for every frame, with a one-time hint (spec 3.5).
- Every error names a TSX `file:line:column`. While a frame renders, it also names the frame and the component path.
- Nothing fails silently: unsupported props and invalid style values become warnings (spec 4.6, 12).
- `oxmotion-core` holds plain data types only (serde, thiserror) and does no I/O (spec 15.2).
- The built-in JS module is TypeScript in `crates/oxmotion-js/js/` (spec 15.3).
- `unsafe_code = "forbid"` applies to the whole workspace.
- CI must stay green: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` on ubuntu, windows and macos.
- Run every command from the repository root unless a step says otherwise.
- The repository's `.gitignore` already ignores `/target/` and `node_modules/`. Its `.gitattributes` checks every file out with LF line endings.

**Not in this plan**

| What | When |
|---|---|
| CI's `gpu-soft` and `e2e` jobs | plans 1c and 1d |
| Caching transforms by content hash | preview, milestone 2 |
| `random()`, `<Series>`, `<Loop>` and npm imports | milestone 3 |
| Parsing style strings in Rust | plan 1b |

## Testing commands

| What | Command |
|---|---|
| One crate | `cargo test -p oxmotion-core` |
| One test binary | `cargo test -p oxmotion-js --test project` |
| Unit tests whose path contains `resolve` | `cargo test -p oxmotion-js --lib resolve` |
| Everything CI checks | `cargo test --workspace && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings` |

Snapshots use insta. The `.snap` files in this plan are complete, so the tests compare against them directly. If a snapshot fails, read insta's diff. Never accept a new snapshot to make a test pass without understanding the diff.

---

### Task 1: Workspace, toolchain, CI and `SourceLocation`

The workspace's dependency table pins every version for the whole plan, so later tasks only add `{ workspace = true }` lines. `SourceLocation` is the one type every error and element carries: a project-relative file with a 1-based line and column.

**Files:**
- Create: `Cargo.toml`
- Create: `rust-toolchain.toml`
- Create: `.github/workflows/ci.yml`
- Create: `crates/oxmotion-core/Cargo.toml`
- Create: `crates/oxmotion-core/src/lib.rs`
- Create: `crates/oxmotion-core/src/location.rs`

**Interfaces:**
- Consumes: nothing.
- Produces:
  - `oxmotion_core::SourceLocation { pub file: String, pub line: u32, pub column: u32 }`. Line and column are 1-based. It derives `Debug, Clone, PartialEq, Eq, Serialize, Deserialize`, and `Display` prints `file:line:column`, for example `src/Intro.tsx:14:9`.
  - `[workspace.dependencies]`, which later crates use with `{ workspace = true }`.

- [ ] **Step 1: Create the workspace and write the failing test**

Create `Cargo.toml`:

```toml
[workspace]
resolver = "3"
members = ["crates/*"]

[workspace.package]
version = "0.0.0"
edition = "2024"
rust-version = "1.99"
license = "MIT OR Apache-2.0"
repository = "https://github.com/ezrabrilliant/oxmotion"

[workspace.dependencies]
oxmotion-core = { path = "crates/oxmotion-core" }
# oxc and rquickjs change their APIs between minor versions, so they are pinned exactly.
oxc = { version = "=0.162.0", features = ["transformer", "semantic", "codegen"] }
oxc_sourcemap = "11"
rquickjs = { version = "=0.15.0", default-features = false, features = ["std", "loader"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
insta = "1.49"
tempfile = "3"

[workspace.lints.rust]
unsafe_code = "forbid"

[workspace.lints.clippy]
dbg_macro = "warn"
todo = "warn"
```

Create `rust-toolchain.toml`:

```toml
[toolchain]
channel = "1.99.1"
components = ["rustfmt", "clippy"]
```

Create `.github/workflows/ci.yml`:

```yaml
name: CI

on:
  push:
    branches: [main]
  pull_request:

env:
  CARGO_TERM_COLOR: always
  RUSTFLAGS: -D warnings

jobs:
  lint:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      # Installs the toolchain and components named in rust-toolchain.toml.
      - run: rustup toolchain install
      - uses: Swatinem/rust-cache@v2
      - run: cargo fmt --all --check
      - run: cargo clippy --workspace --all-targets

  test:
    strategy:
      fail-fast: false
      matrix:
        os: [ubuntu-latest, windows-latest, macos-latest]
    runs-on: ${{ matrix.os }}
    steps:
      - uses: actions/checkout@v7
      - run: rustup toolchain install
      - uses: Swatinem/rust-cache@v2
      - run: cargo test --workspace
```

Create `crates/oxmotion-core/Cargo.toml`:

```toml
[package]
name = "oxmotion-core"
description = "Plain data types shared by the oxmotion crates"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true

[dependencies]
serde.workspace = true
serde_json.workspace = true
thiserror.workspace = true

[lints]
workspace = true
```

Create `crates/oxmotion-core/src/lib.rs`:

```rust
//! Plain data types shared by every oxmotion crate. No I/O and no heavy dependencies,
//! so any crate can use them without depending on another crate's internals.

mod location;

pub use location::SourceLocation;
```

Create `crates/oxmotion-core/src/location.rs`:

```rust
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
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p oxmotion-core`

On the first run, rustup reads `rust-toolchain.toml` and installs Rust 1.99.1 with rustfmt and clippy. If your rustup is too old to do that, run `rustup toolchain install` and try again.

Expected: FAIL to compile, with `error[E0432]: unresolved import location::SourceLocation` and `error[E0422]: cannot find struct, variant or union type SourceLocation in this scope`.

- [ ] **Step 3: Implement `SourceLocation`**

Add at the top of `crates/oxmotion-core/src/location.rs`, above the tests:

```rust
use std::fmt;

use serde::{Deserialize, Serialize};

/// A position in a user's source file. `line` and `column` are 1-based.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
```

- [ ] **Step 4: Run the test to verify it passes**

Run: `cargo test -p oxmotion-core`
Expected: `test result: ok. 1 passed`

- [ ] **Step 5: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings`
Expected: no output from fmt, and clippy finishes without warnings.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml \
        rust-toolchain.toml \
        .github/workflows/ci.yml \
        crates/oxmotion-core/Cargo.toml \
        crates/oxmotion-core/src/lib.rs \
        crates/oxmotion-core/src/location.rs \
        Cargo.lock
git commit -m "build: add cargo workspace, toolchain, CI and SourceLocation"
```

---

### Task 2: Element tree and composition types

What JS hands Rust for one frame. The JSON shape is fixed here, and Task 5's `js/expand.ts` must produce exactly this shape:

- `{"nodes": [...], "warnings": [...]}`
- each node is `{kind, parent, style?, text?, source?}`, in pre-order, so a parent always comes before its children

`ElementTree::validate` enforces the nesting rules, and `to_text` gives the readable form used by snapshots.

**Files:**
- Modify: `crates/oxmotion-core/src/lib.rs`
- Create: `crates/oxmotion-core/src/tree.rs`
- Create: `crates/oxmotion-core/src/composition.rs`

**Interfaces:**
- Consumes: `SourceLocation` (Task 1).
- Produces, all re-exported from `oxmotion_core`:
  - `enum ElementKind { Fill, Box, Text, Span, Run }`. A `Run` is a piece of text inside a `Text` or `Span`.
  - `#[serde(untagged)] enum StyleValue { Number(f64), Text(String) }`
  - `struct Node { kind: ElementKind, parent: Option<u32>, style: BTreeMap<String, StyleValue>, text: Option<String>, source: Option<SourceLocation> }`
  - `struct ElementTree { nodes: Vec<Node> }`, with:
    - `fn validate(&self) -> Result<(), TreeError>`
    - `fn to_text(&self) -> String`
  - `struct Warning { message: String, source: Option<SourceLocation> }`
  - `struct FrameOutput { #[serde(flatten)] tree: ElementTree, warnings: Vec<Warning> }`
  - `enum TreeError { ParentAfterChild { index, parent }, InvalidNesting { index, parent, child }, MissingTextParent { index, kind }, TextMismatch { index } }`
  - `struct CompositionInfo { id: String, width: u32, height: u32, fps: f64, duration_in_frames: u32, default_props: serde_json::Value }`. Its JSON uses camelCase (`durationInFrames`, `defaultProps`).

- [ ] **Step 1: Write the failing tests**

The tests go in first. The types they use don't exist yet.

Replace the whole of `crates/oxmotion-core/src/lib.rs` with:

```rust
//! Plain data types shared by every oxmotion crate. No I/O and no heavy dependencies,
//! so any crate can use them without depending on another crate's internals.

mod composition;
mod location;
mod tree;

pub use composition::CompositionInfo;
pub use location::SourceLocation;
pub use tree::{ElementKind, ElementTree, FrameOutput, Node, StyleValue, TreeError, Warning};
```

Create `crates/oxmotion-core/src/tree.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn node(kind: ElementKind, parent: Option<u32>) -> Node {
        Node {
            kind,
            parent,
            style: BTreeMap::new(),
            text: None,
            source: None,
        }
    }

    fn run(parent: u32, text: &str) -> Node {
        Node {
            text: Some(text.into()),
            ..node(ElementKind::Run, Some(parent))
        }
    }

    #[test]
    fn deserializes_the_js_handoff_format() {
        let json = r##"{
            "nodes": [
                {"kind": "Fill", "parent": null, "style": {"background": "#000", "gap": 32}},
                {"kind": "Text", "parent": 0, "source": {"file": "src/A.tsx", "line": 3, "column": 7}},
                {"kind": "Run", "parent": 1, "text": "Hi"}
            ],
            "warnings": [{"message": "careful"}]
        }"##;
        let output: FrameOutput = serde_json::from_str(json).unwrap();
        assert_eq!(output.tree.nodes.len(), 3);
        assert_eq!(output.tree.nodes[0].style["gap"], StyleValue::Number(32.0));
        assert_eq!(output.tree.nodes[2].text.as_deref(), Some("Hi"));
        assert_eq!(output.warnings[0].message, "careful");
        output.tree.validate().unwrap();
    }

    #[test]
    fn validate_rejects_a_parent_after_its_child() {
        let tree = ElementTree {
            nodes: vec![
                node(ElementKind::Box, Some(1)),
                node(ElementKind::Box, None),
            ],
        };
        assert_eq!(
            tree.validate(),
            Err(TreeError::ParentAfterChild {
                index: 0,
                parent: 1
            })
        );
    }

    #[test]
    fn validate_rejects_text_outside_text() {
        let tree = ElementTree {
            nodes: vec![node(ElementKind::Box, None), run(0, "loose")],
        };
        assert_eq!(
            tree.validate(),
            Err(TreeError::MissingTextParent {
                index: 1,
                kind: ElementKind::Run
            })
        );
    }

    #[test]
    fn validate_rejects_a_box_inside_text() {
        let tree = ElementTree {
            nodes: vec![
                node(ElementKind::Text, None),
                node(ElementKind::Box, Some(0)),
            ],
        };
        assert!(matches!(
            tree.validate(),
            Err(TreeError::InvalidNesting { index: 1, .. })
        ));
    }

    #[test]
    fn to_text_prints_an_indented_tree() {
        let mut fill = node(ElementKind::Fill, None);
        fill.style
            .insert("background".into(), StyleValue::Text("#000".into()));
        let mut text = node(ElementKind::Text, Some(0));
        text.style
            .insert("fontSize".into(), StyleValue::Number(96.0));
        text.source = Some(SourceLocation {
            file: "src/A.tsx".into(),
            line: 3,
            column: 7,
        });
        let tree = ElementTree {
            nodes: vec![
                fill,
                text,
                run(1, "Hello "),
                node(ElementKind::Span, Some(1)),
                run(3, "world"),
                node(ElementKind::Box, None),
            ],
        };
        assert_eq!(
            tree.to_text(),
            "Fill {background: \"#000\"}\n  Text {fontSize: 96}  @src/A.tsx:3:7\n    \"Hello \"\n    Span\n      \"world\"\nBox\n"
        );
    }
}
```

Create `crates/oxmotion-core/src/composition.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_camel_case_fields() {
        let info: CompositionInfo = serde_json::from_str(
            r#"{"id":"Intro","width":1920,"height":1080,"fps":30,"durationInFrames":150,"defaultProps":{"title":"Hello"}}"#,
        )
        .unwrap();
        assert_eq!(info.id, "Intro");
        assert_eq!(info.duration_in_frames, 150);
        assert_eq!(info.default_props["title"], "Hello");
    }
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-core`
Expected: FAIL to compile, with errors such as `error[E0433]: cannot find type ElementKind in this scope` and `error[E0432]: unresolved imports tree::ElementKind, ...`.

- [ ] **Step 3: Implement the types**

Add at the top of `crates/oxmotion-core/src/tree.rs`, above the tests:

````rust
use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::SourceLocation;

/// The native elements a frame is made of. `Run` is a piece of text inside a
/// `Text` or `Span`; users never write it, the JSX runtime creates it from strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ElementKind {
    Fill,
    Box,
    Text,
    Span,
    Run,
}

/// A raw style value exactly as JS produced it. CSS strings are parsed later, in
/// `oxmotion-scene`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StyleValue {
    Number(f64),
    Text(String),
}

/// One element of a frame. Nodes are stored in pre-order: a parent always comes
/// before its children, and siblings keep their JSX order (later siblings paint on top).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub kind: ElementKind,
    /// Index of the parent node; `None` for top-level nodes.
    pub parent: Option<u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub style: BTreeMap<String, StyleValue>,
    /// The text of a `Run`; `None` for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Where the element was written, when the JSX runtime knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceLocation>,
}

/// All elements of one frame, as a flat pre-order list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ElementTree {
    pub nodes: Vec<Node>,
}

/// Something worth telling the user that doesn't stop the render.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Warning {
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceLocation>,
}

/// What running the JS for one frame produces.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrameOutput {
    #[serde(flatten)]
    pub tree: ElementTree,
    #[serde(default)]
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TreeError {
    #[error("node {index}: parent {parent} must come before the node")]
    ParentAfterChild { index: usize, parent: u32 },
    #[error("node {index}: a {child:?} can't be inside a {parent:?}")]
    InvalidNesting {
        index: usize,
        parent: ElementKind,
        child: ElementKind,
    },
    #[error("node {index}: a {kind:?} must be inside a Text or Span")]
    MissingTextParent { index: usize, kind: ElementKind },
    #[error("node {index}: only Run nodes carry text, and every Run needs text")]
    TextMismatch { index: usize },
}

impl ElementTree {
    /// Checks the structural rules the renderer relies on.
    pub fn validate(&self) -> Result<(), TreeError> {
        for (index, node) in self.nodes.iter().enumerate() {
            if (node.kind == ElementKind::Run) != node.text.is_some() {
                return Err(TreeError::TextMismatch { index });
            }
            let parent_kind = match node.parent {
                None => None,
                Some(parent) if parent as usize >= index => {
                    return Err(TreeError::ParentAfterChild { index, parent });
                }
                Some(parent) => Some(self.nodes[parent as usize].kind),
            };
            let in_text = matches!(parent_kind, Some(ElementKind::Text | ElementKind::Span));
            match node.kind {
                ElementKind::Span | ElementKind::Run if !in_text => {
                    return Err(TreeError::MissingTextParent {
                        index,
                        kind: node.kind,
                    });
                }
                ElementKind::Fill | ElementKind::Box | ElementKind::Text if in_text => {
                    return Err(TreeError::InvalidNesting {
                        index,
                        parent: parent_kind.unwrap_or(ElementKind::Text),
                        child: node.kind,
                    });
                }
                _ => {}
            }
            if parent_kind == Some(ElementKind::Run) {
                return Err(TreeError::InvalidNesting {
                    index,
                    parent: ElementKind::Run,
                    child: node.kind,
                });
            }
        }
        Ok(())
    }

    /// A readable, stable text form used by snapshot tests and debugging:
    ///
    /// ```text
    /// Fill {background: "#000"}  @src/Intro.tsx:9:5
    ///   Text {fontSize: 96}  @src/Intro.tsx:10:7
    ///     "Hello"
    /// ```
    pub fn to_text(&self) -> String {
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); self.nodes.len()];
        let mut roots = Vec::new();
        for (index, node) in self.nodes.iter().enumerate() {
            match node.parent {
                Some(parent) => children[parent as usize].push(index),
                None => roots.push(index),
            }
        }
        let mut out = String::new();
        let mut stack: Vec<(usize, usize)> = roots.into_iter().rev().map(|i| (i, 0)).collect();
        while let Some((index, depth)) = stack.pop() {
            let node = &self.nodes[index];
            let indent = "  ".repeat(depth);
            if let Some(text) = &node.text {
                let _ = writeln!(out, "{indent}{text:?}");
            } else {
                let _ = write!(out, "{indent}{:?}", node.kind);
                if !node.style.is_empty() {
                    let props: Vec<String> = node
                        .style
                        .iter()
                        .map(|(key, value)| match value {
                            StyleValue::Number(n) => format!("{key}: {n}"),
                            StyleValue::Text(s) => format!("{key}: {s:?}"),
                        })
                        .collect();
                    let _ = write!(out, " {{{}}}", props.join(", "));
                }
                if let Some(source) = &node.source {
                    let _ = write!(out, "  @{source}");
                }
                out.push('\n');
            }
            for &child in children[index].iter().rev() {
                stack.push((child, depth + 1));
            }
        }
        out
    }
}
````

Add at the top of `crates/oxmotion-core/src/composition.rs`, above the tests:

```rust
use serde::{Deserialize, Serialize};

/// A registered `<Composition>`: one video the project can render.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompositionInfo {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration_in_frames: u32,
    /// The `defaultProps` object, as JSON. Functions inside it are dropped.
    #[serde(default)]
    pub default_props: serde_json::Value,
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-core`
Expected: `test result: ok. 7 passed`

- [ ] **Step 5: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings`
Expected: no warnings.

- [ ] **Step 6: Commit**

```bash
git add crates/oxmotion-core/src/lib.rs \
        crates/oxmotion-core/src/tree.rs \
        crates/oxmotion-core/src/composition.rs \
        Cargo.lock
git commit -m "feat(core): add element tree and composition types"
```

---

### Task 3: TSX transform and `JsError`

`transform` is the oxc step: TS/TSX in, plain JS and a source map out. For example, `src/A.tsx` with `<Box>hi</Box>` on line 3 becomes:

```js
import { Box } from "oxmotion";
var _jsxFileName = "src/A.tsx";
import { jsxDEV as _jsxDEV } from "oxmotion/jsx-dev-runtime";
export const A = () => /* @__PURE__ */ _jsxDEV(Box, { children: "hi" }, void 0, false, {
	fileName: _jsxFileName,
	lineNumber: 3,
	columnNumber: 3
}, this);
```

That fifth argument is how every element knows where it was written. `oxmotion/jsx-dev-runtime` comes in Task 5.

`JsError` defines every error message of the JS layer, so this task writes all of its variants, even those first produced in later tasks.

**Files:**
- Create: `crates/oxmotion-js/Cargo.toml`
- Create: `crates/oxmotion-js/src/lib.rs`
- Create: `crates/oxmotion-js/src/error.rs`
- Create: `crates/oxmotion-js/src/transform.rs`

**Interfaces:**
- Consumes: `oxmotion_core::SourceLocation`.
- Produces:
  - `pub fn transform(module_id: &str, source: &str) -> Result<Transformed, JsError>`. `module_id` is the project-relative path, such as `src/Intro.tsx`, and its extension picks the parser.
  - `pub struct Transformed { pub code: String, pub map: oxc_sourcemap::SourceMap<'static> }`
  - `pub enum JsError`, with these variants and messages:

    | Variant | Message |
    |---|---|
    | `Io { path, message }` | `can't read {path}: {message}` |
    | `Syntax { location, message, code_frame }` | `{location}: {message}` + newline + `{code_frame}` |
    | `Import { specifier, importer, reason }` | `can't import "{specifier}" from {importer}: {reason}` |
    | `Runtime { message, frame: Option<u32>, component_path: Vec<String>, stack: Vec<StackFrame> }` | `frame 12 · <Main> › <Badge>`, the message, then one `    at fn (file:line:col)` line per stack frame |
    | `Timeout { frame, budget }` | `frame 3: JS ran longer than 200 ms` |
    | `OutOfMemory { frame, limit_bytes }` | `frame 0: JS exceeded the 32 MB memory limit` |
    | `UnknownComposition { id, available }` | `there is no composition "{id}"; available: a, b` |
    | `FrameOutOfRange { id, frame, duration }` | `composition "{id}" has {duration} frames, so frame {frame} doesn't exist` |
    | `Internal(String)` | the string |

    `From<rquickjs::Error>` converts to `Internal`.
  - `pub struct StackFrame { pub function: String, pub location: SourceLocation }`
  - Crate-private, for later tasks:
    - `transform::location_at(file: &str, source: &str, offset: usize) -> SourceLocation`
    - `transform::code_frame(source: &str, line: u32, column: u32) -> String`

- [ ] **Step 1: Add the crate, its error type and the failing tests**

The tests assert on `JsError` variants, so `error.rs` comes first.

Create `crates/oxmotion-js/Cargo.toml`:

```toml
[package]
name = "oxmotion-js"
description = "Compiles oxmotion TSX with oxc and runs it in QuickJS to produce element trees"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true

[dependencies]
oxmotion-core.workspace = true
oxc.workspace = true
oxc_sourcemap.workspace = true
rquickjs.workspace = true
serde.workspace = true
serde_json.workspace = true
thiserror.workspace = true

[dev-dependencies]
insta.workspace = true
tempfile.workspace = true

[lints]
workspace = true
```

Create `crates/oxmotion-js/src/lib.rs`:

```rust
//! Turns oxmotion TSX into element trees: oxc compiles each file once, and QuickJS
//! runs the components for every frame. JS only describes a frame; Rust draws it.

mod error;
mod transform;

pub use error::{JsError, StackFrame};
pub use transform::{Transformed, transform};
```

Create `crates/oxmotion-js/src/error.rs`:

```rust
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use oxmotion_core::SourceLocation;

/// One line of a JS stack trace, mapped back to the user's TSX source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackFrame {
    pub function: String,
    pub location: SourceLocation,
}

/// Everything that can go wrong while loading a project or running a frame.
/// Every message names a file, a frame or a composition, so the user knows where to look.
#[derive(Debug, thiserror::Error)]
pub enum JsError {
    #[error("can't read {}: {message}", path.display())]
    Io { path: PathBuf, message: String },

    #[error("{location}: {message}\n{code_frame}")]
    Syntax {
        location: SourceLocation,
        message: String,
        code_frame: String,
    },

    #[error("can't import \"{specifier}\" from {importer}: {reason}")]
    Import {
        specifier: String,
        importer: String,
        reason: String,
    },

    #[error("{}", format_runtime(*frame, component_path, message, stack))]
    Runtime {
        message: String,
        frame: Option<u32>,
        component_path: Vec<String>,
        stack: Vec<StackFrame>,
    },

    #[error("{}JS ran longer than {} ms", frame_prefix(*frame), budget.as_millis())]
    Timeout {
        frame: Option<u32>,
        budget: Duration,
    },

    #[error("{}JS exceeded the {} MB memory limit", frame_prefix(*frame), limit_bytes / (1024 * 1024))]
    OutOfMemory {
        frame: Option<u32>,
        limit_bytes: usize,
    },

    #[error("there is no composition \"{id}\"; available: {}", available.join(", "))]
    UnknownComposition { id: String, available: Vec<String> },

    #[error("composition \"{id}\" has {duration} frames, so frame {frame} doesn't exist")]
    FrameOutOfRange {
        id: String,
        frame: u32,
        duration: u32,
    },

    #[error("internal error: {0}")]
    Internal(String),
}

fn frame_prefix(frame: Option<u32>) -> String {
    match frame {
        Some(frame) => format!("frame {frame}: "),
        None => "while loading the project: ".to_string(),
    }
}

fn format_runtime(
    frame: Option<u32>,
    component_path: &[String],
    message: &str,
    stack: &[StackFrame],
) -> String {
    let mut out = String::new();
    match (frame, component_path.is_empty()) {
        (Some(frame), false) => {
            let _ = writeln!(out, "frame {frame} · {}", component_path.join(" › "));
        }
        (Some(frame), true) => {
            let _ = writeln!(out, "frame {frame}");
        }
        (None, false) => {
            let _ = writeln!(out, "while loading · {}", component_path.join(" › "));
        }
        (None, true) => {}
    }
    out.push_str(message);
    for line in stack {
        let _ = write!(out, "\n    at {} ({})", line.function, line.location);
    }
    out
}

impl From<rquickjs::Error> for JsError {
    fn from(error: rquickjs::Error) -> Self {
        JsError::Internal(error.to_string())
    }
}
```

Create `crates/oxmotion-js/src/transform.rs`:

```rust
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
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-js --lib`

The first build compiles oxc and rquickjs, which takes a few minutes.

Expected: FAIL to compile, with `error[E0425]: cannot find function transform in this scope` and `cannot find function location_at`.

- [ ] **Step 3: Implement the transform**

Add at the top of `crates/oxmotion-js/src/transform.rs`, above the tests:

````rust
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
````

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-js --lib`
Expected: `test result: ok. 4 passed`

- [ ] **Step 5: Run everything CI checks**

Run: `cargo test --workspace && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings`
Expected: all tests pass, and there are no warnings.

- [ ] **Step 6: Commit**

```bash
git add crates/oxmotion-js/Cargo.toml \
        crates/oxmotion-js/src/lib.rs \
        crates/oxmotion-js/src/error.rs \
        crates/oxmotion-js/src/transform.rs \
        Cargo.lock
git commit -m "feat(js): compile TS and TSX with oxc and report syntax errors"
```

---

### Task 4: Import resolution

The rules for what a module may import. Module ids are what QuickJS sees:

| Module | Id |
|---|---|
| a user file | its project-relative path with `/`, such as `src/Badge.tsx` |
| a public built-in | `oxmotion`, `oxmotion/jsx-runtime` or `oxmotion/jsx-dev-runtime` |
| an internal built-in | `oxmotion/internal/<file>.ts`, reached by a built-in's relative imports such as `./element.ts` |

Every refusal gives a reason the user can act on.

`resolve` and `builtins` have no caller until the module loader exists in Task 5, so `lib.rs` marks them `#[allow(dead_code)]` for now. Task 5 removes those attributes.

**Files:**
- Modify: `crates/oxmotion-js/src/lib.rs`
- Create: `crates/oxmotion-js/src/resolve.rs`
- Create: `crates/oxmotion-js/src/builtins.rs`

**Interfaces:**
- Consumes: `JsError::Import` (Task 3).
- Produces:
  - `resolve::resolve(root: &Path, importer: &str, specifier: &str) -> Result<String, JsError>`. It returns a module id.
    - An empty `importer` means the entry point.
    - A relative path that ends in `.tsx`, `.ts`, `.jsx`, `.js` or `.json` must exist as written.
    - A relative path without an extension tries `.tsx`, `.ts`, `.jsx`, `.js`, then `/index` with each of those.
  - `builtins::is_builtin(module_id: &str) -> bool`

  Both are crate-private.

- [ ] **Step 1: Write the failing tests**

Replace the whole of `crates/oxmotion-js/src/lib.rs` with:

```rust
//! Turns oxmotion TSX into element trees: oxc compiles each file once, and QuickJS
//! runs the components for every frame. JS only describes a frame; Rust draws it.

mod error;
// Only its tests call it until the module loader exists.
#[allow(dead_code)]
mod resolve;
mod transform;

pub use error::{JsError, StackFrame};
pub use transform::{Transformed, transform};
```

Create `crates/oxmotion-js/src/resolve.rs`:

```rust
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
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-js --lib resolve`
Expected: FAIL to compile, with `error[E0425]: cannot find function resolve in this scope`.

- [ ] **Step 3: Implement the resolver**

Replace the whole of `crates/oxmotion-js/src/lib.rs` with:

```rust
//! Turns oxmotion TSX into element trees: oxc compiles each file once, and QuickJS
//! runs the components for every frame. JS only describes a frame; Rust draws it.

// Only tests call these until the module loader exists.
#[allow(dead_code)]
mod builtins;
mod error;
#[allow(dead_code)]
mod resolve;
mod transform;

pub use error::{JsError, StackFrame};
pub use transform::{Transformed, transform};
```

Add at the top of `crates/oxmotion-js/src/resolve.rs`, above the tests:

```rust
use std::path::Path;

use crate::JsError;
use crate::builtins;

/// Built-in modules that user code may import.
const PUBLIC_BUILTINS: [&str; 3] = [
    "oxmotion",
    "oxmotion/jsx-runtime",
    "oxmotion/jsx-dev-runtime",
];

const NODE_BUILTINS: [&str; 18] = [
    "assert",
    "buffer",
    "child_process",
    "crypto",
    "events",
    "fs",
    "http",
    "https",
    "module",
    "net",
    "os",
    "path",
    "process",
    "stream",
    "url",
    "util",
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
        return match specifier.strip_prefix("./") {
            Some(file) => Ok(format!("oxmotion/internal/{file}")),
            None if PUBLIC_BUILTINS.contains(&specifier) => Ok(specifier.to_string()),
            None => Err(JsError::Internal(format!(
                "built-in module {importer} imports unknown module {specifier}"
            ))),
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
    if specifier.starts_with("./") || specifier.starts_with("../") {
        return resolve_relative(root, importer, specifier).map_err(fail);
    }
    let first_segment = specifier.split('/').next().unwrap_or(specifier);
    if specifier.starts_with("node:") || NODE_BUILTINS.contains(&first_segment) {
        return Err(fail(
            "Node.js built-in modules aren't available in oxmotion".to_string(),
        ));
    }
    if specifier.starts_with('/') || specifier.contains(':') {
        return Err(fail(
            "absolute paths aren't supported; use a relative import".to_string(),
        ));
    }
    Err(fail(
        "npm packages aren't supported yet; only relative imports and \"oxmotion\" work"
            .to_string(),
    ))
}

fn resolve_relative(root: &Path, importer: &str, specifier: &str) -> Result<String, String> {
    let mut parts: Vec<&str> = importer.split('/').collect();
    parts.pop(); // the importer's file name
    for segment in specifier.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err("the file is outside the project folder".to_string());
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
    candidates
        .iter()
        .find(|candidate| root.join(candidate).is_file())
        .cloned()
        .ok_or_else(|| format!("file not found (tried {})", candidates.join(", ")))
}
```

Create `crates/oxmotion-js/src/builtins.rs`:

```rust
//! The built-in `oxmotion` modules, written in TypeScript in `js/` and embedded in
//! the binary. They are compiled with the same oxc transform as user files.

/// Whether `module_id` names a built-in module.
pub(crate) fn is_builtin(module_id: &str) -> bool {
    module_id == "oxmotion" || module_id.starts_with("oxmotion/")
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-js --lib`
Expected: `test result: ok. 11 passed`

- [ ] **Step 5: Run everything CI checks**

Run: `cargo test --workspace && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings`
Expected: all tests pass, and there are no warnings.

- [ ] **Step 6: Commit**

```bash
git add crates/oxmotion-js/src/lib.rs \
        crates/oxmotion-js/src/resolve.rs \
        crates/oxmotion-js/src/builtins.rs \
        Cargo.lock
git commit -m "feat(js): resolve relative and built-in imports"
```

---

### Task 5: QuickJS engine, JSX runtime and the expand pass

The heart of the crate. After this task, `QuickJsEngine::load` runs a project and lists its compositions, and `render_frame` returns any frame's element tree. Here is what each new piece does:

- **`loader.rs`** plugs `resolve` and `transform` into rquickjs's `Resolver` and `Loader`. It keeps every source map in `ModuleRegistry::maps` for Task 6. It turns `.json` files into `export default {...};`. Errors don't fit rquickjs's error type, so the full `JsError` is parked in `pending_error`, and `engine.rs` takes it back out.
- **`builtins.rs`** embeds the `js/*.ts` modules. The "every builtin compiles" test catches TypeScript that oxc can't parse.
- **`js/registry.ts`** reads the entry's default export, validates every `<Composition>`, and merges `inputProps` over `defaultProps`. Every message names the composition and the TSX location.
- **`js/expand.ts`** runs components lazily for one frame:
  - The hooks read a frame stack, and `<Sequence>` pushes `local = frame − from`.
  - `<Sequence>` adds no node of its own, so it doesn't affect layout.
  - It enforces the `Text`/`Span` nesting rules.
  - It reports unknown props and invalid style values as warnings, never silently.
  - A thrown error gets `__oxmotionPath`, for example `["<Main>", "<Sequence from={10}>", "<Badge>"]`.
- **`engine.rs`** owns the runtime and context, and keeps `renderFrame` as a `Persistent` function. It converts what QuickJS throws into `JsError`.

**Files:**
- Modify: `crates/oxmotion-js/src/lib.rs`
- Modify: `crates/oxmotion-js/src/builtins.rs`
- Create: `crates/oxmotion-js/src/loader.rs`
- Create: `crates/oxmotion-js/src/engine.rs`
- Create: `crates/oxmotion-js/js/element.ts`
- Create: `crates/oxmotion-js/js/jsx-runtime.ts`
- Create: `crates/oxmotion-js/js/jsx-dev-runtime.ts`
- Create: `crates/oxmotion-js/js/registry.ts`
- Create: `crates/oxmotion-js/js/expand.ts`
- Create: `crates/oxmotion-js/js/index.ts`
- Create: `crates/oxmotion-js/tests/common/mod.rs`
- Create: `crates/oxmotion-js/tests/fixtures/basic/src/index.tsx`
- Create: `crates/oxmotion-js/tests/fixtures/basic/src/Intro.tsx`
- Create: `crates/oxmotion-js/tests/fixtures/basic/src/Badge.tsx`
- Create: `crates/oxmotion-js/tests/fixtures/basic/src/Card.tsx`
- Create: `crates/oxmotion-js/tests/fixtures/basic/src/theme.json`
- Create: `crates/oxmotion-js/tests/project.rs`
- Create: `crates/oxmotion-js/tests/snapshots/project__renders_frame_0_before_the_sequence_starts.snap`
- Create: `crates/oxmotion-js/tests/snapshots/project__intro_frame_45.snap`
- Create: `crates/oxmotion-js/tests/snapshots/project__intro_frame_104.snap`
- Create: `crates/oxmotion-js/tests/errors.rs`

**Interfaces:**
- Consumes: `transform`, `transform::code_frame` (Task 3); `resolve`, `builtins::is_builtin` (Task 4); `CompositionInfo`, `FrameOutput` (Task 2).
- Produces:
  - `pub trait JsEngine`, with:
    - `fn compositions(&self) -> &[CompositionInfo]`
    - `fn render_frame(&mut self, composition_id: &str, frame: u32) -> Result<FrameOutput, JsError>`
  - `pub struct QuickJsEngine`, with:
    - `pub fn load(root: &Path, entry: &str, options: LoadOptions) -> Result<QuickJsEngine, JsError>`
    - `pub fn evaluate_module(&mut self, module_id: &str) -> Result<serde_json::Value, JsError>`, which returns a module's default export as JSON. Tests use it to run the helpers inside QuickJS.

    It is not `Send`: create one per thread.
  - `#[derive(Default)] pub struct LoadOptions { pub input_props: Option<serde_json::Value> }`. Task 6 adds the limits.
  - `loader::ModuleRegistry { maps: HashMap<String, SourceMap<'static>>, pending_error: Option<JsError> }` and `loader::SharedRegistry = Rc<RefCell<ModuleRegistry>>`, both crate-private.
  - What `"oxmotion"` exports: `Composition`, `Sequence`, `useCurrentFrame`, `useVideoConfig`, `Fill`, `Box`, `Text` and `Span`. The helpers come in Task 7.
  - `oxmotion/internal/expand.ts` exports `renderFrame(compositionIndex: number, frame: number): string`.
  - In `tests/common/mod.rs`:
    - `fixture(name) -> PathBuf`
    - `project(&[(path, contents)]) -> TempDir`
    - `ENTRY`, an entry file that registers composition `Main`: 100×100, 30 fps, 30 frames, from `src/Main.tsx`
    - `load(root) -> Result<QuickJsEngine, JsError>`

- [ ] **Step 1: Write the fixture project and the failing tests**

The `.snap` files are complete expected outputs. With them in place, insta compares against them instead of recording new ones.

Append to the end of `crates/oxmotion-js/src/builtins.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_compiles() {
        for (id, source) in BUILTINS {
            crate::transform::transform(&file_name(id), source)
                .unwrap_or_else(|e| panic!("{id} doesn't compile: {e}"));
        }
    }

    #[test]
    fn finds_public_and_internal_modules() {
        assert!(source("oxmotion").is_some());
        assert!(source("oxmotion/jsx-dev-runtime").is_some());
        assert!(source("oxmotion/internal/expand.ts").is_some());
        assert!(source("oxmotion/internal/nope.ts").is_none());
        assert!(is_builtin("oxmotion/internal/expand.ts"));
        assert!(!is_builtin("src/oxmotion.ts"));
    }
}
```

Create `crates/oxmotion-js/tests/common/mod.rs`:

```rust
#![allow(dead_code)] // each test binary uses a different subset of these helpers

use std::path::{Path, PathBuf};

use oxmotion_js::{JsError, LoadOptions, QuickJsEngine};

/// The `tests/fixtures/<name>` project folder.
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Writes a throwaway project. `files` are (project-relative path, contents) pairs.
pub fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, contents) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }
    dir
}

/// An entry file that registers one composition, "Main", rendering `Main` from `src/Main.tsx`.
pub const ENTRY: &str = r#"import { Composition } from "oxmotion";
import { Main } from "./Main";
export default <Composition id="Main" component={Main} width={100} height={100} fps={30} durationInFrames={30} />;
"#;

pub fn load(root: &Path) -> Result<QuickJsEngine, JsError> {
    QuickJsEngine::load(root, "src/index.tsx", LoadOptions::default())
}
```

Create `crates/oxmotion-js/tests/fixtures/basic/src/index.tsx`:

```tsx
import { Composition } from "oxmotion";
import { Intro } from "./Intro";
import { Card } from "./Card";

export default (
  <>
    <Composition id="Intro" component={Intro} width={1920} height={1080} fps={30}
                 durationInFrames={150} defaultProps={{ title: "Hello" }} />
    <Composition id="Card" component={Card} width={1080} height={1920} fps={60}
                 durationInFrames={90} />
  </>
);
```

Create `crates/oxmotion-js/tests/fixtures/basic/src/Intro.tsx`:

```tsx
import { Fill, Text, Span, Sequence, useCurrentFrame, useVideoConfig } from "oxmotion";
import { Badge } from "./Badge";
import theme from "./theme.json";

export function Intro({ title }: { title: string }) {
  const frame = useCurrentFrame();
  const { width } = useVideoConfig();
  return (
    <Fill style={{ background: theme.background, alignItems: "center", justifyContent: "center" }}>
      <Text style={{ fontSize: 96, color: theme.text }}>
        {title} <Span style={{ fontWeight: 800 }}>frame {frame}</Span>
      </Text>
      <Sequence from={45} durationInFrames={60}>
        <Badge label={`width ${width}`} />
      </Sequence>
    </Fill>
  );
}
```

Create `crates/oxmotion-js/tests/fixtures/basic/src/Badge.tsx`:

```tsx
import { Box, Text, useCurrentFrame } from "oxmotion";

export function Badge({ label }: { label: string }) {
  const local = useCurrentFrame();
  return (
    <Box style={{ padding: "12px 24px", borderRadius: 999, opacity: local / 10 }}>
      <Text style={{ fontSize: 32 }}>{label} @ {local}</Text>
    </Box>
  );
}
```

Create `crates/oxmotion-js/tests/fixtures/basic/src/Card.tsx`:

```tsx
import { Box, Text, useVideoConfig } from "oxmotion";

export function Card() {
  const { id, width, height, fps, durationInFrames } = useVideoConfig();
  return (
    <Box style={{ width: "100%", height: "100%" }}>
      <Text>{`${id} ${width}x${height} @${fps}fps, ${durationInFrames} frames`}</Text>
    </Box>
  );
}
```

Create `crates/oxmotion-js/tests/fixtures/basic/src/theme.json`:

```json
{ "background": "#0f172a", "text": "white" }
```

Create `crates/oxmotion-js/tests/project.rs`:

```rust
mod common;

use oxmotion_js::{JsEngine, JsError, LoadOptions, QuickJsEngine};
use serde_json::json;

use common::{ENTRY, fixture, load, project};

#[test]
fn lists_the_registered_compositions() {
    let engine = load(&fixture("basic")).unwrap();
    let compositions = engine.compositions();
    assert_eq!(compositions.len(), 2);
    assert_eq!(compositions[0].id, "Intro");
    assert_eq!(
        (compositions[0].width, compositions[0].height),
        (1920, 1080)
    );
    assert_eq!(compositions[0].fps, 30.0);
    assert_eq!(compositions[0].duration_in_frames, 150);
    assert_eq!(compositions[0].default_props, json!({ "title": "Hello" }));
    assert_eq!(compositions[1].id, "Card");
    assert_eq!(compositions[1].default_props, json!({}));
}

#[test]
fn renders_frame_0_before_the_sequence_starts() {
    let mut engine = load(&fixture("basic")).unwrap();
    let output = engine.render_frame("Intro", 0).unwrap();
    output.tree.validate().unwrap();
    assert!(output.warnings.is_empty());
    insta::assert_snapshot!(output.tree.to_text());
}

#[test]
fn sequence_children_see_frames_relative_to_from() {
    let mut engine = load(&fixture("basic")).unwrap();
    let first = engine.render_frame("Intro", 45).unwrap();
    insta::assert_snapshot!("intro_frame_45", first.tree.to_text());
    let last = engine.render_frame("Intro", 104).unwrap();
    insta::assert_snapshot!("intro_frame_104", last.tree.to_text());
}

#[test]
fn sequence_hides_children_after_its_duration() {
    let mut engine = load(&fixture("basic")).unwrap();
    let after = engine.render_frame("Intro", 105).unwrap();
    let before = engine.render_frame("Intro", 44).unwrap();
    assert_eq!(after.tree.nodes.len(), before.tree.nodes.len());
    assert!(!after.tree.to_text().contains("Box"));
}

#[test]
fn use_video_config_returns_the_composition_settings() {
    let mut engine = load(&fixture("basic")).unwrap();
    let output = engine.render_frame("Card", 0).unwrap();
    assert!(
        output
            .tree
            .to_text()
            .contains("\"Card 1080x1920 @60fps, 90 frames\"")
    );
}

#[test]
fn input_props_override_default_props() {
    let options = LoadOptions {
        input_props: Some(json!({ "title": "Overridden" })),
    };
    let mut engine = QuickJsEngine::load(&fixture("basic"), "src/index.tsx", options).unwrap();
    let output = engine.render_frame("Intro", 0).unwrap();
    assert!(output.tree.to_text().contains("\"Overridden\""));
}

#[test]
fn rejects_unknown_compositions_and_frames_out_of_range() {
    let mut engine = load(&fixture("basic")).unwrap();
    let unknown = engine.render_frame("Outro", 0).unwrap_err();
    assert_eq!(
        unknown.to_string(),
        "there is no composition \"Outro\"; available: Intro, Card"
    );
    let out_of_range = engine.render_frame("Intro", 150).unwrap_err();
    assert_eq!(
        out_of_range.to_string(),
        "composition \"Intro\" has 150 frames, so frame 150 doesn't exist"
    );
}

#[test]
fn rejects_invalid_compositions() {
    let cases = [
        (
            r#"import { Composition } from "oxmotion";
const Main = () => null;
export default <><Composition id="A" component={Main} width={10} height={10} fps={30} durationInFrames={5} /><Composition id="A" component={Main} width={10} height={10} fps={30} durationInFrames={5} /></>;
"#,
            "<Composition id=\"A\">: another composition already uses this id (src/index.tsx:3:110)",
        ),
        (
            r#"import { Composition } from "oxmotion";
const Main = () => null;
export default <Composition id="A" component={Main} width={10} height={10} fps={0} durationInFrames={5} />;
"#,
            "<Composition id=\"A\">: fps must be a positive number, got 0 (src/index.tsx:3:16)",
        ),
        (
            r#"import { Composition } from "oxmotion";
const Main = () => null;
export default <Composition id="my video" component={Main} width={10} height={10} fps={30} durationInFrames={5} />;
"#,
            "A composition id may only use letters, digits, \"-\" and \"_\", got \"my video\" (src/index.tsx:3:16)",
        ),
        (
            "export default null;\n",
            "The entry file's default export contains no <Composition>",
        ),
    ];
    for (entry, expected) in cases {
        let dir = project(&[("src/index.tsx", entry)]);
        let error = load(dir.path()).err().expect("loading should fail");
        let JsError::Runtime { message, .. } = &error else {
            panic!("expected a runtime error, got {error:?}");
        };
        assert_eq!(message, &format!("Error: {expected}"));
    }
}

#[test]
fn imports_json_and_index_files() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        (
            "src/Main.tsx",
            r#"import { Text } from "oxmotion";
import data from "./data.json";
import { shout } from "./lib";
export const Main = () => <Text>{shout(data.word)}</Text>;
"#,
        ),
        ("src/data.json", r#"{ "word": "hi" }"#),
        (
            "src/lib/index.ts",
            "export const shout = (s: string): string => s.toUpperCase() + \"!\";\n",
        ),
    ]);
    let mut engine = load(dir.path()).unwrap();
    let output = engine.render_frame("Main", 0).unwrap();
    assert_eq!(output.tree.nodes[1].text.as_deref(), Some("HI!"));
}

#[test]
fn evaluate_module_returns_the_default_export_as_json() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        ("src/Main.tsx", "export const Main = () => null;\n"),
        (
            "src/check.ts",
            "export default { sum: [1, 2, 3].reduce((a, b) => a + b, 0), label: \"ok\" };\n",
        ),
    ]);
    let mut engine = load(dir.path()).unwrap();
    assert_eq!(
        engine.evaluate_module("src/check.ts").unwrap(),
        json!({ "sum": 6, "label": "ok" })
    );
}
```

Create `crates/oxmotion-js/tests/snapshots/project__renders_frame_0_before_the_sequence_starts.snap`:

```text
---
source: crates/oxmotion-js/tests/project.rs
expression: output.tree.to_text()
---
Fill {alignItems: "center", background: "#0f172a", justifyContent: "center"}  @src/Intro.tsx:9:5
  Text {color: "white", fontSize: 96}  @src/Intro.tsx:10:7
    "Hello"
    " "
    Span {fontWeight: 800}  @src/Intro.tsx:11:17
      "frame "
      "0"
```

Create `crates/oxmotion-js/tests/snapshots/project__intro_frame_45.snap`:

```text
---
source: crates/oxmotion-js/tests/project.rs
expression: first.tree.to_text()
---
Fill {alignItems: "center", background: "#0f172a", justifyContent: "center"}  @src/Intro.tsx:9:5
  Text {color: "white", fontSize: 96}  @src/Intro.tsx:10:7
    "Hello"
    " "
    Span {fontWeight: 800}  @src/Intro.tsx:11:17
      "frame "
      "45"
  Box {borderRadius: 999, opacity: 0, padding: "12px 24px"}  @src/Badge.tsx:6:5
    Text {fontSize: 32}  @src/Badge.tsx:7:7
      "width 1920"
      " @ "
      "0"
```

Create `crates/oxmotion-js/tests/snapshots/project__intro_frame_104.snap`:

```text
---
source: crates/oxmotion-js/tests/project.rs
expression: last.tree.to_text()
---
Fill {alignItems: "center", background: "#0f172a", justifyContent: "center"}  @src/Intro.tsx:9:5
  Text {color: "white", fontSize: 96}  @src/Intro.tsx:10:7
    "Hello"
    " "
    Span {fontWeight: 800}  @src/Intro.tsx:11:17
      "frame "
      "104"
  Box {borderRadius: 999, opacity: 5.9, padding: "12px 24px"}  @src/Badge.tsx:6:5
    Text {fontSize: 32}  @src/Badge.tsx:7:7
      "width 1920"
      " @ "
      "59"
```

Create `crates/oxmotion-js/tests/errors.rs`:

```rust
mod common;

use oxmotion_js::{JsEngine, JsError};

use common::{ENTRY, load, project};

/// Loads a project whose `src/Main.tsx` is `main`, and renders frame `frame`.
fn render_main(main: &str, frame: u32) -> Result<oxmotion_core::FrameOutput, JsError> {
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    load(dir.path())?.render_frame("Main", frame)
}

#[test]
fn syntax_errors_point_at_the_tsx_line() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        (
            "src/Main.tsx",
            "import { Box } from \"oxmotion\";\nexport const Main = () => (\n  <Box>hi</Bx>\n);\n",
        ),
    ]);
    let error = load(dir.path()).err().unwrap();
    insta::assert_snapshot!(error.to_string(), @r#"
    src/Main.tsx:3:12: Expected corresponding JSX closing tag for 'Box'.
      1 | import { Box } from "oxmotion";
      2 | export const Main = () => (
    > 3 |   <Box>hi</Bx>
        |            ^
      4 | );
    "#);
}

#[test]
fn unsupported_imports_explain_why() {
    // Each import is used: TypeScript drops imports whose bindings are never used.
    let cases = [
        (
            "import fs from \"node:fs\";\nvoid fs;",
            "can't import \"node:fs\" from src/Main.tsx: Node.js built-in modules aren't available in oxmotion",
        ),
        (
            "import { scaleLinear } from \"d3-scale\";\nvoid scaleLinear;",
            "can't import \"d3-scale\" from src/Main.tsx: npm packages aren't supported yet; only relative imports and \"oxmotion\" work",
        ),
        (
            "import { x } from \"./missing\";\nvoid x;",
            "can't import \"./missing\" from src/Main.tsx: file not found (tried src/missing.tsx, src/missing.ts, src/missing.jsx, src/missing.js, src/missing/index.tsx, src/missing/index.ts, src/missing/index.jsx, src/missing/index.js)",
        ),
    ];
    for (import, expected) in cases {
        let main = format!("{import}\nexport const Main = () => null;\n");
        let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", &main)]);
        let error = load(dir.path()).err().unwrap();
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn html_elements_are_rejected_with_a_hint() {
    let error = render_main("export const Main = () => <div>hi</div>;\n", 0).unwrap_err();
    let JsError::Runtime { message, .. } = error else {
        panic!()
    };
    assert_eq!(
        message,
        "Error: <div> isn't an oxmotion element (src/Main.tsx:1:27). Use <Box> for containers and <Text> for text."
    );
}

#[test]
fn text_must_be_inside_text() {
    let error = render_main(
        "import { Box } from \"oxmotion\";\nexport const Main = () => <Box>hello</Box>;\n",
        0,
    )
    .unwrap_err();
    let JsError::Runtime { message, .. } = error else {
        panic!()
    };
    assert_eq!(
        message,
        "Error: The text \"hello\" must be inside <Text> (src/Main.tsx:2:27)"
    );
}

#[test]
fn span_must_be_inside_text_and_box_cannot_be() {
    let span = render_main(
        "import { Span } from \"oxmotion\";\nexport const Main = () => <Span>x</Span>;\n",
        0,
    )
    .unwrap_err();
    assert!(
        span.to_string()
            .contains("<Span> must be inside <Text> (src/Main.tsx:2:27)")
    );
    let boxed = render_main(
        "import { Box, Text } from \"oxmotion\";\nexport const Main = () => <Text><Box /></Text>;\n",
        0,
    )
    .unwrap_err();
    assert!(
        boxed.to_string().contains(
            "<Box> can't be inside <Text> (src/Main.tsx:2:33). Only text and <Span> can."
        )
    );
}

#[test]
fn bad_style_values_and_unknown_props_become_warnings() {
    let output = render_main(
        "import { Box } from \"oxmotion\";\nexport const Main = () => <Box src=\"x.png\" style={{ opacity: NaN, width: 10, color: true }} />;\n",
        0,
    )
    .unwrap();
    let messages: Vec<String> = output
        .warnings
        .iter()
        .map(|w| format!("{} @{}", w.message, w.source.as_ref().unwrap()))
        .collect();
    assert_eq!(
        messages,
        [
            "style.opacity on <Box> is NaN, so it was skipped @src/Main.tsx:2:27",
            "style.color on <Box> must be a string or a number, got true @src/Main.tsx:2:27",
            "<Box> doesn't support the prop \"src\", so it has no effect @src/Main.tsx:2:27",
        ]
    );
    assert_eq!(
        output.tree.to_text(),
        "Box {width: 10}  @src/Main.tsx:2:27\n"
    );
}

#[test]
fn hooks_outside_a_frame_fail_clearly() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        (
            "src/Main.tsx",
            "import { useCurrentFrame } from \"oxmotion\";\nconst f = useCurrentFrame();\nexport const Main = () => null;\n",
        ),
    ]);
    let error = load(dir.path()).err().unwrap();
    assert!(
        error.to_string().starts_with(
            "Error: useCurrentFrame() can only be called inside a component while a frame renders"
        ),
        "{error}"
    );
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-js`
Expected: FAIL to compile, with errors including:
- `error[E0432]: unresolved imports oxmotion_js::JsEngine, oxmotion_js::LoadOptions, oxmotion_js::QuickJsEngine`
- `error[E0425]: cannot find value BUILTINS in this scope`
- `cannot find function source`

- [ ] **Step 3: Implement the loader, the engine and the built-in modules**

Replace the whole of `crates/oxmotion-js/src/lib.rs` with:

```rust
//! Turns oxmotion TSX into element trees: oxc compiles each file once, and QuickJS
//! runs the components for every frame. JS only describes a frame; Rust draws it.

mod builtins;
mod engine;
mod error;
mod loader;
mod resolve;
mod transform;

pub use engine::{JsEngine, LoadOptions, QuickJsEngine};
pub use error::{JsError, StackFrame};
pub use transform::{Transformed, transform};
```

Replace the whole of `crates/oxmotion-js/src/builtins.rs` with:

```rust
//! The built-in `oxmotion` modules, written in TypeScript in `js/` and embedded in
//! the binary. They are compiled with the same oxc transform as user files.

const BUILTINS: &[(&str, &str)] = &[
    ("oxmotion", include_str!("../js/index.ts")),
    ("oxmotion/jsx-runtime", include_str!("../js/jsx-runtime.ts")),
    (
        "oxmotion/jsx-dev-runtime",
        include_str!("../js/jsx-dev-runtime.ts"),
    ),
    (
        "oxmotion/internal/element.ts",
        include_str!("../js/element.ts"),
    ),
    (
        "oxmotion/internal/registry.ts",
        include_str!("../js/registry.ts"),
    ),
    (
        "oxmotion/internal/expand.ts",
        include_str!("../js/expand.ts"),
    ),
];

/// Whether `module_id` names a built-in module.
pub(crate) fn is_builtin(module_id: &str) -> bool {
    module_id == "oxmotion" || module_id.starts_with("oxmotion/")
}

/// The TypeScript source of a built-in module.
pub(crate) fn source(module_id: &str) -> Option<&'static str> {
    BUILTINS
        .iter()
        .find(|(id, _)| *id == module_id)
        .map(|(_, source)| *source)
}

/// The file name a built-in module should be compiled as (it needs a `.ts` extension).
pub(crate) fn file_name(module_id: &str) -> String {
    if module_id.ends_with(".ts") {
        module_id.to_string()
    } else {
        format!("{module_id}.ts")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_compiles() {
        for (id, source) in BUILTINS {
            crate::transform::transform(&file_name(id), source)
                .unwrap_or_else(|e| panic!("{id} doesn't compile: {e}"));
        }
    }

    #[test]
    fn finds_public_and_internal_modules() {
        assert!(source("oxmotion").is_some());
        assert!(source("oxmotion/jsx-dev-runtime").is_some());
        assert!(source("oxmotion/internal/expand.ts").is_some());
        assert!(source("oxmotion/internal/nope.ts").is_none());
        assert!(is_builtin("oxmotion/internal/expand.ts"));
        assert!(!is_builtin("src/oxmotion.ts"));
    }
}
```

Create `crates/oxmotion-js/src/loader.rs`:

```rust
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use oxc_sourcemap::SourceMap;
use oxmotion_core::SourceLocation;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Ctx, Module};

use crate::resolve::resolve;
use crate::transform::{code_frame, transform};
use crate::{JsError, builtins};

/// State shared by the QuickJS resolver and loader of one engine.
pub(crate) struct ModuleRegistry {
    root: PathBuf,
    /// Source maps of every compiled module, by module id, for mapping stack traces.
    pub(crate) maps: HashMap<String, SourceMap<'static>>,
    /// QuickJS only lets a loader return a generic error, so the detailed error
    /// (with file, line and reason) waits here for the engine to pick it up.
    pub(crate) pending_error: Option<JsError>,
}

pub(crate) type SharedRegistry = Rc<RefCell<ModuleRegistry>>;

impl ModuleRegistry {
    pub(crate) fn new(root: PathBuf) -> SharedRegistry {
        Rc::new(RefCell::new(ModuleRegistry {
            root,
            maps: HashMap::new(),
            pending_error: None,
        }))
    }

    fn fail(&mut self, error: JsError) {
        if self.pending_error.is_none() {
            self.pending_error = Some(error);
        }
    }

    /// Reads and compiles a module to plain JS.
    fn compile(&mut self, module_id: &str) -> Result<String, JsError> {
        if let Some(source) = builtins::source(module_id) {
            let compiled = transform(&builtins::file_name(module_id), source)?;
            self.maps.insert(module_id.to_string(), compiled.map);
            return Ok(compiled.code);
        }
        let path = self.root.join(module_id);
        let text = std::fs::read_to_string(&path).map_err(|e| JsError::Io {
            path: path.clone(),
            message: e.to_string(),
        })?;
        if module_id.ends_with(".json") {
            if let Err(e) = serde_json::from_str::<serde_json::Value>(&text) {
                let (line, column) = (e.line() as u32, e.column() as u32);
                return Err(JsError::Syntax {
                    code_frame: code_frame(&text, line, column),
                    message: format!("invalid JSON: {e}"),
                    location: SourceLocation {
                        file: module_id.to_string(),
                        line,
                        column,
                    },
                });
            }
            return Ok(format!("export default {text};"));
        }
        let compiled = transform(module_id, &text)?;
        self.maps.insert(module_id.to_string(), compiled.map);
        Ok(compiled.code)
    }
}

pub(crate) struct OxResolver(pub(crate) SharedRegistry);

impl Resolver for OxResolver {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        let mut registry = self.0.borrow_mut();
        match resolve(&registry.root, base, name) {
            Ok(id) => Ok(id),
            Err(error) => {
                registry.fail(error);
                Err(rquickjs::Error::new_resolving(base, name))
            }
        }
    }
}

pub(crate) struct OxLoader(pub(crate) SharedRegistry);

impl Loader for OxLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        let compiled = self.0.borrow_mut().compile(name);
        match compiled {
            Ok(code) => Module::declare(ctx.clone(), name, code),
            Err(error) => {
                self.0.borrow_mut().fail(error);
                Err(rquickjs::Error::new_loading(name))
            }
        }
    }
}
```

Create `crates/oxmotion-js/src/engine.rs`:

```rust
use std::path::Path;

use oxmotion_core::{CompositionInfo, FrameOutput};
use rquickjs::{
    CatchResultExt, CaughtError, Context, Ctx, Function, Module, Object, Persistent, Runtime, Value,
};

use crate::JsError;
use crate::loader::{ModuleRegistry, OxLoader, OxResolver, SharedRegistry};

/// Runs a project's JS and returns one element tree per frame.
///
/// QuickJS is the only implementation today; the trait keeps the door open for V8.
pub trait JsEngine {
    /// The compositions registered in the entry file.
    fn compositions(&self) -> &[CompositionInfo];

    /// Runs the composition's component for `frame` and returns its element tree.
    fn render_frame(&mut self, composition_id: &str, frame: u32) -> Result<FrameOutput, JsError>;
}

#[derive(Debug, Clone, Default)]
pub struct LoadOptions {
    /// Merged over each composition's `defaultProps` (the CLI's `--props`).
    pub input_props: Option<serde_json::Value>,
}

/// A QuickJS runtime with a loaded project. It is not `Send`: create one inside
/// each thread that renders frames.
pub struct QuickJsEngine {
    context: Context,
    registry: SharedRegistry,
    render: Persistent<Function<'static>>,
    compositions: Vec<CompositionInfo>,
    // Declared last so the runtime outlives the context and function above.
    _runtime: Runtime,
}

impl QuickJsEngine {
    /// Loads the project at `root`, starting from `entry` (a project-relative path such
    /// as `src/index.tsx`), and reads its compositions.
    pub fn load(root: &Path, entry: &str, options: LoadOptions) -> Result<Self, JsError> {
        let runtime = Runtime::new()?;
        let registry = ModuleRegistry::new(root.to_path_buf());
        runtime.set_loader(OxResolver(registry.clone()), OxLoader(registry.clone()));
        let context = Context::full(&runtime)?;

        let loaded = context.with(|ctx| -> Result<_, JsError> {
            let fail = |caught| convert(&registry, caught, None);
            let entry_module = import(&ctx, entry).map_err(fail)?;
            let root_value: Value = entry_module.get("default")?;
            if root_value.is_undefined() {
                return Err(JsError::Runtime {
                    message: format!("{entry} must `export default` its <Composition> elements"),
                    frame: None,
                    component_path: Vec::new(),
                    stack: Vec::new(),
                });
            }
            let registry_module = import(&ctx, "oxmotion/internal/registry.ts").map_err(fail)?;
            let register: Function = registry_module.get("registerCompositions")?;
            let props_json = options.input_props.as_ref().map(|props| props.to_string());
            let json: String = register
                .call((root_value, props_json))
                .catch(&ctx)
                .map_err(fail)?;
            let compositions: Vec<CompositionInfo> = serde_json::from_str(&json)
                .map_err(|e| JsError::Internal(format!("invalid composition list: {e}")))?;
            let expand_module = import(&ctx, "oxmotion/internal/expand.ts").map_err(fail)?;
            let render: Function = expand_module.get("renderFrame")?;
            Ok((compositions, Persistent::save(&ctx, render)))
        });
        let (compositions, render) = loaded?;
        Ok(QuickJsEngine {
            context,
            registry,
            render,
            compositions,
            _runtime: runtime,
        })
    }

    /// Imports a project module and returns its default export as JSON. Used by tools
    /// and tests to evaluate helpers inside the engine.
    pub fn evaluate_module(&mut self, module_id: &str) -> Result<serde_json::Value, JsError> {
        let result = self.context.with(|ctx| -> Result<String, JsError> {
            let fail = |caught| convert(&self.registry, caught, None);
            let module = import(&ctx, module_id).map_err(fail)?;
            let value: Value = module.get("default")?;
            ctx.json_stringify(value)?
                .map(|s| s.to_string())
                .transpose()?
                .ok_or_else(|| JsError::Internal(format!("{module_id} has no JSON default export")))
        });
        serde_json::from_str(&result?).map_err(|e| JsError::Internal(e.to_string()))
    }
}

impl JsEngine for QuickJsEngine {
    fn compositions(&self) -> &[CompositionInfo] {
        &self.compositions
    }

    fn render_frame(&mut self, composition_id: &str, frame: u32) -> Result<FrameOutput, JsError> {
        let (index, composition) = self
            .compositions
            .iter()
            .enumerate()
            .find(|(_, c)| c.id == composition_id)
            .ok_or_else(|| JsError::UnknownComposition {
                id: composition_id.to_string(),
                available: self.compositions.iter().map(|c| c.id.clone()).collect(),
            })?;
        if frame >= composition.duration_in_frames {
            return Err(JsError::FrameOutOfRange {
                id: composition.id.clone(),
                frame,
                duration: composition.duration_in_frames,
            });
        }
        let result = self.context.with(|ctx| -> Result<String, JsError> {
            let render = self.render.clone().restore(&ctx)?;
            render
                .call((index as u32, frame))
                .catch(&ctx)
                .map_err(|caught| convert(&self.registry, caught, Some(frame)))
        });
        serde_json::from_str(&result?)
            .map_err(|e| JsError::Internal(format!("invalid frame output: {e}")))
    }
}

/// Imports a module and waits for it (and any top-level await) to finish.
fn import<'js>(ctx: &Ctx<'js>, module_id: &str) -> Result<Object<'js>, CaughtError<'js>> {
    Module::import(ctx, module_id)
        .catch(ctx)?
        .finish::<Object>()
        .catch(ctx)
}

/// Turns whatever QuickJS threw into the most specific `JsError`.
fn convert(registry: &SharedRegistry, caught: CaughtError<'_>, frame: Option<u32>) -> JsError {
    if let Some(error) = registry.borrow_mut().pending_error.take() {
        return error;
    }
    match caught {
        CaughtError::Exception(exception) => {
            let message = exception.message().unwrap_or_default();
            let name: Option<String> = exception.get("name").ok();
            let component_path: Vec<String> = exception.get("__oxmotionPath").unwrap_or_default();
            JsError::Runtime {
                message: match name {
                    Some(name) if !name.is_empty() => format!("{name}: {message}"),
                    _ => message,
                },
                frame,
                component_path,
                stack: Vec::new(),
            }
        }
        CaughtError::Value(value) => JsError::Runtime {
            message: format!("a non-Error value was thrown: {value:?}"),
            frame,
            component_path: Vec::new(),
            stack: Vec::new(),
        },
        CaughtError::Error(error) => JsError::Internal(error.to_string()),
    }
}
```

Create `crates/oxmotion-js/js/element.ts`:

```ts
// Element objects created by the JSX runtime. Creating an element never calls a
// component: the expand pass does that later, so <Sequence> can shift the frame first.

export const ELEMENT = Symbol.for("oxmotion.element");
export const Fragment = Symbol.for("oxmotion.fragment");

/** Native elements are plain strings; Rust knows how to lay them out and draw them. */
export const NATIVE_ELEMENTS = ["Fill", "Box", "Text", "Span"];

export type Source = { fileName: string; lineNumber: number; columnNumber: number };
export type Component = (props: Record<string, unknown>) => unknown;
export type ElementType = string | symbol | Component;

export type OxElement = {
  $$typeof: symbol;
  type: ElementType;
  props: Record<string, unknown>;
  key: string | null;
  source: Source | null;
};

export function createElement(
  type: ElementType,
  props: Record<string, unknown> | null | undefined,
  key: unknown,
  source: Source | null | undefined,
): OxElement {
  return {
    $$typeof: ELEMENT,
    type,
    props: props ?? {},
    key: key === undefined || key === null ? null : String(key),
    source: source ?? null,
  };
}

export function isElement(value: unknown): value is OxElement {
  return typeof value === "object" && value !== null && (value as OxElement).$$typeof === ELEMENT;
}

/** " (src/Intro.tsx:12:7)" for messages, or "" when the location is unknown. */
export function at(source: Source | null | undefined): string {
  return source ? ` (${source.fileName}:${source.lineNumber}:${source.columnNumber})` : "";
}

/** A short description of any value, for error messages. */
export function describe(value: unknown): string {
  if (isElement(value)) {
    const type = value.type;
    const name = typeof type === "function" ? type.name || "Anonymous" : String(type);
    return `<${name}>`;
  }
  if (typeof value === "string") return JSON.stringify(value.length > 40 ? value.slice(0, 40) + "…" : value);
  if (typeof value === "function") return `a function (${value.name || "anonymous"})`;
  if (Array.isArray(value)) return "an array";
  if (value === null) return "null";
  return typeof value === "object" ? "an object" : String(value);
}
```

Create `crates/oxmotion-js/js/jsx-runtime.ts`:

```ts
// The automatic JSX runtime ("jsxImportSource": "oxmotion"), production form.
import { createElement, Fragment, type ElementType } from "./element.ts";

export { Fragment };

export function jsx(type: ElementType, props: Record<string, unknown>, key?: unknown) {
  return createElement(type, props, key, null);
}

export const jsxs = jsx;
```

Create `crates/oxmotion-js/js/jsx-dev-runtime.ts`:

```ts
// The automatic JSX runtime in development mode. oxmotion always compiles JSX this
// way, so every element carries the file, line and column it was written on.
import { createElement, Fragment, type ElementType, type Source } from "./element.ts";

export { Fragment };

export function jsxDEV(
  type: ElementType,
  props: Record<string, unknown>,
  key: unknown,
  _isStaticChildren: boolean,
  source?: Source,
) {
  return createElement(type, props, key, source);
}
```

Create `crates/oxmotion-js/js/registry.ts`:

```ts
// Reads the <Composition> elements from the entry file's default export.
import { at, describe, Fragment, isElement, type Component, type OxElement } from "./element.ts";

export type CompositionProps = {
  id: string;
  component: Component;
  width: number;
  height: number;
  fps: number;
  durationInFrames: number;
  defaultProps?: Record<string, unknown>;
};

export type Registered = {
  id: string;
  component: Component;
  width: number;
  height: number;
  fps: number;
  durationInFrames: number;
  defaultProps: Record<string, unknown>;
  /** defaultProps with the input props (CLI --props) merged on top. */
  props: Record<string, unknown>;
};

/** Registers a video in the entry file. It is read by the runtime, never rendered. */
export function Composition(_props: CompositionProps): null {
  throw new Error("<Composition> can only be used in the default export of the entry file");
}

const registered: Registered[] = [];
const ID = /^[A-Za-z0-9_-]+$/;

export function getComposition(index: number): Registered {
  const composition = registered[index];
  if (!composition) throw new Error(`internal: no composition at index ${index}`);
  return composition;
}

/**
 * Called by Rust once per load. Returns the compositions as JSON.
 * `inputPropsJson` arrives as `undefined` when Rust passes `None`.
 */
export function registerCompositions(root: unknown, inputPropsJson?: string): string {
  registered.length = 0;
  const inputProps =
    typeof inputPropsJson === "string" ? (JSON.parse(inputPropsJson) as Record<string, unknown>) : {};
  walk(root, inputProps);
  if (registered.length === 0) {
    throw new Error("The entry file's default export contains no <Composition>");
  }
  return JSON.stringify(
    registered.map(({ id, width, height, fps, durationInFrames, defaultProps }) => ({
      id,
      width,
      height,
      fps,
      durationInFrames,
      defaultProps,
    })),
  );
}

function walk(node: unknown, inputProps: Record<string, unknown>): void {
  if (node === null || node === undefined || typeof node === "boolean") return;
  if (Array.isArray(node)) {
    for (const child of node) walk(child, inputProps);
    return;
  }
  if (!isElement(node)) {
    throw new Error(`The entry file's default export must contain <Composition> elements, found ${describe(node)}`);
  }
  if (node.type === Fragment) {
    walk(node.props.children, inputProps);
  } else if (node.type === Composition) {
    add(node, inputProps);
  } else if (typeof node.type === "function") {
    walk(node.type(node.props), inputProps);
  } else {
    throw new Error(`Only <Composition> elements can be registered, found ${describe(node)}${at(node.source)}`);
  }
}

function add(element: OxElement, inputProps: Record<string, unknown>): void {
  const p = element.props as Partial<CompositionProps>;
  const where = at(element.source);
  if (typeof p.id !== "string" || !ID.test(p.id)) {
    throw new Error(`A composition id may only use letters, digits, "-" and "_", got ${JSON.stringify(p.id)}${where}`);
  }
  const fail = (problem: string) => new Error(`<Composition id="${p.id}">: ${problem}${where}`);
  if (registered.some((c) => c.id === p.id)) throw fail("another composition already uses this id");
  if (typeof p.component !== "function") throw fail("component must be a function component");
  for (const key of ["width", "height", "durationInFrames"] as const) {
    const value = p[key];
    if (typeof value !== "number" || !Number.isInteger(value) || value <= 0) {
      throw fail(`${key} must be a positive whole number, got ${describe(value)}`);
    }
  }
  if (typeof p.fps !== "number" || !Number.isFinite(p.fps) || p.fps <= 0) {
    throw fail(`fps must be a positive number, got ${describe(p.fps)}`);
  }
  const defaultProps = p.defaultProps ?? {};
  if (typeof defaultProps !== "object" || defaultProps === null || Array.isArray(defaultProps)) {
    throw fail("defaultProps must be an object");
  }
  registered.push({
    id: p.id,
    component: p.component,
    width: p.width as number,
    height: p.height as number,
    fps: p.fps,
    durationInFrames: p.durationInFrames as number,
    defaultProps,
    props: { ...defaultProps, ...inputProps },
  });
}
```

Create `crates/oxmotion-js/js/expand.ts`:

```ts
// The expand pass: turns the composition's element tree for one frame into the flat
// node list Rust lays out. Components run here, lazily, so <Sequence> can shift the
// frame number before its children call useCurrentFrame().
import {
  at,
  createElement,
  describe,
  Fragment,
  isElement,
  NATIVE_ELEMENTS,
  type OxElement,
  type Source,
} from "./element.ts";
import { Composition, getComposition, type Registered } from "./registry.ts";

type Location = { file: string; line: number; column: number };
type Node = {
  kind: string;
  parent: number | null;
  style?: Record<string, string | number>;
  text?: string;
  source?: Location;
};
type Warning = { message: string; source?: Location };
type ParentKind = "root" | "Fill" | "Box" | "Text" | "Span";

type FrameState = {
  frames: number[];
  composition: Registered;
  nodes: Node[];
  warnings: Warning[];
  path: string[];
};

let current: FrameState | null = null;

function state(hook: string): FrameState {
  if (current === null) {
    throw new Error(`${hook} can only be called inside a component while a frame renders`);
  }
  return current;
}

/** The frame number, relative to the enclosing <Sequence>. */
export function useCurrentFrame(): number {
  const s = state("useCurrentFrame()");
  return s.frames[s.frames.length - 1];
}

/** The composition's settings. */
export function useVideoConfig() {
  const { id, width, height, fps, durationInFrames } = state("useVideoConfig()").composition;
  return { id, width, height, fps, durationInFrames };
}

export type SequenceProps = { from?: number; durationInFrames?: number; children?: unknown };

/**
 * Shows its children from frame `from` for `durationInFrames` frames, and shifts their
 * frame numbers so they start at 0. It adds no element of its own to the layout.
 */
export function Sequence(_props: SequenceProps): null {
  throw new Error("<Sequence> must be used as a JSX element, not called as a function");
}

/** Called by Rust for every frame. Returns { nodes, warnings } as JSON. */
export function renderFrame(compositionIndex: number, frame: number): string {
  const composition = getComposition(compositionIndex);
  const s: FrameState = { frames: [frame], composition, nodes: [], warnings: [], path: [] };
  current = s;
  try {
    expand(createElement(composition.component, composition.props, null, null), null, "root", null);
    return JSON.stringify({ nodes: s.nodes, warnings: s.warnings });
  } finally {
    current = null;
  }
}

function expand(node: unknown, parent: number | null, parentKind: ParentKind, owner: Source | null): void {
  if (node === null || node === undefined || typeof node === "boolean") return;
  if (Array.isArray(node)) {
    for (const child of node) expand(child, parent, parentKind, owner);
    return;
  }
  if (typeof node === "string" || typeof node === "number") {
    emitText(String(node), parent, parentKind, owner);
    return;
  }
  if (!isElement(node)) {
    throw new Error(
      `Can't render ${describe(node)}${at(owner)}. Components must return elements, strings, numbers, arrays or null.`,
    );
  }
  const { type, props, source } = node;
  if (type === Fragment) {
    expand(props.children, parent, parentKind, source ?? owner);
  } else if (type === Sequence) {
    expandSequence(node, parent, parentKind);
  } else if (type === Composition) {
    throw new Error(`<Composition> can only be used in the default export of the entry file${at(source)}`);
  } else if (typeof type === "function") {
    expandComponent(node, parent, parentKind);
  } else if (typeof type === "string" && NATIVE_ELEMENTS.includes(type)) {
    emitNative(node, parent, parentKind);
  } else {
    throw new Error(
      `${describe(node)} isn't an oxmotion element${at(source)}. Use <Box> for containers and <Text> for text.`,
    );
  }
}

/** Records the component path on the first (innermost) error that passes through. */
function annotate(error: unknown, path: string[]): void {
  if (typeof error === "object" && error !== null && !("__oxmotionPath" in error)) {
    (error as { __oxmotionPath?: string[] }).__oxmotionPath = path.slice();
  }
}

function expandComponent(element: OxElement, parent: number | null, parentKind: ParentKind): void {
  const s = current as FrameState;
  const type = element.type as (props: Record<string, unknown>) => unknown;
  s.path.push(`<${type.name || "Anonymous"}>`);
  try {
    expand(type(element.props), parent, parentKind, element.source);
  } catch (error) {
    annotate(error, s.path);
    throw error;
  } finally {
    s.path.pop();
  }
}

function expandSequence(element: OxElement, parent: number | null, parentKind: ParentKind): void {
  const s = current as FrameState;
  const props = element.props as SequenceProps;
  const from = props.from ?? 0;
  const duration = props.durationInFrames ?? Infinity;
  if (typeof from !== "number" || !Number.isFinite(from)) {
    throw new Error(`<Sequence> from must be a finite number, got ${describe(from)}${at(element.source)}`);
  }
  if (typeof duration !== "number" || !(duration > 0)) {
    throw new Error(`<Sequence> durationInFrames must be a positive number, got ${describe(duration)}${at(element.source)}`);
  }
  const local = s.frames[s.frames.length - 1] - from;
  if (local < 0 || local >= duration) return;
  s.frames.push(local);
  s.path.push(`<Sequence from={${from}}>`);
  try {
    expand(props.children, parent, parentKind, element.source);
  } catch (error) {
    annotate(error, s.path);
    throw error;
  } finally {
    s.frames.pop();
    s.path.pop();
  }
}

function location(source: Source): Location {
  return { file: source.fileName, line: source.lineNumber, column: source.columnNumber };
}

function warn(message: string, source: Source | null): void {
  const s = current as FrameState;
  s.warnings.push(source ? { message, source: location(source) } : { message });
}

function emitNative(element: OxElement, parent: number | null, parentKind: ParentKind): void {
  const s = current as FrameState;
  const kind = element.type as "Fill" | "Box" | "Text" | "Span";
  const { props, source } = element;
  const inText = parentKind === "Text" || parentKind === "Span";
  if (inText && kind !== "Span") {
    throw new Error(`<${kind}> can't be inside <Text>${at(source)}. Only text and <Span> can.`);
  }
  if (!inText && kind === "Span") {
    throw new Error(`<Span> must be inside <Text>${at(source)}`);
  }
  const index = s.nodes.length;
  const node: Node = { kind, parent };
  const style = normalizeStyle(props.style, kind, source);
  if (Object.keys(style).length > 0) node.style = style;
  if (source) node.source = location(source);
  s.nodes.push(node);
  for (const key of Object.keys(props)) {
    if (key !== "style" && key !== "children") {
      warn(`<${kind}> doesn't support the prop "${key}", so it has no effect`, source);
    }
  }
  expand(props.children, index, kind, source);
}

function emitText(text: string, parent: number | null, parentKind: ParentKind, owner: Source | null): void {
  if (text === "") return;
  if (parentKind !== "Text" && parentKind !== "Span") {
    throw new Error(`The text ${describe(text)} must be inside <Text>${at(owner)}`);
  }
  (current as FrameState).nodes.push({ kind: "Run", parent, text });
}

function normalizeStyle(style: unknown, kind: string, source: Source | null): Record<string, string | number> {
  const out: Record<string, string | number> = {};
  if (style === undefined || style === null) return out;
  if (typeof style !== "object" || Array.isArray(style)) {
    warn(`<${kind}> style must be an object, got ${describe(style)}`, source);
    return out;
  }
  for (const [key, value] of Object.entries(style as Record<string, unknown>)) {
    if (value === undefined || value === null) continue;
    if (typeof value === "string") {
      out[key] = value;
    } else if (typeof value === "number" && Number.isFinite(value)) {
      out[key] = value;
    } else if (typeof value === "number") {
      warn(`style.${key} on <${kind}> is ${value}, so it was skipped`, source);
    } else {
      warn(`style.${key} on <${kind}> must be a string or a number, got ${describe(value)}`, source);
    }
  }
  return out;
}
```

Create `crates/oxmotion-js/js/index.ts`:

```ts
// The "oxmotion" module: everything a video imports.
export { Composition } from "./registry.ts";
export { Sequence, useCurrentFrame, useVideoConfig } from "./expand.ts";

// Native elements. Rust lays them out and draws them.

/** A layer that covers the whole frame (like Remotion's AbsoluteFill). */
export const Fill = "Fill";
/** The one container: flexbox, background, border, radius, shadow, transform, clip. */
export const Box = "Box";
/** A paragraph of text. */
export const Text = "Text";
/** A styled run of text inside <Text>. */
export const Span = "Span";
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-js`
Expected:
- unit tests: `test result: ok. 13 passed`
- `tests/errors.rs`: `test result: ok. 7 passed`
- `tests/project.rs`: `test result: ok. 10 passed`

- [ ] **Step 5: Run everything CI checks**

Run: `cargo test --workspace && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings`
Expected: all tests pass, and there are no warnings.

- [ ] **Step 6: Commit**

```bash
git add crates/oxmotion-js/src/lib.rs \
        crates/oxmotion-js/src/builtins.rs \
        crates/oxmotion-js/tests/common/mod.rs \
        crates/oxmotion-js/tests/fixtures/basic/src/index.tsx \
        crates/oxmotion-js/tests/fixtures/basic/src/Intro.tsx \
        crates/oxmotion-js/tests/fixtures/basic/src/Badge.tsx \
        crates/oxmotion-js/tests/fixtures/basic/src/Card.tsx \
        crates/oxmotion-js/tests/fixtures/basic/src/theme.json \
        crates/oxmotion-js/tests/project.rs \
        crates/oxmotion-js/tests/snapshots/project__renders_frame_0_before_the_sequence_starts.snap \
        crates/oxmotion-js/tests/snapshots/project__intro_frame_45.snap \
        crates/oxmotion-js/tests/snapshots/project__intro_frame_104.snap \
        crates/oxmotion-js/tests/errors.rs \
        crates/oxmotion-js/src/loader.rs \
        crates/oxmotion-js/src/engine.rs \
        crates/oxmotion-js/js/element.ts \
        crates/oxmotion-js/js/jsx-runtime.ts \
        crates/oxmotion-js/js/jsx-dev-runtime.ts \
        crates/oxmotion-js/js/registry.ts \
        crates/oxmotion-js/js/expand.ts \
        crates/oxmotion-js/js/index.ts \
        Cargo.lock
git commit -m "feat(js): load projects in QuickJS and render element trees per frame"
```

---

### Task 6: Stack traces mapped to TSX, the time budget and the memory limit

This task turns raw QuickJS errors into errors that name TSX lines, and makes sure bad JS can't hang or exhaust a render.

- **`stack.rs`** parses QuickJS stack lines (`at Badge (src/Badge.tsx:5:12)`) and maps each position through the module's source map back to TSX. It skips built-in modules.
- **`LoadOptions`** gains `time_budget`, 10 s by default, and `memory_limit_bytes`, 512 MiB by default.
- **`Budget`** arms a deadline before any JS runs: loading, `render_frame` and `evaluate_module`. QuickJS's interrupt handler polls it.
- **`convert`** reports a `Timeout` if the deadline passed, and an `OutOfMemory` for QuickJS's `out of memory` exception.

Both limit tests stop on their own even without the limits: a 3-second busy loop, and about 100 MB of allocations. So the failing run can't hang.

`LoadOptions` gets new fields here, so the struct literal in `tests/project.rs` gets `..LoadOptions::default()`.

**Files:**
- Modify: `crates/oxmotion-js/src/lib.rs`
- Modify: `crates/oxmotion-js/src/engine.rs`
- Create: `crates/oxmotion-js/src/stack.rs`
- Modify: `crates/oxmotion-js/tests/project.rs`
- Modify: `crates/oxmotion-js/tests/errors.rs`
- Create: `crates/oxmotion-js/tests/limits.rs`

**Interfaces:**
- Consumes:
  - `ModuleRegistry::maps` and `pending_error` (Task 5)
  - `JsError::Timeout`, `OutOfMemory` and `StackFrame` (Task 3)
  - `builtins::is_builtin` (Task 4)
- Produces:
  - `pub struct LoadOptions { pub input_props: Option<serde_json::Value>, pub time_budget: Duration, pub memory_limit_bytes: usize }`, with a manual `Default` of `None`, 10 s and 512 MiB.
  - `stack::map_stack(registry: &ModuleRegistry, stack: &str) -> Vec<StackFrame>`, crate-private.
  - `JsError::Runtime { stack }` is filled in.
  - `JsError::Timeout` and `JsError::OutOfMemory` are returned by `load`, `render_frame` and `evaluate_module`.

- [ ] **Step 1: Write the failing tests**

Replace the whole of `crates/oxmotion-js/src/lib.rs` with:

```rust
//! Turns oxmotion TSX into element trees: oxc compiles each file once, and QuickJS
//! runs the components for every frame. JS only describes a frame; Rust draws it.

mod builtins;
mod engine;
mod error;
mod loader;
mod resolve;
mod stack;
mod transform;

pub use engine::{JsEngine, LoadOptions, QuickJsEngine};
pub use error::{JsError, StackFrame};
pub use transform::{Transformed, transform};
```

In `crates/oxmotion-js/tests/project.rs`, replace:

```rust
fn input_props_override_default_props() {
    let options = LoadOptions {
        input_props: Some(json!({ "title": "Overridden" })),
    };
    let mut engine = QuickJsEngine::load(&fixture("basic"), "src/index.tsx", options).unwrap();
    let output = engine.render_frame("Intro", 0).unwrap();
```

with:

```rust
fn input_props_override_default_props() {
    let options = LoadOptions {
        input_props: Some(json!({ "title": "Overridden" })),
        ..LoadOptions::default()
    };
    let mut engine = QuickJsEngine::load(&fixture("basic"), "src/index.tsx", options).unwrap();
    let output = engine.render_frame("Intro", 0).unwrap();
```

Append to the end of `crates/oxmotion-js/tests/errors.rs`:

```rust
#[test]
fn runtime_errors_show_frame_component_path_and_tsx_stack() {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        (
            "src/Main.tsx",
            r#"import { Fill, Sequence } from "oxmotion";
import { Badge } from "./Badge";
export const Main = () => (
  <Fill>
    <Sequence from={10}>
      <Badge />
    </Sequence>
  </Fill>
);
"#,
        ),
        (
            "src/Badge.tsx",
            r#"type Theme = { color: string };
const theme: Theme | undefined = undefined;
export function Badge() {
  return theme!.color;
}
"#,
        ),
    ]);
    let mut engine = load(dir.path()).unwrap();
    assert!(
        engine.render_frame("Main", 9).is_ok(),
        "the sequence hasn't started at frame 9"
    );
    let error = engine.render_frame("Main", 12).unwrap_err();
    let JsError::Runtime {
        frame,
        component_path,
        stack,
        ..
    } = &error
    else {
        panic!("expected a runtime error, got {error:?}");
    };
    assert_eq!(*frame, Some(12));
    assert_eq!(
        component_path,
        &["<Main>", "<Sequence from={10}>", "<Badge>"]
    );
    assert_eq!(stack[0].function, "Badge");
    assert_eq!(stack[0].location.file, "src/Badge.tsx");
    assert_eq!(stack[0].location.line, 4);
    insta::assert_snapshot!(error.to_string(), @r"
    frame 12 · <Main> › <Sequence from={10}> › <Badge>
    TypeError: cannot read property 'color' of undefined
        at Badge (src/Badge.tsx:4:10)
    ");
}
```

Create `crates/oxmotion-js/src/stack.rs`:

```rust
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
```

Create `crates/oxmotion-js/tests/limits.rs`:

```rust
//! Each engine stops JS that runs too long or allocates too much, so one bad frame
//! can't hang or exhaust a render. Both tests stop on their own if a limit is missing.

mod common;

use std::time::Duration;

use oxmotion_js::{JsEngine, JsError, LoadOptions, QuickJsEngine};

use common::{ENTRY, project};

#[test]
fn long_running_js_hits_the_time_budget() {
    // Busy for 3 s, far past the 200 ms budget.
    let main = "export const Main = () => { const end = Date.now() + 3000; while (Date.now() < end) {} return null; };\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let options = LoadOptions {
        time_budget: Duration::from_millis(200),
        ..LoadOptions::default()
    };
    let mut engine = QuickJsEngine::load(dir.path(), "src/index.tsx", options).unwrap();
    let error = engine.render_frame("Main", 3).unwrap_err();
    assert!(
        matches!(error, JsError::Timeout { frame: Some(3), .. }),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "frame 3: JS ran longer than 200 ms");
}

#[test]
fn large_allocations_hit_the_memory_limit() {
    // About 100 MB of arrays, far past the 32 MB limit.
    let main = "export const Main = () => { const all = []; for (let i = 0; i < 64; i++) all.push(new Array(100000).fill(1)); return null; };\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let options = LoadOptions {
        memory_limit_bytes: 32 * 1024 * 1024,
        ..LoadOptions::default()
    };
    let mut engine = QuickJsEngine::load(dir.path(), "src/index.tsx", options).unwrap();
    let error = engine.render_frame("Main", 0).unwrap_err();
    assert!(
        matches!(error, JsError::OutOfMemory { frame: Some(0), .. }),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "frame 0: JS exceeded the 32 MB memory limit"
    );
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-js --test errors`
Expected: FAIL. In `runtime_errors_show_frame_component_path_and_tsx_stack`, `index out of bounds: the len is 0 but the index is 0`, because the stack is still empty. `test result: FAILED. 7 passed; 1 failed`

Run: `cargo test -p oxmotion-js --test limits`
Expected: FAIL to compile, with `error[E0560]: struct LoadOptions has no field named time_budget`, and the same for `memory_limit_bytes`.

Run: `cargo test -p oxmotion-js --lib stack`
Expected: FAIL to compile, with `error[E0425]: cannot find function parse_line in this scope`.

- [ ] **Step 3: Implement stack mapping and the limits**

Replace the whole of `crates/oxmotion-js/src/engine.rs` with:

```rust
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use oxmotion_core::{CompositionInfo, FrameOutput};
use rquickjs::{
    CatchResultExt, CaughtError, Context, Ctx, Function, Module, Object, Persistent, Runtime, Value,
};

use crate::JsError;
use crate::loader::{ModuleRegistry, OxLoader, OxResolver, SharedRegistry};
use crate::stack::map_stack;

/// Runs a project's JS and returns one element tree per frame.
///
/// QuickJS is the only implementation today; the trait keeps the door open for V8.
pub trait JsEngine {
    /// The compositions registered in the entry file.
    fn compositions(&self) -> &[CompositionInfo];

    /// Runs the composition's component for `frame` and returns its element tree.
    fn render_frame(&mut self, composition_id: &str, frame: u32) -> Result<FrameOutput, JsError>;
}

#[derive(Debug, Clone)]
pub struct LoadOptions {
    /// Merged over each composition's `defaultProps` (the CLI's `--props`).
    pub input_props: Option<serde_json::Value>,
    /// How long the JS of one frame (or of loading the project) may run.
    pub time_budget: Duration,
    /// The most memory one engine's JS heap may use.
    pub memory_limit_bytes: usize,
}

impl Default for LoadOptions {
    fn default() -> Self {
        LoadOptions {
            input_props: None,
            time_budget: Duration::from_secs(10),
            memory_limit_bytes: 512 * 1024 * 1024,
        }
    }
}

/// A QuickJS runtime with a loaded project. It is not `Send`: create one inside
/// each thread that renders frames.
pub struct QuickJsEngine {
    context: Context,
    registry: SharedRegistry,
    budget: Budget,
    render: Persistent<Function<'static>>,
    compositions: Vec<CompositionInfo>,
    options: LoadOptions,
    // Declared last so the runtime outlives the context and function above.
    _runtime: Runtime,
}

/// Stops JS that runs past its deadline, through QuickJS's interrupt handler.
#[derive(Clone, Default)]
struct Budget {
    deadline: Rc<Cell<Option<Instant>>>,
    expired: Rc<Cell<bool>>,
}

impl Budget {
    fn handler(&self) -> Box<dyn FnMut() -> bool> {
        let budget = self.clone();
        Box::new(move || {
            let expired = budget.deadline.get().is_some_and(|d| Instant::now() > d);
            if expired {
                budget.expired.set(true);
            }
            expired
        })
    }

    fn arm(&self, limit: Duration) {
        self.expired.set(false);
        self.deadline.set(Some(Instant::now() + limit));
    }

    fn disarm(&self) {
        self.deadline.set(None);
    }
}

impl QuickJsEngine {
    /// Loads the project at `root`, starting from `entry` (a project-relative path such
    /// as `src/index.tsx`), and reads its compositions.
    pub fn load(root: &Path, entry: &str, options: LoadOptions) -> Result<Self, JsError> {
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(options.memory_limit_bytes);
        let registry = ModuleRegistry::new(root.to_path_buf());
        runtime.set_loader(OxResolver(registry.clone()), OxLoader(registry.clone()));
        let budget = Budget::default();
        runtime.set_interrupt_handler(Some(budget.handler()));
        let context = Context::full(&runtime)?;

        budget.arm(options.time_budget);
        let loaded = context.with(|ctx| -> Result<_, JsError> {
            let fail = |caught| convert(&registry, &budget, &options, caught, None);
            let entry_module = import(&ctx, entry).map_err(fail)?;
            let root_value: Value = entry_module.get("default")?;
            if root_value.is_undefined() {
                return Err(JsError::Runtime {
                    message: format!("{entry} must `export default` its <Composition> elements"),
                    frame: None,
                    component_path: Vec::new(),
                    stack: Vec::new(),
                });
            }
            let registry_module = import(&ctx, "oxmotion/internal/registry.ts").map_err(fail)?;
            let register: Function = registry_module.get("registerCompositions")?;
            let props_json = options.input_props.as_ref().map(|props| props.to_string());
            let json: String = register
                .call((root_value, props_json))
                .catch(&ctx)
                .map_err(fail)?;
            let compositions: Vec<CompositionInfo> = serde_json::from_str(&json)
                .map_err(|e| JsError::Internal(format!("invalid composition list: {e}")))?;
            let expand_module = import(&ctx, "oxmotion/internal/expand.ts").map_err(fail)?;
            let render: Function = expand_module.get("renderFrame")?;
            Ok((compositions, Persistent::save(&ctx, render)))
        });
        budget.disarm();
        let (compositions, render) = loaded?;
        Ok(QuickJsEngine {
            context,
            registry,
            budget,
            render,
            compositions,
            options,
            _runtime: runtime,
        })
    }

    /// Imports a project module and returns its default export as JSON. Used by tools
    /// and tests to evaluate helpers inside the engine.
    pub fn evaluate_module(&mut self, module_id: &str) -> Result<serde_json::Value, JsError> {
        self.budget.arm(self.options.time_budget);
        let result = self.context.with(|ctx| -> Result<String, JsError> {
            let fail = |caught| convert(&self.registry, &self.budget, &self.options, caught, None);
            let module = import(&ctx, module_id).map_err(fail)?;
            let value: Value = module.get("default")?;
            ctx.json_stringify(value)?
                .map(|s| s.to_string())
                .transpose()?
                .ok_or_else(|| JsError::Internal(format!("{module_id} has no JSON default export")))
        });
        self.budget.disarm();
        serde_json::from_str(&result?).map_err(|e| JsError::Internal(e.to_string()))
    }
}

impl JsEngine for QuickJsEngine {
    fn compositions(&self) -> &[CompositionInfo] {
        &self.compositions
    }

    fn render_frame(&mut self, composition_id: &str, frame: u32) -> Result<FrameOutput, JsError> {
        let (index, composition) = self
            .compositions
            .iter()
            .enumerate()
            .find(|(_, c)| c.id == composition_id)
            .ok_or_else(|| JsError::UnknownComposition {
                id: composition_id.to_string(),
                available: self.compositions.iter().map(|c| c.id.clone()).collect(),
            })?;
        if frame >= composition.duration_in_frames {
            return Err(JsError::FrameOutOfRange {
                id: composition.id.clone(),
                frame,
                duration: composition.duration_in_frames,
            });
        }
        self.budget.arm(self.options.time_budget);
        let result = self.context.with(|ctx| -> Result<String, JsError> {
            let render = self.render.clone().restore(&ctx)?;
            render
                .call((index as u32, frame))
                .catch(&ctx)
                .map_err(|caught| {
                    convert(
                        &self.registry,
                        &self.budget,
                        &self.options,
                        caught,
                        Some(frame),
                    )
                })
        });
        self.budget.disarm();
        serde_json::from_str(&result?)
            .map_err(|e| JsError::Internal(format!("invalid frame output: {e}")))
    }
}

/// Imports a module and waits for it (and any top-level await) to finish.
fn import<'js>(ctx: &Ctx<'js>, module_id: &str) -> Result<Object<'js>, CaughtError<'js>> {
    Module::import(ctx, module_id)
        .catch(ctx)?
        .finish::<Object>()
        .catch(ctx)
}

/// Turns whatever QuickJS threw into the most specific `JsError`.
fn convert(
    registry: &SharedRegistry,
    budget: &Budget,
    options: &LoadOptions,
    caught: CaughtError<'_>,
    frame: Option<u32>,
) -> JsError {
    if let Some(error) = registry.borrow_mut().pending_error.take() {
        return error;
    }
    if budget.expired.get() {
        return JsError::Timeout {
            frame,
            budget: options.time_budget,
        };
    }
    match caught {
        CaughtError::Exception(exception) => {
            let message = exception.message().unwrap_or_default();
            if message == "out of memory" {
                return JsError::OutOfMemory {
                    frame,
                    limit_bytes: options.memory_limit_bytes,
                };
            }
            let name: Option<String> = exception.get("name").ok();
            let component_path: Vec<String> = exception.get("__oxmotionPath").unwrap_or_default();
            let stack = exception
                .stack()
                .map(|stack| map_stack(&registry.borrow(), &stack))
                .unwrap_or_default();
            JsError::Runtime {
                message: match name {
                    Some(name) if !name.is_empty() => format!("{name}: {message}"),
                    _ => message,
                },
                frame,
                component_path,
                stack,
            }
        }
        CaughtError::Value(value) => JsError::Runtime {
            message: format!("a non-Error value was thrown: {value:?}"),
            frame,
            component_path: Vec::new(),
            stack: Vec::new(),
        },
        CaughtError::Error(error) => JsError::Internal(error.to_string()),
    }
}
```

Add at the top of `crates/oxmotion-js/src/stack.rs`, above the tests:

```rust
use oxmotion_core::SourceLocation;

use crate::StackFrame;
use crate::loader::ModuleRegistry;

/// Maps a QuickJS stack trace (`    at Badge (src/Badge.tsx:5:12)`, positions in the
/// compiled JS) back to positions in the user's source files. Frames inside the
/// built-in oxmotion modules and native functions are left out.
pub(crate) fn map_stack(registry: &ModuleRegistry, stack: &str) -> Vec<StackFrame> {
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
        .collect()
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
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-js`
Expected:
- unit tests: `14 passed`
- `errors`: `8 passed`
- `limits`: `2 passed`, in well under a second, because the budget stops the loop at 200 ms
- `project`: `10 passed`

- [ ] **Step 5: Run everything CI checks**

Run: `cargo test --workspace && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings`
Expected: all tests pass, and there are no warnings.

- [ ] **Step 6: Commit**

```bash
git add crates/oxmotion-js/src/lib.rs \
        crates/oxmotion-js/tests/project.rs \
        crates/oxmotion-js/tests/errors.rs \
        crates/oxmotion-js/src/engine.rs \
        crates/oxmotion-js/src/stack.rs \
        crates/oxmotion-js/tests/limits.rs \
        Cargo.lock
git commit -m "feat(js): map stack traces to TSX and enforce time and memory limits"
```

---

### Task 7: `interpolate`, `Easing` and `spring`, checked against Remotion

The helpers must return Remotion's numbers within 1e-6. The test doesn't trust hand-written expectations. It compares against values recorded from Remotion 4.0.549 itself:

- `generate.mjs` runs Remotion's `spring`, `measureSpring`, `interpolate` and `Easing` over 2,626 cases and writes `helpers.json`, which is committed.
- `tests/helpers.rs` runs the same cases inside QuickJS through `evaluate_module` and lists every case that differs.
- `easing-spec.js` parses the easing notation, such as `"inOut(bezier(0.33,1,0.68,1))"`, for both sides. `generate.mjs` imports it, and `tests/helpers.rs` embeds it into the check project, so the two sides can't read a case differently.

The fixture is the only place Node is needed. CI doesn't need it, because `helpers.json` is committed.

The behaviours below were found by comparing outputs, never by reading Remotion's source:

- spring is analytic. A damping ratio ζ ≥ 1 uses the critically damped curve.
- The order of operations is stretch to `durationInFrames`, then `reverse`, then `delay`.
- Past `durationInFrames`, spring returns exactly `to`.
- `measureSpring` scans frames until the motion stays within `threshold` (0.005 by default).
- `Easing.bounce` and `Easing.circle` clamp their input to [0, 1]. The other easings extrapolate.
- The bezier solver uses an 11-entry `Float32Array` table. It runs 4 Newton steps when the slope is ≥ 0.001, and binary subdivision otherwise.

**Files:**
- Modify: `crates/oxmotion-js/src/builtins.rs`
- Modify: `crates/oxmotion-js/js/index.ts`
- Create: `crates/oxmotion-js/js/interpolate.ts`
- Create: `crates/oxmotion-js/js/easing.ts`
- Create: `crates/oxmotion-js/js/spring.ts`
- Create: `crates/oxmotion-js/tests/fixtures/remotion/package.json`
- Create: `crates/oxmotion-js/tests/fixtures/remotion/easing-spec.js`
- Create: `crates/oxmotion-js/tests/fixtures/remotion/generate.mjs`
- Create: `crates/oxmotion-js/tests/helpers.rs`
- Create (generated): `crates/oxmotion-js/tests/fixtures/remotion/helpers.json`
- Create (generated): `crates/oxmotion-js/tests/fixtures/remotion/package-lock.json`

**Interfaces:**
- Consumes:
  - `QuickJsEngine::evaluate_module` (Task 5)
  - the `BUILTINS` table and `js/index.ts` (Task 5)
  - `tests/common` (Task 5)
- Produces, exported from `"oxmotion"`:
  - `interpolate(input, inputRange, outputRange, { easing?, extrapolateLeft?, extrapolateRight? })`. Extrapolation is `"extend"` (the default), `"clamp"` or `"identity"`.
  - `Easing`:
    - `linear`, `ease`, `quad`, `cubic`, `sin`, `circle`, `exp`, `bounce`
    - `poly(n)`, `elastic(bounciness = 1)`, `back(s = 1.70158)`, `bezier(x1, y1, x2, y2)`
    - `in(f)`, `out(f)`, `inOut(f)`
  - `spring({ frame, fps, config?: { mass, damping, stiffness, overshootClamping }, from = 0, to = 1, reverse, delay, durationInFrames, durationRestThreshold })`. The default config is mass 1, damping 10 and stiffness 100.
  - `measureSpring({ fps, config?, threshold = 0.005 })`, which returns the number of frames as an integer.

- [ ] **Step 1: Write the fixture generator and the failing tests**

Create `crates/oxmotion-js/tests/fixtures/remotion/package.json`:

```json
{
  "private": true,
  "description": "Generates helpers.json, Remotion's reference values for oxmotion's helper tests",
  "type": "module",
  "scripts": {
    "generate": "node generate.mjs > helpers.json"
  },
  "dependencies": {
    "react": "19.3.1",
    "react-dom": "19.3.1",
    "remotion": "4.0.549"
  }
}
```

Create `crates/oxmotion-js/tests/fixtures/remotion/easing-spec.js`:

```text
// The easing notation of helpers.json, shared by generate.mjs (Node, running Remotion)
// and tests/helpers.rs (QuickJS, running oxmotion), so both sides read a case the
// same way. Examples: "quad", "poly(4)", "inOut(bezier(0.33,1,0.68,1))".
// `Easing` is the Easing object of the library under test; null means no easing.
export function parseEasing(Easing, spec) {
  if (spec === null) return undefined;
  const [, name, inner] = /^(\w+)(?:\((.*)\))?$/.exec(spec);
  if (inner === undefined) return Easing[name];
  if (name === "in" || name === "out" || name === "inOut") return Easing[name](parseEasing(Easing, inner));
  return Easing[name](...inner.split(",").map(Number));
}
```

Create `crates/oxmotion-js/tests/fixtures/remotion/generate.mjs`:

```js
// Records reference values from Remotion's interpolate(), spring(), measureSpring() and
// Easing, so oxmotion's own implementations can be checked against them in
// tests/helpers.rs. oxmotion never copies Remotion's source; it compares outputs.
//
// Usage (from this folder):  npm install && node generate.mjs > helpers.json
import { createRequire } from "node:module";
import { Easing, interpolate, measureSpring, spring } from "remotion";
import { parseEasing } from "./easing-spec.js";

const { version } = createRequire(import.meta.url)("remotion/package.json");

const easing = (spec) => parseEasing(Easing, spec);

const configs = [
  {},
  { damping: 200 },
  { damping: 5 },
  { damping: 12 },
  { stiffness: 50 },
  { mass: 0.5, damping: 15, stiffness: 50 },
  { mass: 2, damping: 20, stiffness: 400 },
  { overshootClamping: true },
];
const variants = [
  {},
  { from: 10, to: -5 },
  { durationInFrames: 40 },
  { durationInFrames: 20, durationRestThreshold: 0.001 },
  { reverse: true },
  { reverse: true, durationInFrames: 30, delay: 7 },
  { delay: 4 },
];

const springCases = [];
for (const fps of [30, 60])
  for (const config of configs)
    for (const frame of [-3, 0, 1, 3, 8, 10.25, 21, 34, 55, 89])
      for (const variant of variants) {
        const args = { frame, fps, config, ...variant };
        springCases.push({ args, value: spring(args) });
      }

const measureCases = [];
for (const fps of [24, 30, 60])
  for (const config of configs)
    for (const threshold of [undefined, 0.001, 0.01]) {
      const args = { fps, config, threshold };
      measureCases.push({ args, value: measureSpring(args) });
    }

const easingNames = [
  "linear", "ease", "quad", "cubic", "poly(4)", "sin", "circle", "exp", "elastic(1)", "elastic(2.5)",
  "back(1.70158)", "bounce", "bezier(0.25,0.1,0.25,1)", "bezier(0.68,-0.55,0.27,1.55)",
  "out(cubic)", "inOut(quad)", "inOut(bezier(0.33,1,0.68,1))", "out(bounce)",
];
const easingCases = [];
for (const name of easingNames)
  for (const t of [-0.5, ...Array.from({ length: 21 }, (_, i) => i / 20), 1.5])
    easingCases.push({ name, t, value: easing(name)(t) });

const ranges = [
  [[0, 20], [0, 1]],
  [[0, 10, 30], [0, 100, 50]],
  [[-5, 5], [1, 1]],
  [[10, 20, 40, 41], [3, -7, 2, 9]],
];
const extrapolations = [
  ["extend", "extend"],
  ["clamp", "clamp"],
  ["identity", "identity"],
  ["clamp", "extend"],
  ["extend", "identity"],
];
const interpolateCases = [];
for (const [inputRange, outputRange] of ranges)
  for (const [extrapolateLeft, extrapolateRight] of extrapolations)
    for (const easingName of [null, "ease", "bounce"])
      for (let input = -20; input <= 60; input += 5) {
        const options = { extrapolateLeft, extrapolateRight };
        const value = interpolate(input, inputRange, outputRange, { ...options, easing: easing(easingName) });
        interpolateCases.push({ input, inputRange, outputRange, options, easing: easingName, value });
      }

// One case per line keeps diffs readable when the fixture is regenerated.
const group = (cases) => "[\n" + cases.map((c) => "  " + JSON.stringify(c)).join(",\n") + "\n]";
process.stdout.write(
  `{\n"remotion": ${JSON.stringify(version)},\n` +
    `"spring": ${group(springCases)},\n` +
    `"measureSpring": ${group(measureCases)},\n` +
    `"easing": ${group(easingCases)},\n` +
    `"interpolate": ${group(interpolateCases)}\n}\n`,
);
```

Create `crates/oxmotion-js/tests/helpers.rs`:

```rust
//! interpolate(), spring(), measureSpring() and Easing must return what Remotion returns.
//! tests/fixtures/remotion/helpers.json holds Remotion's outputs (see generate.mjs there);
//! a check module runs the same cases inside QuickJS and the results are compared here.

mod common;

use common::{ENTRY, load, project};
use serde_json::{Value, json};

const REFERENCE: &str = include_str!("fixtures/remotion/helpers.json");
const EASING_SPEC: &str = include_str!("fixtures/remotion/easing-spec.js");

/// Runs every reference case through oxmotion's helpers, reading easings with the same
/// parser generate.mjs uses.
const CHECK: &str = r#"import { Easing, interpolate, measureSpring, spring } from "oxmotion";
import cases from "./cases.json";
import { parseEasing } from "./easing-spec.js";

const easing = (spec: string | null) => parseEasing(Easing, spec);

export default {
  spring: cases.spring.map((c: any) => spring(c.args)),
  measureSpring: cases.measureSpring.map((c: any) => measureSpring(c.args)),
  easing: cases.easing.map((c: any) => easing(c.name)(c.t)),
  interpolate: cases.interpolate.map((c: any) =>
    interpolate(c.input, c.inputRange, c.outputRange, { ...c.options, easing: easing(c.easing) }),
  ),
};
"#;

/// Evaluates `source` as `src/check.ts` in a project that also holds the reference
/// cases and the easing parser.
fn evaluate(source: &str) -> Value {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        ("src/Main.tsx", "export const Main = () => null;\n"),
        ("src/cases.json", REFERENCE),
        ("src/easing-spec.js", EASING_SPEC),
        ("src/check.ts", source),
    ]);
    load(dir.path())
        .unwrap()
        .evaluate_module("src/check.ts")
        .unwrap()
}

/// Compares one group of cases ("spring", "easing", ...) and lists every case that differs.
fn assert_matches_remotion(group: &str) {
    let reference: Value = serde_json::from_str(REFERENCE).unwrap();
    let cases = reference[group].as_array().unwrap();
    let actual = evaluate(CHECK);
    let values = actual[group].as_array().unwrap();
    assert_eq!(values.len(), cases.len());

    let mut failures = Vec::new();
    for (case, value) in cases.iter().zip(values) {
        let expected = case["value"].as_f64().unwrap();
        // NaN and infinities become null in JSON, so they fail here too.
        let close = value.as_f64().is_some_and(|v| (v - expected).abs() <= 1e-6);
        if !close {
            let mut inputs = case.clone();
            inputs.as_object_mut().unwrap().remove("value");
            failures.push(format!("{inputs}: Remotion {expected}, oxmotion {value}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} {group} cases differ from Remotion {}:\n{}",
        failures.len(),
        cases.len(),
        reference["remotion"],
        failures.join("\n")
    );
}

#[test]
fn measure_spring_matches_the_documented_example() {
    let source = r#"import { measureSpring } from "oxmotion";
export default measureSpring({ fps: 30, config: { damping: 200 } });
"#;
    assert_eq!(evaluate(source), json!(23));
}

#[test]
fn spring_matches_remotion() {
    assert_matches_remotion("spring");
}

#[test]
fn measure_spring_matches_remotion() {
    assert_matches_remotion("measureSpring");
}

#[test]
fn easing_matches_remotion() {
    assert_matches_remotion("easing");
}

#[test]
fn interpolate_matches_remotion() {
    assert_matches_remotion("interpolate");
}
```

- [ ] **Step 2: Record Remotion's values**

Run:

```bash
cd crates/oxmotion-js/tests/fixtures/remotion
npm install
npm run generate
node -e "const j = require('./helpers.json'); console.log(j.remotion, j.spring.length, j.measureSpring.length, j.easing.length, j.interpolate.length)"
cd ../../../../..
```

Expected:
- `npm install` adds 4 packages.
- `helpers.json` is about 310 KB, with one case per line.
- The `node -e` line prints `4.0.549 1120 72 414 1020`.

The file includes the documented example `measureSpring({ fps: 30, config: { damping: 200 } })`, whose value is `23`.

- [ ] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-js --test helpers`
Expected: FAIL, 5 failed, with `SyntaxError: Could not find export 'measureSpring' in module 'oxmotion'`.

- [ ] **Step 4: Implement the helpers**

In `crates/oxmotion-js/src/builtins.rs`, replace:

```rust
        "oxmotion/internal/expand.ts",
        include_str!("../js/expand.ts"),
    ),
];

/// Whether `module_id` names a built-in module.
```

with:

```rust
        "oxmotion/internal/expand.ts",
        include_str!("../js/expand.ts"),
    ),
    (
        "oxmotion/internal/interpolate.ts",
        include_str!("../js/interpolate.ts"),
    ),
    (
        "oxmotion/internal/easing.ts",
        include_str!("../js/easing.ts"),
    ),
    (
        "oxmotion/internal/spring.ts",
        include_str!("../js/spring.ts"),
    ),
];

/// Whether `module_id` names a built-in module.
```

Append to the end of `crates/oxmotion-js/js/index.ts`:

```ts
// Animation helpers. They return the same numbers as Remotion's.
export { interpolate } from "./interpolate.ts";
export { Easing } from "./easing.ts";
export { spring, measureSpring } from "./spring.ts";
```

Create `crates/oxmotion-js/js/interpolate.ts`:

```ts
import type { EasingFn } from "./easing.ts";

export type ExtrapolateType = "extend" | "clamp" | "identity";
export type InterpolateOptions = {
  easing?: EasingFn;
  extrapolateLeft?: ExtrapolateType;
  extrapolateRight?: ExtrapolateType;
};

function checkRange(name: string, range: readonly number[]): void {
  if (!Array.isArray(range) || range.length < 2) {
    throw new Error(`interpolate: ${name} must have at least 2 values`);
  }
  for (const v of range) {
    if (typeof v !== "number" || !Number.isFinite(v)) {
      throw new Error(`interpolate: ${name} must contain only finite numbers, got ${String(v)}`);
    }
  }
}

export function interpolate(
  input: number,
  inputRange: readonly number[],
  outputRange: readonly number[],
  options: InterpolateOptions = {},
): number {
  if (typeof input !== "number") throw new Error(`interpolate: input must be a number, got ${typeof input}`);
  checkRange("inputRange", inputRange);
  checkRange("outputRange", outputRange);
  if (inputRange.length !== outputRange.length) {
    throw new Error(`interpolate: inputRange (${inputRange.length} values) and outputRange (${outputRange.length} values) must have the same length`);
  }
  for (let i = 1; i < inputRange.length; i++) {
    if (!(inputRange[i] > inputRange[i - 1])) {
      throw new Error(`interpolate: inputRange must be strictly increasing, got [${inputRange.join(", ")}]`);
    }
  }
  const easing = options.easing ?? ((t: number) => t);
  const left = options.extrapolateLeft ?? "extend";
  const right = options.extrapolateRight ?? "extend";

  // Segment i covers [inputRange[i], inputRange[i + 1]]; inputs outside use the first/last segment.
  let i = 1;
  for (; i < inputRange.length - 1; i++) if (inputRange[i] >= input) break;
  i -= 1;
  const inMin = inputRange[i], inMax = inputRange[i + 1];
  const outMin = outputRange[i], outMax = outputRange[i + 1];

  let x = input;
  if (x < inMin) {
    if (left === "identity") return x;
    if (left === "clamp") x = inMin;
  }
  if (x > inMax) {
    if (right === "identity") return x;
    if (right === "clamp") x = inMax;
  }
  if (outMin === outMax) return outMin;
  const progress = easing((x - inMin) / (inMax - inMin));
  return outMin + progress * (outMax - outMin);
}
```

Create `crates/oxmotion-js/js/easing.ts`:

```ts
export type EasingFn = (t: number) => number;

const clamp01 = (t: number) => (t < 0 ? 0 : t > 1 ? 1 : t);

// Cubic bezier easing. The solver follows gre/bezier-easing (MIT): an 11-entry
// Float32Array sample table, then Newton-Raphson or binary subdivision.
// Inputs outside [0, 1] clamp to 0 and 1.
function bezier(x1: number, y1: number, x2: number, y2: number): EasingFn {
  if (!(x1 >= 0 && x1 <= 1 && x2 >= 0 && x2 <= 1)) {
    throw new Error(`Easing.bezier: x1 and x2 must be in [0, 1], got ${x1} and ${x2}`);
  }
  if (x1 === y1 && x2 === y2) return (t) => t;
  const a = (p1: number, p2: number) => 1 - 3 * p2 + 3 * p1;
  const b = (p1: number, p2: number) => 3 * p2 - 6 * p1;
  const c = (p1: number) => 3 * p1;
  const calc = (t: number, p1: number, p2: number) => ((a(p1, p2) * t + b(p1, p2)) * t + c(p1)) * t;
  const slope = (t: number, p1: number, p2: number) => 3 * a(p1, p2) * t * t + 2 * b(p1, p2) * t + c(p1);
  const SIZE = 11;
  const STEP = 1 / (SIZE - 1);
  const samples = new Float32Array(SIZE);
  for (let i = 0; i < SIZE; i++) samples[i] = calc(i * STEP, x1, x2);
  const tForX = (x: number): number => {
    let start = 0;
    let cur = 1;
    for (; cur !== SIZE - 1 && samples[cur] <= x; ++cur) start += STEP;
    --cur;
    const dist = (x - samples[cur]) / (samples[cur + 1] - samples[cur]);
    let t = start + dist * STEP;
    const initialSlope = slope(t, x1, x2);
    if (initialSlope >= 0.001) {
      for (let i = 0; i < 4; i++) {
        const s = slope(t, x1, x2);
        if (s === 0) return t;
        t -= (calc(t, x1, x2) - x) / s;
      }
      return t;
    }
    if (initialSlope === 0) return t;
    let lo = start;
    let hi = start + STEP;
    let curT = 0;
    let curX = 0;
    let i = 0;
    do {
      curT = lo + (hi - lo) / 2;
      curX = calc(curT, x1, x2) - x;
      if (curX > 0) hi = curT;
      else lo = curT;
    } while (Math.abs(curX) > 1e-7 && ++i < 10);
    return curT;
  };
  return (x) => (x <= 0 ? 0 : x >= 1 ? 1 : calc(tForX(x), y1, y2));
}

// Curve formulas follow React Native's Easing module (MIT). `circle` and `bounce`
// clamp their input to [0, 1]; the other curves extrapolate.
export const Easing = {
  linear: (t: number) => t,
  ease: bezier(0.42, 0, 1, 1),
  quad: (t: number) => t * t,
  cubic: (t: number) => t * t * t,
  poly: (n: number): EasingFn => (t) => Math.pow(t, n),
  sin: (t: number) => 1 - Math.cos((t * Math.PI) / 2),
  circle: (t: number) => {
    const u = clamp01(t);
    return 1 - Math.sqrt(1 - u * u);
  },
  exp: (t: number) => Math.pow(2, 10 * (t - 1)),
  elastic: (bounciness = 1): EasingFn => {
    const p = bounciness * Math.PI;
    return (t) => 1 - Math.pow(Math.cos((t * Math.PI) / 2), 3) * Math.cos(t * p);
  },
  back: (s = 1.70158): EasingFn => (t) => t * t * ((s + 1) * t - s),
  bounce: (t: number): number => {
    const u = clamp01(t);
    if (u < 1 / 2.75) return 7.5625 * u * u;
    if (u < 2 / 2.75) {
      const v = u - 1.5 / 2.75;
      return 7.5625 * v * v + 0.75;
    }
    if (u < 2.5 / 2.75) {
      const v = u - 2.25 / 2.75;
      return 7.5625 * v * v + 0.9375;
    }
    const v = u - 2.625 / 2.75;
    return 7.5625 * v * v + 0.984375;
  },
  bezier,
  in: (e: EasingFn): EasingFn => e,
  out: (e: EasingFn): EasingFn => (t) => 1 - e(1 - t),
  inOut: (e: EasingFn): EasingFn => (t) => (t < 0.5 ? e(t * 2) / 2 : 1 - e((1 - t) * 2) / 2),
};
```

Create `crates/oxmotion-js/js/spring.ts`:

```ts
// spring() and measureSpring(): a damped spring solved in closed form. The results
// match Remotion's functions of the same name (see tests/fixtures/remotion).

export type SpringConfig = { mass: number; damping: number; stiffness: number; overshootClamping: boolean };

const DEFAULT_CONFIG: SpringConfig = { mass: 1, damping: 10, stiffness: 100, overshootClamping: false };

/**
 * Position of a spring released at rest from 0 and pulled towards 1, after `t` seconds:
 * the solution of m·x'' + d·x' + k·(x − 1) = 0 with x(0) = 0 and x'(0) = 0.
 * Springs with a damping ratio of 1 or more all follow the critically damped curve.
 */
function progress(t: number, c: SpringConfig): number {
  if (t <= 0) return 0;
  const w0 = Math.sqrt(c.stiffness / c.mass);
  const zeta = c.damping / (2 * Math.sqrt(c.stiffness * c.mass));
  if (zeta < 1) {
    const wd = w0 * Math.sqrt(1 - zeta * zeta);
    return 1 - Math.exp(-zeta * w0 * t) * (Math.cos(wd * t) + ((zeta * w0) / wd) * Math.sin(wd * t));
  }
  return 1 - Math.exp(-w0 * t) * (1 + w0 * t);
}

export type MeasureSpringOptions = { fps: number; config?: Partial<SpringConfig>; threshold?: number };

/** How many frames the spring needs until it stays within `threshold` of its target. */
export function measureSpring({ fps, config, threshold = 0.005 }: MeasureSpringOptions): number {
  if (!(fps > 0)) throw new Error(`measureSpring: fps must be a positive number, got ${fps}`);
  const c = { ...DEFAULT_CONFIG, ...config };
  const w0 = Math.sqrt(c.stiffness / c.mass);
  const zeta = c.damping / (2 * Math.sqrt(c.stiffness * c.mass));
  let lastOutside = 0;
  for (let frame = 0; frame <= 100_000; frame++) {
    const t = frame / fps;
    const offset = Math.abs(progress(t, c) - 1);
    if (offset > threshold) lastOutside = frame;
    // The largest offset the spring can still reach from this frame on.
    const reach = zeta < 1 ? Math.exp(-zeta * w0 * t) / Math.sqrt(1 - zeta * zeta) : offset;
    if (reach < threshold && frame > lastOutside) break;
  }
  return lastOutside + 1;
}

export type SpringOptions = {
  frame: number;
  fps: number;
  config?: Partial<SpringConfig>;
  from?: number;
  to?: number;
  reverse?: boolean;
  delay?: number;
  durationInFrames?: number;
  durationRestThreshold?: number;
};

export function spring({
  frame,
  fps,
  config,
  from = 0,
  to = 1,
  reverse = false,
  delay = 0,
  durationInFrames,
  durationRestThreshold,
}: SpringOptions): number {
  if (typeof frame !== "number") throw new Error(`spring: frame must be a number, got ${typeof frame}`);
  if (!(fps > 0)) throw new Error(`spring: fps must be a positive number, got ${fps}`);
  const c = { ...DEFAULT_CONFIG, ...config };
  // The curve is stretched, then reversed, then delayed, so the frame number is
  // mapped back through those steps in the opposite order.
  let f = frame - delay;
  const natural =
    durationInFrames !== undefined || reverse
      ? measureSpring({ fps, config: c, threshold: durationRestThreshold })
      : 0;
  if (reverse) f = (durationInFrames ?? natural) - f;
  // A stretched spring that is past its duration rests exactly on `to`.
  if (durationInFrames !== undefined && f > durationInFrames) return to;
  if (durationInFrames !== undefined) f = (f * natural) / durationInFrames;
  const value = from + (to - from) * progress(f / fps, c);
  if (!c.overshootClamping) return value;
  return to >= from ? Math.min(value, to) : Math.max(value, to);
}
```

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-js --test helpers`
Expected: `test result: ok. 5 passed`

When a case differs, the failure lists every differing case on its own line, for example `{"name":"circle","t":1.5}: Remotion 1, oxmotion null`. A NaN shows up as `null`.

- [ ] **Step 6: Run everything CI checks**

Run: `cargo test --workspace && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings`
Expected: all tests pass, and there are no warnings.

- [ ] **Step 7: Commit**

`node_modules/` is git-ignored. `package-lock.json` and `helpers.json` are committed, so the reference values can be regenerated exactly.

```bash
git add crates/oxmotion-js/src/builtins.rs \
        crates/oxmotion-js/js/index.ts \
        crates/oxmotion-js/tests/fixtures/remotion/package.json \
        crates/oxmotion-js/tests/fixtures/remotion/easing-spec.js \
        crates/oxmotion-js/tests/fixtures/remotion/generate.mjs \
        crates/oxmotion-js/tests/helpers.rs \
        crates/oxmotion-js/tests/fixtures/remotion/helpers.json \
        crates/oxmotion-js/tests/fixtures/remotion/package-lock.json \
        crates/oxmotion-js/js/interpolate.ts \
        crates/oxmotion-js/js/easing.ts \
        crates/oxmotion-js/js/spring.ts \
        Cargo.lock
git commit -m "feat(js): add interpolate, Easing and spring matching Remotion"
```

---

### Task 8: Seeded `Math.random` and determinism across threads

Workers render frames in any order, each with its own runtime, so a frame must not depend on which engine renders it (spec 3.5).

- `installRandom(frame, ...)` replaces `Math.random` with mulberry32, seeded from the frame number, before every frame.
- Code that runs while the project loads gets seed 0.
- The first call during a frame adds this warning, once per engine: "Math.random() is seeded from the frame number, so it returns the same values for the same frame on every render". It doesn't suggest `random(seed)` yet, because that helper arrives in milestone 3.

**Files:**
- Modify: `crates/oxmotion-js/src/builtins.rs`
- Modify: `crates/oxmotion-js/js/expand.ts`
- Create: `crates/oxmotion-js/js/random.ts`
- Create: `crates/oxmotion-js/tests/purity.rs`

**Interfaces:**
- Consumes: `renderFrame` and its `warnings` list (Task 5); the `BUILTINS` table.
- Produces:
  - `oxmotion/internal/random.ts`, which exports `installRandom(frame: number, onFirstUse: () => void): void`.
  - `Math.random` is deterministic for each frame, on every engine and thread.

- [ ] **Step 1: Write the failing tests**

`engines_on_different_threads_render_identical_frames` already passes at this point, because the fixture doesn't use `Math.random`. It guards the one-engine-per-thread design that plan 1c's workers rely on.

Create `crates/oxmotion-js/tests/purity.rs`:

```rust
//! A frame is a pure function of (composition, frame, props): the same inputs give the
//! same tree on every engine, every thread and every render.

mod common;

use common::{ENTRY, fixture, load, project};
use oxmotion_core::FrameOutput;
use oxmotion_js::{JsEngine, LoadOptions, QuickJsEngine};

const RANDOM_TEXT: &str = r#"import { Text } from "oxmotion";
export const Main = () => <Text>{Math.random()}</Text>;
"#;

/// The text a frame of the RANDOM_TEXT project renders.
fn random_text(engine: &mut QuickJsEngine, frame: u32) -> String {
    let output = engine.render_frame("Main", frame).unwrap();
    output.tree.nodes[1].text.clone().unwrap()
}

#[test]
fn math_random_is_seeded_from_the_frame_number() {
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", RANDOM_TEXT)]);
    let mut first = load(dir.path()).unwrap();
    let mut second = load(dir.path()).unwrap();

    let frame_5 = random_text(&mut first, 5);
    assert_ne!(random_text(&mut first, 6), frame_5);
    assert_eq!(
        random_text(&mut first, 5),
        frame_5,
        "rendering a frame again"
    );
    assert_eq!(random_text(&mut second, 5), frame_5, "another engine");
}

#[test]
fn math_random_shows_its_hint_once() {
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", RANDOM_TEXT)]);
    let mut engine = load(dir.path()).unwrap();
    let hint = "Math.random() is seeded from the frame number, so it returns the same values for the same frame on every render";

    let first = engine.render_frame("Main", 0).unwrap();
    assert_eq!(first.warnings.len(), 1);
    assert_eq!(first.warnings[0].message, hint);
    assert!(engine.render_frame("Main", 1).unwrap().warnings.is_empty());
}

#[test]
fn math_random_while_loading_is_deterministic_and_silent() {
    let main = r#"import { Text } from "oxmotion";
const seed = Math.random();
export const Main = () => <Text>{seed}</Text>;
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let mut first = load(dir.path()).unwrap();
    let mut second = load(dir.path()).unwrap();

    let output = first.render_frame("Main", 0).unwrap();
    assert!(output.warnings.is_empty(), "{:?}", output.warnings);
    assert_eq!(random_text(&mut first, 3), random_text(&mut second, 3));
}

#[test]
fn engines_on_different_threads_render_identical_frames() {
    let render_all = || -> Vec<FrameOutput> {
        let options = LoadOptions::default();
        let mut engine = QuickJsEngine::load(&fixture("basic"), "src/index.tsx", options).unwrap();
        (0..150)
            .map(|frame| engine.render_frame("Intro", frame).unwrap())
            .collect()
    };
    let here = render_all();
    let threads: Vec<_> = (0..2).map(|_| std::thread::spawn(render_all)).collect();
    for thread in threads {
        assert_eq!(thread.join().unwrap(), here);
    }
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-js --test purity`
Expected: `test result: FAILED. 1 passed; 3 failed`, with these failures:
- `math_random_is_seeded_from_the_frame_number`: `assertion left == right failed: rendering a frame again`
- `math_random_shows_its_hint_once`: `left: 0, right: 1`
- `math_random_while_loading_is_deterministic_and_silent`

- [ ] **Step 3: Implement the seeded generator**

In `crates/oxmotion-js/src/builtins.rs`, replace:

```rust
        "oxmotion/internal/expand.ts",
        include_str!("../js/expand.ts"),
    ),
    (
        "oxmotion/internal/interpolate.ts",
        include_str!("../js/interpolate.ts"),
```

with:

```rust
        "oxmotion/internal/expand.ts",
        include_str!("../js/expand.ts"),
    ),
    (
        "oxmotion/internal/random.ts",
        include_str!("../js/random.ts"),
    ),
    (
        "oxmotion/internal/interpolate.ts",
        include_str!("../js/interpolate.ts"),
```

In `crates/oxmotion-js/js/expand.ts`, replace:

```ts
  type Source,
} from "./element.ts";
import { Composition, getComposition, type Registered } from "./registry.ts";

type Location = { file: string; line: number; column: number };
type Node = {
```

with:

```ts
  type Source,
} from "./element.ts";
import { Composition, getComposition, type Registered } from "./registry.ts";
import { installRandom } from "./random.ts";

type Location = { file: string; line: number; column: number };
type Node = {
```

Then replace:

```ts
  const composition = getComposition(compositionIndex);
  const s: FrameState = { frames: [frame], composition, nodes: [], warnings: [], path: [] };
  current = s;
  try {
    expand(createElement(composition.component, composition.props, null, null), null, "root", null);
    return JSON.stringify({ nodes: s.nodes, warnings: s.warnings });
```

with:

```ts
  const composition = getComposition(compositionIndex);
  const s: FrameState = { frames: [frame], composition, nodes: [], warnings: [], path: [] };
  current = s;
  installRandom(frame, () =>
    s.warnings.push({
      message: "Math.random() is seeded from the frame number, so it returns the same values for the same frame on every render",
    }),
  );
  try {
    expand(createElement(composition.component, composition.props, null, null), null, "root", null);
    return JSON.stringify({ nodes: s.nodes, warnings: s.warnings });
```

Create `crates/oxmotion-js/js/random.ts`:

```ts
// Math.random() is replaced by a generator seeded from the frame number, so every
// worker and every render produces the same values for the same frame.

let hintShown = false;

/** mulberry32: a small, fast, deterministic generator returning numbers in [0, 1). */
function generator(seed: number): () => number {
  let state = (Math.imul(seed >>> 0, 0x9e3779b1) ^ 0x85ebca6b) >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Seeds Math.random for `frame`. `onFirstUse` runs the first time a frame calls it. */
export function installRandom(frame: number, onFirstUse: () => void): void {
  const next = generator(frame);
  Math.random = () => {
    if (!hintShown) {
      hintShown = true;
      onFirstUse();
    }
    return next();
  };
}

// Module code that runs before the first frame gets a deterministic generator too.
Math.random = generator(0);
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-js --test purity`
Expected: `test result: ok. 4 passed`

- [ ] **Step 5: Run everything CI checks**

Run: `cargo test --workspace && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings`
Expected: 50 tests pass in total (core 7; js unit 14; errors 8; helpers 5; limits 2; project 10; purity 4), and there are no warnings.

- [ ] **Step 6: Commit**

```bash
git add crates/oxmotion-js/src/builtins.rs \
        crates/oxmotion-js/js/expand.ts \
        crates/oxmotion-js/tests/purity.rs \
        crates/oxmotion-js/js/random.ts \
        Cargo.lock
git commit -m "feat(js): seed Math.random from the frame number"
```

---

## Done when

- [ ] `cargo test --workspace` passes 50 tests on Windows, and on ubuntu and macos in CI.
- [ ] `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` are clean.
- [ ] `QuickJsEngine::load(&fixture("basic"), "src/index.tsx", LoadOptions::default())` lists `Intro` and `Card`, and frame 45 of `Intro` prints the tree shown in "How the pieces fit".
- [ ] The commits are local. Pushing to GitHub waits for the maintainer's go-ahead.

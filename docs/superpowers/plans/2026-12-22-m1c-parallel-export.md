# oxmotion M1c: Parallel Export and `oxmotion render` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Export a TSX composition as an H.264 MP4 with `oxmotion render <composition>`, rendering frames on many threads. Text also gets a built-in default font, and a warning when a character comes from a font nobody named.

**Architecture:** `Project` loads a project once and gives each worker thread its own `FrameRenderer`, with shared fonts. A `Window` hands out frame numbers and puts the finished frames back in order, and never lets more than 2 × workers frames wait in memory. The new crate `oxmotion-encode` starts the FFmpeg program and writes the frames to its stdin. The video is in `<output>.part` until it is complete.

**Tech Stack:**

- Rust 1.99.1 (edition 2024), with the crates of plan 1b
- skrifa 0.50, to read a font's name (parley and vello already use it)
- ctrlc 3.5, for Ctrl+C
- FFmpeg 6 or newer, as a separate program, developed against 9.0.1

**Spec:** `docs/superpowers/specs/2026-12-10-oxmotion-design.md`, sections 3.5, 5, 7.1, 7.3, 9, 11, 12, 13.1, 13.4 and 13.5.

This is plan 1c of milestone 1. Plans 1a and 1b are on `main`. Plans 1d (GPU) and 1e (benchmark) follow.

## How the pieces fit

```
oxmotion render Intro --concurrency 8
  ├─ Ffmpeg::find ──▶ version 6 or newer, or exit code 2                      (oxmotion-encode)
  ├─ Project::load ──▶ compositions, warnings, FontLibrary                     (oxmotion-render)
  └─ Project::render_video
       ├─ VideoEncoder::start ──▶ ffmpeg … out/Intro.mp4.part
       ├─ Project::render_frames
       │    8 threads:  Window::claim ─▶ FrameRenderer::render ─▶ Window::put
       │                    0,1,2,3…          finish as 2,0,3,1…
       │    this thread: Window::take ─▶ 0,1,2,3… ─▶ VideoEncoder::write
       └─ VideoEncoder::finish ──▶ renamed to out/Intro.mp4
```

## Decisions this plan makes

| Topic | Decision | Why |
|---|---|---|
| Default font | **Inter**, a variable font, is part of the program (0.9 MB). The maintainer decided on 2026-12-22 to include a font. | The spec's examples already use it, and it covers Latin, Greek and Cyrillic. A registered font wins over an installed one of the same name, so the result is the same everywhere. |
| Characters from other fonts | A warning that names the characters, the named fonts and the font that draws them. Decided by the maintainer on 2026-12-22. | Another machine may draw them differently. Adding the font to `fontFamily` turns the warning off. |
| `Math.random()` | Its message is a *hint*: shown once, and ignored by `--strict`. It comes with every frame that calls it. | Its replacement `random(seed)` comes in milestone 3. With one hint per engine, a frame's output depended on what the same worker rendered before. |
| Counting warnings | Warnings of the same property and place count as one, whatever value they quote. | An animated bad value gave 90 different lines for 90 frames. |
| Colours | Converted to BT.709 and tagged so. | FFmpeg's default is an untagged BT.601. Players assume BT.709 for HD and showed pure green as (0, 215, 0). |
| Order of errors | The first failing frame *in the video's order* is reported. | The message is the same on every run, whichever thread fails first. |
| Reusing frame buffers | Not done. | It wouldn't help: on a 16-thread PC, drawing reached 319 frames per second and the encoder 174. |
| Ctrl+C | Exit code 130. FFmpeg is stopped, `.part` is deleted and an older video stays. | 130 is what shells expect. |
| Tests with FFmpeg | `#[ignore = "needs FFmpeg"]`, and the `e2e` job in CI runs them. | A plain `cargo test` works without FFmpeg. |

**Known limits**

- There is no sound yet (milestone 3).
- Cancelling waits until each thread has finished its current frame.
- Warnings that JS collected in a frame are lost if that frame's JS throws. Warnings about characters are lost if the same frame fails before it is painted. Warnings about styles aren't.
- The caps of the rasterizer (very large blurs, very far shadows) are still silent. Plan 1d changes the `Rasterizer` trait anyway.
- Each render thread reads the source itself. If a file is saved in the first milliseconds of a render, part of the video can show the new version.
- Closing the terminal ends a render without cleaning up, so its `.part` file stays. A failed or cancelled render can leave an empty `out/` folder.
- If another program locks the old video *during* a render, the finished video can't replace it and is deleted.
- An emoji that is also a plain character, such as ❤️ or ☀️, is drawn by Inter in the text's colour, without a warning.
- Thai, Lao, Khmer and Burmese text doesn't wrap, because parley's dictionaries for these scripts are off.

## Changes made while executing this plan

The reviews found problems in this plan's code, and the fixes are on `main`. The code blocks and test counts of the tasks below are the starting point, not the final code. Don't apply them again. What changed:

| Task | Change | Tests afterwards |
|---|---|---|
| 1 | Error messages, `defaultProps`, `loadFont` options and property names survive half an emoji too. | 279 |
| 2 | A project's own font named "Inter" replaces the built-in one. The README names Inter's licence. | 286 |
| 3 | The warning names a font as `fontFamily` finds it: "Segoe UI", not "Segoe UI Semibold". The `fontFamily` list is part of a warning's group. | 293 |
| 4 | FFmpeg gets the output as `file:…`, so `-a.mp4` and `take:2.mp4` work. A folder, a locked or read-only old video, and a colon in a Windows file name are refused before the first frame. | 309 |
| 5 | There are never more threads than frames in the window. A thread that can't start is an error, not a panic. | 319 |
| 6 | A render can be cancelled while FFmpeg finishes the video. On Unix, `signal-hook` replaces ctrlc: it handles Ctrl+C and SIGTERM, and `nohup` keeps working. `render_video` returns the number of frames. | 333 |
| 7 | The README lists what works today. The spec's sections 3.1, 5, 7, 11, 12 and 13.3 match the code. | 333 |
| Final review | The video goes to `<output>.<process id>.part`, with a counter if that file exists, because two renders to one output gave a broken video and exit code 0. A closed stderr doesn't fail a render. Warnings print Hindi and joined emoji as they are, and no longer claim that no installed font has a character. | 339 |

The counts are for Windows and include the 18 tests that need FFmpeg. Linux and macOS have two more of those, for signals, and lack the few that are about Windows.

## File map

```
crates/oxmotion-js/js/expand.ts        text is always valid Unicode; Math.random's message is a hint
crates/oxmotion-core/src/tree.rs       Warning gets `group` and `hint`
crates/oxmotion-scene/
  assets/Inter.ttf, Inter-OFL.txt      the default font and its licence
  src/fonts.rs                         registers Inter; FontLibrary::contains
  src/text.rs                          optical sizes; missing and borrowed characters
  src/scene.rs                         build() adds warnings to a list, also when it fails
crates/oxmotion-encode/src/
  ffmpeg.rs                            Ffmpeg::find: program and version
  encoder.rs                           VideoEncoder: frames in, MP4 out
crates/oxmotion-encode/tests/ffmpeg.rs colours, cleanup and errors with the real program
crates/oxmotion-render/src/
  window.rs                            Window: hands out frames, puts results in order
  project.rs                           Project: load once, render_frames on many threads
  video.rs                             Video, Progress, Project::render_video
  warnings.rs                          WarningLog: groups and hints
crates/oxmotion/src/
  project.rs                           the project folder and --props, for all commands
  render.rs                            oxmotion render
crates/oxmotion/tests/render.rs        end to end, with the frame barcode
.github/workflows/ci.yml               the e2e job
```

## Global Constraints

- License `MIT OR Apache-2.0`. Every crate uses `license.workspace = true`. Inter is under the SIL Open Font License, and its licence file stays next to it.
- Rust 1.99.1 with edition 2024. `unsafe_code = "forbid"` applies to the whole workspace.
- Only `oxmotion-media` and `oxmotion-encode` start FFmpeg processes (spec 15.2). Only `oxmotion-render` depends on every crate, and the CLI depends only on `oxmotion-render`.
- `oxmotion-core` holds plain data types and has no heavy dependencies (spec 15.2).
- FFmpeg must be on the `PATH`, version **6.0 or newer**. oxmotion checks this before rendering frame 0 and prints an install hint for the user's OS (spec 9).
- Video input: `-f rawvideo -pix_fmt rgba -s WxH -r FPS -i -` on stdin. Video output: H.264 (`libx264`) in MP4, `yuv420p`, CRF 18 by default and the `medium` preset (spec 9).
- A worker may only start frame *i* while *i* < (frames already written + window). The window is 2 × workers frames, capped at 512 MB of frame data (spec 7.1).
- `--concurrency` defaults to logical cores − 1, minimum 1 (spec 7.1).
- Video is written to `<out>.part` and renamed only when the render succeeds. On any error or Ctrl+C, FFmpeg is stopped, the `.part` file is deleted and the exit code isn't 0 (spec 7.3).
- If FFmpeg exits with an error, oxmotion shows the last 20 lines of its stderr (spec 9).
- A render prints each unique warning once with a count, and `--strict` turns warnings into errors (spec 4.6).
- Nothing fails or degrades silently (spec 12). A frame's output depends only on the frame number and the props (spec 3.5).
- Exit codes: `0` success, `1` render error, `2` usage or environment error, `130` cancelled.
- Tests use only `tests/fonts/` and the built-in Inter, with system fonts switched off, except where a test runs the program itself.
- Never copy Remotion's source, which isn't OSI-licensed.
- CI must stay green: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked` on ubuntu, windows and macos, and the FFmpeg tests on ubuntu.
- Run every command from the repository root.

**Not in this plan**

| What | When |
|---|---|
| `--gpu` | plan 1d |
| Tuning the default concurrency and window | plan 1e, with the benchmark |
| Sound, images, video clips | milestone 3 |

## Testing commands

| What | Command |
|---|---|
| One crate | `cargo test -p oxmotion-render` |
| Only the tests that need FFmpeg | `cargo test --workspace -- --ignored` |
| Everything | `cargo test --workspace --locked -- --include-ignored` |
| Everything else CI checks | `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings` |

In a `diff` block, lines with `-` go away and lines with `+` are new. Everything else is context.

---

### Task 1: Text that is cut inside an emoji

A typewriter effect such as `text.slice(0, frame)` cuts emoji in half, because JS counts an emoji as two units. JS then hands Rust a string that isn't valid Unicode, and the whole frame fails with "internal error: invalid frame output". Browsers show the replacement character `�` instead, and so should oxmotion.

**Files:**
- Modify: `crates/oxmotion-js/js/expand.ts`
- Test: `crates/oxmotion-js/tests/text.rs`

**Interfaces:**
- Consumes: `load`, `project` and `ENTRY` from `tests/common/mod.rs`.
- Produces: the text of every `Run` and every style string is valid Unicode.

- [ ] **Step 1: Write the failing test**

`crates/oxmotion-js/tests/text.rs`:

```rust
mod common;

use oxmotion_js::JsEngine;

use common::{ENTRY, load, project};

#[test]
fn text_cut_inside_an_emoji_gets_a_replacement_character() {
    // A typewriter effect does this on every emoji it passes.
    let main = r#"import { Text, useCurrentFrame } from "oxmotion";
export const Main = () => <Text style={{ color: "🚀".slice(1) }}>{"Go 🚀!".slice(0, 3 + useCurrentFrame())}</Text>;
"#;
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let mut engine = load(dir.path()).unwrap();
    for (frame, expected) in [(0, "Go "), (1, "Go \u{fffd}"), (2, "Go 🚀"), (3, "Go 🚀!")] {
        let output = engine.render_frame("Main", frame).unwrap();
        let text = output.tree.nodes[1].text.as_deref();
        assert_eq!(text, Some(expected), "frame {frame}");
    }
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test -p oxmotion-js --test text`
Expected: FAIL with `internal error: invalid frame output: …`.

- [ ] **Step 3: Make the strings valid**

`crates/oxmotion-js/js/expand.ts`:

```diff
@@ -229,5 +229,7 @@ function emitText(text: string, parent: number | null, parentKind: ParentKind, o
     throw new Error(`The text ${describe(text)} must be inside <Text>${at(owner)}`);
   }
-  (current as FrameState).nodes.push({ kind: "Run", parent, text });
+  // Half an emoji, as `text.slice(0, n)` leaves it, isn't valid text for Rust. Like in a
+  // browser, it becomes the replacement character.
+  (current as FrameState).nodes.push({ kind: "Run", parent, text: text.toWellFormed() });
 }
 
@@ -242,5 +244,5 @@ function normalizeStyle(style: unknown, kind: string, source: Source | null): Re
     if (value === undefined || value === null) continue;
     if (typeof value === "string") {
-      out[key] = value;
+      out[key] = value.toWellFormed();
     } else if (typeof value === "number" && Number.isFinite(value)) {
       out[key] = value;
```

- [ ] **Step 4: Run the test to verify it passes**

Run: `cargo test -p oxmotion-js`
Expected: 86 tests pass.

- [ ] **Step 5: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 6: Commit**

```bash
git add crates/oxmotion-js
git commit -m "fix(js): show a replacement character for half an emoji"
```

---

### Task 2: Inter as the default font

`FontLibrary` registers Inter before anything else, so text without a `fontFamily` looks the same on every machine. `sans-serif` and `system-ui` also mean Inter where the machine has no fonts, as on many servers. Inter has an optical size axis: it draws large text with other shapes than small text. Browsers set that axis to the font size, so the text style does too.

**Files:**
- Create: `crates/oxmotion-scene/assets/Inter.ttf`, `crates/oxmotion-scene/assets/Inter-OFL.txt`
- Modify: `crates/oxmotion-scene/src/fonts.rs`, `src/style.rs`, `src/text.rs`, `src/error.rs`
- Test: the unit tests in those files, `crates/oxmotion-render/tests/render.rs`

**Interfaces:**
- Consumes: `FontLibrary`, `TextStyle` (plan 1b).
- Produces: `fonts::DEFAULT_FAMILY: &str = "Inter"`, for this crate only. `FontLibrary::without_system_fonts()` and `with_system_fonts()` always contain Inter.

- [ ] **Step 1: Get the font**

The commit is pinned, so everyone builds the same program.

```bash
mkdir -p crates/oxmotion-scene/assets
BASE=https://raw.githubusercontent.com/google/fonts/ba5b6e57f9ba58c967fbe54dafb5eaa12fcc77c9/ofl/inter
curl -fL -o crates/oxmotion-scene/assets/Inter.ttf "$BASE/Inter%5Bopsz%2Cwght%5D.ttf"
curl -fL -o crates/oxmotion-scene/assets/Inter-OFL.txt "$BASE/OFL.txt"
sha256sum crates/oxmotion-scene/assets/*
```

Expected:

```text
5b9321a4298cfeb6b34354164a1c3afc3db114569984c502b9b35d988fd58c57  crates/oxmotion-scene/assets/Inter-OFL.txt
29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031  crates/oxmotion-scene/assets/Inter.ttf
```

- [ ] **Step 2: Write the failing tests**

`crates/oxmotion-scene/src/fonts.rs` (its tests):

```diff
@@ -159,5 +187,6 @@ mod tests {
             check("Quicksand"),
             Err(
-                "<Text>: there is no font family \"Quicksand\"; available: Test, Other Font".into()
+                "<Text>: there is no font family \"Quicksand\"; available: Test, Other Font, Inter"
+                    .into()
             )
         );
@@ -168,10 +197,13 @@ mod tests {
         assert_eq!(
             check("Test, Missing"),
-            Err("<Text>: there is no font family \"Missing\"; available: Test, Other Font".into())
+            Err(
+                "<Text>: there is no font family \"Missing\"; available: Test, Other Font, Inter"
+                    .into()
+            )
         );
         assert_eq!(
-            check("sans-serif"),
+            check("Test, serif"),
             Err(
-                "<Text>: there is no font family \"sans-serif\"; available: Test, Other Font"
+                "<Text>: there is no font family \"serif\"; available: Test, Other Font, Inter"
                     .into()
             )
@@ -193,8 +225,15 @@ mod tests {
                 .check("Missing", ElementKind::Text, None)
                 .map_err(|e| e.to_string()),
-            Err("<Text>: there is no font family \"Missing\"; available: Test".into())
+            Err("<Text>: there is no font family \"Missing\"; available: Test, Inter".into())
         );
     }
 
+    #[test]
+    fn inter_is_always_there_and_stands_in_for_sans_serif() {
+        for list in ["Inter", "sans-serif", "Test, sans-serif", "system-ui"] {
+            assert_eq!(check(list), Ok(()), "{list}");
+        }
+    }
+
     #[test]
     fn files_that_are_not_fonts_are_errors() {
```

`crates/oxmotion-scene/src/text.rs` (its tests):

```diff
@@ -443,4 +449,32 @@ mod tests {
     }
 
+    #[test]
+    fn text_without_a_family_uses_the_built_in_font() {
+        let run = |style: &str| {
+            let mut p = simple(style, "x");
+            p.break_lines(100.0);
+            p.glyph_runs(Point::default()).0.remove(0)
+        };
+        // Each test library numbers its fonts itself, so only the files can be compared.
+        let file = |style: &str| (*run(style).font.bytes).as_ref().len();
+        assert_eq!(file("{}"), file(r#"{"fontFamily":"Inter"}"#));
+        assert_ne!(file("{}"), file(r#"{"fontFamily":"Test"}"#));
+        let bold = run(r#"{"fontWeight":900}"#);
+        assert!(!bold.synthetic_bold);
+        assert_ne!(bold.variations, run("{}").variations);
+    }
+
+    #[test]
+    fn large_text_gets_the_shapes_for_large_sizes() {
+        let variations = |size: u32| {
+            let mut p = simple(&format!(r#"{{"fontSize":{size}}}"#), "x");
+            p.break_lines(100.0);
+            p.glyph_runs(Point::default()).0[0].variations.clone()
+        };
+        // Inter's optical sizes go from 14 to 32.
+        assert_ne!(variations(14), variations(32));
+        assert_eq!(variations(32), variations(200));
+    }
+
     #[test]
     fn characters_without_a_glyph_are_reported() {
@@ -464,5 +498,5 @@ mod tests {
         assert_eq!(
             error.to_string(),
-            "src/A.tsx:4:9: <Span>: there is no font family \"Tset\"; available: Test"
+            "src/A.tsx:4:9: <Span>: there is no font family \"Tset\"; available: Test, Inter"
         );
     }
```

`crates/oxmotion-scene/src/error.rs` (its tests):

```diff
@@ -86,8 +83,4 @@ mod tests {
             "src/Intro.tsx:12:7: <Text>: there is no font family \"Intre\"; available: Inter, Arial"
         );
-        assert_eq!(
-            not_found(&[]),
-            "src/Intro.tsx:12:7: <Text>: there is no font family \"Intre\"; no fonts are available, so load one with loadFont()"
-        );
         assert!(not_found(&["A"; 32]).ends_with("A, A and 2 more"));
     }
```

`crates/oxmotion-render/tests/render.rs`:

```diff
@@ -125,5 +125,5 @@ fn an_unknown_family_names_the_frame_and_the_element() {
              export const Main = () => (\n  <Text style={{ fontFamily: \"Intre\" }}>Hi</Text>\n);\n"
         ),
-        "frame 3: src/Main.tsx:3:3: <Text>: there is no font family \"Intre\"; no fonts are available, so load one with loadFont()"
+        "frame 3: src/Main.tsx:3:3: <Text>: there is no font family \"Intre\"; available: Inter"
     );
 }
```

- [ ] **Step 3: Run the tests to verify they fail**

Run: `cargo test --no-fail-fast -p oxmotion-scene -p oxmotion-render`
Expected: 8 tests fail. Most say that `Inter` isn't available, for example `there is no font family "Inter"; available: Test` or `there is no font family "sans-serif"`.

- [ ] **Step 4: Add the font**

`crates/oxmotion-scene/src/fonts.rs`:

```diff
@@ -1,11 +1,22 @@
+use std::sync::Arc;
+
 use oxmotion_core::{ElementKind, FontRegistration, FontSlant, SourceLocation};
-use parley::fontique::{Blob, Collection, CollectionOptions, FontInfoOverride, SourceCache};
+use parley::fontique::{
+    Blob, Collection, CollectionOptions, FontInfoOverride, GenericFamily, SourceCache,
+};
 use parley::{FontContext, FontFamilyName, FontStyle, FontWeight};
 
 use crate::SceneError;
 
-/// The fonts a project can use: files registered with `loadFont()` and, if wanted, the
-/// fonts installed on this machine. Clones share the font files' bytes, so each render
-/// thread can have its own.
+/// The family of text that doesn't set `fontFamily`. It is part of oxmotion, so such text
+/// looks the same on every machine.
+pub(crate) const DEFAULT_FAMILY: &str = "Inter";
+
+/// Inter: a variable font with weights from 100 to 900 and an optical size axis.
+static INTER: &[u8] = include_bytes!("../assets/Inter.ttf");
+
+/// The fonts a project can use: the built-in Inter, files registered with `loadFont()`
+/// and, if wanted, the fonts installed on this machine. Clones share the font files'
+/// bytes, so each render thread can have its own.
 #[derive(Clone)]
 pub struct FontLibrary {
@@ -16,11 +27,11 @@ pub struct FontLibrary {
 
 impl FontLibrary {
-    /// Only fonts added with `register`. Tests use this, so their output doesn't depend
-    /// on the machine.
+    /// Inter, and the fonts added with `register`. Tests use this, so their output doesn't
+    /// depend on the machine.
     pub fn without_system_fonts() -> Self {
         Self::new(false)
     }
 
-    /// Installed fonts, and the ones added with `register`.
+    /// Installed fonts too.
     pub fn with_system_fonts() -> Self {
         Self::new(true)
@@ -28,10 +39,23 @@ impl FontLibrary {
 
     fn new(system_fonts: bool) -> Self {
+        let mut collection = Collection::new(CollectionOptions {
+            shared: false,
+            system_fonts,
+        });
+        let inter = FontInfoOverride {
+            family_name: Some(DEFAULT_FAMILY),
+            ..FontInfoOverride::default()
+        };
+        let added = collection.register_fonts(Blob::new(Arc::new(INTER)), Some(inter));
+        // A server often has no fonts at all. `sans-serif` is Inter there, so that a list
+        // such as "Brand, sans-serif" works on it.
+        for generic in [GenericFamily::SansSerif, GenericFamily::SystemUi] {
+            if collection.generic_families(generic).next().is_none() {
+                collection.set_generic_families(generic, added.iter().map(|(id, _)| *id));
+            }
+        }
         FontLibrary {
             context: FontContext {
-                collection: Collection::new(CollectionOptions {
-                    shared: false,
-                    system_fonts,
-                }),
+                collection,
                 source_cache: SourceCache::new_shared(),
             },
@@ -107,5 +131,10 @@ impl FontLibrary {
     }
 
+    /// Every family, the ones a project is most likely to mean first.
     fn available(&mut self) -> Vec<String> {
+        let mut names = self.loaded.clone();
+        if !names.iter().any(|name| same_family(name, DEFAULT_FAMILY)) {
+            names.push(DEFAULT_FAMILY.to_string());
+        }
         let mut installed: Vec<String> = self
             .context
@@ -113,9 +142,8 @@ impl FontLibrary {
             .family_names()
             .map(str::to_string)
-            .filter(|name| !self.loaded.iter().any(|l| same_family(l, name)))
+            .filter(|name| !names.iter().any(|n| same_family(n, name)))
             .collect();
         installed.sort_unstable();
         installed.dedup();
-        let mut names = self.loaded.clone();
         names.extend(installed);
         names
```

`crates/oxmotion-scene/src/text.rs`:

```diff
@@ -4,7 +4,8 @@ use std::sync::Arc;
 
 use oxmotion_core::{Color, ElementKind, ElementTree, FontData, Glyph, GlyphRun, Point};
+use parley::setting::Tag;
 use parley::{
-    Alignment, AlignmentOptions, FontFamily, FontWeight, LayoutContext, PositionedLayoutItem,
-    TextWrapMode, WhiteSpaceCollapse,
+    Alignment, AlignmentOptions, FontFamily, FontVariation, FontVariations, FontWeight,
+    LayoutContext, PositionedLayoutItem, TextWrapMode, WhiteSpaceCollapse,
 };
 use taffy::{AvailableSpace, Size};
@@ -175,4 +176,9 @@ fn parley_style(style: &TextStyle) -> parley::TextStyle<'_, 'static, TextBrush>
         font_weight: FontWeight::new(style.weight),
         font_style: font_style(style.slant),
+        // Large text gets the shapes a font has for large sizes, as in browsers
+        // (`font-optical-sizing: auto`). Fonts without this axis ignore it.
+        font_variations: FontVariations::List(
+            vec![FontVariation::new(Tag::new(b"opsz"), style.size)].into(),
+        ),
         brush: TextBrush(style.color),
         line_height: match style.line_height {
```

`crates/oxmotion-scene/src/error.rs`:

```diff
@@ -51,7 +51,4 @@ const MAX_LISTED: usize = 30;
 
 fn list_families(available: &[String]) -> String {
-    if available.is_empty() {
-        return "no fonts are available, so load one with loadFont()".to_string();
-    }
     let shown = available.len().min(MAX_LISTED);
     let mut list = format!("available: {}", available[..shown].join(", "));
```

`crates/oxmotion-scene/src/style.rs`:

```diff
@@ -14,4 +14,5 @@ use crate::css::{
     Background, BoxShadow, Length, MAX_NUMBER, Parser, Position, TransformList, ValueError, parse,
 };
+use crate::fonts::DEFAULT_FAMILY;
 use properties::{AppliesTo, PROPERTIES};
 
@@ -79,5 +80,5 @@ impl Default for TextStyle {
     fn default() -> Self {
         TextStyle {
-            family: Arc::from("sans-serif"),
+            family: Arc::from(DEFAULT_FAMILY),
             size: 16.0,
             weight: 400.0,
```

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test --workspace --locked`
Expected: 274 tests pass. The scene snapshots don't change, because every scene names its font.

- [ ] **Step 6: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 7: Commit**

```bash
git add crates/oxmotion-scene crates/oxmotion-render
git commit -m "feat(scene): use the built-in Inter for text without a fontFamily"
```

---

### Task 3: Warnings for a whole video

Four changes, because a render collects the warnings of many frames from many threads:

1. **Characters from other fonts** become warnings (`Borrowed`), with the name of the font that draws them. The check runs once for each shaped text, and remembers for each `fontFamily` list which fonts belong to it.
2. **Groups:** warnings with the same `group` and place count as one, even if they quote different values.
3. **Hints:** `Math.random()`'s message is a hint, and every frame that calls it has one.
4. **Failing frames keep their warnings.** `SceneBuilder::build` and `FrameRenderer::render` add warnings to a list that the caller owns, so an error doesn't lose them. The `Scene` and `RenderedFrame` structs go away.

**Files:**
- Modify: `Cargo.toml`, `crates/oxmotion-core/src/tree.rs`, `crates/oxmotion-js/js/element.ts`, `js/expand.ts`, `js/random.ts`, `crates/oxmotion-scene/Cargo.toml`, `src/fonts.rs`, `src/text.rs`, `src/paint.rs`, `src/style.rs`, `src/layout.rs`, `src/scene.rs`, `src/lib.rs`, `crates/oxmotion-render/src/lib.rs`, `src/frame.rs`, `src/warnings.rs`, `crates/oxmotion/src/still.rs`
- Test: the unit tests in those files, `crates/oxmotion-js/tests/purity.rs`, `crates/oxmotion-render/tests/render.rs`, `tests/scenes.rs`

**Interfaces:**
- Consumes: Task 2's `FontLibrary`.
- Produces:
  - `oxmotion_core::Warning { message: String, group: Option<String>, hint: bool, source: Option<SourceLocation> }`
  - `SceneBuilder::build(&mut self, tree, width, height, warnings: &mut Vec<Warning>) -> Result<DisplayList, SceneError>`
  - `FrameRenderer::render(&mut self, composition: &str, frame: u32, warnings: &mut Vec<Warning>) -> Result<FrameBuffer, RenderError>`
  - `FrameRenderer::scene(…, warnings: &mut Vec<Warning>) -> Result<(ElementTree, DisplayList), RenderError>`
  - `WarningLog::problems(&self) -> usize`: the number of different warnings without the hints
  - `oxmotion_render` re-exports `DisplayList` instead of `Scene`

- [ ] **Step 1: Write the failing tests**

`crates/oxmotion-core/src/tree.rs` (its tests):

```diff
@@ -315,4 +322,6 @@ mod tests {
         let warning = |line| Warning {
             message: "careful".into(),
+            group: None,
+            hint: false,
             source: Some(SourceLocation {
                 file: "src/A.tsx".into(),
```

`crates/oxmotion-js/tests/purity.rs`:

```diff
@@ -35,13 +35,17 @@ fn math_random_is_seeded_from_the_frame_number() {
 
 #[test]
-fn math_random_shows_its_hint_once() {
+fn math_random_comes_with_a_hint_on_every_frame() {
     let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", RANDOM_TEXT)]);
     let mut engine = load(dir.path()).unwrap();
     let hint = "Math.random() is seeded from the frame number, so it returns the same values for the same frame on every render";
 
-    let first = engine.render_frame("Main", 0).unwrap();
-    assert_eq!(first.warnings.len(), 1);
-    assert_eq!(first.warnings[0].message, hint);
-    assert!(engine.render_frame("Main", 1).unwrap().warnings.is_empty());
+    // Not only on the first one: a frame's output must not depend on which frames the
+    // same engine rendered before.
+    for frame in [0, 1, 0] {
+        let output = engine.render_frame("Main", frame).unwrap();
+        assert_eq!(output.warnings.len(), 1, "frame {frame}");
+        assert_eq!(output.warnings[0].message, hint);
+        assert!(output.warnings[0].hint);
+    }
 }
 
```

`crates/oxmotion-scene/src/text.rs` (its tests):

```diff
@@ -314,4 +426,5 @@ mod tests {
     use super::*;
     use crate::testing::{styles, test_fonts, tree};
+    use parley::fontique::Script;
     use taffy::prelude::{TaffyMaxContent, TaffyMinContent};
 
@@ -342,5 +455,5 @@ mod tests {
     fn runs(paragraph: &mut Paragraph, width: f32) -> Vec<String> {
         paragraph.break_lines(width);
-        let (runs, _) = paragraph.glyph_runs(Point::new(0.0, 0.0));
+        let runs = paragraph.glyph_runs(Point::new(0.0, 0.0));
         runs.iter().map(ToString::to_string).collect()
     }
@@ -422,5 +535,5 @@ mod tests {
             let mut p = simple(&style, "x");
             p.break_lines(100.0);
-            p.glyph_runs(Point::new(10.0, 0.0)).0[0].glyphs[0].x
+            p.glyph_runs(Point::new(10.0, 0.0))[0].glyphs[0].x
         };
         let width = simple(r#"{"fontFamily":"Test"}"#, "x")
@@ -438,5 +551,5 @@ mod tests {
             let mut p = simple(style, "x");
             p.break_lines(100.0);
-            p.glyph_runs(Point::default()).0.remove(0)
+            p.glyph_runs(Point::default()).remove(0)
         };
         let regular = run(r#"{"fontFamily":"Test"}"#);
@@ -454,5 +567,5 @@ mod tests {
             let mut p = simple(style, "x");
             p.break_lines(100.0);
-            p.glyph_runs(Point::default()).0.remove(0)
+            p.glyph_runs(Point::default()).remove(0)
         };
         // Each test library numbers its fonts itself, so only the files can be compared.
@@ -470,5 +583,5 @@ mod tests {
             let mut p = simple(&format!(r#"{{"fontSize":{size}}}"#), "x");
             p.break_lines(100.0);
-            p.glyph_runs(Point::default()).0[0].variations.clone()
+            p.glyph_runs(Point::default())[0].variations.clone()
         };
         // Inter's optical sizes go from 14 to 32.
@@ -479,7 +592,39 @@ mod tests {
     #[test]
     fn characters_without_a_glyph_are_reported() {
-        let mut p = simple(r#"{"fontFamily":"Test"}"#, "a漢b字");
-        p.break_lines(1000.0);
-        assert_eq!(p.glyph_runs(Point::default()).1, "漢字");
+        let p = simple(r#"{"fontFamily":"Test"}"#, "a漢b字");
+        assert_eq!(p.missing, "漢字");
+        assert_eq!(p.borrowed, []);
+        // What is left of an emoji that a typewriter effect cuts in half.
+        assert_eq!(simple(r#"{"fontFamily":"Test"}"#, "a\u{fffd}").missing, "");
+    }
+
+    #[test]
+    fn characters_from_a_font_that_was_not_named_are_reported() {
+        let mut fonts = test_fonts();
+        // Installed fonts can't be used in a test, so Inter stands in for Cyrillic.
+        let collection = &mut fonts.context.collection;
+        let inter = collection.family_id("Inter").unwrap();
+        collection.append_fallbacks(Script::from_bytes(*b"Cyrl"), std::iter::once(inter));
+        let mut engine = TextEngine::new(fonts);
+        let mut borrowed = |family: &str| {
+            let tree = tree(&format!(
+                r#"[
+                    {{"kind":"Text","parent":null,"style":{{"fontFamily":"{family}"}}}},
+                    {{"kind":"Run","parent":0,"text":"a Жд Ж"}}
+                ]"#
+            ));
+            let paragraph = engine.paragraph(&tree, 0, &styles(&tree)).unwrap();
+            assert_eq!(paragraph.missing, "");
+            let messages = paragraph.borrowed.iter().map(ToString::to_string);
+            messages.collect::<Vec<String>>()
+        };
+        assert_eq!(
+            borrowed("Test"),
+            [
+                "\"Жд\" isn't in the font \"Test\", so this machine's \"Inter\" draws it. It can look different on another machine; add a font that has it to fontFamily"
+            ]
+        );
+        assert_eq!(borrowed("Test, Inter"), [""; 0]);
+        assert_eq!(borrowed("Test, sans-serif"), [""; 0]);
     }
 
@@ -528,5 +673,5 @@ mod tests {
             assert_eq!(p.text, expected, "{text:?}");
             p.break_lines(1000.0);
-            assert_eq!(p.glyph_runs(Point::default()).1, "", "{text:?}");
+            assert_eq!(p.missing, "", "{text:?}");
         }
     }
@@ -568,5 +713,5 @@ mod tests {
         let mut p = paragraph(nodes).unwrap();
         p.break_lines(1000.0);
-        let (runs, _) = p.glyph_runs(Point::default());
+        let runs = p.glyph_runs(Point::default());
         runs.into_iter().map(|run| (run.text, run.color)).collect()
     }
@@ -591,5 +736,5 @@ mod tests {
         let mut p = simple(r#"{"fontFamily":"Test"}"#, "office");
         p.break_lines(1000.0);
-        let (runs, _) = p.glyph_runs(Point::default());
+        let runs = p.glyph_runs(Point::default());
         assert_eq!(runs.len(), 1);
         assert_eq!(runs[0].text, "office");
```

`crates/oxmotion-scene/src/layout.rs` (its tests):

```diff
@@ -158,5 +158,5 @@ mod tests {
     /// How many lines the text of a paragraph is on: one per baseline.
     fn line_count(paragraph: &Paragraph) -> usize {
-        let (runs, _) = paragraph.glyph_runs(Point::default());
+        let runs = paragraph.glyph_runs(Point::default());
         let baselines: BTreeSet<u32> = runs
             .iter()
```

`crates/oxmotion-scene/src/scene.rs` (its tests):

```diff
@@ -61,9 +52,10 @@ mod tests {
     /// The display list of JSON nodes in a 200×100 frame, without its first line.
     fn list(nodes: &str) -> String {
-        let scene = SceneBuilder::new(test_fonts())
-            .build(&tree(nodes), 200, 100)
+        let mut warnings = Vec::new();
+        let list = SceneBuilder::new(test_fonts())
+            .build(&tree(nodes), 200, 100, &mut warnings)
             .unwrap();
-        assert_eq!(scene.warnings, []);
-        let text = scene.display_list.to_text();
+        assert_eq!(warnings, []);
+        let text = list.to_text();
         text.strip_prefix("frame 200x100\n").unwrap().to_string()
     }
@@ -96,5 +88,6 @@ fill ring(0 0 100x50 r=8 minus 2 2 96x46 r=6)  #000000
     #[test]
     fn huge_numbers_are_warnings_and_never_reach_text_layout() {
-        let scene = SceneBuilder::new(test_fonts())
+        let mut warnings = Vec::new();
+        SceneBuilder::new(test_fonts())
             .build(
                 &tree(
@@ -106,7 +99,8 @@ fill ring(0 0 100x50 r=8 minus 2 2 96x46 r=6)  #000000
                 200,
                 100,
+                &mut warnings,
             )
             .unwrap();
-        let messages: Vec<&str> = scene.warnings.iter().map(|w| w.message.as_str()).collect();
+        let messages: Vec<&str> = warnings.iter().map(|w| w.message.as_str()).collect();
         assert_eq!(
             messages,
@@ -374,12 +368,28 @@ pop
             {"kind":"Run","parent":0,"text":"漢"}
         ]"#;
-        let scene = SceneBuilder::new(test_fonts())
-            .build(&tree(nodes), 200, 100)
+        let mut warnings = Vec::new();
+        SceneBuilder::new(test_fonts())
+            .build(&tree(nodes), 200, 100, &mut warnings)
             .unwrap();
         assert_eq!(
-            scene.warnings[0].message,
+            warnings[0].message,
             "<Text>: no available font has a glyph for \"漢\""
         );
-        assert_eq!(scene.warnings[0].source.as_ref().unwrap().line, 3);
+        assert_eq!(warnings[0].source.as_ref().unwrap().line, 3);
+    }
+
+    #[test]
+    fn warnings_come_out_even_when_the_frame_fails() {
+        let nodes = r#"[
+            {"kind":"Text","parent":null,"style":{"fontfamily":"Test","fontFamily":"Tset"}},
+            {"kind":"Run","parent":0,"text":"x"}
+        ]"#;
+        let mut warnings = Vec::new();
+        let error = SceneBuilder::new(test_fonts())
+            .build(&tree(nodes), 200, 100, &mut warnings)
+            .unwrap_err();
+        assert!(error.to_string().contains("\"Tset\""), "{error}");
+        assert_eq!(warnings.len(), 1);
+        assert_eq!(warnings[0].group.as_deref(), Some("style.fontfamily"));
     }
 
@@ -393,6 +403,7 @@ pop
         );
         let mut builder = SceneBuilder::new(test_fonts());
-        let first = builder.build(&nodes, 200, 100).unwrap();
-        assert_eq!(builder.build(&nodes, 200, 100).unwrap(), first);
+        let mut build = || builder.build(&nodes, 200, 100, &mut Vec::new()).unwrap();
+        let first = build();
+        assert_eq!(build(), first);
     }
 }
```

`crates/oxmotion-render/tests/render.rs`:

```diff
@@ -40,5 +40,5 @@ fn error(main: &str) -> String {
     on_render_thread(|| {
         load(dir.path())
-            .and_then(|mut renderer| renderer.render("Main", 3))
+            .and_then(|mut renderer| renderer.render("Main", 3, &mut Vec::new()))
             .unwrap_err()
             .to_string()
@@ -61,15 +61,17 @@ fn renders_a_frame_from_tsx_to_pixels() {
         assert_eq!(ids[0].id, "Main");
         // Any order works.
-        let frame = renderer.render("Main", 2).unwrap();
-        assert_eq!((frame.pixels.width, frame.pixels.height), (40, 30));
-        assert_eq!(frame.pixels.pixel(19, 5), [255, 0, 0, 255]);
-        assert_eq!(frame.pixels.pixel(20, 5), [255; 4]);
-        assert_eq!(frame.warnings.len(), 1);
+        let mut warnings = Vec::new();
+        let frame = renderer.render("Main", 2, &mut warnings).unwrap();
+        assert_eq!((frame.width, frame.height), (40, 30));
+        assert_eq!(frame.pixel(19, 5), [255, 0, 0, 255]);
+        assert_eq!(frame.pixel(20, 5), [255; 4]);
+        assert_eq!(warnings.len(), 1);
         assert_eq!(
-            frame.warnings[0].message,
+            warnings[0].message,
             "<Box> style.zIndex isn't supported, so it has no effect"
         );
-        let first = renderer.render("Main", 0).unwrap();
-        assert_eq!(first.pixels.pixel(0, 5), [255; 4]);
+        let first = renderer.render("Main", 0, &mut warnings).unwrap();
+        assert_eq!(first.pixel(0, 5), [255; 4]);
+        assert_eq!(warnings.len(), 2);
     });
 }
@@ -83,7 +85,9 @@ fn loaded_fonts_can_be_used_by_their_family_name() {
     );
     on_render_thread(|| {
-        let frame = load(dir.path()).unwrap().render("Main", 0).unwrap();
-        assert!(frame.pixels.pixels.iter().any(|byte| *byte > 0));
-        assert!(frame.warnings.is_empty());
+        let mut warnings = Vec::new();
+        let mut renderer = load(dir.path()).unwrap();
+        let frame = renderer.render("Main", 0, &mut warnings).unwrap();
+        assert!(frame.pixels.iter().any(|byte| *byte > 0));
+        assert!(warnings.is_empty());
     });
 }
@@ -148,5 +152,5 @@ fn the_types_the_api_returns_can_be_named() {
     )> = None;
     let _: Option<(
-        oxmotion_render::Scene,
+        oxmotion_render::DisplayList,
         oxmotion_render::SceneError,
         oxmotion_render::RasterError,
@@ -193,6 +197,5 @@ fn scene_returns_the_element_tree_and_the_display_list() {
     on_render_thread(|| {
         let mut renderer = load(dir.path()).unwrap();
-        let (tree, scene): (oxmotion_render::ElementTree, oxmotion_render::Scene) =
-            renderer.scene("Main", 0).unwrap();
+        let (tree, list) = renderer.scene("Main", 0, &mut Vec::new()).unwrap();
         let tree_text = tree.to_text();
         assert!(
@@ -202,5 +205,5 @@ fn scene_returns_the_element_tree_and_the_display_list() {
             "{tree_text}"
         );
-        let list_text = scene.display_list.to_text();
+        let list_text = list.to_text();
         assert!(list_text.starts_with("frame 40x30\n"), "{list_text}");
         assert!(
```

`crates/oxmotion-render/tests/scenes.rs`:

```diff
@@ -103,10 +103,11 @@ fn check(name: &str) {
     let mut texts = Vec::new();
     for frame in frames {
-        let (tree, scene) = renderer.scene("Scene", frame).unwrap();
-        let text = format!("{}\n{}", tree.to_text(), scene.display_list.to_text());
+        let mut warnings = Vec::new();
+        let (tree, list) = renderer.scene("Scene", frame, &mut warnings).unwrap();
+        let text = format!("{}\n{}", tree.to_text(), list.to_text());
         let snapshot = format!("{name}-{frame}");
-        let pixels = renderer.render("Scene", frame).unwrap().pixels;
+        let pixels = renderer.render("Scene", frame, &mut Vec::new()).unwrap();
         problems.extend(compare(&snapshot, &pixels));
-        texts.push((snapshot, text, scene.warnings));
+        texts.push((snapshot, text, warnings));
     }
     if !problems.is_empty() {
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --workspace`
Expected: it doesn't compile: `struct 'tree::Warning' has no field named 'group'`.

- [ ] **Step 3: Give warnings a group and a hint**

`crates/oxmotion-core/src/tree.rs`:

```diff
@@ -60,4 +60,11 @@ pub struct ElementTree {
 pub struct Warning {
     pub message: String,
+    /// Warnings of the same group and source count as one, even if their messages quote
+    /// different values, as with an animated style. Without a group the message decides.
+    #[serde(default, skip_serializing_if = "Option::is_none")]
+    pub group: Option<String>,
+    /// Good to know, but nothing is wrong: `--strict` ignores it.
+    #[serde(default)]
+    pub hint: bool,
     #[serde(default, skip_serializing_if = "Option::is_none")]
     pub source: Option<SourceLocation>,
```

`crates/oxmotion-js/js/element.ts`:

```diff
@@ -42,5 +42,5 @@ export function isElement(value: unknown): value is OxElement {
 export type Location = { file: string; line: number; column: number };
 /** Something worth telling the user that doesn't stop the render, as Rust's Warning reads it. */
-export type Warning = { message: string; source?: Location };
+export type Warning = { message: string; hint?: boolean; source?: Location };
 
 export function location(source: Source): Location {
```

`crates/oxmotion-js/js/expand.ts`:

```diff
@@ -93,4 +93,5 @@ export function renderFrame(compositionIndex: number, frame: number): string {
     s.warnings.push({
       message: "Math.random() is seeded from the frame number, so it returns the same values for the same frame on every render",
+      hint: true,
     }),
   );
```

`crates/oxmotion-js/js/random.ts`:

```diff
@@ -2,6 +2,4 @@
 // worker and every render produces the same values for the same frame.
 
-let hintShown = false;
-
 /** mulberry32: a small, fast, deterministic generator returning numbers in [0, 1). */
 function generator(seed: number): () => number {
@@ -16,10 +14,11 @@ function generator(seed: number): () => number {
 }
 
-/** Seeds Math.random for `frame`. `onFirstUse` runs the first time a frame calls it. */
+/** Seeds Math.random for `frame`. `onFirstUse` runs the first time this frame calls it. */
 export function installRandom(frame: number, onFirstUse: () => void): void {
   const next = generator(frame);
+  let used = false;
   Math.random = () => {
-    if (!hintShown) {
-      hintShown = true;
+    if (!used) {
+      used = true;
       onFirstUse();
     }
```

- [ ] **Step 4: Find borrowed characters, and keep warnings when a frame fails**

`Cargo.toml`:

```diff
@@ -32,4 +32,6 @@ parley = "=0.14.0"
 # A machine without the library has no system fonts.
 fontique = { version = "=0.14.0", default-features = false, features = ["fontconfig-dlopen"] }
+# Reads the names of fonts. parley and vello use the same version.
+skrifa = "0.50"
 vello_cpu = { version = "=0.5.0", default-features = false, features = ["std", "text", "png", "u8_pipeline", "multithreading"] }
 # vello_cpu's glyph renderer, for the one type vello_cpu doesn't re-export (FontEmbolden).
```

`crates/oxmotion-scene/Cargo.toml`:

```diff
@@ -14,4 +14,5 @@ color.workspace = true
 fontique.workspace = true
 parley.workspace = true
+skrifa.workspace = true
 taffy.workspace = true
 thiserror.workspace = true
```

`crates/oxmotion-scene/src/fonts.rs`:

```diff
@@ -131,4 +131,28 @@ impl FontLibrary {
     }
 
+    /// Whether `font` belongs to a family of the `fontFamily` list.
+    pub(crate) fn contains(&mut self, list: &str, font: &parley::FontData) -> bool {
+        let FontContext {
+            collection,
+            source_cache,
+        } = &mut self.context;
+        FontFamilyName::parse_css_list(list).flatten().any(|name| {
+            let ids: Vec<_> = match name {
+                FontFamilyName::Named(name) => collection.family_id(&name).into_iter().collect(),
+                FontFamilyName::Generic(generic) => collection.generic_families(generic).collect(),
+            };
+            ids.into_iter()
+                .filter_map(|id| collection.family(id))
+                .any(|family| {
+                    family.fonts().iter().any(|info| {
+                        info.index() == font.index
+                            && info
+                                .load(Some(source_cache))
+                                .is_some_and(|bytes| bytes.id() == font.data.id())
+                    })
+                })
+        })
+    }
+
     /// Every family, the ones a project is most likely to mean first.
     fn available(&mut self) -> Vec<String> {
```

`crates/oxmotion-scene/src/text.rs`:

```diff
@@ -1,4 +1,5 @@
 use std::borrow::Cow;
-use std::collections::HashSet;
+use std::collections::{HashMap, HashSet};
+use std::fmt;
 use std::sync::Arc;
 
@@ -9,4 +10,6 @@ use parley::{
     LayoutContext, PositionedLayoutItem, TextWrapMode, WhiteSpaceCollapse,
 };
+use skrifa::string::StringId;
+use skrifa::{FontRef, MetadataProvider};
 use taffy::{AvailableSpace, Size};
 
@@ -16,10 +19,17 @@ use crate::{FontLibrary, SceneError};
 
 /// What parley carries along with each piece of text.
-#[derive(Debug, Clone, Copy, PartialEq)]
-struct TextBrush(Color);
+#[derive(Debug, Clone, PartialEq)]
+struct TextBrush {
+    color: Color,
+    /// The `fontFamily` list as written.
+    family: Arc<str>,
+}
 
 impl Default for TextBrush {
     fn default() -> Self {
-        TextBrush(Color::BLACK)
+        TextBrush {
+            color: Color::BLACK,
+            family: Arc::from(""),
+        }
     }
 }
@@ -31,4 +41,6 @@ pub(crate) struct TextEngine {
     /// `fontFamily` lists that were already found to be fine.
     checked: HashSet<Arc<str>>,
+    /// Whether a font (its id and index) belongs to a `fontFamily` list.
+    named: HashMap<(Arc<str>, u64, u32), bool>,
 }
 
@@ -39,4 +51,31 @@ pub(crate) struct Paragraph {
     /// The text after white space was collapsed; glyph positions refer to it.
     text: String,
+    /// The characters no font has a glyph for.
+    pub(crate) missing: String,
+    /// The characters that come from a font `fontFamily` doesn't name.
+    pub(crate) borrowed: Vec<Borrowed>,
+}
+
+/// Characters the named fonts don't have, drawn with another font of this machine.
+#[derive(Debug, Clone, PartialEq)]
+pub(crate) struct Borrowed {
+    characters: String,
+    family: Arc<str>,
+    /// The name of the font that draws them.
+    pub(crate) font: String,
+}
+
+impl fmt::Display for Borrowed {
+    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
+        let Borrowed {
+            characters,
+            family,
+            font,
+        } = self;
+        write!(
+            f,
+            "{characters:?} isn't in the font \"{family}\", so this machine's \"{font}\" draws it. It can look different on another machine; add a font that has it to fontFamily"
+        )
+    }
 }
 
@@ -47,4 +86,5 @@ impl TextEngine {
             layouts: LayoutContext::new(),
             checked: HashSet::new(),
+            named: HashMap::new(),
         }
     }
@@ -114,8 +154,79 @@ impl TextEngine {
         };
         layout.set_alignment(alignment, AlignmentOptions::default());
-        Ok(Paragraph { layout, text })
+        // Which font draws a character is known once there are lines.
+        layout.break_all_lines(None);
+        let (missing, borrowed) = self.check_characters(&layout, &text);
+        Ok(Paragraph {
+            layout,
+            text,
+            missing,
+            borrowed,
+        })
+    }
+
+    /// Finds the characters without a glyph, and the ones that come from a font the text
+    /// doesn't name.
+    fn check_characters(
+        &mut self,
+        layout: &parley::Layout<TextBrush>,
+        text: &str,
+    ) -> (String, Vec<Borrowed>) {
+        let mut missing = String::new();
+        let mut borrowed: Vec<Borrowed> = Vec::new();
+        for run in layout.lines().flat_map(|line| line.runs()) {
+            let font = run.font();
+            for cluster in run.clusters() {
+                let characters = &text[cluster.text_range()];
+                // Half an emoji, which nobody wants to see in any font.
+                if characters == "\u{fffd}" {
+                    continue;
+                }
+                if cluster.glyphs().any(|glyph| glyph.id == 0) {
+                    missing.push_str(characters);
+                    continue;
+                }
+                let family = &cluster.style().brush.family;
+                if self.is_named(family, font) || characters.trim().is_empty() {
+                    continue;
+                }
+                let font = font_name(font);
+                match borrowed
+                    .iter_mut()
+                    .find(|b| b.font == font && b.family == *family)
+                {
+                    Some(known) if known.characters.contains(characters) => {}
+                    Some(known) => known.characters.push_str(characters),
+                    None => borrowed.push(Borrowed {
+                        characters: characters.to_string(),
+                        family: family.clone(),
+                        font,
+                    }),
+                }
+            }
+        }
+        (missing, borrowed)
+    }
+
+    fn is_named(&mut self, family: &Arc<str>, font: &parley::FontData) -> bool {
+        let key = (family.clone(), font.data.id(), font.index);
+        let fonts = &mut self.fonts;
+        *self
+            .named
+            .entry(key)
+            .or_insert_with(|| fonts.contains(family, font))
     }
 }
 
+/// The family name written in a font file.
+fn font_name(font: &parley::FontData) -> String {
+    FontRef::from_index(font.data.data(), font.index)
+        .ok()
+        .and_then(|file| {
+            file.localized_strings(StringId::FAMILY_NAME)
+                .english_or_first()
+        })
+        .map_or_else(|| "unknown font".to_string(), |name| name.to_string())
+}
+
 /// Where the text of a `<Text>` has got to on its line, which decides how far a tab
 /// goes. White space outside `pre` is counted as parley collapses it.
@@ -181,5 +292,8 @@ fn parley_style(style: &TextStyle) -> parley::TextStyle<'_, 'static, TextBrush>
             vec![FontVariation::new(Tag::new(b"opsz"), style.size)].into(),
         ),
-        brush: TextBrush(style.color),
+        brush: TextBrush {
+            color: style.color,
+            family: style.family.clone(),
+        },
         line_height: match style.line_height {
             LineHeight::Normal => parley::LineHeight::NORMAL,
@@ -221,6 +335,9 @@ impl Paragraph {
     }
 
+    /// The first line's baseline. An empty text has none, as an empty block in CSS.
     pub(crate) fn first_baseline(&self) -> Option<f32> {
-        self.layout.first_baseline()
+        self.layout
+            .first_baseline()
+            .filter(|_| !self.text.is_empty())
     }
 
@@ -230,9 +347,7 @@ impl Paragraph {
     }
 
-    /// The glyphs to draw when the text box starts at `origin`, and the characters no
-    /// font has a glyph for.
-    pub(crate) fn glyph_runs(&self, origin: Point) -> (Vec<GlyphRun>, String) {
+    /// The glyphs to draw when the text box starts at `origin`.
+    pub(crate) fn glyph_runs(&self, origin: Point) -> Vec<GlyphRun> {
         let mut runs = Vec::new();
-        let mut missing = String::new();
         for line in self.layout.lines() {
             // A parley run can hold several glyph runs that differ in colour. Walking the
@@ -274,11 +389,8 @@ impl Paragraph {
                     next += 1;
                     let range = cluster.text_range();
-                    if cluster.glyphs().any(|g| g.id == 0) {
-                        missing.push_str(&self.text[range.clone()]);
-                    }
                     start = start.min(range.start);
                     end = end.max(range.end);
                 }
-                let color = glyph_run.style().brush.0;
+                let color = glyph_run.style().brush.color;
                 if color.a == 0 || glyphs.is_empty() {
                     continue;
@@ -306,5 +418,5 @@ impl Paragraph {
             }
         }
-        (runs, missing)
+        runs
     }
 }
```

`crates/oxmotion-scene/src/paint.rs`:

```diff
@@ -39,14 +39,23 @@ pub(crate) fn paint(
         if let Some(paragraph) = &paragraphs[index] {
             let content = boxes[index].content_box();
-            let (runs, missing) = paragraph.glyph_runs(Point::new(content.x, content.y));
+            let runs = paragraph.glyph_runs(Point::new(content.x, content.y));
             let glyphs = runs
                 .into_iter()
                 .map(|run| DisplayItem::Glyphs { run, transform });
             painter.items.extend(glyphs);
+            let warning = |group: &str, message: String| Warning {
+                message: format!("<Text>: {message}"),
+                group: Some(group.to_string()),
+                hint: false,
+                source: node.source.clone(),
+            };
+            let missing = &paragraph.missing;
             if !missing.is_empty() {
-                warnings.push(Warning {
-                    message: format!("<Text>: no available font has a glyph for {missing:?}"),
-                    source: node.source.clone(),
-                });
+                let message = format!("no available font has a glyph for {missing:?}");
+                warnings.push(warning("missing characters", message));
+            }
+            for borrowed in &paragraph.borrowed {
+                let group = format!("characters from {}", borrowed.font);
+                warnings.push(warning(&group, borrowed.to_string()));
             }
         }
```

`crates/oxmotion-scene/src/style.rs`:

```diff
@@ -201,4 +201,6 @@ impl StyleResolver {
         let mut warn = |name: &str, problem: String| {
             warnings.push(Warning {
+                group: Some(format!("style.{name}")),
+                hint: false,
                 message: format!("<{:?}> style.{name}{problem}", node.kind),
                 source: node.source.clone(),
```

`crates/oxmotion-scene/src/scene.rs`:

```diff
@@ -7,12 +7,4 @@ use crate::text::TextEngine;
 use crate::{FontLibrary, SceneError};
 
-/// One frame, ready to be drawn.
-#[derive(Debug, Clone, PartialEq)]
-pub struct Scene {
-    pub display_list: DisplayList,
-    /// Styles that had no effect and characters without a glyph.
-    pub warnings: Vec<Warning>,
-}
-
 /// Turns element trees into display lists. It keeps fonts, parsed CSS and scratch
 /// memory between frames, so each render thread should reuse its own.
@@ -30,5 +22,7 @@ impl SceneBuilder {
     }
 
-    /// Lays out `tree` in a frame of `width` × `height` pixels.
+    /// Lays out `tree` in a frame of `width` × `height` pixels. Styles that have no effect
+    /// and characters the fonts don't have are added to `warnings`, also when it fails:
+    /// a warning often explains the error.
     pub fn build(
         &mut self,
@@ -36,18 +30,15 @@ impl SceneBuilder {
         width: u32,
         height: u32,
-    ) -> Result<Scene, SceneError> {
+        warnings: &mut Vec<Warning>,
+    ) -> Result<DisplayList, SceneError> {
         tree.validate()?;
-        let mut warnings = Vec::new();
-        let styles = self.styles.resolve_tree(tree, &mut warnings);
+        let styles = self.styles.resolve_tree(tree, warnings);
         let mut paragraphs = self.text.paragraphs(tree, &styles)?;
         let boxes = layout(tree, &styles, &mut paragraphs, width, height);
-        let items = paint(tree, &styles, &boxes, &paragraphs, &mut warnings);
-        Ok(Scene {
-            display_list: DisplayList {
-                width,
-                height,
-                items,
-            },
-            warnings,
+        let items = paint(tree, &styles, &boxes, &paragraphs, warnings);
+        Ok(DisplayList {
+            width,
+            height,
+            items,
         })
     }
```

`crates/oxmotion-scene/src/lib.rs`:

```diff
@@ -15,3 +15,3 @@ mod text;
 pub use error::SceneError;
 pub use fonts::FontLibrary;
-pub use scene::{Scene, SceneBuilder};
+pub use scene::SceneBuilder;
```

- [ ] **Step 5: Count groups in the log, and pass the list through**

Replace the whole of `crates/oxmotion-render/src/warnings.rs` with:

`crates/oxmotion-render/src/warnings.rs`:

```rust
use std::collections::HashMap;
use std::fmt;

use oxmotion_core::{SourceLocation, Warning};

/// Collects warnings so that each different one is shown once, with a count. An element
/// that warns usually does so on every frame.
#[derive(Debug, Default)]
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
```

`crates/oxmotion-render/src/frame.rs`:

```diff
@@ -1,8 +1,10 @@
 use std::path::Path;
 
-use oxmotion_core::{CompositionInfo, ElementTree, FontRegistration, FrameBuffer, Warning};
+use oxmotion_core::{
+    CompositionInfo, DisplayList, ElementTree, FontRegistration, FrameBuffer, Warning,
+};
 use oxmotion_js::{JsEngine, JsError, LoadOptions, QuickJsEngine};
 use oxmotion_raster::{CpuRasterizer, Rasterizer};
-use oxmotion_scene::{FontLibrary, Scene, SceneBuilder};
+use oxmotion_scene::{FontLibrary, SceneBuilder};
 
 use crate::RenderError;
@@ -30,11 +32,4 @@ impl Default for RenderOptions {
 }
 
-/// One frame's pixels, and what is worth telling the user about it.
-#[derive(Debug)]
-pub struct RenderedFrame {
-    pub pixels: FrameBuffer,
-    pub warnings: Vec<Warning>,
-}
-
 /// Renders any frame of a project, in any order. It isn't `Send`: each thread that
 /// renders has its own. Use `on_render_thread` for a thread with enough stack.
@@ -67,24 +62,27 @@ impl FrameRenderer {
     }
 
-    pub fn render(&mut self, composition: &str, frame: u32) -> Result<RenderedFrame, RenderError> {
-        let (_, scene) = self.scene(composition, frame)?;
-        let pixels = self
-            .rasterizer
-            .render(&scene.display_list)
-            .map_err(|error| RenderError::Raster { frame, error })?;
-        Ok(RenderedFrame {
-            pixels,
-            warnings: scene.warnings,
-        })
+    /// Draws one frame. What is worth telling the user is added to `warnings`, also when
+    /// the frame fails.
+    pub fn render(
+        &mut self,
+        composition: &str,
+        frame: u32,
+        warnings: &mut Vec<Warning>,
+    ) -> Result<FrameBuffer, RenderError> {
+        let (_, list) = self.scene(composition, frame, warnings)?;
+        self.rasterizer
+            .render(&list)
+            .map_err(|error| RenderError::Raster { frame, error })
     }
 
-    /// A frame's elements and what they draw, without drawing it. The warnings are the
-    /// ones `render` returns.
+    /// A frame's elements and what they draw, without drawing it.
     pub fn scene(
         &mut self,
         composition: &str,
         frame: u32,
-    ) -> Result<(ElementTree, Scene), RenderError> {
-        let output = self.engine.render_frame(composition, frame)?;
+        warnings: &mut Vec<Warning>,
+    ) -> Result<(ElementTree, DisplayList), RenderError> {
+        let mut output = self.engine.render_frame(composition, frame)?;
+        warnings.append(&mut output.warnings);
         let (width, height) = self
             .compositions()
@@ -95,12 +93,9 @@ impl FrameRenderer {
                 JsError::Internal(format!("{composition} was rendered but isn't listed"))
             })?;
-        let mut scene = self
+        let list = self
             .scenes
-            .build(&output.tree, width, height)
+            .build(&output.tree, width, height, warnings)
             .map_err(|error| RenderError::Scene { frame, error })?;
-        let mut warnings = output.warnings;
-        warnings.append(&mut scene.warnings);
-        scene.warnings = warnings;
-        Ok((output.tree, scene))
+        Ok((output.tree, list))
     }
 }
```

`crates/oxmotion-render/src/lib.rs`:

```diff
@@ -8,6 +8,7 @@
 //!     let mut renderer =
 //!         FrameRenderer::load(Path::new("my-video"), "src/index.tsx", RenderOptions::default())?;
-//!     let frame = renderer.render("Intro", 45)?;
-//!     Ok::<_, oxmotion_render::RenderError>(encode_png(&frame.pixels))
+//!     let mut warnings = Vec::new();
+//!     let frame = renderer.render("Intro", 45, &mut warnings)?;
+//!     Ok::<_, oxmotion_render::RenderError>(encode_png(&frame))
 //! })?;
 //! # Ok::<(), oxmotion_render::RenderError>(())
@@ -20,10 +21,12 @@ mod warnings;
 
 pub use error::RenderError;
-pub use frame::{FrameRenderer, RenderOptions, RenderedFrame, on_render_thread};
+pub use frame::{FrameRenderer, RenderOptions, on_render_thread};
 pub use image::encode_png;
-pub use oxmotion_core::{CompositionInfo, ElementTree, FrameBuffer, SourceLocation, Warning};
+pub use oxmotion_core::{
+    CompositionInfo, DisplayList, ElementTree, FrameBuffer, SourceLocation, Warning,
+};
 pub use oxmotion_js::{JsError, LoadOptions};
 pub use oxmotion_media::AssetError;
 pub use oxmotion_raster::RasterError;
-pub use oxmotion_scene::{Scene, SceneError};
+pub use oxmotion_scene::SceneError;
 pub use warnings::WarningLog;
```

`crates/oxmotion/src/still.rs`:

```diff
@@ -4,6 +4,5 @@ use std::path::{Path, PathBuf};
 use clap::Args;
 use oxmotion_render::{
-    FrameRenderer, LoadOptions, RenderError, RenderOptions, WarningLog, encode_png,
-    on_render_thread,
+    FrameRenderer, LoadOptions, RenderOptions, WarningLog, encode_png, on_render_thread,
 };
 
@@ -64,7 +63,8 @@ pub fn run(args: &StillArgs) -> Result<(), CliError> {
         let mut renderer = FrameRenderer::load(&root, ENTRY, options)?;
         warnings.add(renderer.load_warnings().iter().cloned());
-        let frame = renderer.render(&args.composition, args.frame)?;
-        warnings.add(frame.warnings);
-        Ok::<_, RenderError>(frame.pixels)
+        let mut found = Vec::new();
+        let pixels = renderer.render(&args.composition, args.frame, &mut found);
+        warnings.add(found);
+        pixels
     });
     // The warnings come out even when the render fails, since they explain it.
```

- [ ] **Step 6: Run the tests to verify they pass**

Run: `cargo test --workspace` (without `--locked`, because `oxmotion-scene` has a new dependency)
Expected: 277 tests pass.

- [ ] **Step 7: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 8: Commit**

```bash
git add Cargo.toml Cargo.lock crates
git commit -m "feat: warn when a character comes from a font that wasn't named"
```

---

### Task 4: `oxmotion-encode`

`Ffmpeg` finds the program and checks its version. `VideoEncoder` writes frames to its stdin. A thread collects the last 20 lines FFmpeg prints, so that its stderr can't fill up and block it, and so that an error can show them. Dropping an encoder that isn't finished stops FFmpeg and deletes the `.part` file; that is the whole cancellation.

**Files:**
- Create: `crates/oxmotion-encode/Cargo.toml`, `src/lib.rs`, `src/ffmpeg.rs`, `src/encoder.rs`
- Modify: `Cargo.toml`
- Test: the unit tests in those files, `crates/oxmotion-encode/tests/ffmpeg.rs`

**Interfaces:**
- Consumes: nothing from other crates.
- Produces, from `oxmotion_encode`:
  - `Ffmpeg::find() -> Result<Ffmpeg, FfmpegError>`, `version(&self) -> &str`, `FfmpegError::{Missing, TooOld { version }, Broken { message }}`
  - `VideoSettings { width: u32, height: u32, fps: f64, crf: u8 }`
  - `VideoEncoder::start(&Ffmpeg, &VideoSettings, output: &Path) -> Result<Self, EncodeError>`, `write(&mut self, pixels: &[u8]) -> Result<(), EncodeError>`, `finish(self) -> Result<(), EncodeError>`
  - `EncodeError::{OddSize { width, height }, Output { path, error }, Start(io::Error), Failed { status, messages }}`

- [ ] **Step 1: Add the crate with failing tests**

`Cargo.toml`:

```diff
@@ -12,4 +12,5 @@ repository = "https://github.com/ezrabrilliant/oxmotion"
 [workspace.dependencies]
 oxmotion-core = { path = "crates/oxmotion-core" }
+oxmotion-encode = { path = "crates/oxmotion-encode" }
 oxmotion-js = { path = "crates/oxmotion-js" }
 oxmotion-media = { path = "crates/oxmotion-media" }
```

`crates/oxmotion-encode/Cargo.toml`:

```toml
[package]
name = "oxmotion-encode"
description = "Encodes oxmotion frames as video with FFmpeg"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true

[dependencies]
thiserror.workspace = true

[dev-dependencies]
tempfile.workspace = true

[lints]
workspace = true
```

`crates/oxmotion-encode/src/lib.rs`:

```rust
//! Encodes frames as H.264 video with the FFmpeg program.

mod encoder;
mod ffmpeg;

pub use encoder::{EncodeError, VideoEncoder, VideoSettings};
pub use ffmpeg::{Ffmpeg, FfmpegError};
```

`crates/oxmotion-encode/src/ffmpeg.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_versions_of_common_builds() {
        for (line, expected, number) in [
            (
                "ffmpeg version 9.0.1-full_build-www.gyan.dev Copyright (c) 2000-2026",
                "9.0.1-full_build-www.gyan.dev",
                Some(9),
            ),
            (
                "ffmpeg version 6.1.1-3ubuntu5 Copyright (c) 2000-2023",
                "6.1.1-3ubuntu5",
                Some(6),
            ),
            (
                "ffmpeg version n7.1 Copyright (c) 2000-2024",
                "n7.1",
                Some(7),
            ),
            (
                "ffmpeg version 4.4.2-0ubuntu0.22.04.1 Copyright",
                "4.4.2-0ubuntu0.22.04.1",
                Some(4),
            ),
            (
                "ffmpeg version N-118315-g4f3c9f2061 Copyright",
                "N-118315-g4f3c9f2061",
                None,
            ),
            (
                "ffmpeg version git-2024-01-01-abc Copyright",
                "git-2024-01-01-abc",
                None,
            ),
        ] {
            assert_eq!(version(line), Some(expected));
            assert_eq!(major(expected), number, "{expected}");
        }
        assert_eq!(version("something else"), None);
        assert_eq!(version(""), None);
    }

    #[test]
    fn a_missing_program_comes_with_an_install_hint() {
        let error = Ffmpeg::check("oxmotion-has-no-such-program".into()).unwrap_err();
        assert_eq!(error, FfmpegError::Missing);
        let message = error.to_string();
        assert!(message.starts_with("oxmotion needs FFmpeg 6 or newer to write videos, but there is no ffmpeg on the PATH. Install it with"), "{message}");
    }

    #[test]
    fn an_old_version_is_named() {
        let error = FfmpegError::TooOld {
            version: "4.4.2".into(),
        };
        assert!(
            error
                .to_string()
                .contains("the ffmpeg on the PATH is version 4.4.2. Install it with")
        );
    }

    #[test]
    fn a_program_that_is_not_ffmpeg_is_an_error() {
        // cargo is always there while tests run, and it doesn't know `-version`.
        let error = Ffmpeg::check(env!("CARGO").into()).unwrap_err();
        assert!(matches!(error, FfmpegError::Broken { .. }), "{error}");
    }
}
```

`crates/oxmotion-encode/src/encoder.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broadcast_frame_rates_are_exact() {
        for (fps, expected) in [
            (30.0, "30"),
            (29.97, "30000/1001"),
            (23.976, "24000/1001"),
            (59.94, "60000/1001"),
            (12.5, "12.5"),
            (29.5, "29.5"),
        ] {
            assert_eq!(frame_rate(fps), expected);
        }
    }

    #[test]
    fn describes_the_video_to_ffmpeg() {
        let arguments = arguments(&VideoSettings {
            width: 1920,
            height: 1080,
            fps: 30.0,
            crf: 20,
        })
        .join(" ");
        assert!(arguments.contains("-f rawvideo -pix_fmt rgba -s 1920x1080 -r 30 -i -"));
        assert!(arguments.contains("-c:v libx264 -preset medium -crf 20"));
        assert!(arguments.contains(
            "out_color_matrix=bt709:out_range=tv,format=yuv420p,setparams=colorspace=bt709"
        ));
    }
}
```

`crates/oxmotion-encode/tests/ffmpeg.rs`:

```rust
//! These tests run FFmpeg, so a plain `cargo test` skips them:
//! `cargo test --workspace -- --ignored`

use std::path::Path;
use std::process::Command;

use oxmotion_encode::{EncodeError, Ffmpeg, VideoEncoder, VideoSettings};

const SIZE: usize = 64;

fn settings() -> VideoSettings {
    VideoSettings {
        width: SIZE as u32,
        height: SIZE as u32,
        fps: 30.0,
        crf: 18,
    }
}

fn frame(color: [u8; 4]) -> Vec<u8> {
    color.repeat(SIZE * SIZE)
}

fn start(output: &Path) -> Result<VideoEncoder, EncodeError> {
    VideoEncoder::start(&Ffmpeg::find().unwrap(), &settings(), output)
}

fn files(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// The RGB colour in the middle of each frame, decoded like a player would.
fn colors(video: &Path) -> Vec<[u8; 3]> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(video)
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    let middle = 3 * (SIZE * SIZE / 2 + SIZE / 2);
    output
        .stdout
        .chunks(3 * SIZE * SIZE)
        .map(|frame| frame[middle..][..3].try_into().unwrap())
        .collect()
}

#[test]
#[ignore = "needs FFmpeg"]
fn colours_survive_and_transparency_becomes_black() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("new/folder/video.mp4");
    let mut encoder = start(&output).unwrap();
    let opaque = [[124, 92, 255], [255, 0, 0], [0, 255, 0], [15, 23, 42]];
    for [r, g, b] in opaque {
        encoder.write(&frame([r, g, b, 255])).unwrap();
    }
    // Half transparent red, premultiplied.
    encoder.write(&frame([128, 0, 0, 128])).unwrap();
    encoder.finish().unwrap();
    assert_eq!(files(output.parent().unwrap()), ["video.mp4"]);

    let expected = opaque.into_iter().chain([[128, 0, 0]]);
    let decoded = colors(&output);
    assert_eq!(decoded.len(), 5);
    for (actual, expected) in decoded.iter().zip(expected) {
        let close = actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 4);
        assert!(close, "{actual:?} isn't close to {expected:?}");
    }
}

#[test]
#[ignore = "needs FFmpeg"]
fn an_unfinished_video_leaves_the_old_one_alone() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("video.mp4");
    std::fs::write(&output, "the old video").unwrap();
    let mut encoder = start(&output).unwrap();
    encoder.write(&frame([255; 4])).unwrap();
    assert_eq!(files(dir.path()), ["video.mp4", "video.mp4.part"]);
    drop(encoder);
    assert_eq!(files(dir.path()), ["video.mp4"]);
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "the old video");

    let mut encoder = start(&output).unwrap();
    encoder.write(&frame([255; 4])).unwrap();
    encoder.finish().unwrap();
    assert_eq!(files(dir.path()), ["video.mp4"]);
    assert_eq!(colors(&output).len(), 1);
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_failure_shows_what_ffmpeg_printed() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("video.mp4");
    let wrong = VideoSettings {
        height: 0,
        ..settings()
    };
    let mut encoder = VideoEncoder::start(&Ffmpeg::find().unwrap(), &wrong, &output).unwrap();
    // FFmpeg may stop before or after it has read the first frames.
    let result = (0..50).try_for_each(|_| encoder.write(&frame([255; 4])));
    let error = result.and_then(|()| encoder.finish()).unwrap_err();
    let EncodeError::Failed { status, messages } = &error else {
        panic!("{error}");
    };
    assert!(!status.success());
    assert!(messages.contains("64x0"), "{messages}");
    assert_eq!(files(dir.path()), [""; 0]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn bad_sizes_and_paths_fail_before_the_first_frame() {
    let dir = tempfile::tempdir().unwrap();
    let odd = VideoSettings {
        width: 63,
        ..settings()
    };
    let error = VideoEncoder::start(&Ffmpeg::find().unwrap(), &odd, &dir.path().join("a.mp4"));
    assert_eq!(
        error.err().unwrap().to_string(),
        "an MP4 video needs an even width and height, but this one is 63x64"
    );
    std::fs::write(dir.path().join("file"), "").unwrap();
    let error = start(&dir.path().join("file/a.mp4")).err().unwrap();
    assert!(matches!(error, EncodeError::Output { .. }), "{error}");
    assert_eq!(files(dir.path()), ["file"]);
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-encode`
Expected: it doesn't compile: `unresolved imports 'encoder::EncodeError', 'encoder::VideoEncoder', …` and `'ffmpeg::Ffmpeg', 'ffmpeg::FfmpegError'`.

- [ ] **Step 3: Implement the encoder**

Above the tests in each file:

`crates/oxmotion-encode/src/ffmpeg.rs`, above the tests:

```rust
use std::ffi::OsString;
use std::process::{Command, Stdio};

/// The oldest major version oxmotion supports.
const OLDEST: u32 = 6;

/// An FFmpeg program that is new enough.
#[derive(Debug, Clone)]
pub struct Ffmpeg {
    program: OsString,
    version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FfmpegError {
    #[error(
        "oxmotion needs FFmpeg {OLDEST} or newer to write videos, but there is no ffmpeg on the PATH. {}",
        install_hint()
    )]
    Missing,

    #[error(
        "oxmotion needs FFmpeg {OLDEST} or newer to write videos, but the ffmpeg on the PATH is version {version}. {}",
        install_hint()
    )]
    TooOld { version: String },

    #[error("can't run ffmpeg: {message}")]
    Broken { message: String },
}

fn install_hint() -> &'static str {
    if cfg!(windows) {
        "Install it with: winget install Gyan.FFmpeg"
    } else if cfg!(target_os = "macos") {
        "Install it with: brew install ffmpeg"
    } else {
        "Install it with your package manager, for example: sudo apt install ffmpeg"
    }
}

impl Ffmpeg {
    /// Finds `ffmpeg` on the PATH and checks its version.
    pub fn find() -> Result<Self, FfmpegError> {
        Self::check("ffmpeg".into())
    }

    fn check(program: OsString) -> Result<Self, FfmpegError> {
        let broken = |message: String| FfmpegError::Broken { message };
        let output = Command::new(&program)
            .arg("-version")
            .stdin(Stdio::null())
            .output()
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => FfmpegError::Missing,
                _ => broken(error.to_string()),
            })?;
        let text = String::from_utf8_lossy(&output.stdout);
        let version = version(&text).ok_or_else(|| {
            let line = text.lines().next().unwrap_or_default();
            broken(format!("`ffmpeg -version` printed {line:?}"))
        })?;
        if major(version).is_some_and(|major| major < OLDEST) {
            return Err(FfmpegError::TooOld {
                version: version.to_string(),
            });
        }
        Ok(Ffmpeg {
            version: version.to_string(),
            program,
        })
    }

    /// As FFmpeg prints it, such as `7.1` or `N-118315-g4f3c9f2061`.
    pub fn version(&self) -> &str {
        &self.version
    }

    pub(crate) fn command(&self) -> Command {
        Command::new(&self.program)
    }
}

/// The version in the first line of `ffmpeg -version`.
fn version(text: &str) -> Option<&str> {
    let line = text.lines().next()?;
    line.strip_prefix("ffmpeg version ")?.split(' ').next()
}

/// The major version of a release. Builds from FFmpeg's repository have none
/// (`N-118315-g…`, `git-2024-…`); they are newer than any release at their time.
fn major(version: &str) -> Option<u32> {
    let number = version.strip_prefix('n').unwrap_or(version);
    let end = number
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(number.len());
    number[..end].parse().ok()
}
```

`crates/oxmotion-encode/src/encoder.rs`, above the tests:

```rust
use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ExitStatus, Stdio};
use std::thread::JoinHandle;

use crate::Ffmpeg;

/// How many lines of FFmpeg's messages an error shows.
const LAST_LINES: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub struct VideoSettings {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// x264's quality: 0 is lossless, 51 the worst, and 18 looks lossless to most people.
    pub crf: u8,
}

#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    /// H.264 in its common form (yuv420p) stores colours for blocks of 2×2 pixels.
    #[error("an MP4 video needs an even width and height, but this one is {width}x{height}")]
    OddSize { width: u32, height: u32 },

    #[error("can't write {}: {error}", path.display())]
    Output { path: PathBuf, error: io::Error },

    #[error("can't run ffmpeg: {0}")]
    Start(io::Error),

    #[error("ffmpeg stopped with {status}. The last lines it printed:\n{messages}")]
    Failed {
        status: ExitStatus,
        messages: String,
    },
}

/// Writes an H.264 MP4 file, one frame after the other.
///
/// The video goes to `<output>.part`, which gets its real name in `finish`. Dropping an
/// encoder without finishing it stops FFmpeg and deletes that file, so a failed render
/// leaves nothing behind and never damages an older video.
pub struct VideoEncoder {
    child: Child,
    /// `None` once all frames are written.
    frames: Option<ChildStdin>,
    /// Collects the last lines FFmpeg prints.
    messages: Option<JoinHandle<VecDeque<String>>>,
    output: PathBuf,
    part: PathBuf,
    finished: bool,
}

impl VideoEncoder {
    /// Starts FFmpeg. Missing folders of `output` are created.
    pub fn start(
        ffmpeg: &Ffmpeg,
        settings: &VideoSettings,
        output: &Path,
    ) -> Result<Self, EncodeError> {
        let VideoSettings { width, height, .. } = *settings;
        if width % 2 != 0 || height % 2 != 0 {
            return Err(EncodeError::OddSize { width, height });
        }
        let mut part = OsString::from(output);
        part.push(".part");
        let part = PathBuf::from(part);
        let folder = output.parent().unwrap_or(Path::new(""));
        // Creating the file here gives a clear error when the path can't be written.
        fs::create_dir_all(folder)
            .and_then(|()| fs::File::create(&part))
            .map_err(|error| EncodeError::Output {
                path: output.to_path_buf(),
                error,
            })?;
        let mut child = ffmpeg
            .command()
            .args(arguments(settings))
            .arg(&part)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                let _ = fs::remove_file(&part);
                EncodeError::Start(error)
            })?;
        let messages = child.stderr.take().map(|stderr| {
            std::thread::spawn(move || {
                let mut last = VecDeque::with_capacity(LAST_LINES);
                for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                    if last.len() == LAST_LINES {
                        last.pop_front();
                    }
                    let line = String::from_utf8_lossy(&line);
                    last.push_back(line.trim_end().to_string());
                }
                last
            })
        });
        Ok(VideoEncoder {
            frames: child.stdin.take(),
            child,
            messages,
            output: output.to_path_buf(),
            part,
            finished: false,
        })
    }

    /// Adds a frame: premultiplied RGBA, 8 bits per channel, as large as the settings
    /// say. Transparent areas become black.
    pub fn write(&mut self, pixels: &[u8]) -> Result<(), EncodeError> {
        let written = match &mut self.frames {
            Some(frames) => frames.write_all(pixels),
            None => Ok(()),
        };
        // FFmpeg only closes its end when it stops, and then it says why.
        written.map_err(|error| match self.wait() {
            Ok(()) => EncodeError::Start(error),
            Err(error) => error,
        })
    }

    /// Waits until FFmpeg has written the file, and gives it its name.
    pub fn finish(mut self) -> Result<(), EncodeError> {
        self.wait()?;
        fs::rename(&self.part, &self.output).map_err(|error| EncodeError::Output {
            path: self.output.clone(),
            error,
        })?;
        self.finished = true;
        Ok(())
    }

    /// Ends the video and waits for FFmpeg.
    fn wait(&mut self) -> Result<(), EncodeError> {
        self.frames = None;
        let status = self.child.wait().map_err(EncodeError::Start)?;
        if status.success() {
            return Ok(());
        }
        let messages = self.messages.take().and_then(|thread| thread.join().ok());
        let lines: Vec<String> = messages.unwrap_or_default().into();
        Err(EncodeError::Failed {
            status,
            messages: lines.join("\n"),
        })
    }
}

impl Drop for VideoEncoder {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.child.kill();
            // The file can only be deleted once FFmpeg has let go of it.
            let _ = self.child.wait();
            let _ = fs::remove_file(&self.part);
        }
    }
}

/// Everything but the program and the output file.
fn arguments(settings: &VideoSettings) -> Vec<String> {
    // Without a matrix, FFmpeg converts colours the way SD video needs and doesn't say so
    // in the file. Players assume BT.709 for HD, so colours would shift.
    let colors = "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,\
        setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv";
    let size = format!("{}x{}", settings.width, settings.height);
    let rate = frame_rate(settings.fps);
    let crf = settings.crf.to_string();
    [
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &size,
        "-r",
        &rate,
        "-i",
        "-",
        "-vf",
        colors,
        "-c:v",
        "libx264",
        "-preset",
        "medium",
        "-crf",
        &crf,
        // Puts the index first, so that a video starts playing while it downloads.
        "-movflags",
        "+faststart",
        "-f",
        "mp4",
    ]
    .map(str::to_string)
    .to_vec()
}

/// 29.97 stands for 30000/1001 in video, and so do its relatives.
fn frame_rate(fps: f64) -> String {
    let nominal = fps.ceil();
    if fps != nominal && (nominal * 1000.0 / 1001.0 - fps).abs() < 0.005 {
        format!("{}/1001", nominal * 1000.0)
    } else {
        fps.to_string()
    }
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-encode -- --include-ignored`
Expected: 10 tests pass, 4 of them with the real FFmpeg. This needs FFmpeg 6 or newer on the `PATH`.

- [ ] **Step 5: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml Cargo.lock crates/oxmotion-encode
git commit -m "feat(encode): write H.264 videos with FFmpeg"
```

---

### Task 5: Rendering frames in parallel

`Window` holds the rules of spec 7.1 in a small state machine without any waiting (`State`), so a test can try 500 random schedules. Around it there is one mutex and one condition variable.

Three things can go wrong with threads here, and each has a test:
- A thread that panics never hands in its frame, and the writer would wait forever. `StopOnDrop` sends everyone home.
- A callback that fails or panics leaves workers waiting for room. The same guard wakes them.
- After a cancellation, nobody signals the condition variable. Waiting threads look at the flag every 50 ms.

**Files:**
- Create: `crates/oxmotion-render/src/window.rs`, `src/project.rs`
- Modify: `crates/oxmotion-render/Cargo.toml`, `src/lib.rs`, `src/frame.rs`, `src/error.rs`
- Test: the unit tests in the new files, `crates/oxmotion-render/tests/parallel.rs`

**Interfaces:**
- Consumes: `FrameRenderer::render` (Task 3), `FontLibrary: Clone + Send + Sync`.
- Produces, from `oxmotion_render`:
  - `Project::load(root: &Path, entry: &str, options: RenderOptions) -> Result<Self, RenderError>`, `compositions()`, `composition(id) -> Result<&CompositionInfo, RenderError>`, `warnings()`, `renderer(&self) -> Result<FrameRenderer, RenderError>`
  - `Project::render_frames<E: From<RenderError>>(&self, composition: &str, frames: RangeInclusive<u32>, concurrency: usize, cancelled: &AtomicBool, each: impl FnMut(RenderedFrame) -> Result<(), E>) -> Result<(), E>`
  - `RenderedFrame { frame: u32, pixels: Result<FrameBuffer, RenderError>, warnings: Vec<Warning> }`
  - `RenderError::Cancelled`

- [ ] **Step 1: Write the failing tests**

`crates/oxmotion-render/Cargo.toml`:

```diff
@@ -18,4 +18,5 @@ thiserror.workspace = true
 
 [dev-dependencies]
+serde_json.workspace = true
 insta.workspace = true
 tempfile.workspace = true
```

`crates/oxmotion-render/src/lib.rs`:

```diff
@@ -18,5 +18,7 @@ mod error;
 mod frame;
 mod image;
+mod project;
 mod warnings;
+mod window;
 
 pub use error::RenderError;
@@ -30,3 +32,4 @@ pub use oxmotion_media::AssetError;
 pub use oxmotion_raster::RasterError;
 pub use oxmotion_scene::SceneError;
+pub use project::{Project, RenderedFrame};
 pub use warnings::WarningLog;
```

`crates/oxmotion-render/src/window.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    /// A small random number generator, so that a failure can be repeated.
    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (self.0 >> 33) as usize % limit
        }
    }

    #[test]
    fn frames_that_finish_in_any_order_come_out_in_order() {
        for seed in 0..500 {
            let mut random = Random(seed);
            let count = random.below(40) as u32;
            let size = 1 + random.below(8) as u32;
            let cancelled = AtomicBool::new(false);
            let window = Window::new(count, size, &cancelled);
            let mut state = window.state.into_inner().unwrap();
            let mut working = Vec::new();
            let mut written = Vec::new();
            loop {
                match random.below(3) {
                    0 => {
                        if let Step::Go(frame) = state.claim() {
                            working.push(frame);
                        }
                    }
                    1 if !working.is_empty() => {
                        let frame = working.swap_remove(random.below(working.len()));
                        state.ready.insert(frame, frame);
                    }
                    _ => match state.take() {
                        Step::Go(frame) => written.push(frame),
                        Step::Wait => {}
                        Step::End => break,
                    },
                }
                let started = working.len() + state.ready.len() + usize::from(state.writing);
                assert!(started <= size as usize, "seed {seed}: {state:?}");
            }
            assert_eq!(written, (0..count).collect::<Vec<u32>>(), "seed {seed}");
        }
    }

    #[test]
    fn threads_share_the_work_and_the_writer_sees_every_frame_once() {
        let cancelled = AtomicBool::new(false);
        let window = Window::new(200, 6, &cancelled);
        let mut frames = Vec::new();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while let Some(frame) = window.claim() {
                        window.put(frame, frame * 10);
                    }
                });
            }
            while let Some(result) = window.take() {
                frames.push(result);
            }
        });
        assert_eq!(frames, (0..200).map(|f| f * 10).collect::<Vec<u32>>());
    }

    #[test]
    fn stopping_and_cancelling_wake_everyone_up() {
        for cancel in [false, true] {
            let cancelled = AtomicBool::new(false);
            let window: Window<'_, u32> = Window::new(10, 1, &cancelled);
            assert_eq!(window.claim(), Some(0));
            std::thread::scope(|scope| {
                // One waits for room, the other for frame 0.
                let worker = scope.spawn(|| window.claim());
                let writer = scope.spawn(|| window.take());
                if cancel {
                    cancelled.store(true, Ordering::Relaxed);
                } else {
                    window.stop();
                }
                assert_eq!(worker.join().unwrap(), None);
                assert_eq!(writer.join().unwrap(), None);
            });
        }
    }
}
```

`crates/oxmotion-render/src/project.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_limited_by_memory() {
        let info = |width, height| CompositionInfo {
            id: "Main".into(),
            width,
            height,
            fps: 30.0,
            duration_in_frames: 100,
            default_props: serde_json::Value::Null,
        };
        assert_eq!(window_size(8, &info(1920, 1080)), 16);
        // 33 MB for each frame.
        assert_eq!(window_size(15, &info(3840, 2160)), 16);
        assert_eq!(window_size(4, &info(16384, 16384)), 0);
    }
}
```

`crates/oxmotion-render/tests/parallel.rs`:

```rust
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use oxmotion_render::{Project, RenderError, RenderOptions, RenderedFrame};

/// Writes a project with a composition of 40 frames, whose `src/Main.tsx` is `main`.
fn project(main: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    write(
        "src/index.tsx",
        r#"import { Composition } from "oxmotion";
import { Main } from "./Main";
export default <Composition id="Main" component={Main} width={40} height={2} fps={30} durationInFrames={40} />;
"#,
    );
    write("src/Main.tsx", main);
    dir
}

fn load(root: &Path) -> Project {
    let options = RenderOptions {
        system_fonts: false,
        ..RenderOptions::default()
    };
    Project::load(root, "src/index.tsx", options).unwrap()
}

/// Frame n is n pixels of red. Some frames take longer, so they finish out of order.
const BARS: &str = r#"import { Box, useCurrentFrame } from "oxmotion";
export const Main = () => {
  const frame = useCurrentFrame();
  let sum = 0;
  for (let i = 0; i < (frame % 5) * 20000; i++) sum += i;
  return <Box style={{ width: frame, height: 2, background: "red", zIndex: frame }} />;
};
"#;

fn red_pixels(frame: &RenderedFrame) -> usize {
    let pixels = &frame.pixels.as_ref().unwrap().pixels;
    pixels.chunks(4).filter(|p| p[0] == 255).count() / 2
}

#[test]
fn frames_arrive_in_order_with_their_warnings() {
    let dir = project(BARS);
    let project = load(dir.path());
    for concurrency in [1, 6, 1000] {
        let mut seen = Vec::new();
        project
            .render_frames(
                "Main",
                3..=39,
                concurrency,
                &AtomicBool::new(false),
                |frame| {
                    assert_eq!(red_pixels(&frame), frame.frame as usize);
                    assert_eq!(frame.warnings.len(), 1);
                    seen.push(frame.frame);
                    Ok::<_, RenderError>(())
                },
            )
            .unwrap();
        assert_eq!(
            seen,
            (3..=39).collect::<Vec<u32>>(),
            "{concurrency} threads"
        );
    }
}

#[test]
fn the_first_failing_frame_is_reported_whatever_finishes_first() {
    let dir = project(
        r#"import { Box, useCurrentFrame } from "oxmotion";
export const Main = () => {
  const frame = useCurrentFrame();
  let sum = 0;
  for (let i = 0; i < 20000 * (20 - frame); i++) sum += i;
  if (frame >= 7) throw new Error("boom " + frame);
  return <Box />;
};
"#,
    );
    let mut good = 0;
    let error = load(dir.path())
        .render_frames("Main", 0..=39, 8, &AtomicBool::new(false), |frame| {
            frame.pixels?;
            good += 1;
            Ok::<_, RenderError>(())
        })
        .unwrap_err();
    assert_eq!(good, 7);
    assert!(error.to_string().contains("boom 7"), "{error}");
}

#[test]
fn cancelling_ends_the_work_soon() {
    let dir = project(BARS);
    let cancelled = AtomicBool::new(false);
    let start = Instant::now();
    let error = load(dir.path())
        .render_frames("Main", 0..=39, 4, &cancelled, |frame| {
            if frame.frame == 2 {
                cancelled.store(true, Ordering::Relaxed);
            }
            Ok::<_, RenderError>(())
        })
        .unwrap_err();
    assert!(matches!(error, RenderError::Cancelled), "{error}");
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn ranges_must_exist() {
    let dir = project(BARS);
    let project = load(dir.path());
    let render = |id: &str, frames| {
        project
            .render_frames(id, frames, 2, &AtomicBool::new(false), |_| {
                Ok::<_, RenderError>(())
            })
            .map_err(|error| error.to_string())
    };
    assert_eq!(
        render("Main", 10..=40),
        Err("composition \"Main\" has 40 frames, so frame 40 doesn't exist".into())
    );
    assert_eq!(
        render("Intro", 0..=1),
        Err("there is no composition \"Intro\"; available: Main".into())
    );
}

#[test]
#[should_panic(expected = "the callback panics")]
fn a_panic_in_the_callback_does_not_hang() {
    let dir = project(BARS);
    let _ = load(dir.path()).render_frames(
        "Main",
        0..=39,
        4,
        &AtomicBool::new(false),
        |_| -> Result<(), RenderError> { panic!("the callback panics") },
    );
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-render`
Expected: it doesn't compile: `unresolved imports 'project::Project', 'project::RenderedFrame'`.

- [ ] **Step 3: Implement the window**

`crates/oxmotion-render/src/window.rs`, above the tests:

```rust
//! Puts the frames that workers finish in any order back in order.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How long a waiting thread sleeps before it looks for a cancellation again.
const CANCEL_CHECK: Duration = Duration::from_millis(50);

/// What a thread can do next.
#[derive(Debug, PartialEq)]
enum Step<T> {
    Go(T),
    Wait,
    End,
}

/// The rules of the window, without any waiting.
#[derive(Debug)]
struct State<T> {
    /// How many frames there are.
    count: u32,
    /// How many frames may be started and not written yet.
    size: u32,
    /// The next frame to start.
    next: u32,
    /// How many frames are written; the writer is busy with, or waits for, this one.
    written: u32,
    /// Whether the writer has got frame `written` already.
    writing: bool,
    /// Finished frames that wait for their turn.
    ready: BTreeMap<u32, T>,
    stopped: bool,
}

impl<T> State<T> {
    /// The next frame for a worker.
    fn claim(&mut self) -> Step<u32> {
        if self.stopped || self.next == self.count {
            return Step::End;
        }
        if self.next >= self.written + self.size {
            return Step::Wait;
        }
        self.next += 1;
        Step::Go(self.next - 1)
    }

    /// The next frame for the writer, which is done with the one before it.
    fn take(&mut self) -> Step<T> {
        if std::mem::take(&mut self.writing) {
            self.written += 1;
        }
        if self.stopped || self.written == self.count {
            return Step::End;
        }
        match self.ready.remove(&self.written) {
            Some(frame) => {
                self.writing = true;
                Step::Go(frame)
            }
            None => Step::Wait,
        }
    }
}

/// Hands out frame numbers to workers, and their results to one writer in order.
///
/// A worker may only start a frame that is less than `size` frames ahead of the last
/// written one. If the writer is the slow part, workers wait instead of filling memory.
pub(crate) struct Window<'a, T> {
    state: Mutex<State<T>>,
    changed: Condvar,
    cancelled: &'a AtomicBool,
}

impl<'a, T> Window<'a, T> {
    pub(crate) fn new(count: u32, size: u32, cancelled: &'a AtomicBool) -> Self {
        Window {
            state: Mutex::new(State {
                count,
                size: size.max(1),
                next: 0,
                written: 0,
                writing: false,
                ready: BTreeMap::new(),
                stopped: false,
            }),
            changed: Condvar::new(),
            cancelled,
        }
    }

    /// The next frame to render, once there is room for it. `None` when there are no more
    /// frames, or after `stop` or a cancellation.
    pub(crate) fn claim(&self) -> Option<u32> {
        self.wait_for(State::claim)
    }

    /// Hands in what became of a claimed frame.
    pub(crate) fn put(&self, frame: u32, result: T) {
        self.lock().ready.insert(frame, result);
        self.changed.notify_all();
    }

    /// The next frame to write. Calling it again says that the last one is written.
    /// `None` after the last frame, or after `stop` or a cancellation.
    pub(crate) fn take(&self) -> Option<T> {
        self.wait_for(State::take)
    }

    /// Sends everyone home.
    pub(crate) fn stop(&self) {
        self.lock().stopped = true;
        self.changed.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        // Nothing panics while it holds the lock, so the state is always whole.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait_for<R>(&self, mut step: impl FnMut(&mut State<T>) -> Step<R>) -> Option<R> {
        let mut state = self.lock();
        loop {
            if self.cancelled.load(Ordering::Relaxed) {
                state.stopped = true;
            }
            let written = state.written;
            let next = step(&mut state);
            if state.written != written || state.stopped {
                self.changed.notify_all();
            }
            match next {
                Step::Go(value) => return Some(value),
                Step::End => return None,
                Step::Wait => {
                    let waited = self.changed.wait_timeout(state, CANCEL_CHECK);
                    state = waited.unwrap_or_else(PoisonError::into_inner).0;
                }
            }
        }
    }
}
```

- [ ] **Step 4: Implement the project**

`crates/oxmotion-render/src/project.rs`, above the tests:

```rust
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use oxmotion_core::{CompositionInfo, FrameBuffer, Warning};
use oxmotion_js::{JsEngine, JsError, QuickJsEngine};
use oxmotion_scene::FontLibrary;

use crate::frame::{load_fonts, render_thread};
use crate::window::Window;
use crate::{FrameRenderer, RenderError, RenderOptions};

/// The most memory for frames that are started and not written yet.
const MAX_WINDOW_BYTES: u64 = 512 << 20;

/// A project whose compositions and fonts are known. Many threads can use it at once:
/// each gets its own `renderer`, and the font files are read only once.
pub struct Project {
    root: PathBuf,
    entry: String,
    options: RenderOptions,
    compositions: Vec<CompositionInfo>,
    warnings: Vec<Warning>,
    fonts: FontLibrary,
}

/// What became of one frame.
pub struct RenderedFrame {
    /// Its number in the composition.
    pub frame: u32,
    pub pixels: Result<FrameBuffer, RenderError>,
    /// What is worth telling the user, also when the frame failed.
    pub warnings: Vec<Warning>,
}

impl Project {
    /// Loads the project at `root`, whose compositions are registered in `entry` (such as
    /// `src/index.tsx`), and its fonts.
    pub fn load(root: &Path, entry: &str, options: RenderOptions) -> Result<Self, RenderError> {
        crate::on_render_thread(|| {
            let engine = QuickJsEngine::load(root, entry, options.js.clone())?;
            Ok(Project {
                root: root.to_path_buf(),
                entry: entry.to_string(),
                compositions: engine.compositions().to_vec(),
                warnings: engine.load_warnings().to_vec(),
                fonts: load_fonts(root, engine.fonts(), options.system_fonts)?,
                options,
            })
        })
    }

    pub fn compositions(&self) -> &[CompositionInfo] {
        &self.compositions
    }

    pub fn composition(&self, id: &str) -> Result<&CompositionInfo, RenderError> {
        let found = self.compositions.iter().find(|c| c.id == id);
        found.ok_or_else(|| {
            RenderError::Js(JsError::UnknownComposition {
                id: id.to_string(),
                available: self.compositions.iter().map(|c| c.id.clone()).collect(),
            })
        })
    }

    /// Problems found while loading that didn't stop it.
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// A renderer for this thread, which needs a large stack: see `on_render_thread`.
    pub fn renderer(&self) -> Result<FrameRenderer, RenderError> {
        FrameRenderer::with_fonts(
            &self.root,
            &self.entry,
            self.options.clone(),
            self.fonts.clone(),
        )
    }

    /// Renders `frames` on several threads, and calls `each` on this thread with every
    /// frame, in order. An error from `each` ends the work.
    ///
    /// `concurrency` threads render one frame each at a time. Once `cancelled` is true,
    /// nothing new starts, and the result is `RenderError::Cancelled`.
    pub fn render_frames<E: From<RenderError>>(
        &self,
        composition: &str,
        frames: RangeInclusive<u32>,
        concurrency: usize,
        cancelled: &AtomicBool,
        mut each: impl FnMut(RenderedFrame) -> Result<(), E>,
    ) -> Result<(), E> {
        let info = self.composition(composition)?;
        if frames.is_empty() {
            return Ok(());
        }
        let (first, last) = frames.into_inner();
        if last >= info.duration_in_frames {
            return Err(RenderError::Js(JsError::FrameOutOfRange {
                id: info.id.clone(),
                frame: last,
                duration: info.duration_in_frames,
            })
            .into());
        }
        let count = last - first + 1;
        let workers = concurrency.clamp(1, count as usize);
        let window = Window::new(count, window_size(workers, info), cancelled);
        std::thread::scope(|scope| {
            let _stop = StopOnDrop(&window);
            for _ in 0..workers {
                let work = || self.work(composition, first, &window);
                render_thread()
                    .spawn_scoped(scope, work)
                    .expect("the system can start a thread");
            }
            while let Some(frame) = window.take() {
                each(frame)?;
            }
            if cancelled.load(Ordering::Relaxed) {
                return Err(RenderError::Cancelled.into());
            }
            Ok(())
        })
    }

    /// Renders one frame after the other, until there are no more.
    fn work(&self, composition: &str, first: u32, window: &Window<'_, RenderedFrame>) {
        // If this thread panics, its frame never arrives, and the writer mustn't wait for
        // it. The scope passes the panic on.
        let stop = StopOnDrop(window);
        let mut renderer = None;
        while let Some(index) = window.claim() {
            let frame = first + index;
            let mut warnings = Vec::new();
            let loaded = match &mut renderer {
                Some(renderer) => Ok(renderer),
                None => self.renderer().map(|new| renderer.insert(new)),
            };
            let pixels =
                loaded.and_then(|renderer| renderer.render(composition, frame, &mut warnings));
            window.put(
                index,
                RenderedFrame {
                    frame,
                    pixels,
                    warnings,
                },
            );
        }
        // The other workers may still be busy with the last frames.
        std::mem::forget(stop);
    }
}

struct StopOnDrop<'a, 'b, T>(&'a Window<'b, T>);

impl<T> Drop for StopOnDrop<'_, '_, T> {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// Twice as many frames as workers, so that nobody waits for a slow frame, unless they
/// need too much memory.
fn window_size(workers: usize, info: &CompositionInfo) -> u32 {
    let frame_bytes = u64::from(info.width) * u64::from(info.height) * 4;
    let fits = MAX_WINDOW_BYTES / frame_bytes.max(1);
    u32::try_from(fits.min(2 * workers as u64)).unwrap_or(u32::MAX)
}
```

`crates/oxmotion-render/src/frame.rs`:

```diff
@@ -46,9 +46,24 @@ impl FrameRenderer {
         let engine = QuickJsEngine::load(root, entry, options.js)?;
         let fonts = load_fonts(root, engine.fonts(), options.system_fonts)?;
-        Ok(FrameRenderer {
+        Ok(Self::new(engine, fonts, options.raster_threads))
+    }
+
+    /// Like `load`, with fonts that were read before.
+    pub(crate) fn with_fonts(
+        root: &Path,
+        entry: &str,
+        options: RenderOptions,
+        fonts: FontLibrary,
+    ) -> Result<Self, RenderError> {
+        let engine = QuickJsEngine::load(root, entry, options.js)?;
+        Ok(Self::new(engine, fonts, options.raster_threads))
+    }
+
+    fn new(engine: QuickJsEngine, fonts: FontLibrary, raster_threads: u16) -> Self {
+        FrameRenderer {
             engine,
             scenes: SceneBuilder::new(fonts),
-            rasterizer: CpuRasterizer::new(options.raster_threads),
-        })
+            rasterizer: CpuRasterizer::new(raster_threads),
+        }
     }
 
@@ -102,5 +117,5 @@ impl FrameRenderer {
 
 /// Reads the files of every `loadFont()` call.
-fn load_fonts(
+pub(crate) fn load_fonts(
     root: &Path,
     registrations: &[FontRegistration],
@@ -128,7 +143,5 @@ fn load_fonts(
 pub fn on_render_thread<T: Send>(work: impl FnOnce() -> T + Send) -> T {
     std::thread::scope(|scope| {
-        let thread = std::thread::Builder::new()
-            .name("oxmotion-render".into())
-            .stack_size(STACK_BYTES)
+        let thread = render_thread()
             .spawn_scoped(scope, work)
             .expect("the system can start a thread");
@@ -138,2 +151,9 @@ pub fn on_render_thread<T: Send>(work: impl FnOnce() -> T + Send) -> T {
     })
 }
+
+/// A thread that can run a `FrameRenderer`.
+pub(crate) fn render_thread() -> std::thread::Builder {
+    std::thread::Builder::new()
+        .name("oxmotion-render".into())
+        .stack_size(STACK_BYTES)
+}
```

`crates/oxmotion-render/src/error.rs`:

```diff
@@ -27,4 +27,7 @@ pub enum RenderError {
     #[error("frame {frame}: {error}")]
     Raster { frame: u32, error: RasterError },
+
+    #[error("cancelled")]
+    Cancelled,
 }
 
```

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-render`
Expected: 33 tests pass: 8 unit tests, 5 in `parallel`, 8 in `render`, 11 in `scenes` and 1 documentation test. A test that hangs means that someone isn't woken up: find out who, instead of adding a timeout.

- [ ] **Step 6: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 7: Commit**

```bash
git add Cargo.lock crates/oxmotion-render
git commit -m "feat(render): render frames on many threads, in order"
```

---

### Task 6: `oxmotion render`

`Project::render_video` connects the frames with the encoder, and the command adds its flags, the progress line and Ctrl+C. The barcode test is the proof for the whole pipeline: each frame draws its own number as 16 black or white blocks, and the decoded video must show 0, 1, 2, …, 89.

**Files:**
- Create: `crates/oxmotion-render/src/video.rs`, `crates/oxmotion/src/project.rs`, `crates/oxmotion/src/render.rs`, `crates/oxmotion/tests/common/mod.rs`
- Modify: `Cargo.toml`, `crates/oxmotion-render/Cargo.toml`, `src/lib.rs`, `src/error.rs`, `src/project.rs`, `crates/oxmotion/Cargo.toml`, `src/main.rs`, `src/still.rs`, `tests/still.rs`
- Test: `crates/oxmotion/tests/render.rs`

**Interfaces:**
- Consumes: `Ffmpeg`, `VideoEncoder`, `VideoSettings`, `EncodeError` (Task 4), `Project::render_frames` (Task 5), `WarningLog::problems` (Task 3).
- Produces:
  - From `oxmotion_render`: `Video { composition, output, frames: Option<RangeInclusive<u32>>, concurrency: usize, crf: u8, strict: bool }` with `Video::new(composition, output)`, `Progress { written: u32, total: u32 }`, `default_concurrency() -> usize`, `Project::render_video(&self, video: &Video, ffmpeg: &Ffmpeg, cancelled: &AtomicBool, warnings: &mut WarningLog, progress: impl FnMut(Progress)) -> Result<(), RenderError>`, `RenderError::{Encode(EncodeError), Strict}`, and the re-exports `Ffmpeg`, `FfmpegError` and `EncodeError`
  - The command `oxmotion render <composition> [-o <file.mp4>] [--concurrency <n>] [--props <json|file>] [--frames <a-b>] [--crf <n>] [--strict]`

- [ ] **Step 1: Write the failing tests**

`crates/oxmotion/tests/common/mod.rs`:

```rust
use std::path::Path;
use std::process::Command;

/// Writes a project whose `src/index.tsx` is `index`.
pub fn write_project(index: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/index.tsx"), index).unwrap();
    dir
}

/// The program, ready to run in `folder`.
pub fn command(folder: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_oxmotion"));
    command.current_dir(folder).args(args);
    command
}

pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Runs `oxmotion` in `folder`.
pub fn oxmotion(folder: &Path, args: &[&str]) -> Output {
    run(&mut command(folder, args))
}

pub fn run(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap().replace('\\', "/");
    Output {
        code: output.status.code().unwrap(),
        stdout: text(output.stdout),
        stderr: text(output.stderr),
    }
}
```

`crates/oxmotion/tests/still.rs`:

```diff
@@ -1,4 +1,7 @@
+mod common;
+
 use std::path::Path;
-use std::process::Command;
+
+use common::{oxmotion, write_project};
 
 const INDEX: &str = r#"import { Box, Composition, Fill, useCurrentFrame } from "oxmotion";
@@ -33,29 +36,5 @@ export default (
 
 fn project() -> tempfile::TempDir {
-    let dir = tempfile::tempdir().unwrap();
-    std::fs::create_dir(dir.path().join("src")).unwrap();
-    std::fs::write(dir.path().join("src/index.tsx"), INDEX).unwrap();
-    dir
-}
-
-struct Output {
-    code: i32,
-    stdout: String,
-    stderr: String,
-}
-
-/// Runs `oxmotion` in `folder`.
-fn oxmotion(folder: &Path, args: &[&str]) -> Output {
-    let output = Command::new(env!("CARGO_BIN_EXE_oxmotion"))
-        .current_dir(folder)
-        .args(args)
-        .output()
-        .unwrap();
-    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap().replace('\\', "/");
-    Output {
-        code: output.status.code().unwrap(),
-        stdout: text(output.stdout),
-        stderr: text(output.stderr),
-    }
+    write_project(INDEX)
 }
 
```

`crates/oxmotion/tests/render.rs`:

```rust
//! End-to-end tests of `oxmotion render`. The ones that need FFmpeg are skipped by a plain
//! `cargo test`; run them with `cargo test --workspace -- --ignored`.

mod common;

use std::path::Path;
use std::process::Command;

use common::{command, oxmotion, run, write_project};

const WIDTH: usize = 320;
const HEIGHT: usize = 48;
const BITS: usize = 16;

/// Each frame shows its own number as 16 black or white blocks, the lowest bit first.
/// Frames take different times, so the workers finish them out of order.
const BARCODE: &str = r#"import { Box, Composition, Fill, useCurrentFrame } from "oxmotion";

function Barcode() {
  const frame = useCurrentFrame();
  let sum = 0;
  for (let i = 0; i < (frame % 7) * 20000; i++) sum += i;
  return (
    <Fill style={{ flexDirection: "row" }}>
      {Array.from({ length: 16 }, (_, bit) => (
        <Box style={{ width: 20, height: 48, background: (frame >> bit) & 1 ? "white" : "black" }} />
      ))}
    </Fill>
  );
}

export default (
  <Composition id="Barcode" component={Barcode} width={320} height={48} fps={30} durationInFrames={90} />
);
"#;

/// The frame numbers a video shows.
fn barcodes(video: &Path) -> Vec<usize> {
    let decoded = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(video)
        .args(["-f", "rawvideo", "-pix_fmt", "gray", "-"])
        .output()
        .unwrap();
    let read = |frame: &[u8]| {
        let block = WIDTH / BITS;
        let middle = |bit: usize| frame[HEIGHT / 2 * WIDTH + bit * block + block / 2];
        (0..BITS)
            .filter(|bit| middle(*bit) > 127)
            .map(|bit| 1 << bit)
            .sum()
    };
    decoded.stdout.chunks(WIDTH * HEIGHT).map(read).collect()
}

/// What ffprobe says about a video's streams, one `name=value` per line.
fn probe(video: &Path) -> String {
    let entries = "stream=codec_type,codec_name,width,height,pix_fmt,r_frame_rate,nb_frames,duration,color_space";
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            entries,
            "-of",
            "default=nw=1",
        ])
        .arg(video)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    text.lines()
        .map(|line| format!("{}\n", line.trim_end()))
        .collect()
}

fn files(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
#[ignore = "needs FFmpeg"]
fn every_frame_is_in_the_video_once_and_in_order() {
    let dir = write_project(BARCODE);
    let output = oxmotion(dir.path(), &["render", "Barcode", "--concurrency", "8"]);
    assert_eq!(output.stderr, "");
    assert_eq!(
        output.stdout,
        "out/Barcode.mp4 (320x48, 90 frames, 3.00 s)\n"
    );
    assert_eq!(output.code, 0);
    assert_eq!(files(&dir.path().join("out")), ["Barcode.mp4"]);
    let video = dir.path().join("out/Barcode.mp4");
    assert_eq!(barcodes(&video), (0..90).collect::<Vec<usize>>());
    // One stream, so there is no sound.
    assert_eq!(
        probe(&video),
        "\
codec_name=h264
codec_type=video
width=320
height=48
pix_fmt=yuv420p
color_space=bt709
r_frame_rate=30/1
duration=3.000000
nb_frames=90
"
    );
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_part_of_the_video_can_be_rendered() {
    let dir = write_project(BARCODE);
    let args = [
        "render", "Barcode", "--frames", "60-74", "-o", "a/b.MP4", "--crf", "30",
    ];
    let output = oxmotion(dir.path(), &args);
    assert_eq!(output.stdout, "a/b.MP4 (320x48, 15 frames, 0.50 s)\n");
    let video = dir.path().join("a/b.MP4");
    assert_eq!(barcodes(&video), (60..75).collect::<Vec<usize>>());
}

/// A project that warns on every frame, and fails at frame 20.
fn warning_project() -> tempfile::TempDir {
    write_project(
        r#"import { Box, Composition, useCurrentFrame } from "oxmotion";

function Main() {
  const frame = useCurrentFrame();
  if (frame === 20) throw new Error("boom");
  Math.random();
  return <Box style={{ width: `${frame}vw` }} />;
}

export default <Composition id="Main" component={Main} width={64} height={64} fps={30} durationInFrames={30} />;
"#,
    )
}

const WARNING: &str = "warning: src/index.tsx:7:10: <Box> style.width: expected a length such as 12px or 50%, found \"0vw\" (character 1)";
const HINT: &str = "hint: Math.random() is seeded from the frame number, so it returns the same values for the same frame on every render";

#[test]
#[ignore = "needs FFmpeg"]
fn warnings_are_counted_and_strict_makes_them_errors() {
    let dir = warning_project();
    let output = oxmotion(dir.path(), &["render", "Main", "--frames", "0-9"]);
    assert_eq!(
        output.stderr,
        format!("{HINT} (10 times)\n{WARNING} (10 times)\n")
    );
    assert_eq!(output.code, 0);

    let args = [
        "render",
        "Main",
        "--frames",
        "0-9",
        "--strict",
        "-o",
        "strict.mp4",
    ];
    let strict = oxmotion(dir.path(), &args);
    assert_eq!(
        strict.stderr,
        format!("{HINT}\n{WARNING}\nerror: stopped because of the warnings, as --strict asks\n")
    );
    assert_eq!((strict.code, strict.stdout.as_str()), (1, ""));
    assert_eq!(files(dir.path()), ["out", "src"]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn a_failed_render_keeps_the_old_video() {
    let dir = warning_project();
    std::fs::write(dir.path().join("old.mp4"), "the old video").unwrap();
    let output = oxmotion(dir.path(), &["render", "Main", "-o", "old.mp4"]);
    assert_eq!(output.code, 1);
    let (warnings, error) = output.stderr.split_once("error: ").unwrap();
    assert!(warnings.contains("(20 times)"), "{warnings}");
    assert!(
        error.starts_with("frame 20 · <Main>\nError: boom"),
        "{error}"
    );
    assert_eq!(files(dir.path()), ["old.mp4", "src"]);
    let old = std::fs::read_to_string(dir.path().join("old.mp4")).unwrap();
    assert_eq!(old, "the old video");
}

#[test]
#[ignore = "needs FFmpeg"]
fn odd_sizes_are_errors() {
    let dir = write_project(&BARCODE.replace("height={48} fps", "height={47} fps"));
    let output = oxmotion(dir.path(), &["render", "Barcode"]);
    assert_eq!(
        output.stderr,
        "error: an MP4 video needs an even width and height, but this one is 320x47\n"
    );
    assert_eq!(output.code, 1);
}

/// Windows can't send Ctrl+C to a single program, so this runs on Linux and macOS.
#[cfg(unix)]
#[test]
#[ignore = "needs FFmpeg"]
fn ctrl_c_stops_the_render_and_cleans_up() {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let long = BARCODE.replace("durationInFrames={90}", "durationInFrames={100000}");
    let dir = write_project(&long);
    let mut render = command(dir.path(), &["render", "Barcode"])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let part = dir.path().join("out/Barcode.mp4.part");
    let start = Instant::now();
    while !part.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "it never started"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let id = render.id().to_string();
    assert!(
        Command::new("kill")
            .args(["-INT", &id])
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(render.wait().unwrap().code(), Some(130));
    assert_eq!(files(&dir.path().join("out")), [""; 0]);
}

#[test]
fn wrong_arguments_exit_with_2() {
    let dir = write_project(BARCODE);
    for (args, message) in [
        (
            &["-o", "video.mov"][..],
            "error: the output needs a name that ends in .mp4, such as out/video.mp4 (got video.mov)\n",
        ),
        (
            &["--frames", "5"],
            "error: invalid value '5' for '--frames <A-B>': write the first and the last frame, for example 0-89\n",
        ),
        (
            &["--crf", "52"],
            "error: invalid value '52' for '--crf <N>': 52 is not in 0..=51\n",
        ),
        (
            &["--concurrency", "0"],
            "error: invalid value '0' for '--concurrency <N>': 0 is not in 1..=65535\n",
        ),
    ] {
        let output = oxmotion(dir.path(), &[&["render", "Barcode"], args].concat());
        assert!(output.stderr.starts_with(message), "{}", output.stderr);
        assert_eq!((output.code, output.stdout.as_str()), (2, ""));
    }
    assert_eq!(files(dir.path()), ["src"]);
}

#[test]
#[ignore = "needs FFmpeg"]
fn compositions_and_frames_must_exist() {
    let dir = write_project(BARCODE);
    for (args, message) in [
        (
            &["render", "Intro"][..],
            "error: there is no composition \"Intro\"; available: Barcode\n",
        ),
        (
            &["render", "Barcode", "--frames", "80-90"],
            "error: composition \"Barcode\" has 90 frames, so frame 90 doesn't exist\n",
        ),
    ] {
        let output = oxmotion(dir.path(), args);
        assert_eq!((output.code, output.stderr.as_str()), (2, message));
    }
    assert_eq!(files(dir.path()), ["src"]);
}

#[test]
fn without_ffmpeg_nothing_starts() {
    let dir = write_project(BARCODE);
    let output = run(command(dir.path(), &["render", "Barcode"]).env("PATH", ""));
    let expected = "error: oxmotion needs FFmpeg 6 or newer to write videos, but there is no ffmpeg on the PATH. Install it with";
    assert!(output.stderr.starts_with(expected), "{}", output.stderr);
    assert_eq!(output.code, 2);
    assert_eq!(files(dir.path()), ["src"]);
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --no-fail-fast -p oxmotion -- --include-ignored`
Expected: the 7 tests of `still` pass, and the 8 tests of `render` fail with `error: unrecognized subcommand 'render'`.

- [ ] **Step 3: Implement `render_video`**

`crates/oxmotion-render/src/video.rs`:

```rust
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use oxmotion_encode::{Ffmpeg, VideoEncoder, VideoSettings};

use crate::{Project, RenderError, WarningLog};

/// A video to write.
#[derive(Debug, Clone)]
pub struct Video {
    pub composition: String,
    /// The MP4 file. While it isn't complete, the video is in `<output>.part`.
    pub output: PathBuf,
    /// The frames to render; `None` means all of them.
    pub frames: Option<RangeInclusive<u32>>,
    /// How many threads render frames.
    pub concurrency: usize,
    /// H.264 quality, from 0 (lossless) to 51 (worst).
    pub crf: u8,
    /// Whether a warning ends the render as an error does.
    pub strict: bool,
}

impl Video {
    /// The whole composition in the default quality.
    pub fn new(composition: impl Into<String>, output: impl Into<PathBuf>) -> Self {
        Video {
            composition: composition.into(),
            output: output.into(),
            frames: None,
            concurrency: default_concurrency(),
            crf: 18,
            strict: false,
        }
    }
}

/// One thread for each processor core but one, which is left to FFmpeg and the system.
pub fn default_concurrency() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    (cores - 1).max(1)
}

/// How far a render is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub written: u32,
    pub total: u32,
}

impl Project {
    /// Renders a video and encodes it as H.264. `progress` is called after every frame.
    ///
    /// What is worth telling the user is added to `warnings`, also when the render fails.
    /// If it fails or is cancelled, `video.output` stays as it was.
    pub fn render_video(
        &self,
        video: &Video,
        ffmpeg: &Ffmpeg,
        cancelled: &AtomicBool,
        warnings: &mut WarningLog,
        mut progress: impl FnMut(Progress),
    ) -> Result<(), RenderError> {
        let info = self.composition(&video.composition)?;
        warnings.add(self.warnings().iter().cloned());
        let check = |warnings: &WarningLog| match warnings.problems() {
            count if video.strict && count > 0 => Err(RenderError::Strict),
            _ => Ok(()),
        };
        check(warnings)?;
        let frames = match &video.frames {
            Some(frames) => frames.clone(),
            None => 0..=info.duration_in_frames.saturating_sub(1),
        };
        // Before FFmpeg starts, because a missing frame is a mistake in the command.
        self.check_range(info, &frames)?;
        let total = frames.end() - frames.start() + 1;

        let settings = VideoSettings {
            width: info.width,
            height: info.height,
            fps: info.fps,
            crf: video.crf,
        };
        let mut encoder = VideoEncoder::start(ffmpeg, &settings, &video.output)?;
        let mut written = 0;
        let rendered = self.render_frames(
            &video.composition,
            frames,
            video.concurrency,
            cancelled,
            |frame| {
                warnings.add(frame.warnings);
                let pixels = frame.pixels?;
                check(warnings)?;
                encoder.write(&pixels.pixels)?;
                written += 1;
                progress(Progress { written, total });
                Ok::<_, RenderError>(())
            },
        );
        rendered
            .and_then(|()| Ok(encoder.finish()?))
            .map_err(|error| {
                // Ctrl+C reaches FFmpeg too, which then fails first.
                if cancelled.load(Ordering::Relaxed) {
                    RenderError::Cancelled
                } else {
                    error
                }
            })
    }
}
```

`crates/oxmotion-render/src/project.rs`:

```diff
@@ -94,16 +94,6 @@ impl Project {
     ) -> Result<(), E> {
         let info = self.composition(composition)?;
-        if frames.is_empty() {
-            return Ok(());
-        }
+        self.check_range(info, &frames)?;
         let (first, last) = frames.into_inner();
-        if last >= info.duration_in_frames {
-            return Err(RenderError::Js(JsError::FrameOutOfRange {
-                id: info.id.clone(),
-                frame: last,
-                duration: info.duration_in_frames,
-            })
-            .into());
-        }
         let count = last - first + 1;
         let workers = concurrency.clamp(1, count as usize);
@@ -127,4 +117,21 @@ impl Project {
     }
 
+    /// Checks that a range has frames, and that the composition has them all.
+    pub(crate) fn check_range(
+        &self,
+        info: &CompositionInfo,
+        frames: &RangeInclusive<u32>,
+    ) -> Result<(), RenderError> {
+        let (first, last) = (*frames.start(), *frames.end());
+        if first <= last && last < info.duration_in_frames {
+            return Ok(());
+        }
+        Err(RenderError::Js(JsError::FrameOutOfRange {
+            id: info.id.clone(),
+            frame: first.max(last),
+            duration: info.duration_in_frames,
+        }))
+    }
+
     /// Renders one frame after the other, until there are no more.
     fn work(&self, composition: &str, first: u32, window: &Window<'_, RenderedFrame>) {
```

`crates/oxmotion-render/src/error.rs`:

```diff
@@ -1,3 +1,4 @@
 use oxmotion_core::SourceLocation;
+use oxmotion_encode::EncodeError;
 use oxmotion_js::JsError;
 use oxmotion_media::AssetError;
@@ -28,4 +29,11 @@ pub enum RenderError {
     Raster { frame: u32, error: RasterError },
 
+    #[error(transparent)]
+    Encode(#[from] EncodeError),
+
+    /// `Video::strict` is on, and there was a warning.
+    #[error("stopped because of the warnings, as --strict asks")]
+    Strict,
+
     #[error("cancelled")]
     Cancelled,
```

`crates/oxmotion-render/src/lib.rs`:

```diff
@@ -19,4 +19,5 @@ mod frame;
 mod image;
 mod project;
+mod video;
 mod warnings;
 mod window;
@@ -28,4 +29,5 @@ pub use oxmotion_core::{
     CompositionInfo, DisplayList, ElementTree, FrameBuffer, SourceLocation, Warning,
 };
+pub use oxmotion_encode::{EncodeError, Ffmpeg, FfmpegError};
 pub use oxmotion_js::{JsError, LoadOptions};
 pub use oxmotion_media::AssetError;
@@ -33,3 +35,4 @@ pub use oxmotion_raster::RasterError;
 pub use oxmotion_scene::SceneError;
 pub use project::{Project, RenderedFrame};
+pub use video::{Progress, Video, default_concurrency};
 pub use warnings::WarningLog;
```

`crates/oxmotion-render/Cargo.toml`:

```diff
@@ -10,4 +10,5 @@ repository.workspace = true
 [dependencies]
 oxmotion-core.workspace = true
+oxmotion-encode.workspace = true
 oxmotion-js.workspace = true
 oxmotion-media.workspace = true
```

- [ ] **Step 4: Implement the command**

`Cargo.toml`:

```diff
@@ -38,4 +38,5 @@ vello_cpu = { version = "=0.5.0", default-features = false, features = ["std", "
 # vello_cpu's glyph renderer, for the one type vello_cpu doesn't re-export (FontEmbolden).
 glifo = { version = "=0.6.0", default-features = false }
+ctrlc = "3.5"
 clap = { version = "4.6", features = ["derive"] }
 png = "0.18"
```

`crates/oxmotion/Cargo.toml`:

```diff
@@ -10,4 +10,5 @@ repository.workspace = true
 [dependencies]
 clap.workspace = true
+ctrlc = { workspace = true, features = ["termination"] }
 oxmotion-render.workspace = true
 serde_json.workspace = true
```

`crates/oxmotion/src/project.rs`:

```rust
//! What every command that renders needs: the project's folder and its props.

use std::path::PathBuf;

use crate::CliError;

/// The file that registers the compositions.
pub const ENTRY: &str = "src/index.tsx";

/// The project is the current folder.
pub fn find_project() -> Result<PathBuf, CliError> {
    let root = std::env::current_dir()
        .map_err(|e| CliError::Usage(format!("can't find the current folder: {e}")))?;
    if root.join(ENTRY).is_file() {
        return Ok(root);
    }
    Err(CliError::Usage(format!(
        "there is no {ENTRY} in {}; run oxmotion in your project's folder",
        root.display()
    )))
}

/// `--props` is JSON when it starts with `{` or `[`, and a file name otherwise. A byte
/// order mark at the start of the text is skipped, as PowerShell 5.1 writes one.
pub fn read_props(props: &str) -> Result<serde_json::Value, CliError> {
    let (text, origin) = if props.trim_start().starts_with(['{', '[']) {
        (props.to_string(), "--props".to_string())
    } else {
        let bytes = std::fs::read(props)
            .map_err(|e| CliError::Usage(format!("can't read the props file {props}: {e}")))?;
        let text = String::from_utf8(bytes).map_err(|_| {
            CliError::Usage(format!(
                "can't read the props file {props}: it isn't UTF-8; save it as UTF-8"
            ))
        })?;
        (text, props.to_string())
    };
    let json = text.strip_prefix('\u{feff}').unwrap_or(&text);
    serde_json::from_str(json)
        .map_err(|e| CliError::Usage(format!("{origin} isn't valid JSON: {e}")))
}
```

`crates/oxmotion/src/still.rs`:

```diff
@@ -8,7 +8,5 @@ use oxmotion_render::{
 
 use crate::CliError;
-
-/// The file that registers the compositions.
-const ENTRY: &str = "src/index.tsx";
+use crate::project::{ENTRY, find_project, read_props};
 
 #[derive(Args)]
@@ -42,12 +40,5 @@ pub fn run(args: &StillArgs) -> Result<(), CliError> {
         )));
     }
-    let root = std::env::current_dir()
-        .map_err(|e| CliError::Usage(format!("can't find the current folder: {e}")))?;
-    if !root.join(ENTRY).is_file() {
-        return Err(CliError::Usage(format!(
-            "there is no {ENTRY} in {}; run oxmotion in your project's folder",
-            root.display()
-        )));
-    }
+    let root = find_project()?;
     let options = RenderOptions {
         js: LoadOptions {
@@ -92,24 +83,4 @@ fn extra_threads() -> u16 {
 }
 
-/// `--props` is JSON when it starts with `{` or `[`, and a file name otherwise. A byte
-/// order mark at the start of the text is skipped, as PowerShell 5.1 writes one.
-fn read_props(props: &str) -> Result<serde_json::Value, CliError> {
-    let (text, origin) = if props.trim_start().starts_with(['{', '[']) {
-        (props.to_string(), "--props".to_string())
-    } else {
-        let bytes = std::fs::read(props)
-            .map_err(|e| CliError::Usage(format!("can't read the props file {props}: {e}")))?;
-        let text = String::from_utf8(bytes).map_err(|_| {
-            CliError::Usage(format!(
-                "can't read the props file {props}: it isn't UTF-8; save it as UTF-8"
-            ))
-        })?;
-        (text, props.to_string())
-    };
-    let json = text.strip_prefix('\u{feff}').unwrap_or(&text);
-    serde_json::from_str(json)
-        .map_err(|e| CliError::Usage(format!("{origin} isn't valid JSON: {e}")))
-}
-
 fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
     if let Some(folder) = path.parent() {
```

`crates/oxmotion/src/render.rs`:

```rust
use std::io::{IsTerminal, Write};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use clap::Args;
use oxmotion_render::{Ffmpeg, LoadOptions, Progress, Project, RenderOptions, Video, WarningLog};

use crate::CliError;
use crate::project::{ENTRY, find_project, read_props};

#[derive(Args)]
pub struct RenderArgs {
    /// The id of the <Composition> to render
    composition: String,

    /// Where to write the video [default: out/<composition>.mp4]
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// How many frames to render at once [default: the number of processor cores - 1]
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u16).range(1..))]
    concurrency: Option<u16>,

    /// Props that override defaultProps: a JSON object, or a file that contains one
    #[arg(long, value_name = "JSON|FILE")]
    props: Option<String>,

    /// Render only the frames from A to B, both included; the first frame is 0
    #[arg(long, value_name = "A-B", value_parser = parse_frames)]
    frames: Option<RangeInclusive<u32>>,

    /// H.264 quality, from 0 (lossless) to 51 (worst)
    #[arg(long, value_name = "N", default_value_t = 18, value_parser = clap::value_parser!(u8).range(0..=51))]
    crf: u8,

    /// Treat warnings as errors
    #[arg(long)]
    strict: bool,
}

fn parse_frames(text: &str) -> Result<RangeInclusive<u32>, String> {
    let frames = text
        .split_once('-')
        .and_then(|(first, last)| Some(first.parse().ok()?..=last.parse().ok()?))
        .ok_or("write the first and the last frame, for example 0-89")?;
    if frames.is_empty() {
        return Err("the first frame must not come after the last one".to_string());
    }
    Ok(frames)
}

pub fn run(args: RenderArgs) -> Result<(), CliError> {
    let mut video = Video::new(
        &args.composition,
        args.output
            .unwrap_or_else(|| Path::new("out").join(format!("{}.mp4", args.composition))),
    );
    let is_mp4 = |extension: &std::ffi::OsStr| extension.eq_ignore_ascii_case("mp4");
    if !video.output.extension().is_some_and(is_mp4) {
        return Err(CliError::Usage(format!(
            "the output needs a name that ends in .mp4, such as out/video.mp4 (got {})",
            video.output.display()
        )));
    }
    video.frames = args.frames;
    video.crf = args.crf;
    video.strict = args.strict;
    if let Some(concurrency) = args.concurrency {
        video.concurrency = concurrency.into();
    }
    let root = find_project()?;
    let options = RenderOptions {
        js: LoadOptions {
            input_props: args.props.as_deref().map(read_props).transpose()?,
            ..LoadOptions::default()
        },
        ..RenderOptions::default()
    };
    // First of all, so that nobody waits for a video that can't be written.
    let ffmpeg = Ffmpeg::find().map_err(|e| CliError::Usage(e.to_string()))?;

    let cancelled = Arc::new(AtomicBool::new(false));
    let handler = cancelled.clone();
    ctrlc::set_handler(move || handler.store(true, Ordering::Relaxed))
        .map_err(|e| CliError::Usage(format!("can't listen for Ctrl+C: {e}")))?;

    let project = Project::load(&root, ENTRY, options)?;
    let mut warnings = WarningLog::default();
    let mut line = ProgressLine::new();
    let rendered = project.render_video(&video, &ffmpeg, &cancelled, &mut warnings, |progress| {
        line.show(progress);
    });
    line.clear();
    // The warnings come out even when the render fails, since they explain it.
    eprint!("{warnings}");
    rendered?;

    let info = project.composition(&video.composition)?;
    let frames = line.last.written;
    // The video is written already, so a stdout that has been closed isn't an error.
    let _ = writeln!(
        std::io::stdout(),
        "{} ({}x{}, {frames} frames, {:.2} s)",
        video.output.display(),
        info.width,
        info.height,
        f64::from(frames) / info.fps,
    );
    Ok(())
}

/// Shows how far the render is, in one line that changes. Only on a terminal: in a log
/// file it would be noise.
struct ProgressLine {
    start: Instant,
    shown: Option<Instant>,
    last: Progress,
}

impl ProgressLine {
    fn new() -> Self {
        ProgressLine {
            start: Instant::now(),
            shown: None,
            last: Progress {
                written: 0,
                total: 0,
            },
        }
    }

    fn show(&mut self, progress: Progress) {
        self.last = progress;
        let recent = self.shown.is_some_and(|at| at.elapsed().as_millis() < 100);
        if recent || !std::io::stderr().is_terminal() {
            return;
        }
        self.shown = Some(Instant::now());
        let Progress { written, total } = progress;
        let speed = f64::from(written) / self.start.elapsed().as_secs_f64();
        eprint!("\rframe {written} of {total}  {speed:.0} frames/s   ");
    }

    fn clear(&self) {
        if self.shown.is_some() {
            eprint!("\r{:60}\r", "");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_a_range_with_both_ends() {
        assert_eq!(parse_frames("0-89"), Ok(0..=89));
        assert_eq!(parse_frames("7-7"), Ok(7..=7));
        for wrong in ["", "5", "-5", "5-", "a-b", "0..9"] {
            assert_eq!(
                parse_frames(wrong),
                Err("write the first and the last frame, for example 0-89".into()),
                "{wrong}"
            );
        }
        assert_eq!(
            parse_frames("9-3"),
            Err("the first frame must not come after the last one".into())
        );
    }
}
```

`crates/oxmotion/src/main.rs`:

```diff
@@ -1,4 +1,6 @@
 //! The `oxmotion` command.
 
+mod project;
+mod render;
 mod still;
 
@@ -6,5 +8,5 @@ use std::process::ExitCode;
 
 use clap::{Parser, Subcommand};
-use oxmotion_render::{JsError, RenderError};
+use oxmotion_render::{EncodeError, JsError, RenderError};
 
 /// Programmatic video in TSX, rendered natively.
@@ -18,4 +20,6 @@ struct Cli {
 #[derive(Subcommand)]
 enum Command {
+    /// Render a video as MP4
+    Render(render::RenderArgs),
     /// Render one frame as a PNG image
     Still(still::StillArgs),
@@ -29,4 +33,6 @@ enum CliError {
     /// The project couldn't be rendered: exit code 1.
     Render(String),
+    /// The user pressed Ctrl+C: exit code 130, as in most programs.
+    Cancelled,
 }
 
@@ -39,5 +45,7 @@ impl From<RenderError> for CliError {
                 | JsError::FrameOutOfRange { .. }
                 | JsError::InvalidInputProps { .. },
-            ) => CliError::Usage(message),
+            )
+            | RenderError::Encode(EncodeError::Output { .. }) => CliError::Usage(message),
+            RenderError::Cancelled => CliError::Cancelled,
             _ => CliError::Render(message),
         }
@@ -47,4 +55,5 @@ impl From<RenderError> for CliError {
 fn main() -> ExitCode {
     let result = match Cli::parse().command {
+        Command::Render(args) => render::run(args),
         Command::Still(args) => still::run(&args),
     };
@@ -53,4 +62,5 @@ fn main() -> ExitCode {
         Err(CliError::Render(message)) => (message, 1),
         Err(CliError::Usage(message)) => (message, 2),
+        Err(CliError::Cancelled) => ("cancelled".to_string(), 130),
     };
     eprintln!("error: {message}");
```

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p oxmotion -- --include-ignored`
Expected: 16 tests pass on Windows, and 17 on Linux and macOS, which also test Ctrl+C.

- [ ] **Step 6: Render a real video**

Copy the README's `src/index.tsx` into a new folder outside the repository, and run the binary from `cargo build --release -p oxmotion` there: `oxmotion render Intro`

Expected: a line with the progress while it runs, then `out/Intro.mp4 (1920x1080, 90 frames, 3.00 s)`. Look at some frames, for example with `ffmpeg -i out/Intro.mp4 -vf "fps=2,scale=480:-1,tile=3x2" -frames:v 1 sheet.png`. Then start it again with `durationInFrames={90000}`, press Ctrl+C, and check that `out/` holds only the old video.

- [ ] **Step 7: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 8: Commit**

```bash
git add Cargo.toml Cargo.lock crates/oxmotion crates/oxmotion-render
git commit -m "feat(cli): add oxmotion render"
```

---

### Task 7: CI, README and spec

**Files:**
- Modify: `.github/workflows/ci.yml`, `README.md`, `docs/superpowers/specs/2026-12-10-oxmotion-design.md`

**Interfaces:**
- Consumes: the ignored tests of Tasks 4 and 6.
- Produces: the `e2e` job.

- [ ] **Step 1: Add the job and update the documents**

`.github/workflows/ci.yml`:

```diff
@@ -40,2 +40,12 @@ jobs:
           path: target/snapshots/
           if-no-files-found: ignore
+
+  # The tests that need FFmpeg: they render videos, decode them and check every frame.
+  e2e:
+    runs-on: ubuntu-latest
+    steps:
+      - uses: actions/checkout@v7
+      - run: rustup toolchain install
+      - uses: Swatinem/rust-cache@v2
+      - run: sudo apt-get update && sudo apt-get install --yes ffmpeg
+      - run: cargo test --workspace --locked -- --ignored
```

`README.md`:

````diff
@@ -6,5 +6,5 @@ oxmotion isn't fast because your code becomes Rust.
 It's fast because there's no browser in the way.
 
-> **Status: early development.** Single frames render today, on the CPU. Video export, the GPU path and the preview window come next. Star or watch the repo to follow along.
+> **Status: early development.** Silent videos made of shapes and text render today, on the CPU. The GPU path, the preview window, images and audio come next. Star or watch the repo to follow along.
 
 ## The idea
@@ -34,5 +34,5 @@ export function Intro() {
 ## Try it
 
-You need [Rust](https://rustup.rs) and a C compiler, which builds the JavaScript engine. In a clone of this repo:
+You need [Rust](https://rustup.rs), a C compiler, which builds the JavaScript engine, and [FFmpeg](https://ffmpeg.org) 6 or newer. In a clone of this repo:
 
 ```sh
@@ -60,13 +60,15 @@ export default (
 ```
 
-and render a frame of it from that folder:
+and render it from that folder:
 
 ```sh
-oxmotion still Intro --frame 12 --props '{ "title": "Hi" }'
+oxmotion render Intro
 ```
 
-Windows shells treat the quotes in inline JSON differently, so there, put the props in a file and pass its name: `--props props.json`.
+The video is `out/Intro.mp4`. For a single frame as a PNG image, use `oxmotion still Intro --frame 12`.
 
-The image is `out/Intro.png`. `<Text>` uses this machine's sans-serif font unless you name another. (On Linux, installed fonts are found through the fontconfig library. A server without it needs a font of your own.) Fonts of your own go in `public/`: `loadFont({ family: "Inter", src: staticFile("Inter.ttf") })`, then `fontFamily: "Inter"`.
+Both commands take `--props`, so one composition makes many videos: `--props '{ "title": "Hi" }'`. Windows shells treat the quotes in inline JSON differently, so there, put the props in a file and pass its name: `--props props.json`.
+
+`<Text>` uses the built-in font Inter unless you name another, so it looks the same on every machine. Fonts of your own go in `public/`: `loadFont({ family: "Brand", src: staticFile("Brand.ttf") })`, then `fontFamily: "Brand"`. Installed fonts work by their name too. oxmotion warns when a character comes from a font you didn't name.
 
 ## How it works
````

`docs/superpowers/specs/2026-12-10-oxmotion-design.md`:

```diff
@@ -134,6 +134,7 @@ order and each worker has its own JS runtime.
 
 - `Math.random()` is re-seeded from the frame number at the start of every frame. It returns
-  the same values on every worker and every run, and the preview shows a one-time hint to use
-  `random(seed)` instead.
+  the same values on every worker and every run. Each frame that calls it comes with a hint
+  to use `random(seed)` instead, so a frame's output never depends on which frames the same
+  worker rendered before. The hint is shown once, and `--strict` ignores it.
 - Module-level mutable state is not shared between workers. The docs say so plainly; v0.1
   doesn't try to detect it.
@@ -281,8 +282,14 @@ Remotion's source code, which isn't OSI-licensed.
   taffy node, and `<Text>` nodes are measured by parley during layout.
 - **Text:** `parley` handles shaping, line breaking, bidi and mixed `<Span>` styles. Fonts
-  come from `loadFont()` and from installed system fonts. **A `fontFamily` that matches
-  neither is an error**, never a silent fallback, because a silent fallback makes a video look
-  different on another machine. This includes every name in a list such as
-  `"Inter, sans-serif"`. A `<Text>` without a `fontFamily` uses `sans-serif`.
+  come from `loadFont()`, from the built-in Inter and from installed system fonts. **A
+  `fontFamily` that matches none of them is an error**, never a silent fallback, because a
+  silent fallback makes a video look different on another machine. This includes every name
+  in a list such as `"Brand, sans-serif"`.
+  - A `<Text>` without a `fontFamily` uses **Inter**, which is part of the program (0.9 MB,
+    SIL Open Font License), so it looks the same everywhere. `sans-serif` and `system-ui`
+    also mean Inter on a machine that has no fonts of its own.
+  - A character that the named fonts don't have, such as an emoji, can still come from an
+    installed font. That is a warning that names both fonts.
+  - Fonts with an optical size axis get the size of the text, as in browsers.
 - **Display list:** layout produces a flat list of draw operations (fill/stroke a path, draw
   glyphs, draw an image) plus layer pushes and pops (opacity, clip, blur, drop shadow, blend
@@ -328,5 +335,6 @@ Remotion's source code, which isn't OSI-licensed.
   free. Frames are not split into fixed chunks.
 - **Window rule:** a worker may only start frame *i* while *i* < (frames already written +
-  window). The window is 2 × workers frames, capped at 512 MB of frame data. At 1080p
+  window). The window is 2 × workers frames, capped at 512 MB of frame data, but always at
+  least one frame. At 1080p
   (8.3 MB per frame) with 8 workers, that's 16 frames, about 133 MB. If FFmpeg is the slow
   stage, workers wait instead of filling memory.
@@ -460,5 +468,8 @@ clip.mp4 ─▶ ffmpeg: -ss start · fps=<comp fps> · scale ≤ comp size · rg
 - Video input: `-f rawvideo -pix_fmt rgba -s WxH -r FPS -i -` on stdin.
 - Video output: H.264 (`libx264`) in MP4, `yuv420p`, CRF 18 by default (`--crf`) and the
-  `medium` preset.
+  `medium` preset. An odd width or height is an error, because `yuv420p` can't store it.
+- **Colours are converted to BT.709 and tagged as BT.709.** FFmpeg's default is an untagged
+  BT.601, which players show with shifted colours in HD: pure green became (0, 215, 0).
+- 29.97, 23.976 and 59.94 fps are passed on as 30000/1001, 24000/1001 and 60000/1001.
 - Audio is added by the mux step in 8.3.
 - If FFmpeg exits with an error, oxmotion shows the last 20 lines of its stderr.
@@ -524,5 +535,5 @@ oxmotion still <composition> [--frame <n>] [-o <file.png>] [--gpu] [--props …]
 
 Exit codes: `0` success, `1` render error, `2` usage or environment error (bad flag, FFmpeg
-missing, no GPU for `--gpu`).
+missing, no GPU for `--gpu`, output that can't be written), `130` cancelled with Ctrl+C.
 
 ---
@@ -548,5 +559,6 @@ missing, no GPU for `--gpu`).
 | FFmpeg crashes | Its exit code and the last 20 lines of its stderr |
 | `--gpu` with no usable GPU | Error (exit code 2), not a silent fallback, because a hidden 5× slowdown is worse than an error. The preview falls back to the CPU and shows a banner |
-| `Math.random()` used | Works deterministically (3.5), plus a one-time hint to use `random(seed)` |
+| A character from a font that wasn't named | A warning with the character, the named fonts and the font that draws it |
+| `Math.random()` used | Works deterministically (3.5), plus a hint to use `random(seed)`, shown once |
 
 When a render fails, oxmotion runs the cancellation in 7.3.
```

- [ ] **Step 2: Follow the README**

In a new folder outside the repository, do exactly what "Try it" says, with the binary from `cargo build --release -p oxmotion`: `oxmotion render Intro`, `oxmotion still Intro --frame 12`, and both with a props file.
Expected: every command works as the text says.

- [ ] **Step 3: Run everything**

Run: `cargo test --workspace --locked -- --include-ignored`
Expected: 305 tests pass on Windows.

Run: `cargo test --workspace --locked`
Expected: 295 tests pass and 10 are ignored.

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 4: Commit**

```bash
git add .github README.md docs
git commit -m "docs: describe video export, and test it in CI"
```

---

## Done when

- [ ] `cargo test --workspace --locked -- --include-ignored` passes 305 tests on Windows.
- [ ] `oxmotion render Intro` writes a video that plays, with the right colours and every frame in order.
- [ ] Ctrl+C leaves no `.part` file and no FFmpeg process.
- [ ] The branch is pushed, CI is green on it, including the new `e2e` job, and the work is on `main`.

# oxmotion M1b: Scene, CPU Raster and `oxmotion still` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Render any frame of a TSX project to a PNG with `oxmotion still <composition>`. This covers styles, flexbox layout, text and fonts, the display list, the CPU rasterizer, and pixel snapshots in CI.

**Architecture:** `oxmotion-scene` turns the element tree from plan 1a into a backend-independent `DisplayList`: a property table parses CSS values, taffy lays out the boxes, and parley shapes the text. `oxmotion-raster` draws that list with vello_cpu. `oxmotion-render` connects the JS engine, the font files, the scene and the rasterizer in one `FrameRenderer`, which plan 1c will give to each worker thread. The `oxmotion` binary is a thin command line on top.

**Tech Stack:**

- Rust 1.99.1 (edition 2024)
- taffy 0.17.0, parley 0.14.0 (with fontique) and color 0.3.3
- vello_cpu 0.5.0 (with glifo 0.6.0)
- png 0.18 and clap 4.6
- insta 1.49 and tempfile 3

**Spec:** `docs/superpowers/specs/2026-12-10-oxmotion-design.md`, sections 4.4–4.6, 5, 6, 8.2, 11, 12, 13.1–13.3 and 15.

This is plan 1b of milestone 1. Plan 1a (the JS layer) is on `main`. Plans 1c (FFmpeg and parallel export), 1d (GPU) and 1e (benchmark) follow.

## How the pieces fit

```
oxmotion still Intro --frame 45
  └─▶ FrameRenderer::load                                              (oxmotion-render)
        QuickJsEngine::load ──▶ compositions, loadFont() calls         (oxmotion-js)
        read_asset("public/Inter.ttf") ──▶ FontLibrary::register       (oxmotion-media, -scene)
  └─▶ FrameRenderer::render("Intro", 45)
        engine.render_frame ──▶ ElementTree                            (plan 1a)
        SceneBuilder::build                                            (oxmotion-scene)
          style.rs   raw values ──▶ typed Style, one per node          CSS parsers in css/
          text.rs    <Text> ──▶ shaped Paragraph                       parley
          layout.rs  Style + Paragraph ──▶ LayoutBox                   taffy
          paint.rs   everything ──▶ DisplayList
        CpuRasterizer::render ──▶ FrameBuffer                          (oxmotion-raster)
  └─▶ encode_png ──▶ out/Intro.png
```

Frame 15 of the `animation` test scene as a display list, printed with `DisplayList::to_text()`:

```text
frame 320x180
fill 0 0 320x180  #0f172a
text "frame 15"  x=58 y=85  size=48  #ffffff  matrix(1.08 0 0 1.08 -12 -5.02)
fill 97 111 126x32 r=16  #f472b6  matrix(1 0 0 1 -17.78 0)
text "local frame 5"  x=111 y=133  size=16  #ffffff  matrix(1 0 0 1 -17.78 0)
```

## Decisions this plan makes

The spec leaves these open. They were settled while the code below was built and tested. The CSS behaviour was checked by drawing the test scenes in headless Chrome and comparing the pixels.

| Topic | Decision | Why |
|---|---|---|
| Default layout | `<Fill>` is a column, `<Box>` is a row. Sizes include padding and border. Elements are `position: relative`. | `<Fill>` matches `AbsoluteFill`, and `<Box>` matches a CSS flex container. There is no `static`, so absolute children always refer to their parent. |
| Shorthand and longhand | The longhand always wins, in whatever order they are written. | JS hands styles over sorted by name, so the written order is gone. |
| No `fontFamily` | `<Text>` uses the machine's `sans-serif`. | It is what CSS does. A named family that is missing stays an error, also inside a list. |
| `loadFont()` | Only at the top level of a module. Its `src` is relative to the project; `staticFile("x")` is `public/x`. | Fonts are then known before the first frame, and every worker has the same ones. |
| Font hinting | Off. | Hinting snaps outlines to whole pixels, so text would wobble while it scales. |
| Blurred `boxShadow` | Drawn with a filter layer, not vello's direct blurred rectangle. | Same speed (about 1.5 ms for a 400×200 box), and it follows the Gaussian that CSS asks for. The direct formula is off by up to 22 of 255 levels. |
| `drop-shadow()` | Its third length is the standard deviation. For `boxShadow` it is twice that. | Measured in Chrome. |
| `overflow: hidden` | A clip path, or a clip layer around a filter. | vello applies clip paths before filters, so a blur would spill out. Clip layers everywhere would cut off blend modes. |

**Known limits**

- vello_cpu 0.5 panics when it filters on several threads, so frames with a blur or a blurred shadow are drawn on one thread.
- Blurs are capped at a standard deviation of 600 frame pixels, or 424 if the blur is turned by 45°. Zooming in by a large factor reaches that. Without a cap, vello needs gigabytes or panics.
- Drop shadows that are very far away are drawn in the wrong place or not at all. At 1920×1080 the limit is about 7,000 px sideways and 4,000 px vertically. Sharp shadows reach further: 22,000 px to the right and 12,000 px down.
- A `drop-shadow()` under different x and y scales is blurred by the average of the two. `blur()` and `boxShadow` are right.
- With a translucent border, CSS repeats a gradient background under the border. oxmotion continues its end colours.
- Tab stops in `whiteSpace: "pre"` count characters, so they only line up exactly in monospace fonts.
- On Windows, Chrome draws small light text on a dark background slightly bolder than oxmotion does, because it adjusts text contrast. Glyph positions match.
- Errors from layout name the frame and the TSX location, but not the component path, because display nodes don't carry it.
- The warnings of a frame that itself fails to render aren't shown. Plan 1c changes how warnings are reported.

## Changes made while executing this plan

The task reviews found problems in this plan's code, and the fixes are on `main`. The code blocks of Tasks 2 to 11 below are the starting point, not the final code. Don't apply them again. What changed:

| Task | Change |
|---|---|
| 2 | `loadFont` rejects unknown options and odd weights. `staticFile` rejects every `..`. |
| 3 | Invalid radial gradients are errors, and stops before the centre follow CSS. Numbers must be finite. |
| 4 | Negative `flex` factors warn. Bare numbers are pixels in `border` and `transformOrigin` too. Maximum sizes take `none`. |
| 5 | Tabs in preformatted text advance to tab stops. Empty text has no size. |
| 6 | Text with padding and a set width wraps inside the padding. |
| 7 | Shadow corners, thin borders and borders of several colours follow CSS. `ElementTree::validate` rejects trees that aren't in pre-order. |
| 8 | Drop shadows are right at the frame edge. Extreme blurs are capped instead of panicking. Emoji fonts without outlines work. |
| 9 | Folders that can't be read are reported as such, not as missing files. |
| 10 | Warnings are shown when a render fails. Props files from PowerShell work. A failed write exits with 2. |
| 11 | The text scene is smaller, so all of it is inside the frame. Its two checksums below are the old ones. |

## File map

```
crates/oxmotion-core/src/
  geometry.rs                    Point, Rect, Radius, RoundedRect, Transform
  font.rs                        FontRegistration (one loadFont call), FontSlant, FontData
  frame.rs                       FrameBuffer: premultiplied RGBA8
  display.rs                     DisplayList and its items; to_text()
  tree.rs                        + ElementKind::is_inline
crates/oxmotion-js/
  js/fonts.ts                    loadFont, staticFile
  src/engine.rs                  + JsEngine::fonts()
crates/oxmotion-scene/src/
  css/parser.rs                  tokenizer: numbers, lengths, angles, colours, positions
  css/transform.rs, shadow.rs, filter.rs, background.rs    one parser per kind of value
  style.rs                       Style, StyleResolver, the string cache, warnings
  style/properties.rs            the table of every supported property
  error.rs                       SceneError
  fonts.rs                       FontLibrary
  text.rs                        TextEngine, Paragraph
  layout.rs                      layout(): one LayoutBox per node
  paint.rs                       paint(): layers, shadows, backgrounds, borders, glyphs
  scene.rs                       SceneBuilder, the crate's entry point
  testing.rs                     helpers for the unit tests
crates/oxmotion-raster/src/
  lib.rs                         the Rasterizer trait, RasterError
  convert.rs                     display-list types → vello types, outlines
  cpu.rs                         CpuRasterizer
crates/oxmotion-media/src/asset.rs    read_asset: project files, exact upper and lower case
crates/oxmotion-render/
  src/frame.rs                   FrameRenderer, RenderOptions, on_render_thread
  src/error.rs, image.rs, warnings.rs    RenderError, encode_png, WarningLog
  tests/render.rs                TSX → pixels, font errors
  tests/scenes.rs                compares tests/scenes/ with tests/snapshots/
crates/oxmotion/
  src/main.rs                    commands and exit codes
  src/still.rs                   oxmotion still
xtask/src/main.rs                cargo xtask bless
tests/fonts/                     Quicksand (OFL), the only font the tests use
tests/scenes/*.tsx               one small scene per feature
tests/snapshots/                 their element trees, display lists and pixels
```

## Global Constraints

- License `MIT OR Apache-2.0`. Every crate uses `license.workspace = true`.
- Rust 1.99.1 with edition 2024. `unsafe_code = "forbid"` applies to the whole workspace.
- Pin `taffy = "=0.17.0"`, `parley = "=0.14.0"`, `vello_cpu = "=0.5.0"` and `glifo = "=0.6.0"`. The spec's table says taffy 0.16.1; Task 11 updates it.
- `oxmotion-core` holds plain data types and has no heavy dependencies (spec 15.2). Nothing from vello, parley or taffy may appear in it.
- `oxmotion-scene` and `oxmotion-raster` read no files (spec 15.2). The one exception is fontique looking up installed fonts, which the caller turns on with `FontLibrary::with_system_fonts()`.
- Only `oxmotion-render` depends on every crate. The CLI depends only on `oxmotion-render` (spec 15.2).
- A bare number in a style means pixels. Strings accept `px`, and `%` wherever flexbox accepts it (spec 4.6).
- **Unsupported properties and invalid values are never ignored silently.** They become warnings that name the element, the property and the TSX location (spec 4.6, 12).
- **A `fontFamily` that isn't loaded or installed is an error**, never a silent fallback (spec 5).
- Text properties are inherited from `<Text>` to its `<Span>` children. Nothing else cascades (spec 4.6).
- Paint order follows tree order (spec 4.6).
- Output is premultiplied RGBA8 (spec 6).
- Exit codes: `0` success, `1` render error, `2` usage or environment error (spec 11).
- Tests use only `tests/fonts/`, with system fonts switched off (spec 13.3).
- Never copy Remotion's source, which isn't OSI-licensed.
- CI must stay green: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked` on ubuntu, windows and macos.
- Run every command from the repository root.

**Not in this plan**

| What | When |
|---|---|
| `oxmotion render`, worker threads, FFmpeg, `--strict` | plan 1c |
| `--gpu` and the `gpu-soft` CI job | plan 1d |
| `<Img>`, `<Svg>`, `<Path>`, `clipPath` | milestone 3 |
| Generated TypeScript types for the style properties | milestone 2 |

## Testing commands

| What | Command |
|---|---|
| One crate | `cargo test -p oxmotion-scene` |
| Unit tests whose path contains `layout` | `cargo test -p oxmotion-scene layout` |
| One scene | `cargo test -p oxmotion-render --test scenes borders` |
| Accept new scene snapshots | `cargo xtask bless` |
| Everything CI checks | `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked` |

In a `diff` block, lines with `-` go away and lines with `+` are new. Everything else is context.

---

### Task 1: Display list, geometry, fonts and frames in `oxmotion-core`

The plain types that the other crates share. A display list is what a frame draws, in paint order. It doesn't know about CSS, layout or vello, and `to_text()` prints it for snapshots.

**Files:**
- Create: `crates/oxmotion-core/src/geometry.rs`, `font.rs`, `frame.rs`, `display.rs`
- Modify: `crates/oxmotion-core/src/lib.rs`, `crates/oxmotion-core/src/tree.rs`

**Interfaces:**
- Consumes: `SourceLocation`, `ElementKind` (plan 1a).
- Produces, all re-exported from `oxmotion_core`:
  - `Point { x, y: f64 }`, `Rect { x, y, width, height: f64 }` with `right()`, `bottom()`, `is_empty()`, `inset([top, right, bottom, left])`
  - `Radius { x, y: f64 }`, `RoundedRect { rect: Rect, radii: [Radius; 4] }` (top-left, top-right, bottom-right, bottom-left) with `RoundedRect::sharp(rect)`
  - `Transform(pub [f64; 6])` in CSS `matrix()` order, with `IDENTITY`, `translate`, `scale`, `rotate`, `skew`, `then_inner(&inner)`, `apply(point)`
  - `Color { r, g, b, a: u8 }` (not premultiplied) with `rgba`, `BLACK`, `TRANSPARENT`
  - `Paint::{Solid, Gradient}`, `Gradient { kind, stops }`, `GradientKind::{Linear, Radial}`, `GradientStop { offset: f32, color }`
  - `Shape::{Rounded, Ring { outer, inner }, Polygon}`, `Layer::{Group { opacity, blend }, Filter, Clip}`, `Filter::{Blur { std_dev }, DropShadow { x, y, std_dev, color }}`, `BlendMode`
  - `Glyph { id: u32, x, y: f32 }`, `GlyphRun { font, size, variations: Arc<[i16]>, synthetic_bold, synthetic_slant: Option<f32>, color, glyphs, text }`
  - `DisplayItem::{Fill, Shadow, Glyphs, Push, Pop}`, `DisplayList { width, height, items }` with `to_text()`
  - `FontRegistration { family, src, weight: Option<f32>, style: Option<FontSlant>, source: Option<SourceLocation> }`, `FontSlant::{Normal, Italic}`, `FontData { bytes, id: u64, index: u32 }`
  - `FrameBuffer { width, height, pixels: Vec<u8> }` with `new(width, height)` and `pixel(x, y) -> [u8; 4]`
  - `ElementKind::is_inline(self) -> bool`: true for `Span` and `Run`

- [ ] **Step 1: Write the failing tests**

Replace the whole of `crates/oxmotion-core/src/lib.rs` with:

`crates/oxmotion-core/src/lib.rs`:

```rust
//! Plain data types shared by every oxmotion crate. No I/O and no heavy dependencies,
//! so any crate can use them without depending on another crate's internals.

mod composition;
mod display;
mod font;
mod frame;
mod geometry;
mod location;
mod tree;

pub use composition::CompositionInfo;
pub use display::{
    BlendMode, Color, DisplayItem, DisplayList, Filter, Glyph, GlyphRun, Gradient, GradientKind,
    GradientStop, Layer, Paint, Shape,
};
pub use font::{FontData, FontRegistration, FontSlant};
pub use frame::FrameBuffer;
pub use geometry::{Point, Radius, Rect, RoundedRect, Transform};
pub use location::SourceLocation;
pub use tree::{ElementKind, ElementTree, FrameOutput, Node, StyleValue, TreeError, Warning};
```

Create the four files with only their tests for now.

`crates/oxmotion-core/src/geometry.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Point, x: f64, y: f64) {
        assert!(
            (actual.x - x).abs() < 1e-9 && (actual.y - y).abs() < 1e-9,
            "{actual:?} isn't ({x}, {y})"
        );
    }

    #[test]
    fn then_inner_applies_the_inner_transform_first() {
        let outer = Transform::translate(100.0, 0.0);
        let combined = outer.then_inner(&Transform::scale(2.0, 3.0));
        assert_close(combined.apply(Point::new(10.0, 10.0)), 120.0, 30.0);
    }

    #[test]
    fn rotate_turns_clockwise_on_screen() {
        let quarter = Transform::rotate(std::f64::consts::FRAC_PI_2);
        // Pointing right becomes pointing down, because y grows downwards.
        assert_close(quarter.apply(Point::new(1.0, 0.0)), 0.0, 1.0);
    }

    #[test]
    fn inset_moves_each_edge_and_never_goes_negative() {
        let rect = Rect::new(10.0, 20.0, 100.0, 50.0);
        assert_eq!(
            rect.inset([1.0, 2.0, 3.0, 4.0]),
            Rect::new(14.0, 21.0, 94.0, 46.0)
        );
        assert_eq!(rect.inset([-5.0; 4]), Rect::new(5.0, 15.0, 110.0, 60.0));
        assert!(rect.inset([30.0; 4]).is_empty());
    }

    #[test]
    fn displays_rounded_and_without_negative_zero() {
        let mut shape = RoundedRect::sharp(Rect::new(-0.001, 1.005, 33.3333, 4.0));
        assert_eq!(shape.to_string(), "0 1 33.33x4");
        shape.radii = [Radius { x: 8.0, y: 8.0 }; 4];
        assert_eq!(shape.to_string(), "0 1 33.33x4 r=8");
        shape.radii[1] = Radius { x: 2.0, y: 4.0 };
        assert_eq!(shape.to_string(), "0 1 33.33x4 r=[8/8 2/4 8/8 8/8]");
    }
}
```

`crates/oxmotion-core/src/font.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_data_is_compared_by_id_not_by_bytes() {
        let bytes: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(vec![1u8, 2, 3]);
        let font = |id, index| FontData {
            bytes: bytes.clone(),
            id,
            index,
        };
        assert_eq!(font(7, 0), font(7, 0));
        assert_ne!(font(7, 0), font(8, 0));
        assert_ne!(font(7, 0), font(7, 1));
        assert_eq!(
            format!("{:?}", font(7, 0)),
            "FontData(#7, index 0, 3 bytes)"
        );
    }

    #[test]
    fn registrations_read_the_js_format() {
        let font: FontRegistration = serde_json::from_str(
            r#"{"family":"Inter","src":"public/Inter.ttf","weight":800,"style":"italic"}"#,
        )
        .unwrap();
        assert_eq!(font.weight, Some(800.0));
        assert_eq!(font.style, Some(FontSlant::Italic));
        assert_eq!(font.source, None);
    }
}
```

`crates/oxmotion-core/src/frame.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pixels_by_position() {
        let mut frame = FrameBuffer::new(3, 2);
        assert_eq!(frame.pixels.len(), 24);
        frame.pixels[4 * (3 + 2)..][..4].copy_from_slice(&[1, 2, 3, 4]);
        assert_eq!(frame.pixel(2, 1), [1, 2, 3, 4]);
        assert_eq!(frame.pixel(0, 0), [0; 4]);
    }
}
```

`crates/oxmotion-core/src/display.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Radius, Rect};

    #[test]
    fn to_text_indents_layers_and_hides_identity_transforms() {
        let rect = RoundedRect::sharp(Rect::new(0.0, 0.0, 200.0, 100.0));
        let round = RoundedRect {
            rect: Rect::new(10.0, 10.0, 50.0, 20.0),
            radii: [Radius { x: 4.0, y: 4.0 }; 4],
        };
        let list = DisplayList {
            width: 200,
            height: 100,
            items: vec![
                DisplayItem::Fill {
                    shape: Shape::Rounded(rect),
                    paint: Paint::Gradient(Gradient {
                        kind: GradientKind::Linear {
                            start: Point::new(0.0, 50.0),
                            end: Point::new(200.0, 50.0),
                        },
                        stops: vec![
                            GradientStop {
                                offset: 0.0,
                                color: Color::BLACK,
                            },
                            GradientStop {
                                offset: 1.0,
                                color: Color::rgba(255, 0, 0, 128),
                            },
                        ],
                    }),
                    transform: Transform::IDENTITY,
                },
                DisplayItem::Push {
                    layer: Layer::Group {
                        opacity: 0.5,
                        blend: BlendMode::Multiply,
                    },
                    transform: Transform::IDENTITY,
                },
                DisplayItem::Shadow {
                    shape: round,
                    std_dev: 12.0,
                    color: Color::BLACK,
                    cutout: round,
                    transform: Transform::translate(5.0, 0.0),
                },
                DisplayItem::Pop,
            ],
        };
        assert_eq!(
            list.to_text(),
            "\
frame 200x100
fill 0 0 200x100  linear(0 50 to 200 50, #000000 0, #ff000080 1)
push group opacity=0.5 blend=Multiply
  shadow 10 10 50x20 r=4  blur=12  #000000  outside 10 10 50x20 r=4  matrix(1 0 0 1 5 0)
pop
"
        );
    }
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-core`
Expected: it doesn't compile: `unresolved imports` for `display::DisplayList`, `geometry::Rect` and the others.

- [ ] **Step 3: Implement the types**

Put this code above the tests in each file.

`crates/oxmotion-core/src/geometry.rs`, above the tests:

```rust
use std::fmt;

/// A point in frame pixels; `y` grows downwards.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Point { x, y }
    }
}

/// An axis-aligned rectangle.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    /// The rectangle with each edge moved inwards: `[top, right, bottom, left]`.
    /// Negative amounts move the edge outwards. Sizes never go below 0.
    pub fn inset(&self, [top, right, bottom, left]: [f64; 4]) -> Rect {
        Rect {
            x: self.x + left,
            y: self.y + top,
            width: (self.width - left - right).max(0.0),
            height: (self.height - top - bottom).max(0.0),
        }
    }
}

/// `x y WIDTHxHEIGHT`, rounded to 2 decimals.
impl fmt::Display for Rect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [x, y, w, h] = [self.x, self.y, self.width, self.height].map(short);
        write!(f, "{x} {y} {w}x{h}")
    }
}

/// The horizontal and vertical radius of one rounded corner.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Radius {
    pub x: f64,
    pub y: f64,
}

/// A rectangle with rounded corners: `[top-left, top-right, bottom-right, bottom-left]`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RoundedRect {
    pub rect: Rect,
    pub radii: [Radius; 4],
}

impl RoundedRect {
    pub const fn sharp(rect: Rect) -> Self {
        RoundedRect {
            rect,
            radii: [Radius { x: 0.0, y: 0.0 }; 4],
        }
    }

    /// The one circular radius all four corners share, if they do.
    fn uniform_radius(&self) -> Option<f64> {
        let first = self.radii[0];
        let same = self.radii.iter().all(|r| *r == first) && first.x == first.y;
        same.then_some(first.x)
    }
}

impl fmt::Display for RoundedRect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.rect)?;
        match self.uniform_radius() {
            Some(0.0) => Ok(()),
            Some(radius) => write!(f, " r={}", short(radius)),
            None => {
                let radii = self.radii.map(|r| format!("{}/{}", short(r.x), short(r.y)));
                write!(f, " r=[{}]", radii.join(" "))
            }
        }
    }
}

/// A 2D affine transform, with the same six numbers as CSS `matrix(a, b, c, d, e, f)`:
/// `x' = a·x + c·y + e` and `y' = b·x + d·y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform(pub [f64; 6]);

impl Transform {
    pub const IDENTITY: Transform = Transform([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub const fn translate(x: f64, y: f64) -> Self {
        Transform([1.0, 0.0, 0.0, 1.0, x, y])
    }

    pub const fn scale(x: f64, y: f64) -> Self {
        Transform([x, 0.0, 0.0, y, 0.0, 0.0])
    }

    /// Clockwise on screen, as in CSS.
    pub fn rotate(radians: f64) -> Self {
        let (sin, cos) = radians.sin_cos();
        Transform([cos, sin, -sin, cos, 0.0, 0.0])
    }

    pub fn skew(x_radians: f64, y_radians: f64) -> Self {
        Transform([1.0, y_radians.tan(), x_radians.tan(), 1.0, 0.0, 0.0])
    }

    /// The transform that applies `inner` first and `self` second, like nested elements
    /// (`parent.then_inner(child)`) and like `a b` in a CSS transform list.
    pub fn then_inner(&self, inner: &Transform) -> Transform {
        let [a, b, c, d, e, f] = self.0;
        let [ia, ib, ic, id, ie, jf] = inner.0;
        Transform([
            a * ia + c * ib,
            b * ia + d * ib,
            a * ic + c * id,
            b * ic + d * id,
            a * ie + c * jf + e,
            b * ie + d * jf + f,
        ])
    }

    pub fn apply(&self, p: Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        Point::new(a * p.x + c * p.y + e, b * p.x + d * p.y + f)
    }
}

impl Default for Transform {
    fn default() -> Self {
        Transform::IDENTITY
    }
}

/// A number rounded to 2 decimals, without trailing zeros or `-0`, so that text
/// snapshots don't depend on the last bits of a platform's float maths.
pub(crate) fn short(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    format!("{}", if rounded == 0.0 { 0.0 } else { rounded })
}
```

`crates/oxmotion-core/src/font.rs`, above the tests:

```rust
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::SourceLocation;

/// Whether a font is upright or slanted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontSlant {
    #[default]
    Normal,
    Italic,
}

/// One `loadFont()` call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FontRegistration {
    /// The name `fontFamily` uses for this font.
    pub family: String,
    /// The font file, relative to the project root, e.g. `public/Inter.ttf`.
    pub src: String,
    /// Overrides the weight written in the file.
    #[serde(default)]
    pub weight: Option<f32>,
    /// Overrides the slant written in the file.
    #[serde(default)]
    pub style: Option<FontSlant>,
    /// Where `loadFont()` was called.
    #[serde(default)]
    pub source: Option<SourceLocation>,
}

/// A font file's bytes, shared between threads. `id` is unique to those bytes, so a
/// renderer can use it as a cache key.
#[derive(Clone)]
pub struct FontData {
    pub bytes: Arc<dyn AsRef<[u8]> + Send + Sync>,
    pub id: u64,
    /// The font's index inside the file, for collections (`.ttc`).
    pub index: u32,
}

impl PartialEq for FontData {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.index == other.index
    }
}

impl fmt::Debug for FontData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let len = (*self.bytes).as_ref().len();
        write!(
            f,
            "FontData(#{}, index {}, {len} bytes)",
            self.id, self.index
        )
    }
}
```

`crates/oxmotion-core/src/frame.rs`, above the tests:

```rust
/// The pixels of one frame: premultiplied RGBA, 8 bits per channel, rows top to bottom
/// with no padding between them.
#[derive(Clone, PartialEq, Eq)]
pub struct FrameBuffer {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl FrameBuffer {
    /// A fully transparent frame.
    pub fn new(width: u32, height: u32) -> Self {
        FrameBuffer {
            width,
            height,
            pixels: vec![0; width as usize * height as usize * 4],
        }
    }

    /// The premultiplied `[r, g, b, a]` at `(x, y)`. Panics outside the frame.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        assert!(x < self.width && y < self.height, "({x}, {y}) is outside");
        let start = (y as usize * self.width as usize + x as usize) * 4;
        [0, 1, 2, 3].map(|channel| self.pixels[start + channel])
    }
}

/// Prints the size only: a frame has millions of bytes.
impl std::fmt::Debug for FrameBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FrameBuffer({}x{})", self.width, self.height)
    }
}
```

`crates/oxmotion-core/src/display.rs`, above the tests:

````rust
use std::fmt::{self, Write as _};
use std::sync::Arc;

use crate::geometry::short;
use crate::{FontData, Point, RoundedRect, Transform};

/// An sRGB colour, not premultiplied, 8 bits per channel as in CSS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color::rgba(0, 0, 0, 255);
    pub const TRANSPARENT: Color = Color::rgba(0, 0, 0, 0);

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Color { r, g, b, a }
    }
}

/// `#rrggbb`, or `#rrggbbaa` when it isn't opaque.
impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)?;
        if self.a != 255 {
            write!(f, "{:02x}", self.a)?;
        }
        Ok(())
    }
}

/// A colour at a position along a gradient. Offsets are between 0 and 1, ascending.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    pub offset: f32,
    pub color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GradientKind {
    /// Offset 0 is at `start` and offset 1 at `end`.
    Linear { start: Point, end: Point },
    /// Offset 0 is at `center` and offset 1 on the ellipse with these radii.
    Radial {
        center: Point,
        radius_x: f64,
        radius_y: f64,
    },
}

/// A gradient. Outside its stops, the first and last colours continue.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub kind: GradientKind,
    pub stops: Vec<GradientStop>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Solid(Color),
    Gradient(Gradient),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Rounded(RoundedRect),
    /// What is inside `outer` but not inside `inner`.
    Ring {
        outer: RoundedRect,
        inner: RoundedRect,
    },
    Polygon(Vec<Point>),
}

/// A glyph of a font, at the position of its origin on the baseline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

/// Glyphs that share a font, a size and a colour.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphRun {
    pub font: FontData,
    pub size: f32,
    /// A variable font's settings: one normalised F2Dot14 value per axis.
    pub variations: Arc<[i16]>,
    /// Draw thicker strokes, because the family has no bold font.
    pub synthetic_bold: bool,
    /// Slant the glyphs by this many degrees, because the family has no italic font.
    pub synthetic_slant: Option<f32>,
    pub color: Color,
    pub glyphs: Vec<Glyph>,
    /// The text the glyphs came from, for snapshots and debugging.
    pub text: String,
}

/// CSS `mix-blend-mode`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

/// Lengths are in the units of the layer's own transform: `scale(2)` doubles a blur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Filter {
    Blur {
        std_dev: f32,
    },
    DropShadow {
        x: f32,
        y: f32,
        std_dev: f32,
        color: Color,
    },
}

/// What happens to everything drawn between a `Push` and its `Pop`.
#[derive(Debug, Clone, PartialEq)]
pub enum Layer {
    /// Draws the content as one group, then blends the group with what is below it.
    Group { opacity: f32, blend: BlendMode },
    /// Draws the content as one group, then filters the group.
    Filter(Filter),
    /// Hides what is outside the shape. It doesn't make a group: blend modes inside
    /// still see what is below.
    Clip(Shape),
}

#[derive(Debug, Clone, PartialEq)]
pub enum DisplayItem {
    Fill {
        shape: Shape,
        paint: Paint,
        transform: Transform,
    },
    /// A blurred `shape`, drawn only outside `cutout` (the box that casts the shadow).
    Shadow {
        shape: RoundedRect,
        std_dev: f32,
        color: Color,
        cutout: RoundedRect,
        transform: Transform,
    },
    Glyphs {
        run: GlyphRun,
        transform: Transform,
    },
    Push {
        layer: Layer,
        transform: Transform,
    },
    Pop,
}

/// Everything one frame draws, in paint order. It doesn't depend on a rendering
/// backend, and it knows nothing about time. Positions are in frame pixels, before each
/// item's own `transform`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DisplayList {
    pub width: u32,
    pub height: u32,
    pub items: Vec<DisplayItem>,
}

impl DisplayList {
    /// A readable, stable text form used by snapshot tests and debugging. Numbers are
    /// rounded to 2 decimals, and identity transforms aren't printed:
    ///
    /// ```text
    /// frame 200x100
    /// fill 0 0 200x100  #0f172a
    /// push group opacity=0.5
    ///   text "Hello"  x=12 y=48.5  size=32  #ffffff
    /// pop
    /// ```
    pub fn to_text(&self) -> String {
        let mut out = format!("frame {}x{}\n", self.width, self.height);
        let mut depth = 0usize;
        for item in &self.items {
            if matches!(item, DisplayItem::Pop) {
                depth = depth.saturating_sub(1);
            }
            let indent = "  ".repeat(depth);
            let transform = match item {
                DisplayItem::Fill {
                    shape,
                    paint,
                    transform,
                } => {
                    let _ = write!(out, "{indent}fill {shape}  {paint}");
                    transform
                }
                DisplayItem::Shadow {
                    shape,
                    std_dev,
                    color,
                    cutout,
                    transform,
                } => {
                    let blur = short(f64::from(*std_dev));
                    let _ = write!(
                        out,
                        "{indent}shadow {shape}  blur={blur}  {color}  outside {cutout}"
                    );
                    transform
                }
                DisplayItem::Glyphs { run, transform } => {
                    let _ = write!(out, "{indent}{run}");
                    transform
                }
                DisplayItem::Push { layer, transform } => {
                    let _ = write!(out, "{indent}push {layer}");
                    depth += 1;
                    transform
                }
                DisplayItem::Pop => {
                    let _ = write!(out, "{indent}pop");
                    &Transform::IDENTITY
                }
            };
            if *transform != Transform::IDENTITY {
                let _ = write!(out, "  matrix({})", transform.0.map(short).join(" "));
            }
            out.push('\n');
        }
        out
    }
}

impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Shape::Rounded(rect) => write!(f, "{rect}"),
            Shape::Ring { outer, inner } => write!(f, "ring({outer} minus {inner})"),
            Shape::Polygon(points) => {
                let points: Vec<String> = points
                    .iter()
                    .map(|p| format!("{} {}", short(p.x), short(p.y)))
                    .collect();
                write!(f, "polygon({})", points.join(", "))
            }
        }
    }
}

impl fmt::Display for Paint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let gradient = match self {
            Paint::Solid(color) => return write!(f, "{color}"),
            Paint::Gradient(gradient) => gradient,
        };
        match gradient.kind {
            GradientKind::Linear { start, end } => write!(
                f,
                "linear({} {} to {} {}",
                short(start.x),
                short(start.y),
                short(end.x),
                short(end.y)
            )?,
            GradientKind::Radial {
                center,
                radius_x,
                radius_y,
            } => write!(
                f,
                "radial({}x{} at {} {}",
                short(radius_x),
                short(radius_y),
                short(center.x),
                short(center.y)
            )?,
        }
        for stop in &gradient.stops {
            write!(f, ", {} {}", stop.color, short(f64::from(stop.offset)))?;
        }
        write!(f, ")")
    }
}

impl fmt::Display for GlyphRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "text {:?}", self.text)?;
        if let Some(first) = self.glyphs.first() {
            let [x, y] = [first.x, first.y].map(|v| short(f64::from(v)));
            write!(f, "  x={x} y={y}")?;
        }
        write!(f, "  size={}  {}", short(f64::from(self.size)), self.color)?;
        if self.synthetic_bold {
            write!(f, "  synthetic-bold")?;
        }
        if let Some(degrees) = self.synthetic_slant {
            write!(f, "  synthetic-slant={}", short(f64::from(degrees)))?;
        }
        Ok(())
    }
}

impl fmt::Display for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Layer::Group { opacity, blend } => {
                write!(f, "group")?;
                if *opacity != 1.0 {
                    write!(f, " opacity={}", short(f64::from(*opacity)))?;
                }
                if *blend != BlendMode::Normal {
                    write!(f, " blend={blend:?}")?;
                }
                Ok(())
            }
            Layer::Filter(Filter::Blur { std_dev }) => {
                write!(f, "blur {}", short(f64::from(*std_dev)))
            }
            Layer::Filter(Filter::DropShadow {
                x,
                y,
                std_dev,
                color,
            }) => {
                let [x, y, blur] = [*x, *y, *std_dev].map(|v| short(f64::from(v)));
                write!(f, "drop-shadow {x} {y}  blur={blur}  {color}")
            }
            Layer::Clip(shape) => write!(f, "clip {shape}"),
        }
    }
}
````

And in `crates/oxmotion-core/src/tree.rs`:

`crates/oxmotion-core/src/tree.rs`:

```diff
@@ -17,4 +17,11 @@ pub enum ElementKind {
 }
 
+impl ElementKind {
+    /// Whether the element is part of a `Text` instead of having a box of its own.
+    pub fn is_inline(self) -> bool {
+        matches!(self, ElementKind::Span | ElementKind::Run)
+    }
+}
+
 /// A raw style value exactly as JS produced it. CSS strings are parsed later, in
 /// `oxmotion-scene`.
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-core`
Expected: 16 tests pass.

- [ ] **Step 5: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: no output from fmt, no warnings from clippy.

- [ ] **Step 6: Commit**

```bash
git add crates/oxmotion-core
git commit -m "feat(core): add the display list, geometry, font and frame types"
```

---

### Task 2: `loadFont()` and `staticFile()`

JS only records which fonts a project wants. Rust reads the files later (Task 9). The registry hands the list over once, after every module has loaded, together with the compositions.

**Files:**
- Create: `crates/oxmotion-js/js/fonts.ts`
- Modify: `crates/oxmotion-js/js/index.ts`, `js/registry.ts`, `src/builtins.rs`, `src/engine.rs`
- Test: `crates/oxmotion-js/tests/fonts.rs`

**Interfaces:**
- Consumes: `FontRegistration`, `FontSlant` (Task 1); `map_stack`, `ModuleRegistry`, `describe` (plan 1a).
- Produces:
  - `JsEngine::fonts(&self) -> &[FontRegistration]`, in call order
  - TSX: `loadFont({ family, src, weight?, style? }): void` and `staticFile(path): string`, exported from `"oxmotion"`

- [ ] **Step 1: Write the failing tests**

`crates/oxmotion-js/tests/fonts.rs`:

```rust
mod common;

use oxmotion_core::{FontRegistration, FontSlant};
use oxmotion_js::JsEngine;

use common::{ENTRY, load, project};

const MAIN: &str = "export const Main = () => null;\n";

/// Loads a project whose `src/fonts.ts` is `fonts`, imported before the entry's module.
fn fonts_of(fonts: &str) -> Result<Vec<FontRegistration>, String> {
    let entry = format!("import \"./fonts\";\n{ENTRY}");
    let dir = project(&[
        ("src/index.tsx", &entry),
        ("src/Main.tsx", MAIN),
        ("src/fonts.ts", fonts),
    ]);
    load(dir.path())
        .map(|engine| engine.fonts().to_vec())
        .map_err(|e| e.to_string())
}

#[test]
fn load_font_records_the_call_and_its_location() {
    let mut fonts = fonts_of(
        "import { loadFont, staticFile } from \"oxmotion\";\n\
         loadFont({ family: \" Inter \", src: staticFile(\"fonts/Inter.ttf\") });\n\
         loadFont({ family: \"Inter\", src: \"assets/b.otf\", weight: \"bold\", style: \"italic\" });\n",
    )
    .unwrap();
    // Only the line: the column QuickJS reports depends on the call's arguments.
    let lines: Vec<(String, u32)> = fonts
        .iter_mut()
        .map(|font| font.source.take().unwrap())
        .map(|source| (source.file, source.line))
        .collect();
    assert_eq!(
        lines,
        [("src/fonts.ts".into(), 2), ("src/fonts.ts".into(), 3)]
    );
    assert_eq!(
        fonts,
        [
            FontRegistration {
                family: "Inter".into(),
                src: "public/fonts/Inter.ttf".into(),
                weight: None,
                style: None,
                source: None,
            },
            FontRegistration {
                family: "Inter".into(),
                src: "assets/b.otf".into(),
                weight: Some(700.0),
                style: Some(FontSlant::Italic),
                source: None,
            },
        ]
    );
}

#[test]
fn a_project_without_fonts_has_none() {
    assert_eq!(fonts_of("export {};").unwrap(), []);
}

#[test]
fn bad_font_options_are_errors() {
    let cases = [
        (
            "loadFont({ src: \"a.ttf\" })",
            "loadFont() needs a family name, got undefined",
        ),
        (
            "loadFont({ family: \"Inter\" })",
            "loadFont() needs src, the font file of \"Inter\", got undefined",
        ),
        (
            "loadFont({ family: \"Inter\", src: \"a.ttf\", weight: \"100 900\" })",
            "loadFont() weight must be a number from 1 to 1000, \"normal\" or \"bold\", got \"100 900\". Leave it out for a variable font.",
        ),
        (
            "loadFont({ family: \"Inter\", src: \"a.ttf\", style: \"oblique\" })",
            "loadFont() style must be \"normal\" or \"italic\", got \"oblique\"",
        ),
        (
            "staticFile(\"./a.ttf\")",
            "staticFile(\"./a.ttf\"): write the path relative to public/, with forward slashes, e.g. staticFile(\"fonts/Inter.ttf\")",
        ),
        (
            "staticFile(\"public/a.ttf\")",
            "staticFile(\"public/a.ttf\"): write the path relative to public/, with forward slashes, e.g. staticFile(\"fonts/Inter.ttf\")",
        ),
        (
            "staticFile(undefined)",
            "staticFile() needs the name of a file in public/, got undefined",
        ),
    ];
    for (call, expected) in cases {
        let error = fonts_of(&format!(
            "import * as oxmotion from \"oxmotion\";\nconst {{ loadFont, staticFile }} = oxmotion as any;\nvoid loadFont, staticFile;\n{call};\n"
        ))
        .unwrap_err();
        assert!(error.contains(expected), "{call}:\n{error}");
        assert!(error.contains("src/fonts.ts:4:"), "{call}:\n{error}");
    }
}

#[test]
fn load_font_inside_a_component_is_an_error() {
    let main = "import { loadFont } from \"oxmotion\";\n\
        export const Main = () => {\n  loadFont({ family: \"Inter\", src: \"a.ttf\" });\n  return null;\n};\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let error = load(dir.path())
        .unwrap()
        .render_frame("Main", 0)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains(
            "loadFont() must be called at the top level of a module, not inside a component"
        ),
        "{error}"
    );
    assert!(error.contains("src/Main.tsx:3:"), "{error}");
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-js --test fonts`
Expected: it doesn't compile: `no method named 'fonts' found for struct 'QuickJsEngine'`.

- [ ] **Step 3: Implement the module and the engine method**

`crates/oxmotion-js/js/fonts.ts`:

```ts
// Files in public/, and the fonts a project loads.
import { describe } from "./element.ts";

/** A font as Rust's FontRegistration reads it. Rust maps `stack` to a TSX location. */
type RegisteredFont = {
  family: string;
  src: string;
  weight: number | null;
  style: "normal" | "italic" | null;
  stack: string;
};

export type FontOptions = {
  /** The name to use in `fontFamily`. */
  family: string;
  /** The font file, usually `staticFile("Inter.ttf")`. */
  src: string;
  /** Overrides the weight in the file: 1 to 1000, "normal" or "bold". */
  weight?: number | string;
  /** Overrides the style in the file. */
  style?: "normal" | "italic";
};

let fonts: RegisteredFont[] = [];
/** False once Rust has read the list, which is after every module has loaded. */
let open = true;

/**
 * The path of a file in the project's public/ folder: `staticFile("logo.png")` is
 * "public/logo.png".
 */
export function staticFile(path: string): string {
  if (typeof path !== "string" || path === "") {
    throw new Error(`staticFile() needs the name of a file in public/, got ${describe(path)}`);
  }
  if (/^\.{0,2}\/|^public\/|\\|:/.test(path)) {
    throw new Error(
      `staticFile(${describe(path)}): write the path relative to public/, with forward slashes, e.g. staticFile("fonts/Inter.ttf")`,
    );
  }
  return `public/${path}`;
}

/**
 * Makes a font file available to `fontFamily`. Call it at the top level of a module, so
 * the font is known before the first frame. For a variable font, leave `weight` out:
 * every weight in the file works.
 */
export function loadFont({ family, src, weight, style }: FontOptions): void {
  if (!open) {
    throw new Error("loadFont() must be called at the top level of a module, not inside a component");
  }
  if (typeof family !== "string" || family.trim() === "") {
    throw new Error(`loadFont() needs a family name, got ${describe(family)}`);
  }
  if (typeof src !== "string" || src === "") {
    throw new Error(`loadFont() needs src, the font file of "${family}", got ${describe(src)}`);
  }
  if (style !== undefined && style !== "normal" && style !== "italic") {
    throw new Error(`loadFont() style must be "normal" or "italic", got ${describe(style)}`);
  }
  fonts.push({
    family: family.trim(),
    src,
    weight: weight === undefined ? null : parseWeight(weight),
    style: style ?? null,
    stack: new Error().stack ?? "",
  });
}

function parseWeight(weight: number | string): number {
  const value = weight === "normal" ? 400 : weight === "bold" ? 700 : Number(weight);
  if (weight === "" || !(value >= 1 && value <= 1000)) {
    throw new Error(
      `loadFont() weight must be a number from 1 to 1000, "normal" or "bold", got ${describe(weight)}. Leave it out for a variable font.`,
    );
  }
  return value;
}

/** Called once by registry.ts, after every module has loaded. */
export function takeFonts(): RegisteredFont[] {
  open = false;
  return fonts;
}
```

`crates/oxmotion-js/js/index.ts`:

```diff
@@ -18,2 +18,5 @@ export { interpolate } from "./interpolate.ts";
 export { Easing } from "./easing.ts";
 export { spring, measureSpring } from "./spring.ts";
+
+// Files and fonts.
+export { loadFont, staticFile } from "./fonts.ts";
```

`crates/oxmotion-js/js/registry.ts`:

```diff
@@ -11,4 +11,5 @@ import {
   type Warning,
 } from "./element.ts";
+import { takeFonts } from "./fonts.ts";
 
 export type CompositionProps = {
@@ -60,5 +61,5 @@ export function getComposition(index: number): Registered {
 
 /**
- * Called by Rust once per load. Returns `{ compositions, warnings }` as JSON.
+ * Called by Rust once per load. Returns `{ compositions, fonts, warnings }` as JSON.
  * `inputPropsJson` arrives as `undefined` when Rust passes `None`.
  */
@@ -74,5 +75,6 @@ export function registerCompositions(root: unknown, inputPropsJson: string | und
   }
   const compositions = registered.map((c) => c.json).join(",");
-  return `{"compositions":[${compositions}],"warnings":${JSON.stringify(warnings)}}`;
+  const fonts = JSON.stringify(takeFonts());
+  return `{"compositions":[${compositions}],"fonts":${fonts},"warnings":${JSON.stringify(warnings)}}`;
 }
 
```

`crates/oxmotion-js/src/builtins.rs`:

```diff
@@ -21,4 +21,5 @@ const BUILTINS: &[(&str, &str)] = &[
         include_str!("../js/expand.ts"),
     ),
+    ("oxmotion/internal/fonts.ts", include_str!("../js/fonts.ts")),
     (
         "oxmotion/internal/random.ts",
```

`crates/oxmotion-js/src/engine.rs`:

```diff
@@ -4,5 +4,5 @@ use std::rc::Rc;
 use std::time::{Duration, Instant};
 
-use oxmotion_core::{CompositionInfo, FrameOutput, SourceLocation, Warning};
+use oxmotion_core::{CompositionInfo, FontRegistration, FrameOutput, SourceLocation, Warning};
 use rquickjs::{
     CatchResultExt, CaughtError, Context, Ctx, Function, Module, Object, Persistent, Runtime, Value,
@@ -22,4 +22,7 @@ pub trait JsEngine {
     fn compositions(&self) -> &[CompositionInfo];
 
+    /// The fonts the project's modules registered with `loadFont()`, in call order.
+    fn fonts(&self) -> &[FontRegistration];
+
     /// Problems found while loading that didn't stop it, such as unknown
     /// `<Composition>` props.
@@ -115,4 +118,5 @@ pub struct QuickJsEngine {
     failure_site: Persistent<Function<'static>>,
     compositions: Vec<CompositionInfo>,
+    fonts: Vec<FontRegistration>,
     load_warnings: Vec<Warning>,
     options: LoadOptions,
@@ -125,7 +129,27 @@ pub struct QuickJsEngine {
 struct Registration {
     compositions: Vec<CompositionInfo>,
+    fonts: Vec<LoadedFont>,
     warnings: Vec<Warning>,
 }
 
+/// A `loadFont()` call as fonts.ts records it: its options and the JS stack of the call.
+#[derive(Deserialize)]
+struct LoadedFont {
+    #[serde(flatten)]
+    font: FontRegistration,
+    stack: String,
+}
+
+impl LoadedFont {
+    /// Fills in where in the user's source the font was loaded.
+    fn locate(self, registry: &ModuleRegistry) -> FontRegistration {
+        let call = map_stack(registry, &self.stack).into_iter().next();
+        FontRegistration {
+            source: call.map(|frame| frame.location),
+            ..self.font
+        }
+    }
+}
+
 /// The component path and innermost component element of a frame's error, as
 /// expand.ts recorded them.
@@ -236,4 +260,9 @@ impl QuickJsEngine {
         budget.disarm();
         let (registration, render, failure_site) = loaded?;
+        let fonts = registration
+            .fonts
+            .into_iter()
+            .map(|font| font.locate(&registry.borrow()))
+            .collect();
         Ok(QuickJsEngine {
             context,
@@ -243,4 +272,5 @@ impl QuickJsEngine {
             failure_site,
             compositions: registration.compositions,
+            fonts,
             load_warnings: registration.warnings,
             options,
@@ -284,4 +314,8 @@ impl JsEngine for QuickJsEngine {
     }
 
+    fn fonts(&self) -> &[FontRegistration] {
+        &self.fonts
+    }
+
     fn load_warnings(&self) -> &[Warning] {
         &self.load_warnings
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-js`
Expected: 84 tests pass, 4 of them in `tests/fonts.rs`.

- [ ] **Step 5: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 6: Commit**

```bash
git add crates/oxmotion-js
git commit -m "feat(js): add loadFont and staticFile"
```

---

### Task 3: CSS value parsers

Pure functions from strings to typed values. Each error says what was expected, what was found and at which character. `color::parse_color_prefix` reads the colours, so the 148 colour names and `hsl()` don't have to be written here.

**Files:**
- Create: `crates/oxmotion-scene/Cargo.toml`, `src/lib.rs`, `src/css/mod.rs`, `src/css/parser.rs`, `src/css/transform.rs`, `src/css/shadow.rs`, `src/css/filter.rs`, `src/css/background.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: `Color`, `Filter`, `Gradient`, `GradientKind`, `GradientStop`, `Paint`, `Point`, `Rect`, `Transform` (Task 1).
- Produces, for this crate only (`crate::css::…`):
  - `parse(input: &str, value: impl FnOnce(&mut Parser) -> Result<T, ValueError>) -> Result<T, ValueError>`, which fails when anything is left over
  - `Parser` with `eat`, `eat_keyword`, `expect`, `keyword(&[(&str, T)])`, `function`, `number`, `number_or_percent`, `px`, `length`, `angle` (radians), `color`, `eat_color`, `position`, `comma_separated`, `is_at`, `is_at_end`, `is_at_number`, `expected(what) -> ValueError`
  - `Length::{Px(f32), Percent(f32)}` (0.5 is `50%`) with `ZERO` and `resolve(whole: f64) -> f64`; `Position { x, y: Length }` with `CENTER`
  - `background(p) -> Background { images: Vec<GradientImage>, color: Option<Color> }`, `GradientImage::resolve(rect) -> Paint`
  - `transform_list(p) -> TransformList`, `TransformList::resolve(border_box: Rect, origin: Position) -> Transform`, `is_empty()`
  - `box_shadows(p) -> Vec<BoxShadow { x, y, blur, spread: f32, color }>`, `filters(p) -> Vec<Filter>`

- [ ] **Step 1: Add the crate with failing tests**

`Cargo.toml`:

```diff
@@ -18,4 +18,6 @@ rquickjs = { version = "=0.15.0", default-features = false, features = ["std", "
 # Measures the thread's remaining stack; its unsafe code stays in the dependency.
 stacker = "=0.1.25"
+# CSS colours. vello and parley use the same crate, so it adds nothing to a build.
+color = "0.3.3"
 serde = { version = "1", features = ["derive"] }
 serde_json = "1"
```

`crates/oxmotion-scene/Cargo.toml`:

```toml
[package]
name = "oxmotion-scene"
description = "Turns oxmotion element trees into display lists: CSS values, layout and text"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true

[dependencies]
oxmotion-core.workspace = true
color.workspace = true
thiserror.workspace = true

[lints]
workspace = true
```

`crates/oxmotion-scene/src/lib.rs`:

```rust
//! Turns an element tree into a display list: CSS values, flexbox layout and text.
//! It draws nothing and reads no files.

// Most of the crate has no users until the display list is built.
#![allow(dead_code, unused_imports)]

mod css;
```

`crates/oxmotion-scene/src/css/mod.rs`:

```rust
//! Parsers for the CSS values oxmotion supports. Each one turns a string into a typed
//! value, or into a `ValueError` that says what was expected and where.

mod background;
mod filter;
mod parser;
mod shadow;
mod transform;

pub(crate) use background::{Background, background};
pub(crate) use filter::filters;
pub(crate) use parser::{Length, Parser, Position, ValueError, parse};
pub(crate) use shadow::{BoxShadow, box_shadows};
pub(crate) use transform::{TransformList, transform_list};
```

The tests of each parser, at the end of its file:

`crates/oxmotion-scene/src/css/parser.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn error<T: std::fmt::Debug>(result: Result<T, ValueError>) -> String {
        result.unwrap_err().to_string()
    }

    #[test]
    fn reads_numbers_the_way_js_prints_them() {
        for (text, expected) in [
            ("0", 0.0),
            ("-1.5", -1.5),
            ("+.25", 0.25),
            ("1e-7", 1e-7),
            ("1.2E+3", 1200.0),
        ] {
            assert_eq!(parse(text, Parser::number), Ok(expected), "{text}");
        }
        assert_eq!(
            error(parse("NaN", Parser::number)),
            "expected a number, found \"NaN\" (character 1)"
        );
    }

    #[test]
    fn lengths_need_a_unit_unless_they_are_0() {
        assert_eq!(parse("12px", Parser::length), Ok(Length::Px(12.0)));
        assert_eq!(parse(" 50% ", Parser::length), Ok(Length::Percent(0.5)));
        assert_eq!(parse("0", Parser::length), Ok(Length::Px(0.0)));
        assert_eq!(
            error(parse("12", Parser::length)),
            "expected a length such as 12px or 50%, found \"12\" (character 1)"
        );
        // `e` starts a unit here, not an exponent.
        assert_eq!(
            error(parse("2em", Parser::px)),
            "expected a length such as 12px, found \"2em\" (character 1)"
        );
    }

    #[test]
    fn errors_count_characters_not_bytes() {
        assert_eq!(
            error(parse("é 2x", |p| p.keyword(&[
                ("a", 1),
                ("b", 2),
                ("c", 3)
            ]))),
            "expected a, b or c, found \"é\" (character 1)"
        );
        assert_eq!(
            error(parse("1px 2x", |p| {
                p.px()?;
                p.px()
            })),
            "expected a length such as 12px, found \"2x\" (character 5)"
        );
        assert_eq!(
            error(parse("1px 2px", Parser::px)),
            "expected nothing more, found \"2px\" (character 5)"
        );
        assert_eq!(
            error(parse("", Parser::px)),
            "expected a length such as 12px, found the end (character 1)"
        );
    }

    #[test]
    fn colors_can_be_hex_functions_or_names() {
        for (text, expected) in [
            ("#f00", Color::rgba(255, 0, 0, 255)),
            ("#f008", Color::rgba(255, 0, 0, 136)),
            ("#7c5cff", Color::rgba(124, 92, 255, 255)),
            ("#7c5cff80", Color::rgba(124, 92, 255, 128)),
            ("rgb(1, 2, 3)", Color::rgba(1, 2, 3, 255)),
            ("rgba(1, 2, 3, 0.5)", Color::rgba(1, 2, 3, 128)),
            ("rgb(1 2 3 / 50%)", Color::rgba(1, 2, 3, 128)),
            ("hsl(120, 100%, 50%)", Color::rgba(0, 255, 0, 255)),
            ("RebeccaPurple", Color::rgba(102, 51, 153, 255)),
            ("transparent", Color::TRANSPARENT),
        ] {
            assert_eq!(parse(text, Parser::color), Ok(expected), "{text}");
        }
        assert_eq!(
            error(parse("#12", Parser::color)),
            "expected a colour such as #7c5cff or white, found \"#12\" (character 1)"
        );
    }

    #[test]
    fn angles_convert_to_radians() {
        use std::f64::consts::PI;
        for text in ["180deg", "3.141592653589793rad", "0.5turn", "200grad"] {
            let angle = parse(text, Parser::angle).unwrap();
            assert!((angle - PI).abs() < 1e-12, "{text}: {angle}");
        }
        assert!(parse("45", Parser::angle).is_err());
    }

    #[test]
    fn positions_accept_keywords_in_either_order() {
        let position = |x, y| Ok(Position { x, y });
        let percent = Length::Percent;
        assert_eq!(
            parse("top left", Parser::position),
            position(percent(0.0), percent(0.0))
        );
        assert_eq!(
            parse("right 20px", Parser::position),
            position(percent(1.0), Length::Px(20.0))
        );
        assert_eq!(
            parse("bottom", Parser::position),
            position(percent(0.5), percent(1.0))
        );
        assert_eq!(
            parse("25%", Parser::position),
            position(percent(0.25), percent(0.5))
        );
        assert_eq!(
            error(parse("left right", Parser::position)),
            "expected a position on the other axis, found \"right\" (character 6)"
        );
    }
}
```

`crates/oxmotion-scene/src/css/transform.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::parse;

    const BOX: Rect = Rect::new(100.0, 100.0, 200.0, 50.0);

    /// Where `transform` moves a point of `BOX`.
    fn moved(transform: &str, origin: Position, point: (f64, f64)) -> (f64, f64) {
        let list = parse(transform, transform_list).unwrap();
        let p = list
            .resolve(BOX, origin)
            .apply(Point::new(point.0, point.1));
        // Whole numbers are enough here, and hide rounding in sin and cos.
        ((p.x * 1e6).round() / 1e6, (p.y * 1e6).round() / 1e6)
    }

    #[test]
    fn transforms_turn_around_the_centre_by_default() {
        let center = Position::CENTER;
        assert_eq!(moved("scale(2)", center, (200.0, 125.0)), (200.0, 125.0));
        assert_eq!(moved("scale(2)", center, (300.0, 150.0)), (400.0, 175.0));
        assert_eq!(
            moved("rotate(90deg)", center, (300.0, 125.0)),
            (200.0, 225.0)
        );
    }

    #[test]
    fn transform_origin_moves_the_fixed_point() {
        let top_left = parse("top left", Parser::position).unwrap();
        assert_eq!(moved("scale(2)", top_left, (100.0, 100.0)), (100.0, 100.0));
        assert_eq!(moved("scale(2)", top_left, (300.0, 150.0)), (500.0, 200.0));
    }

    #[test]
    fn functions_apply_from_right_to_left() {
        let top_left = parse("0 0", Parser::position).unwrap();
        // The point is scaled first, then moved.
        assert_eq!(
            moved("translateX(10px) scale(2)", top_left, (101.0, 100.0)),
            (112.0, 100.0)
        );
        assert_eq!(
            moved("scale(2) translateX(10px)", top_left, (101.0, 100.0)),
            (122.0, 100.0)
        );
    }

    #[test]
    fn percentages_refer_to_the_element_itself() {
        assert_eq!(
            moved("translate(-50%, 100%)", Position::CENTER, (0.0, 0.0)),
            (-100.0, 50.0)
        );
    }

    #[test]
    fn matrix_uses_the_css_order() {
        let top_left = parse("0 0", Parser::position).unwrap();
        assert_eq!(
            moved("matrix(1, 0, 0, 1, 30, 40)", top_left, (100.0, 100.0)),
            (130.0, 140.0)
        );
    }

    #[test]
    fn rejects_3d_and_unknown_functions() {
        let error = |text| parse(text, transform_list).unwrap_err().to_string();
        assert_eq!(
            error("rotateX(45deg)"),
            "rotatex() isn't supported; use translate, scale, rotate, skew or matrix (2D only)"
        );
        assert_eq!(
            error("scale(2"),
            "expected \")\", found the end (character 8)"
        );
        assert_eq!(
            error("2px"),
            "expected a transform function such as scale(1.5), found \"2px\" (character 1)"
        );
    }
}
```

`crates/oxmotion-scene/src/css/shadow.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::parse;

    #[test]
    fn reads_one_shadow() {
        assert_eq!(
            parse("0 8px 24px #7c5cff80", box_shadows),
            Ok(vec![BoxShadow {
                x: 0.0,
                y: 8.0,
                blur: 24.0,
                spread: 0.0,
                color: Color::rgba(124, 92, 255, 128),
            }])
        );
    }

    #[test]
    fn reads_a_list_with_colours_on_either_side() {
        let shadows = parse("rgba(0, 0, 0, 0.5) 1px 2px 3px -4px, 5px 6px", box_shadows).unwrap();
        assert_eq!(shadows.len(), 2);
        assert_eq!(shadows[0].spread, -4.0);
        assert_eq!(shadows[0].color, Color::rgba(0, 0, 0, 128));
        assert_eq!((shadows[1].x, shadows[1].blur), (5.0, 0.0));
        assert_eq!(shadows[1].color, Color::BLACK);
    }

    #[test]
    fn explains_what_is_wrong() {
        let error = |text| parse(text, box_shadows).unwrap_err().to_string();
        assert_eq!(error("inset 0 0 4px red"), "inset shadows aren't supported");
        assert_eq!(error("0 8px -1px"), "a blur radius can't be negative");
        assert_eq!(
            error("0 8 24px"),
            "expected a length such as 12px, found \"8\" (character 3)"
        );
        assert_eq!(
            error("0 8px, "),
            "expected a length such as 12px, found the end (character 8)"
        );
    }
}
```

`crates/oxmotion-scene/src/css/filter.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::parse;
    use oxmotion_core::Color;

    #[test]
    fn reads_blur_and_drop_shadow_in_order() {
        assert_eq!(
            parse("blur(4px) drop-shadow(1px 2px 6px red)", filters),
            Ok(vec![
                Filter::Blur { std_dev: 4.0 },
                Filter::DropShadow {
                    x: 1.0,
                    y: 2.0,
                    std_dev: 6.0,
                    color: Color::rgba(255, 0, 0, 255),
                },
            ])
        );
        assert_eq!(parse("none", filters), Ok(vec![]));
    }

    #[test]
    fn explains_what_is_wrong() {
        let error = |text| parse(text, filters).unwrap_err().to_string();
        assert_eq!(
            error("brightness(1.2)"),
            "brightness() isn't supported yet; use blur() or drop-shadow()"
        );
        assert_eq!(error("blur(-1px)"), "a blur radius can't be negative");
        // drop-shadow has no spread.
        assert_eq!(
            error("drop-shadow(1px 2px 3px 4px)"),
            "expected \")\", found \"4px\" (character 25)"
        );
    }
}
```

`crates/oxmotion-scene/src/css/background.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::parse;

    /// The paints of `text` on `rect`, top layer first, as a display list prints them.
    fn paints(text: &str, rect: Rect) -> Vec<String> {
        let background = parse(text, background).unwrap();
        let images = background.images.iter().map(|i| i.resolve(rect));
        let color = background.color.map(Paint::Solid);
        images.chain(color).map(|p| p.to_string()).collect()
    }

    fn paint(text: &str) -> String {
        let paints = paints(text, Rect::new(0.0, 0.0, 200.0, 100.0));
        assert_eq!(paints.len(), 1, "{text}");
        paints.into_iter().next().unwrap()
    }

    #[test]
    fn linear_gradients_follow_the_css_gradient_line() {
        for (text, expected) in [
            (
                "linear-gradient(red, blue)",
                "linear(100 0 to 100 100, #ff0000 0, #0000ff 1)",
            ),
            (
                "linear-gradient(90deg, red, blue)",
                "linear(0 50 to 200 50, #ff0000 0, #0000ff 1)",
            ),
            (
                "linear-gradient(to left, red, blue)",
                "linear(200 50 to 0 50, #ff0000 0, #0000ff 1)",
            ),
            // 45deg reaches the corners: the line is (200 + 100) · sin 45° long.
            (
                "linear-gradient(45deg, red, blue)",
                "linear(25 125 to 175 -25, #ff0000 0, #0000ff 1)",
            ),
            // The middle colour runs from the top-left to the bottom-right corner.
            (
                "linear-gradient(to top right, red, blue)",
                "linear(60 130 to 140 -30, #ff0000 0, #0000ff 1)",
            ),
        ] {
            assert_eq!(paint(text), expected, "{text}");
        }
    }

    #[test]
    fn stops_are_placed_the_css_way() {
        for (stops, expected) in [
            ("red, lime, blue", "#ff0000 0, #00ff00 0.5, #0000ff 1"),
            (
                "red 20%, lime, blue 60%",
                "#ff0000 0.2, #00ff00 0.4, #0000ff 0.6",
            ),
            ("red 50px, blue 100px", "#ff0000 0.25, #0000ff 0.5"),
            (
                "red 0% 50%, blue 50% 100%",
                "#ff0000 0, #ff0000 0.5, #0000ff 0.5, #0000ff 1",
            ),
            // blue can't come before red.
            ("red 60%, blue 20%", "#ff0000 0.6, #0000ff 0.6"),
        ] {
            assert_eq!(
                paint(&format!("linear-gradient(90deg, {stops})")),
                format!("linear(0 50 to 200 50, {expected})"),
                "{stops}"
            );
        }
    }

    #[test]
    fn stops_outside_the_box_move_the_ends_instead() {
        assert_eq!(
            paint("linear-gradient(90deg, red -50%, blue 150%)"),
            "linear(-100 50 to 300 50, #ff0000 0, #0000ff 1)"
        );
        assert_eq!(
            paint("radial-gradient(circle 10px, red, blue 200%)"),
            "radial(20x20 at 100 50, #ff0000 0, #0000ff 1)"
        );
    }

    #[test]
    fn radial_gradients_support_every_size() {
        for (shape, expected) in [
            ("", "141.42x70.71 at 100 50"),
            ("circle, ", "111.8x111.8 at 100 50"),
            ("closest-side, ", "100x50 at 100 50"),
            ("circle closest-side, ", "50x50 at 100 50"),
            ("circle farthest-side at left, ", "200x200 at 0 50"),
            ("closest-corner circle at 30px 40px, ", "50x50 at 30 40"),
            ("30px, ", "30x30 at 100 50"),
            ("50% 20px at top left, ", "100x20 at 0 0"),
        ] {
            assert_eq!(
                paint(&format!("radial-gradient({shape}red, blue)")),
                format!("radial({expected}, #ff0000 0, #0000ff 1)"),
                "{shape}"
            );
        }
    }

    #[test]
    fn gradients_stack_on_a_colour() {
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        let layers = paints(
            "radial-gradient(red, transparent), linear-gradient(red, blue), #123456",
            rect,
        );
        assert_eq!(layers.len(), 3);
        assert!(layers[0].starts_with("radial("));
        assert_eq!(layers[2], "#123456");
        assert_eq!(paints("none", rect), Vec::<String>::new());
    }

    #[test]
    fn explains_what_is_wrong() {
        let error = |text| parse(text, background).unwrap_err().to_string();
        assert_eq!(
            error("url(a.png)"),
            "url() isn't supported; use a colour, linear-gradient() or radial-gradient()"
        );
        assert_eq!(
            error("linear-gradient(135deg, #0f172a)"),
            "a gradient needs at least two colours"
        );
        assert_eq!(
            error("linear-gradient(135, red, blue)"),
            "expected an angle such as 45deg, found \"135\" (character 17)"
        );
        assert_eq!(
            error("linear-gradient(red, blu)"),
            "expected a colour such as #7c5cff or white, found \"blu\" (character 22)"
        );
        assert_eq!(
            error("whte"),
            "expected a colour or a gradient, found \"whte\" (character 1)"
        );
    }
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-scene`
Expected: it doesn't compile: `unresolved imports` for `parser::Parser`, `background::Background` and the others.

- [ ] **Step 3: Implement the parsers**

Above the tests in each file:

`crates/oxmotion-scene/src/css/parser.rs`, above the tests:

```rust
use oxmotion_core::Color;

/// Why a CSS value was rejected, e.g. `expected a length such as 12px, found "2x"
/// (character 6)`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub(crate) struct ValueError {
    message: String,
}

impl ValueError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        ValueError {
            message: message.into(),
        }
    }
}

/// A length in pixels, or a fraction of some size that layout decides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Length {
    Px(f32),
    /// 0.5 is `50%`.
    Percent(f32),
}

impl Length {
    pub(crate) const ZERO: Length = Length::Px(0.0);

    /// The length in pixels when 100% is `whole` pixels.
    pub(crate) fn resolve(self, whole: f64) -> f64 {
        match self {
            Length::Px(px) => f64::from(px),
            Length::Percent(fraction) => f64::from(fraction) * whole,
        }
    }
}

/// A point inside a box: `50% 50%`, `left 20px`, `top right`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Position {
    pub(crate) x: Length,
    pub(crate) y: Length,
}

impl Position {
    pub(crate) const CENTER: Position = Position {
        x: Length::Percent(0.5),
        y: Length::Percent(0.5),
    };
}

/// Parses the whole of `input` with `value`.
pub(crate) fn parse<'a, T>(
    input: &'a str,
    value: impl FnOnce(&mut Parser<'a>) -> Result<T, ValueError>,
) -> Result<T, ValueError> {
    let mut parser = Parser { input, at: 0 };
    let result = value(&mut parser)?;
    if !parser.is_at_end() {
        return Err(parser.expected("nothing more"));
    }
    Ok(result)
}

/// Reads one CSS value from left to right. Every method skips leading spaces.
pub(crate) struct Parser<'a> {
    input: &'a str,
    /// Byte offset of the next character.
    at: usize,
}

impl<'a> Parser<'a> {
    fn rest(&mut self) -> &'a str {
        let rest = &self.input[self.at..];
        let trimmed = rest.trim_start();
        self.at += rest.len() - trimmed.len();
        trimmed
    }

    pub(crate) fn is_at_end(&mut self) -> bool {
        self.rest().is_empty()
    }

    /// An error that says what should have been at the current position.
    pub(crate) fn expected(&mut self, what: &str) -> ValueError {
        let rest = self.rest();
        // One word or function name is enough to recognise the place.
        let end = rest
            .char_indices()
            .skip(1)
            .find(|(i, c)| c.is_whitespace() || matches!(c, ',' | '(' | ')') || *i >= 24)
            .map_or(rest.len(), |(i, _)| i);
        let found = match &rest[..end] {
            "" => "the end".to_string(),
            word => format!("{word:?}"),
        };
        let character = self.input[..self.at].chars().count() + 1;
        ValueError::new(format!(
            "expected {what}, found {found} (character {character})"
        ))
    }

    /// Whether `symbol` is next.
    pub(crate) fn is_at(&mut self, symbol: char) -> bool {
        self.rest().starts_with(symbol)
    }

    /// Consumes `symbol` if it is next.
    pub(crate) fn eat(&mut self, symbol: char) -> bool {
        let found = self.is_at(symbol);
        if found {
            self.at += symbol.len_utf8();
        }
        found
    }

    pub(crate) fn expect(&mut self, symbol: char) -> Result<(), ValueError> {
        if self.eat(symbol) {
            Ok(())
        } else {
            Err(self.expected(&format!("\"{symbol}\"")))
        }
    }

    /// The next word (`center`, `flex-start`, `translateX`), without consuming it.
    fn peek_word(&mut self) -> &'a str {
        let rest = self.rest();
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(rest.len());
        let word = &rest[..end];
        if word.starts_with(|c: char| c.is_ascii_digit() || c == '-') {
            return "";
        }
        word
    }

    /// Consumes the next word if it is `keyword`, ignoring case. A function name
    /// (`circle(`) isn't a keyword.
    pub(crate) fn eat_keyword(&mut self, keyword: &str) -> bool {
        let word = self.peek_word();
        let found = word.eq_ignore_ascii_case(keyword)
            && !self.input[self.at + word.len()..].starts_with('(');
        if found {
            self.at += word.len();
        }
        found
    }

    /// Consumes one of `keywords` and returns the value it stands for.
    pub(crate) fn keyword<T: Copy>(&mut self, keywords: &[(&str, T)]) -> Result<T, ValueError> {
        for (keyword, value) in keywords {
            if self.eat_keyword(keyword) {
                return Ok(*value);
            }
        }
        let names: Vec<&str> = keywords.iter().map(|(name, _)| *name).collect();
        Err(self.expected(&one_of(&names)))
    }

    /// Consumes a function's name and `(`. Returns the name in lower case.
    pub(crate) fn function(&mut self) -> Option<String> {
        let word = self.peek_word();
        let is_function = !word.is_empty() && self.input[self.at + word.len()..].starts_with('(');
        is_function.then(|| {
            self.at += word.len() + 1;
            word.to_ascii_lowercase()
        })
    }

    /// The byte length of the number at the start of `text`; 0 when there is none.
    fn number_length(text: &str) -> usize {
        let bytes = text.as_bytes();
        let digits = |mut i: usize| {
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            i
        };
        let start = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
        let mut end = digits(start);
        let mut count = end - start;
        if bytes.get(end) == Some(&b'.') {
            let fraction = digits(end + 1);
            count += fraction - end - 1;
            if fraction > end + 1 {
                end = fraction;
            }
        }
        if count == 0 {
            return 0;
        }
        // JS prints small numbers as 1e-7. An `e` without digits starts a unit (`2em`).
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
            let exponent = digits(end + 1 + sign);
            if exponent > end + 1 + sign {
                end = exponent;
            }
        }
        end
    }

    /// A number and its unit: `("12px")` is `(12.0, "px")`. Consumes nothing on `None`.
    fn dimension(&mut self) -> Option<(f64, &'a str)> {
        let rest = self.rest();
        let end = Self::number_length(rest);
        let number: f64 = rest[..end].parse().ok()?;
        let unit = &rest[end..];
        let unit_end = unit
            .find(|c: char| !(c.is_ascii_alphabetic() || c == '%'))
            .unwrap_or(unit.len());
        self.at += end + unit_end;
        Some((number, &unit[..unit_end]))
    }

    /// Whether a number (with or without a unit) is next.
    pub(crate) fn is_at_number(&mut self) -> bool {
        Self::number_length(self.rest()) > 0
    }

    /// Reads a dimension that `convert` accepts; otherwise fails at its start.
    fn dimension_as<T>(
        &mut self,
        what: &str,
        convert: impl FnOnce(f64, &str) -> Option<T>,
    ) -> Result<T, ValueError> {
        self.rest();
        let start = self.at;
        if let Some((number, unit)) = self.dimension()
            && let Some(value) = convert(number, unit)
        {
            return Ok(value);
        }
        self.at = start;
        Err(self.expected(what))
    }

    /// A plain number, such as an opacity.
    pub(crate) fn number(&mut self) -> Result<f64, ValueError> {
        self.dimension_as("a number", |n, unit| unit.is_empty().then_some(n))
    }

    /// A number, or a percentage as a fraction: `1.5` or `150%`.
    pub(crate) fn number_or_percent(&mut self) -> Result<f64, ValueError> {
        self.dimension_as("a number", |n, unit| match unit {
            "" => Some(n),
            "%" => Some(n / 100.0),
            _ => None,
        })
    }

    /// A length in pixels. Only 0 may leave out the unit, as in CSS.
    pub(crate) fn px(&mut self) -> Result<f32, ValueError> {
        self.dimension_as("a length such as 12px", |n, unit| {
            is_px(n, unit).then_some(n as f32)
        })
    }

    /// A length in pixels or a percentage.
    pub(crate) fn length(&mut self) -> Result<Length, ValueError> {
        self.dimension_as("a length such as 12px or 50%", |n, unit| match unit {
            "%" => Some(Length::Percent((n / 100.0) as f32)),
            _ => is_px(n, unit).then_some(Length::Px(n as f32)),
        })
    }

    /// An angle, in radians.
    pub(crate) fn angle(&mut self) -> Result<f64, ValueError> {
        self.dimension_as("an angle such as 45deg", |n, unit| {
            match unit.to_ascii_lowercase().as_str() {
                "deg" => Some(n.to_radians()),
                "rad" => Some(n),
                "turn" => Some(n * std::f64::consts::TAU),
                "grad" => Some(n * std::f64::consts::PI / 200.0),
                "" if n == 0.0 => Some(0.0),
                _ => None,
            }
        })
    }

    pub(crate) fn color(&mut self) -> Result<Color, ValueError> {
        self.eat_color()
            .ok_or_else(|| self.expected("a colour such as #7c5cff or white"))
    }

    /// Consumes a colour if one is next.
    pub(crate) fn eat_color(&mut self) -> Option<Color> {
        let (length, color) = color::parse_color_prefix(self.rest()).ok()?;
        self.at += length;
        let c = color.to_alpha_color::<color::Srgb>().to_rgba8();
        Some(Color::rgba(c.r, c.g, c.b, c.a))
    }

    /// One or two of `left`, `center`, `right`, `top`, `bottom` and lengths. A missing
    /// value is `center`.
    pub(crate) fn position(&mut self) -> Result<Position, ValueError> {
        #[derive(Clone, Copy, PartialEq)]
        enum Axis {
            X,
            Y,
            Either,
        }
        let part = |p: &mut Self| -> Result<(Axis, Length), ValueError> {
            for (name, axis, fraction) in [
                ("left", Axis::X, 0.0),
                ("right", Axis::X, 1.0),
                ("top", Axis::Y, 0.0),
                ("bottom", Axis::Y, 1.0),
                ("center", Axis::Either, 0.5),
            ] {
                if p.eat_keyword(name) {
                    return Ok((axis, Length::Percent(fraction)));
                }
            }
            match p.length() {
                Ok(length) => Ok((Axis::Either, length)),
                Err(_) => Err(p.expected("a position such as center, left or 50%")),
            }
        };
        let (first_axis, first) = part(self)?;
        let rest = self.rest();
        if rest.is_empty() || rest.starts_with([',', ')']) {
            return Ok(match first_axis {
                Axis::Y => Position {
                    y: first,
                    ..Position::CENTER
                },
                _ => Position {
                    x: first,
                    ..Position::CENTER
                },
            });
        }
        let second_start = self.at;
        let (second_axis, second) = part(self)?;
        // `top left` names the axes in the other order.
        if first_axis == Axis::Y || second_axis == Axis::X {
            if first_axis == Axis::X || second_axis == Axis::Y {
                self.at = second_start;
                return Err(self.expected("a position on the other axis"));
            }
            return Ok(Position {
                x: second,
                y: first,
            });
        }
        Ok(Position {
            x: first,
            y: second,
        })
    }

    /// `value, value, …` with at least one value.
    pub(crate) fn comma_separated<T>(
        &mut self,
        mut value: impl FnMut(&mut Self) -> Result<T, ValueError>,
    ) -> Result<Vec<T>, ValueError> {
        let mut values = vec![value(self)?];
        while self.eat(',') {
            values.push(value(self)?);
        }
        Ok(values)
    }
}

fn is_px(number: f64, unit: &str) -> bool {
    unit.eq_ignore_ascii_case("px") || (unit.is_empty() && number == 0.0)
}

/// `a, b or c`.
fn one_of(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [only] => (*only).to_string(),
        [first @ .., last] => format!("{} or {last}", first.join(", ")),
    }
}
```

`crates/oxmotion-scene/src/css/transform.rs`, above the tests:

```rust
use oxmotion_core::{Point, Rect, Transform};

use super::parser::{Length, Parser, Position, ValueError};

#[derive(Debug, Clone, Copy, PartialEq)]
enum TransformOp {
    /// Kept apart because percentages refer to the element's own size.
    Translate(Length, Length),
    Fixed(Transform),
}

/// A CSS `transform` value.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TransformList(Vec<TransformOp>);

impl TransformList {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The transform of an element whose border box is `rect`, around `origin`.
    pub(crate) fn resolve(&self, rect: Rect, origin: Position) -> Transform {
        if self.is_empty() {
            return Transform::IDENTITY;
        }
        let pivot = Point::new(
            rect.x + origin.x.resolve(rect.width),
            rect.y + origin.y.resolve(rect.height),
        );
        self.0
            .iter()
            .fold(Transform::translate(pivot.x, pivot.y), |result, op| {
                result.then_inner(&match *op {
                    TransformOp::Translate(x, y) => {
                        Transform::translate(x.resolve(rect.width), y.resolve(rect.height))
                    }
                    TransformOp::Fixed(transform) => transform,
                })
            })
            .then_inner(&Transform::translate(-pivot.x, -pivot.y))
    }
}

/// `none`, or functions such as `translate(10px, 50%) rotate(45deg) scale(1.2)`.
pub(crate) fn transform_list(p: &mut Parser<'_>) -> Result<TransformList, ValueError> {
    if p.eat_keyword("none") {
        return Ok(TransformList::default());
    }
    let mut ops = Vec::new();
    while !p.is_at_end() || ops.is_empty() {
        ops.push(transform_function(p)?);
    }
    Ok(TransformList(ops))
}

fn transform_function(p: &mut Parser<'_>) -> Result<TransformOp, ValueError> {
    let name = p
        .function()
        .ok_or_else(|| p.expected("a transform function such as scale(1.5)"))?;
    let zero = Length::ZERO;
    let op = match name.as_str() {
        "translate" => {
            let x = p.length()?;
            TransformOp::Translate(x, second(p, Parser::length)?.unwrap_or(zero))
        }
        "translatex" => TransformOp::Translate(p.length()?, zero),
        "translatey" => TransformOp::Translate(zero, p.length()?),
        "scale" => {
            let x = p.number_or_percent()?;
            let y = second(p, Parser::number_or_percent)?.unwrap_or(x);
            TransformOp::Fixed(Transform::scale(x, y))
        }
        "scalex" => TransformOp::Fixed(Transform::scale(p.number_or_percent()?, 1.0)),
        "scaley" => TransformOp::Fixed(Transform::scale(1.0, p.number_or_percent()?)),
        "rotate" | "rotatez" => TransformOp::Fixed(Transform::rotate(p.angle()?)),
        "skew" => {
            let x = p.angle()?;
            let y = second(p, Parser::angle)?.unwrap_or(0.0);
            TransformOp::Fixed(Transform::skew(x, y))
        }
        "skewx" => TransformOp::Fixed(Transform::skew(p.angle()?, 0.0)),
        "skewy" => TransformOp::Fixed(Transform::skew(0.0, p.angle()?)),
        "matrix" => {
            let mut values = [0.0; 6];
            for (i, value) in values.iter_mut().enumerate() {
                if i > 0 {
                    p.expect(',')?;
                }
                *value = p.number()?;
            }
            TransformOp::Fixed(Transform(values))
        }
        _ => {
            return Err(ValueError::new(format!(
                "{name}() isn't supported; use translate, scale, rotate, skew or matrix (2D only)"
            )));
        }
    };
    p.expect(')')?;
    Ok(op)
}

/// The optional second argument of a function.
fn second<'a, T>(
    p: &mut Parser<'a>,
    value: impl FnOnce(&mut Parser<'a>) -> Result<T, ValueError>,
) -> Result<Option<T>, ValueError> {
    if p.eat(',') {
        value(p).map(Some)
    } else {
        Ok(None)
    }
}
```

`crates/oxmotion-scene/src/css/shadow.rs`, above the tests:

```rust
use oxmotion_core::Color;

use super::parser::{Parser, ValueError};

/// One outer `box-shadow`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BoxShadow {
    pub(crate) x: f32,
    pub(crate) y: f32,
    /// CSS blur radius: twice the standard deviation of the blur.
    pub(crate) blur: f32,
    pub(crate) spread: f32,
    pub(crate) color: Color,
}

/// `none`, or one or more shadows such as `0 8px 24px #7c5cff80`.
pub(crate) fn box_shadows(p: &mut Parser<'_>) -> Result<Vec<BoxShadow>, ValueError> {
    if p.eat_keyword("none") {
        return Ok(Vec::new());
    }
    p.comma_separated(box_shadow)
}

fn box_shadow(p: &mut Parser<'_>) -> Result<BoxShadow, ValueError> {
    let (lengths, color) = lengths_and_color(p, 4)?;
    Ok(BoxShadow {
        x: lengths[0],
        y: lengths[1],
        blur: lengths[2],
        spread: lengths[3],
        color,
    })
}

/// 2 to `max` lengths with a colour before or after them. Missing lengths are 0, and a
/// missing colour is black. The third length, a blur, can't be negative.
pub(super) fn lengths_and_color(
    p: &mut Parser<'_>,
    max: usize,
) -> Result<([f32; 4], Color), ValueError> {
    if p.eat_keyword("inset") {
        return Err(ValueError::new("inset shadows aren't supported"));
    }
    let mut color = p.eat_color();
    let mut lengths = [0.0; 4];
    for (i, length) in lengths.iter_mut().enumerate().take(max) {
        if i >= 2 && !p.is_at_number() {
            break;
        }
        let value = p.px()?;
        if i == 2 && value < 0.0 {
            return Err(ValueError::new("a blur radius can't be negative"));
        }
        *length = value;
    }
    if color.is_none() {
        color = p.eat_color();
    }
    if p.eat_keyword("inset") {
        return Err(ValueError::new("inset shadows aren't supported"));
    }
    Ok((lengths, color.unwrap_or(Color::BLACK)))
}
```

`crates/oxmotion-scene/src/css/filter.rs`, above the tests:

```rust
use oxmotion_core::Filter;

use super::parser::{Parser, ValueError};
use super::shadow::lengths_and_color;

/// `none`, or functions such as `blur(4px) drop-shadow(0 2px 8px black)`.
///
/// Both blur lengths are standard deviations. That differs from `box-shadow`, whose blur
/// radius is twice the standard deviation.
pub(crate) fn filters(p: &mut Parser<'_>) -> Result<Vec<Filter>, ValueError> {
    if p.eat_keyword("none") {
        return Ok(Vec::new());
    }
    let mut filters = Vec::new();
    while !p.is_at_end() || filters.is_empty() {
        filters.push(filter(p)?);
    }
    Ok(filters)
}

fn filter(p: &mut Parser<'_>) -> Result<Filter, ValueError> {
    let name = p
        .function()
        .ok_or_else(|| p.expected("a filter function such as blur(4px)"))?;
    let filter = match name.as_str() {
        "blur" => {
            let std_dev = p.px()?;
            if std_dev < 0.0 {
                return Err(ValueError::new("a blur radius can't be negative"));
            }
            Filter::Blur { std_dev }
        }
        "drop-shadow" => {
            let ([x, y, std_dev, _], color) = lengths_and_color(p, 3)?;
            Filter::DropShadow {
                x,
                y,
                std_dev,
                color,
            }
        }
        _ => {
            return Err(ValueError::new(format!(
                "{name}() isn't supported yet; use blur() or drop-shadow()"
            )));
        }
    };
    p.expect(')')?;
    Ok(filter)
}
```

`crates/oxmotion-scene/src/css/background.rs`, above the tests:

```rust
use oxmotion_core::{Color, Gradient, GradientKind, GradientStop, Paint, Point, Rect};

use super::parser::{Length, Parser, Position, ValueError};

/// A CSS `background`: gradients on top of a colour.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Background {
    /// First on top, as in CSS.
    pub(crate) images: Vec<GradientImage>,
    pub(crate) color: Option<Color>,
}

/// A gradient whose geometry depends on the box it fills.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GradientImage {
    line: GradientLine,
    stops: Vec<ColorStop>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum GradientLine {
    /// Radians; 0 points up, and angles grow clockwise.
    Angle(f64),
    /// Towards a corner: -1 is left or top, 1 is right or bottom.
    Corner(f64, f64),
    Radial {
        circle: bool,
        size: RadialSize,
        center: Position,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum RadialSize {
    ClosestSide,
    ClosestCorner,
    FarthestSide,
    FarthestCorner,
    Fixed(Length, Length),
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ColorStop {
    color: Color,
    at: Option<Length>,
}

/// `none`, a colour, or gradients separated by commas with an optional colour last.
pub(crate) fn background(p: &mut Parser<'_>) -> Result<Background, ValueError> {
    let mut background = Background::default();
    if p.eat_keyword("none") {
        return Ok(background);
    }
    loop {
        if let Some(color) = p.eat_color() {
            background.color = Some(color);
            return Ok(background);
        }
        let name = p
            .function()
            .ok_or_else(|| p.expected("a colour or a gradient"))?;
        background.images.push(match name.as_str() {
            "linear-gradient" => linear_gradient(p)?,
            "radial-gradient" => radial_gradient(p)?,
            _ => {
                return Err(ValueError::new(format!(
                    "{name}() isn't supported; use a colour, linear-gradient() or radial-gradient()"
                )));
            }
        });
        p.expect(')')?;
        // A colour may also share the last layer: `linear-gradient(…) red`.
        if !p.eat(',') {
            background.color = p.eat_color();
            return Ok(background);
        }
    }
}

fn linear_gradient(p: &mut Parser<'_>) -> Result<GradientImage, ValueError> {
    use std::f64::consts::{FRAC_PI_2, PI};
    let line = if p.is_at_number() {
        let angle = p.angle()?;
        p.expect(',')?;
        GradientLine::Angle(angle)
    } else if p.eat_keyword("to") {
        let position = p.position()?;
        p.expect(',')?;
        let side = |length| match length {
            Length::Percent(0.0) => Some(-1.0),
            Length::Percent(1.0) => Some(1.0),
            Length::Percent(0.5) => Some(0.0),
            _ => None,
        };
        match (side(position.x), side(position.y)) {
            (Some(0.0), Some(-1.0)) => GradientLine::Angle(0.0),
            (Some(1.0), Some(0.0)) => GradientLine::Angle(FRAC_PI_2),
            (Some(0.0), Some(1.0)) => GradientLine::Angle(PI),
            (Some(-1.0), Some(0.0)) => GradientLine::Angle(3.0 * FRAC_PI_2),
            (Some(x), Some(y)) if x != 0.0 && y != 0.0 => GradientLine::Corner(x, y),
            _ => {
                return Err(ValueError::new(
                    "a gradient direction is written like \"to right\" or \"to bottom left\"",
                ));
            }
        }
    } else {
        GradientLine::Angle(PI)
    };
    Ok(GradientImage {
        line,
        stops: color_stops(p)?,
    })
}

fn radial_gradient(p: &mut Parser<'_>) -> Result<GradientImage, ValueError> {
    let mut circle = None;
    let mut size = None;
    // The shape and the size can come in either order.
    for _ in 0..2 {
        if p.eat_keyword("circle") {
            circle = Some(true);
        } else if p.eat_keyword("ellipse") {
            circle = Some(false);
        } else if p.is_at_number() {
            let x = p.length()?;
            size = Some(if p.is_at_number() {
                RadialSize::Fixed(x, p.length()?)
            } else {
                circle = Some(true);
                RadialSize::Fixed(x, x)
            });
        } else if let Ok(keyword) = p.keyword(&[
            ("closest-side", RadialSize::ClosestSide),
            ("closest-corner", RadialSize::ClosestCorner),
            ("farthest-side", RadialSize::FarthestSide),
            ("farthest-corner", RadialSize::FarthestCorner),
        ]) {
            size = Some(keyword);
        }
    }
    let center = if p.eat_keyword("at") {
        Some(p.position()?)
    } else {
        None
    };
    if circle.is_some() || size.is_some() || center.is_some() {
        p.expect(',')?;
    }
    Ok(GradientImage {
        line: GradientLine::Radial {
            circle: circle.unwrap_or(false),
            size: size.unwrap_or(RadialSize::FarthestCorner),
            center: center.unwrap_or(Position::CENTER),
        },
        stops: color_stops(p)?,
    })
}

/// Two or more stops. `red 10% 30%` counts as two.
fn color_stops(p: &mut Parser<'_>) -> Result<Vec<ColorStop>, ValueError> {
    let mut stops = Vec::new();
    for (color, first, second) in p.comma_separated(|p| {
        let color = p.color()?;
        let first = p.is_at_number().then(|| p.length()).transpose()?;
        let second = p.is_at_number().then(|| p.length()).transpose()?;
        Ok((color, first, second))
    })? {
        stops.push(ColorStop { color, at: first });
        if second.is_some() {
            stops.push(ColorStop { color, at: second });
        }
    }
    if stops.len() < 2 {
        return Err(ValueError::new("a gradient needs at least two colours"));
    }
    Ok(stops)
}

impl GradientImage {
    /// The gradient's geometry when it fills `rect`.
    pub(crate) fn resolve(&self, rect: Rect) -> Paint {
        let center = Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        match self.line {
            GradientLine::Angle(angle) => {
                let (sin, cos) = angle.sin_cos();
                self.linear(rect, center, sin, -cos)
            }
            GradientLine::Corner(x, y) => {
                // The middle colour passes through the two other corners.
                let (dx, dy) = (x * rect.height, y * rect.width);
                let length = dx.hypot(dy).max(f64::MIN_POSITIVE);
                self.linear(rect, center, dx / length, dy / length)
            }
            GradientLine::Radial {
                circle,
                size,
                center,
            } => self.radial(rect, circle, size, center),
        }
    }

    /// `(dx, dy)` is the unit vector the gradient follows.
    fn linear(&self, rect: Rect, center: Point, dx: f64, dy: f64) -> Paint {
        let length = (rect.width * dx).abs() + (rect.height * dy).abs();
        let at = |offset: f64| {
            let distance = (offset - 0.5) * length;
            Point::new(center.x + dx * distance, center.y + dy * distance)
        };
        let offsets = self.offsets(length);
        // Stops may lie outside 0–100%, but display lists only allow 0 to 1. Moving the
        // ends to the outermost stops keeps every colour where it was.
        let low = offsets[0].min(0.0);
        let high = offsets[offsets.len() - 1].max(1.0);
        self.paint(
            GradientKind::Linear {
                start: at(low),
                end: at(high),
            },
            offsets.iter().map(|o| (o - low) / (high - low)),
        )
    }

    fn radial(&self, rect: Rect, circle: bool, size: RadialSize, center: Position) -> Paint {
        let center_x = center.x.resolve(rect.width);
        let center_y = center.y.resolve(rect.height);
        let to_sides_x = [center_x.abs(), (rect.width - center_x).abs()];
        let to_sides_y = [center_y.abs(), (rect.height - center_y).abs()];
        let near = |d: [f64; 2]| d[0].min(d[1]);
        let far = |d: [f64; 2]| d[0].max(d[1]);
        // An ellipse through a corner keeps the proportions of the ellipse that touches
        // the matching sides.
        let through_corner = |x: f64, y: f64| {
            if circle {
                let radius = x.hypot(y);
                (radius, radius)
            } else {
                (x * std::f64::consts::SQRT_2, y * std::f64::consts::SQRT_2)
            }
        };
        let (radius_x, radius_y) = match size {
            RadialSize::ClosestSide if circle => {
                let radius = near(to_sides_x).min(near(to_sides_y));
                (radius, radius)
            }
            RadialSize::FarthestSide if circle => {
                let radius = far(to_sides_x).max(far(to_sides_y));
                (radius, radius)
            }
            RadialSize::ClosestSide => (near(to_sides_x), near(to_sides_y)),
            RadialSize::FarthestSide => (far(to_sides_x), far(to_sides_y)),
            RadialSize::ClosestCorner => through_corner(near(to_sides_x), near(to_sides_y)),
            RadialSize::FarthestCorner => through_corner(far(to_sides_x), far(to_sides_y)),
            RadialSize::Fixed(x, y) => (x.resolve(rect.width), y.resolve(rect.height)),
        };
        // A radius of 0 would divide by 0; this one paints only the last colour.
        let [radius_x, radius_y] = [radius_x, radius_y].map(|r| r.max(1e-3));
        let offsets = self.offsets(radius_x);
        let high = offsets[offsets.len() - 1].max(1.0);
        self.paint(
            GradientKind::Radial {
                center: Point::new(rect.x + center_x, rect.y + center_y),
                radius_x: radius_x * high,
                radius_y: radius_y * high,
            },
            // Nothing is nearer than the centre, so offsets below 0 can't be seen.
            offsets.iter().map(|o| o.max(0.0) / high),
        )
    }

    fn paint(&self, kind: GradientKind, offsets: impl Iterator<Item = f64>) -> Paint {
        let stops = self
            .stops
            .iter()
            .zip(offsets)
            .map(|(stop, offset)| GradientStop {
                offset: offset as f32,
                color: stop.color,
            })
            .collect();
        Paint::Gradient(Gradient { kind, stops })
    }

    /// Each stop's position as a fraction of `length` pixels, in ascending order.
    fn offsets(&self, length: f64) -> Vec<f64> {
        let last = self.stops.len() - 1;
        let mut known: Vec<Option<f64>> = self
            .stops
            .iter()
            .map(|stop| {
                stop.at.map(|at| match at {
                    Length::Percent(fraction) => f64::from(fraction),
                    Length::Px(px) => f64::from(px) / length.max(1e-3),
                })
            })
            .collect();
        known[0].get_or_insert(0.0);
        known[last].get_or_insert(1.0);
        // A stop can't come before an earlier one.
        let mut highest = f64::NEG_INFINITY;
        for offset in known.iter_mut().flatten() {
            highest = highest.max(*offset);
            *offset = highest;
        }
        // Stops without a position are spread evenly between their neighbours.
        let mut offsets = Vec::with_capacity(known.len());
        let mut previous = (0, 0.0);
        for (index, offset) in known.iter().enumerate() {
            let Some(offset) = *offset else { continue };
            let (start, from) = previous;
            for missing in start + 1..index {
                let share = (missing - start) as f64 / (index - start) as f64;
                offsets.push(from + (offset - from) * share);
            }
            offsets.push(offset);
            previous = (index, offset);
        }
        offsets
    }
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-scene`
Expected: 23 tests pass.

- [ ] **Step 5: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml Cargo.lock crates/oxmotion-scene
git commit -m "feat(scene): parse CSS lengths, colours, gradients, shadows, transforms and filters"
```

---

### Task 4: The property table and style resolution

`PROPERTIES` is the single list of what a style can contain, and milestone 2 generates the TypeScript types from it. Its order matters: a shorthand comes before its longhands. Values whose strings can be long (backgrounds, shadows, transforms, filters) go through a cache keyed by the string (spec 4.6).

**Files:**
- Create: `crates/oxmotion-scene/src/style.rs`, `src/style/properties.rs`
- Modify: `Cargo.toml`, `crates/oxmotion-scene/Cargo.toml`, `crates/oxmotion-scene/src/lib.rs`

**Interfaces:**
- Consumes: everything Task 3 produces; `ElementTree`, `Node`, `StyleValue`, `Warning`, `ElementKind::is_inline`.
- Produces, for this crate only (`crate::style::…`):
  - `StyleResolver::default()` and `resolve_tree(&mut self, tree: &ElementTree, warnings: &mut Vec<Warning>) -> Vec<Style>`, with one style per node
  - `Style { layout: taffy::Style, background: Arc<Background>, background_color: Option<Color>, border_colors: [Color; 4], radii: [[Length; 2]; 4], shadows: Arc<Vec<BoxShadow>>, opacity: f32, transform: Arc<TransformList>, transform_origin: Position, filters: Arc<Vec<Filter>>, blend: BlendMode, text: TextStyle }`
  - `TextStyle { family: Arc<str>, size, weight: f32, slant: FontSlant, color, letter_spacing: f32, line_height: LineHeight, align: TextAlign, white_space: WhiteSpace }`
  - `LineHeight::{Normal, Factor(f32), Px(f32)}`, `TextAlign::{Start, End, Left, Center, Right, Justify}`, `WhiteSpace::{Normal, NoWrap, Pre}`

- [ ] **Step 1: Write the failing tests**

`Cargo.toml`:

```diff
@@ -20,4 +20,6 @@ stacker = "=0.1.25"
 # CSS colours. vello and parley use the same crate, so it adds nothing to a build.
 color = "0.3.3"
+# Layout, text and drawing. All of them still change their APIs between minor versions.
+taffy = { version = "=0.17.0", default-features = false, features = ["std", "taffy_tree", "flexbox"] }
 serde = { version = "1", features = ["derive"] }
 serde_json = "1"
```

`crates/oxmotion-scene/Cargo.toml`:

```diff
@@ -11,4 +11,5 @@ repository.workspace = true
 oxmotion-core.workspace = true
 color.workspace = true
+taffy.workspace = true
 thiserror.workspace = true
 
```

Replace the whole of `crates/oxmotion-scene/src/lib.rs` with:

`crates/oxmotion-scene/src/lib.rs`:

```rust
//! Turns an element tree into a display list: CSS values, flexbox layout and text.
//! It draws nothing and reads no files.

// Most of the crate has no users until the display list is built.
#![allow(dead_code)]

mod css;
mod style;
```

`crates/oxmotion-scene/src/style.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use oxmotion_core::StyleValue;
    use taffy::prelude::{LengthPercentage, LengthPercentageAuto};

    fn node(kind: ElementKind, style: &[(&str, StyleValue)]) -> Node {
        Node {
            kind,
            parent: None,
            style: style
                .iter()
                .map(|(name, value)| ((*name).to_string(), value.clone()))
                .collect(),
            text: None,
            source: None,
        }
    }

    fn text(value: &str) -> StyleValue {
        StyleValue::Text(value.into())
    }

    fn number(value: f64) -> StyleValue {
        StyleValue::Number(value)
    }

    /// Resolves a style that must not cause warnings.
    fn resolve(kind: ElementKind, style: &[(&str, StyleValue)]) -> Style {
        let mut warnings = Vec::new();
        let style = StyleResolver::default().resolve(
            &node(kind, style),
            TextStyle::default(),
            &mut warnings,
        );
        assert_eq!(warnings, []);
        style
    }

    fn warnings(kind: ElementKind, style: &[(&str, StyleValue)]) -> Vec<String> {
        let mut warnings = Vec::new();
        StyleResolver::default().resolve(&node(kind, style), TextStyle::default(), &mut warnings);
        warnings.into_iter().map(|w| w.message).collect()
    }

    #[test]
    fn numbers_are_pixels_and_strings_are_css() {
        let style = resolve(
            ElementKind::Box,
            &[
                ("padding", text("12px 5%")),
                ("marginTop", text("auto")),
                ("width", number(200.0)),
                ("height", text("50%")),
                ("gap", number(8.0)),
            ],
        );
        let layout = &style.layout;
        assert_eq!(layout.padding.top, LengthPercentage::length(12.0));
        assert_eq!(layout.padding.left, LengthPercentage::percent(0.05));
        assert_eq!(layout.margin.top, LengthPercentageAuto::auto());
        assert_eq!(layout.margin.left, LengthPercentageAuto::length(0.0));
        assert_eq!(layout.size.width, length(200.0));
        assert_eq!(layout.size.height, percent(0.5));
        assert_eq!(layout.gap.height, LengthPercentage::length(8.0));
    }

    #[test]
    fn longhands_win_over_shorthands() {
        // Alphabetical order would apply `borderTopWidth` and `bottom` first.
        let style = resolve(
            ElementKind::Box,
            &[
                ("borderWidth", number(1.0)),
                ("borderTopWidth", number(5.0)),
                ("inset", number(0.0)),
                ("bottom", number(7.0)),
                ("background", text("red")),
                ("backgroundColor", text("blue")),
            ],
        );
        assert_eq!(style.layout.border.top, LengthPercentage::length(5.0));
        assert_eq!(style.layout.border.left, LengthPercentage::length(1.0));
        assert_eq!(style.layout.inset.bottom, LengthPercentageAuto::length(7.0));
        assert_eq!(style.layout.inset.top, LengthPercentageAuto::length(0.0));
        assert_eq!(style.background_color, Some(Color::rgba(0, 0, 255, 255)));
    }

    #[test]
    fn reads_the_flex_shorthand() {
        let flex = |value: StyleValue| {
            let layout = resolve(ElementKind::Box, &[("flex", value)]).layout;
            (layout.flex_grow, layout.flex_shrink, layout.flex_basis)
        };
        assert_eq!(flex(number(2.0)), (2.0, 1.0, length(0.0)));
        assert_eq!(flex(text("none")), (0.0, 0.0, auto()));
        assert_eq!(flex(text("auto")), (1.0, 1.0, auto()));
        assert_eq!(flex(text("1 0 200px")), (1.0, 0.0, length(200.0)));
        assert_eq!(flex(text("3 50%")), (3.0, 1.0, percent(0.5)));
    }

    #[test]
    fn reads_borders_in_any_order() {
        let red = Color::rgba(255, 0, 0, 255);
        let style = resolve(
            ElementKind::Box,
            &[
                ("border", text("solid red 2px")),
                ("borderLeft", text("none")),
                ("borderBottomColor", text("blue")),
            ],
        );
        let border = style.layout.border;
        assert_eq!(border.top, LengthPercentage::length(2.0));
        assert_eq!(border.left, LengthPercentage::length(0.0));
        assert_eq!(style.border_colors[0], red);
        assert_eq!(style.border_colors[2], Color::rgba(0, 0, 255, 255));
    }

    #[test]
    fn reads_corner_radii() {
        let px = |x, y| [Length::Px(x), Length::Px(y)];
        let radii = |value: StyleValue| resolve(ElementKind::Box, &[("borderRadius", value)]).radii;
        assert_eq!(radii(number(8.0)), [px(8.0, 8.0); 4]);
        assert_eq!(
            radii(text("1px 2px 3px")),
            [px(1.0, 1.0), px(2.0, 2.0), px(3.0, 3.0), px(2.0, 2.0)]
        );
        assert_eq!(radii(text("4px / 6px")), [px(4.0, 6.0); 4]);
    }

    #[test]
    fn spans_inherit_text_properties_only() {
        let parent = node(
            ElementKind::Text,
            &[
                ("fontSize", number(32.0)),
                ("color", text("red")),
                ("opacity", number(0.5)),
            ],
        );
        let mut span = node(ElementKind::Span, &[("fontWeight", text("bold"))]);
        span.parent = Some(0);
        let tree = ElementTree {
            nodes: vec![parent, span],
        };
        let mut warnings = Vec::new();
        let styles = StyleResolver::default().resolve_tree(&tree, &mut warnings);
        let span = &styles[1];
        assert_eq!(span.text.size, 32.0);
        assert_eq!(span.text.color, Color::rgba(255, 0, 0, 255));
        assert_eq!(span.text.weight, 700.0);
        assert_eq!(span.opacity, 1.0);
        assert_eq!(warnings, []);
    }

    #[test]
    fn unsupported_properties_are_warnings() {
        assert_eq!(
            warnings(
                ElementKind::Text,
                &[
                    ("textDecoration", text("underline")),
                    ("font-size", number(12.0))
                ]
            ),
            [
                "<Text> style.font-size isn't supported; write it as fontSize",
                "<Text> style.textDecoration isn't supported, so it has no effect",
            ]
        );
    }

    #[test]
    fn properties_on_the_wrong_element_are_warnings() {
        assert_eq!(
            warnings(ElementKind::Fill, &[("fontSize", number(12.0))]),
            [
                "<Fill> style.fontSize has no effect: set it on the <Text>; text properties aren't inherited from boxes"
            ]
        );
        assert_eq!(
            warnings(ElementKind::Text, &[("gap", number(12.0))]),
            ["<Text> style.gap has no effect: a <Text> has no child boxes to arrange"]
        );
        assert_eq!(
            warnings(
                ElementKind::Span,
                &[("padding", number(1.0)), ("textAlign", text("center"))]
            ),
            [
                "<Span> style.padding has no effect: a <Span> only takes text properties",
                "<Span> style.textAlign has no effect: set it on the <Text> around the <Span>",
            ]
        );
    }

    #[test]
    fn invalid_values_are_warnings_and_change_nothing() {
        for (name, value, problem) in [
            (
                "padding",
                text("12px 2x"),
                "expected a length such as 12px or 50%, found \"2x\" (character 6)",
            ),
            ("width", number(-5.0), "a size can't be negative"),
            (
                "display",
                text("grid"),
                "expected flex or none, found \"grid\" (character 1)",
            ),
            (
                "position",
                text("fixed"),
                "expected relative or absolute, found \"fixed\" (character 1)",
            ),
            (
                "borderStyle",
                text("dashed"),
                "expected solid or none, found \"dashed\" (character 1)",
            ),
            (
                "background",
                number(5.0),
                "expected a colour or a gradient, found \"5\" (character 1)",
            ),
            (
                "opacity",
                text("half"),
                "expected a number, found \"half\" (character 1)",
            ),
        ] {
            assert_eq!(
                warnings(ElementKind::Box, &[(name, value)]),
                [format!("<Box> style.{name}: {problem}")]
            );
        }
        let mut ignored = Vec::new();
        let style = StyleResolver::default().resolve(
            &node(ElementKind::Box, &[("padding", text("12px 2x"))]),
            TextStyle::default(),
            &mut ignored,
        );
        assert_eq!(style.layout.padding.top, LengthPercentage::length(0.0));
    }

    #[test]
    fn a_full_cache_is_emptied() {
        let mut cache = StringCache::default();
        for i in 0..CACHE_CAPACITY + 1 {
            cache
                .parse(&format!("scale({i})"), crate::css::transform_list)
                .unwrap();
        }
        assert_eq!(cache.0.len(), 1);
        assert!(cache.parse("nope", crate::css::transform_list).is_err());
        assert_eq!(cache.0.len(), 2);
    }
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-scene`
Expected: it doesn't compile: `cannot find type 'StyleResolver' in this scope`.

- [ ] **Step 3: Implement the styles**

Above the tests in `style.rs`:

`crates/oxmotion-scene/src/style.rs`, above the tests:

```rust
//! The typed style of one element, resolved from the raw values JS produced.

mod properties;

use std::collections::HashMap;
use std::sync::Arc;

use oxmotion_core::{BlendMode, Color, ElementKind, ElementTree, Filter, FontSlant, Node, Warning};
use taffy::prelude::{auto, length, percent};

use crate::css::{
    Background, BoxShadow, Length, Parser, Position, TransformList, ValueError, parse,
};
use properties::{AppliesTo, PROPERTIES};

/// Everything layout and painting need to know about one element.
#[derive(Debug, Clone)]
pub(crate) struct Style {
    pub(crate) layout: taffy::Style,
    pub(crate) background: Arc<Background>,
    pub(crate) background_color: Option<Color>,
    /// `[top, right, bottom, left]`. The widths are in `layout.border`.
    pub(crate) border_colors: [Color; 4],
    /// `[top-left, top-right, bottom-right, bottom-left]`, each horizontal and vertical.
    pub(crate) radii: [[Length; 2]; 4],
    pub(crate) shadows: Arc<Vec<BoxShadow>>,
    pub(crate) opacity: f32,
    pub(crate) transform: Arc<TransformList>,
    pub(crate) transform_origin: Position,
    pub(crate) filters: Arc<Vec<Filter>>,
    pub(crate) blend: BlendMode,
    pub(crate) text: TextStyle,
}

/// The text properties, which `<Span>` inherits from its parent.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TextStyle {
    /// The CSS `font-family` list as written.
    pub(crate) family: Arc<str>,
    pub(crate) size: f32,
    pub(crate) weight: f32,
    pub(crate) slant: FontSlant,
    pub(crate) color: Color,
    pub(crate) letter_spacing: f32,
    pub(crate) line_height: LineHeight,
    pub(crate) align: TextAlign,
    pub(crate) white_space: WhiteSpace,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum LineHeight {
    /// What the font asks for.
    Normal,
    /// A multiple of the font size.
    Factor(f32),
    Px(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextAlign {
    Start,
    End,
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WhiteSpace {
    Normal,
    NoWrap,
    Pre,
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            family: Arc::from("sans-serif"),
            size: 16.0,
            weight: 400.0,
            slant: FontSlant::Normal,
            color: Color::BLACK,
            letter_spacing: 0.0,
            line_height: LineHeight::Normal,
            align: TextAlign::Start,
            white_space: WhiteSpace::Normal,
        }
    }
}

impl Style {
    /// The style of an element that sets nothing. `text` is what it inherits.
    fn initial(kind: ElementKind, text: TextStyle) -> Self {
        let mut layout = taffy::Style {
            // There is no `static`, so absolute children always refer to their parent.
            position: taffy::Position::Relative,
            ..taffy::Style::default()
        };
        if kind == ElementKind::Fill {
            layout.position = taffy::Position::Absolute;
            layout.inset = taffy::Rect {
                left: length(0.0),
                right: auto(),
                top: length(0.0),
                bottom: auto(),
            };
            layout.size = taffy::Size {
                width: percent(1.0),
                height: percent(1.0),
            };
            layout.flex_direction = taffy::FlexDirection::Column;
        }
        Style {
            layout,
            background: Arc::default(),
            background_color: None,
            border_colors: [Color::BLACK; 4],
            radii: [[Length::ZERO; 2]; 4],
            shadows: Arc::default(),
            opacity: 1.0,
            transform: Arc::default(),
            transform_origin: Position::CENTER,
            filters: Arc::default(),
            blend: BlendMode::Normal,
            text,
        }
    }
}

/// How many different strings a cache keeps. Animated values such as `scale(1.0372)`
/// rarely repeat, so a full cache is emptied instead of growing for the whole video.
const CACHE_CAPACITY: usize = 1024;

/// Remembers the parsed form of the strings one property was given.
struct StringCache<T>(HashMap<String, Result<Arc<T>, ValueError>>);

impl<T> Default for StringCache<T> {
    fn default() -> Self {
        StringCache(HashMap::new())
    }
}

impl<T> StringCache<T> {
    fn parse(
        &mut self,
        text: &str,
        value: for<'a> fn(&mut Parser<'a>) -> Result<T, ValueError>,
    ) -> Result<Arc<T>, ValueError> {
        if let Some(known) = self.0.get(text) {
            return known.clone();
        }
        let parsed = parse(text, value).map(Arc::new);
        if self.0.len() >= CACHE_CAPACITY {
            self.0.clear();
        }
        self.0.insert(text.to_string(), parsed.clone());
        parsed
    }
}

/// Parsed values of the properties whose strings can be long. Short values such as
/// `12px` or `center` are parsed every time.
#[derive(Default)]
struct Caches {
    backgrounds: StringCache<Background>,
    shadows: StringCache<Vec<BoxShadow>>,
    transforms: StringCache<TransformList>,
    filters: StringCache<Vec<Filter>>,
}

/// Turns raw styles into typed ones.
#[derive(Default)]
pub(crate) struct StyleResolver {
    caches: Caches,
}

impl StyleResolver {
    /// Resolves the style of every node, in order. Anything that can't be used becomes a
    /// warning.
    pub(crate) fn resolve_tree(
        &mut self,
        tree: &ElementTree,
        warnings: &mut Vec<Warning>,
    ) -> Vec<Style> {
        let mut styles: Vec<Style> = Vec::with_capacity(tree.nodes.len());
        for node in &tree.nodes {
            let inherited = node.parent.filter(|_| node.kind.is_inline());
            let text = inherited.map(|parent| styles[parent as usize].text.clone());
            styles.push(self.resolve(node, text.unwrap_or_default(), warnings));
        }
        styles
    }

    /// Resolves the style of `node`, starting from the text style it inherits.
    fn resolve(&mut self, node: &Node, text: TextStyle, warnings: &mut Vec<Warning>) -> Style {
        let mut style = Style::initial(node.kind, text);
        let mut warn = |name: &str, problem: String| {
            warnings.push(Warning {
                message: format!("<{:?}> style.{name}{problem}", node.kind),
                source: node.source.clone(),
            });
        };
        // `node.style` is sorted by name, but shorthands have to come first: the table
        // lists `padding` before `paddingTop`, so the longhand always wins.
        let mut known = Vec::with_capacity(node.style.len());
        for (name, value) in &node.style {
            match properties::find(name) {
                Some(index) => known.push((index, value)),
                None => warn(name, unknown_property(name)),
            }
        }
        known.sort_unstable_by_key(|(index, _)| *index);
        for (index, value) in known {
            let property = &PROPERTIES[index];
            if let Some(problem) = misplaced(property.applies_to, node.kind) {
                warn(property.name, format!(" has no effect: {problem}"));
            } else if let Err(error) = (property.set)(&mut style, value, &mut self.caches) {
                warn(property.name, format!(": {error}"));
            }
        }
        style
    }
}

fn unknown_property(name: &str) -> String {
    if !name.contains('-') {
        return " isn't supported, so it has no effect".to_string();
    }
    // `font-size` → `fontSize`
    let mut camel = String::new();
    let mut upper = false;
    for c in name.chars() {
        match c {
            '-' => upper = !camel.is_empty(),
            c if upper => {
                camel.extend(c.to_uppercase());
                upper = false;
            }
            c => camel.push(c),
        }
    }
    if properties::find(&camel).is_some() {
        format!(" isn't supported; write it as {camel}")
    } else {
        " isn't supported, so it has no effect".to_string()
    }
}

/// Why a property does nothing on this kind of element, if so.
fn misplaced(applies_to: AppliesTo, kind: ElementKind) -> Option<&'static str> {
    use ElementKind::{Box, Fill, Span, Text};
    match (applies_to, kind) {
        (AppliesTo::Boxes, Fill | Box | Text)
        | (AppliesTo::Containers, Fill | Box)
        | (AppliesTo::Paragraphs, Text)
        | (AppliesTo::Characters, Text | Span) => None,
        (AppliesTo::Boxes | AppliesTo::Containers, Span) => {
            Some("a <Span> only takes text properties")
        }
        (AppliesTo::Paragraphs, Span) => Some("set it on the <Text> around the <Span>"),
        (AppliesTo::Containers, Text) => Some("a <Text> has no child boxes to arrange"),
        _ => Some("set it on the <Text>; text properties aren't inherited from boxes"),
    }
}
```

`crates/oxmotion-scene/src/style/properties.rs`:

```rust
//! The table of every style property oxmotion supports.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use oxmotion_core::{BlendMode, Color, FontSlant, StyleValue};
use taffy::prelude::{Dimension, LengthPercentage, LengthPercentageAuto, auto};

use super::{Caches, LineHeight, Style, TextAlign, WhiteSpace};
use crate::css::{
    Length, Parser, ValueError, background, box_shadows, filters, parse, transform_list,
};

/// Which elements a property has an effect on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AppliesTo {
    /// `<Fill>`, `<Box>` and `<Text>`.
    Boxes,
    /// `<Fill>` and `<Box>`: it arranges child elements.
    Containers,
    /// `<Text>`.
    Paragraphs,
    /// `<Text>` and `<Span>`.
    Characters,
}

type Setter = fn(&mut Style, &StyleValue, &mut Caches) -> Result<(), ValueError>;

pub(super) struct Property {
    pub(super) name: &'static str,
    pub(super) applies_to: AppliesTo,
    /// Reads the value and stores it. On an error the style stays as it was.
    pub(super) set: Setter,
}

const fn property(name: &'static str, applies_to: AppliesTo, set: Setter) -> Property {
    Property {
        name,
        applies_to,
        set,
    }
}

/// The position of a property in `PROPERTIES`.
pub(super) fn find(name: &str) -> Option<usize> {
    static INDEX: LazyLock<HashMap<&str, usize>> = LazyLock::new(|| {
        PROPERTIES
            .iter()
            .enumerate()
            .map(|(index, property)| (property.name, index))
            .collect()
    });
    INDEX.get(name).copied()
}

use AppliesTo::{Boxes, Characters, Containers, Paragraphs};

/// Applied in this order, so a shorthand must come before its longhands.
pub(super) static PROPERTIES: &[Property] = &[
    // Layout
    property("display", Boxes, |s, v, _| {
        s.layout.display = keyword(
            v,
            &[
                ("flex", taffy::Display::Flex),
                ("none", taffy::Display::None),
            ],
        )?;
        Ok(())
    }),
    property("position", Boxes, |s, v, _| {
        s.layout.position = keyword(
            v,
            &[
                ("relative", taffy::Position::Relative),
                ("absolute", taffy::Position::Absolute),
            ],
        )?;
        Ok(())
    }),
    property("inset", Boxes, |s, v, _| {
        s.layout.inset = rect(sides(v, length_or_auto)?);
        Ok(())
    }),
    property("top", Boxes, |s, v, _| {
        s.layout.inset.top = one(v, length_or_auto)?;
        Ok(())
    }),
    property("right", Boxes, |s, v, _| {
        s.layout.inset.right = one(v, length_or_auto)?;
        Ok(())
    }),
    property("bottom", Boxes, |s, v, _| {
        s.layout.inset.bottom = one(v, length_or_auto)?;
        Ok(())
    }),
    property("left", Boxes, |s, v, _| {
        s.layout.inset.left = one(v, length_or_auto)?;
        Ok(())
    }),
    property("width", Boxes, |s, v, _| {
        s.layout.size.width = one(v, dimension)?;
        Ok(())
    }),
    property("height", Boxes, |s, v, _| {
        s.layout.size.height = one(v, dimension)?;
        Ok(())
    }),
    property("minWidth", Boxes, |s, v, _| {
        s.layout.min_size.width = one(v, limit)?;
        Ok(())
    }),
    property("minHeight", Boxes, |s, v, _| {
        s.layout.min_size.height = one(v, limit)?;
        Ok(())
    }),
    property("maxWidth", Boxes, |s, v, _| {
        s.layout.max_size.width = one(v, limit)?;
        Ok(())
    }),
    property("maxHeight", Boxes, |s, v, _| {
        s.layout.max_size.height = one(v, limit)?;
        Ok(())
    }),
    property("aspectRatio", Boxes, |s, v, _| {
        s.layout.aspect_ratio = value(v, |p| {
            if p.eat_keyword("auto") {
                return Ok(None);
            }
            let width = p.number()?;
            let height = if p.eat('/') { p.number()? } else { 1.0 };
            let ratio = width / height;
            if ratio.is_finite() && ratio > 0.0 {
                Ok(Some(ratio as f32))
            } else {
                Err(ValueError::new("an aspect ratio must be greater than 0"))
            }
        })?;
        Ok(())
    }),
    property("margin", Boxes, |s, v, _| {
        s.layout.margin = rect(sides(v, length_or_auto)?);
        Ok(())
    }),
    property("marginTop", Boxes, |s, v, _| {
        s.layout.margin.top = one(v, length_or_auto)?;
        Ok(())
    }),
    property("marginRight", Boxes, |s, v, _| {
        s.layout.margin.right = one(v, length_or_auto)?;
        Ok(())
    }),
    property("marginBottom", Boxes, |s, v, _| {
        s.layout.margin.bottom = one(v, length_or_auto)?;
        Ok(())
    }),
    property("marginLeft", Boxes, |s, v, _| {
        s.layout.margin.left = one(v, length_or_auto)?;
        Ok(())
    }),
    property("padding", Boxes, |s, v, _| {
        s.layout.padding = rect(sides(v, size)?);
        Ok(())
    }),
    property("paddingTop", Boxes, |s, v, _| {
        s.layout.padding.top = one(v, size)?;
        Ok(())
    }),
    property("paddingRight", Boxes, |s, v, _| {
        s.layout.padding.right = one(v, size)?;
        Ok(())
    }),
    property("paddingBottom", Boxes, |s, v, _| {
        s.layout.padding.bottom = one(v, size)?;
        Ok(())
    }),
    property("paddingLeft", Boxes, |s, v, _| {
        s.layout.padding.left = one(v, size)?;
        Ok(())
    }),
    property("alignSelf", Boxes, |s, v, _| {
        s.layout.align_self = keyword(
            v,
            &[
                ("auto", None),
                ("stretch", Some(taffy::AlignItems::STRETCH)),
                ("flex-start", Some(taffy::AlignItems::FLEX_START)),
                ("flex-end", Some(taffy::AlignItems::FLEX_END)),
                ("start", Some(taffy::AlignItems::START)),
                ("end", Some(taffy::AlignItems::END)),
                ("center", Some(taffy::AlignItems::CENTER)),
                ("baseline", Some(taffy::AlignItems::BASELINE)),
            ],
        )?;
        Ok(())
    }),
    property("flex", Boxes, |s, v, _| {
        let (grow, shrink, basis) = value(v, flex)?;
        s.layout.flex_grow = grow;
        s.layout.flex_shrink = shrink;
        s.layout.flex_basis = basis;
        Ok(())
    }),
    property("flexGrow", Boxes, |s, v, _| {
        s.layout.flex_grow = value(v, flex_factor)?;
        Ok(())
    }),
    property("flexShrink", Boxes, |s, v, _| {
        s.layout.flex_shrink = value(v, flex_factor)?;
        Ok(())
    }),
    property("flexBasis", Boxes, |s, v, _| {
        s.layout.flex_basis = one(v, dimension)?;
        Ok(())
    }),
    // Layout of the children
    property("flexDirection", Containers, |s, v, _| {
        s.layout.flex_direction = keyword(
            v,
            &[
                ("row", taffy::FlexDirection::Row),
                ("column", taffy::FlexDirection::Column),
                ("row-reverse", taffy::FlexDirection::RowReverse),
                ("column-reverse", taffy::FlexDirection::ColumnReverse),
            ],
        )?;
        Ok(())
    }),
    property("flexWrap", Containers, |s, v, _| {
        s.layout.flex_wrap = keyword(
            v,
            &[
                ("nowrap", taffy::FlexWrap::NoWrap),
                ("wrap", taffy::FlexWrap::Wrap),
                ("wrap-reverse", taffy::FlexWrap::WrapReverse),
            ],
        )?;
        Ok(())
    }),
    property("alignItems", Containers, |s, v, _| {
        s.layout.align_items = keyword(
            v,
            &[
                ("stretch", taffy::AlignItems::STRETCH),
                ("flex-start", taffy::AlignItems::FLEX_START),
                ("flex-end", taffy::AlignItems::FLEX_END),
                ("start", taffy::AlignItems::START),
                ("end", taffy::AlignItems::END),
                ("center", taffy::AlignItems::CENTER),
                ("baseline", taffy::AlignItems::BASELINE),
            ],
        )?;
        Ok(())
    }),
    property("alignContent", Containers, |s, v, _| {
        s.layout.align_content = keyword(v, DISTRIBUTIONS)?;
        Ok(())
    }),
    property("justifyContent", Containers, |s, v, _| {
        s.layout.justify_content = keyword(v, DISTRIBUTIONS)?;
        Ok(())
    }),
    property("gap", Containers, |s, v, _| {
        let [row, column] = pair(v, size)?;
        s.layout.gap = taffy::Size {
            width: column,
            height: row,
        };
        Ok(())
    }),
    property("rowGap", Containers, |s, v, _| {
        s.layout.gap.height = one(v, size)?;
        Ok(())
    }),
    property("columnGap", Containers, |s, v, _| {
        s.layout.gap.width = one(v, size)?;
        Ok(())
    }),
    // Visuals
    property("background", Boxes, |s, v, caches| {
        let parsed = caches.backgrounds.parse(&css_text(v), background)?;
        s.background_color = parsed.color;
        s.background = parsed;
        Ok(())
    }),
    property("backgroundColor", Boxes, |s, v, _| {
        s.background_color = Some(value(v, |p| p.color())?);
        Ok(())
    }),
    property("border", Boxes, |s, v, _| {
        let (width, color) = value(v, border)?;
        s.layout.border = rect([width; 4]);
        s.border_colors = [color; 4];
        Ok(())
    }),
    property("borderWidth", Boxes, |s, v, _| {
        s.layout.border = rect(sides(v, border_width)?);
        Ok(())
    }),
    property("borderColor", Boxes, |s, v, _| {
        s.border_colors = value(v, |p| four(p, Parser::color))?;
        Ok(())
    }),
    property("borderStyle", Boxes, |s, v, _| {
        // Borders are always solid here, so `solid` changes nothing.
        if keyword(v, &[("solid", false), ("none", true)])? {
            s.layout.border = rect([LengthPercentage::length(0.0); 4]);
        }
        Ok(())
    }),
    property("borderTop", Boxes, |s, v, _| {
        (s.layout.border.top, s.border_colors[0]) = value(v, border)?;
        Ok(())
    }),
    property("borderRight", Boxes, |s, v, _| {
        (s.layout.border.right, s.border_colors[1]) = value(v, border)?;
        Ok(())
    }),
    property("borderBottom", Boxes, |s, v, _| {
        (s.layout.border.bottom, s.border_colors[2]) = value(v, border)?;
        Ok(())
    }),
    property("borderLeft", Boxes, |s, v, _| {
        (s.layout.border.left, s.border_colors[3]) = value(v, border)?;
        Ok(())
    }),
    property("borderTopWidth", Boxes, |s, v, _| {
        s.layout.border.top = one(v, border_width)?;
        Ok(())
    }),
    property("borderRightWidth", Boxes, |s, v, _| {
        s.layout.border.right = one(v, border_width)?;
        Ok(())
    }),
    property("borderBottomWidth", Boxes, |s, v, _| {
        s.layout.border.bottom = one(v, border_width)?;
        Ok(())
    }),
    property("borderLeftWidth", Boxes, |s, v, _| {
        s.layout.border.left = one(v, border_width)?;
        Ok(())
    }),
    property("borderTopColor", Boxes, |s, v, _| {
        s.border_colors[0] = value(v, |p| p.color())?;
        Ok(())
    }),
    property("borderRightColor", Boxes, |s, v, _| {
        s.border_colors[1] = value(v, |p| p.color())?;
        Ok(())
    }),
    property("borderBottomColor", Boxes, |s, v, _| {
        s.border_colors[2] = value(v, |p| p.color())?;
        Ok(())
    }),
    property("borderLeftColor", Boxes, |s, v, _| {
        s.border_colors[3] = value(v, |p| p.color())?;
        Ok(())
    }),
    property("borderRadius", Boxes, |s, v, _| {
        s.radii = match v {
            StyleValue::Number(n) => [[radius(px(*n))?; 2]; 4],
            StyleValue::Text(text) => parse(text, |p| {
                let x = four(p, corner)?;
                let y = if p.eat('/') { four(p, corner)? } else { x };
                Ok([0, 1, 2, 3].map(|i| [x[i], y[i]]))
            })?,
        };
        Ok(())
    }),
    property("borderTopLeftRadius", Boxes, |s, v, _| {
        s.radii[0] = pair(v, radius)?;
        Ok(())
    }),
    property("borderTopRightRadius", Boxes, |s, v, _| {
        s.radii[1] = pair(v, radius)?;
        Ok(())
    }),
    property("borderBottomRightRadius", Boxes, |s, v, _| {
        s.radii[2] = pair(v, radius)?;
        Ok(())
    }),
    property("borderBottomLeftRadius", Boxes, |s, v, _| {
        s.radii[3] = pair(v, radius)?;
        Ok(())
    }),
    property("boxShadow", Boxes, |s, v, caches| {
        s.shadows = caches.shadows.parse(&css_text(v), box_shadows)?;
        Ok(())
    }),
    property("opacity", Boxes, |s, v, _| {
        s.opacity = value(v, |p| p.number_or_percent())?.clamp(0.0, 1.0) as f32;
        Ok(())
    }),
    property("transform", Boxes, |s, v, caches| {
        s.transform = caches.transforms.parse(&css_text(v), transform_list)?;
        Ok(())
    }),
    property("transformOrigin", Boxes, |s, v, _| {
        s.transform_origin = value(v, |p| p.position())?;
        Ok(())
    }),
    property("filter", Boxes, |s, v, caches| {
        s.filters = caches.filters.parse(&css_text(v), filters)?;
        Ok(())
    }),
    property("mixBlendMode", Boxes, |s, v, _| {
        s.blend = keyword(
            v,
            &[
                ("normal", BlendMode::Normal),
                ("multiply", BlendMode::Multiply),
                ("screen", BlendMode::Screen),
                ("overlay", BlendMode::Overlay),
                ("darken", BlendMode::Darken),
                ("lighten", BlendMode::Lighten),
                ("color-dodge", BlendMode::ColorDodge),
                ("color-burn", BlendMode::ColorBurn),
                ("hard-light", BlendMode::HardLight),
                ("soft-light", BlendMode::SoftLight),
                ("difference", BlendMode::Difference),
                ("exclusion", BlendMode::Exclusion),
                ("hue", BlendMode::Hue),
                ("saturation", BlendMode::Saturation),
                ("color", BlendMode::Color),
                ("luminosity", BlendMode::Luminosity),
            ],
        )?;
        Ok(())
    }),
    property("overflow", Boxes, |s, v, _| {
        let overflow = keyword(
            v,
            &[
                ("visible", taffy::Overflow::Visible),
                ("hidden", taffy::Overflow::Hidden),
            ],
        )?;
        s.layout.overflow = taffy::Point {
            x: overflow,
            y: overflow,
        };
        Ok(())
    }),
    // Text
    property("textAlign", Paragraphs, |s, v, _| {
        s.text.align = keyword(
            v,
            &[
                ("left", TextAlign::Left),
                ("center", TextAlign::Center),
                ("right", TextAlign::Right),
                ("justify", TextAlign::Justify),
                ("start", TextAlign::Start),
                ("end", TextAlign::End),
            ],
        )?;
        Ok(())
    }),
    property("fontFamily", Characters, |s, v, _| {
        let family = css_text(v);
        if family.trim().is_empty() {
            return Err(ValueError::new("expected a font family, found the end"));
        }
        s.text.family = Arc::from(family.trim());
        Ok(())
    }),
    property("fontSize", Characters, |s, v, _| {
        let size = match v {
            StyleValue::Number(n) => *n as f32,
            StyleValue::Text(text) => parse(text, |p| p.px())?,
        };
        if size < 0.0 {
            return Err(ValueError::new("a size can't be negative"));
        }
        s.text.size = size;
        Ok(())
    }),
    property("fontWeight", Characters, |s, v, _| {
        s.text.weight = value(v, |p| {
            if p.eat_keyword("normal") {
                return Ok(400.0);
            }
            if p.eat_keyword("bold") {
                return Ok(700.0);
            }
            let weight = p.number()?;
            if (1.0..=1000.0).contains(&weight) {
                Ok(weight as f32)
            } else {
                Err(ValueError::new("a font weight must be from 1 to 1000"))
            }
        })?;
        Ok(())
    }),
    property("fontStyle", Characters, |s, v, _| {
        s.text.slant = keyword(
            v,
            &[("normal", FontSlant::Normal), ("italic", FontSlant::Italic)],
        )?;
        Ok(())
    }),
    property("color", Characters, |s, v, _| {
        s.text.color = value(v, |p| p.color())?;
        Ok(())
    }),
    property("letterSpacing", Characters, |s, v, _| {
        s.text.letter_spacing = match v {
            StyleValue::Number(n) => *n as f32,
            StyleValue::Text(text) => parse(text, |p| {
                if p.eat_keyword("normal") {
                    Ok(0.0)
                } else {
                    p.px()
                }
            })?,
        };
        Ok(())
    }),
    property("lineHeight", Characters, |s, v, _| {
        let line_height = value(v, |p| {
            if p.eat_keyword("normal") {
                return Ok(LineHeight::Normal);
            }
            // A plain number is a multiple of the font size, not pixels.
            if let Ok(factor) = p.number() {
                return Ok(LineHeight::Factor(factor as f32));
            }
            p.px().map(LineHeight::Px)
        })?;
        if let LineHeight::Factor(n) | LineHeight::Px(n) = line_height
            && n < 0.0
        {
            return Err(ValueError::new("a line height can't be negative"));
        }
        s.text.line_height = line_height;
        Ok(())
    }),
    property("whiteSpace", Characters, |s, v, _| {
        s.text.white_space = keyword(
            v,
            &[
                ("normal", WhiteSpace::Normal),
                ("nowrap", WhiteSpace::NoWrap),
                ("pre", WhiteSpace::Pre),
            ],
        )?;
        Ok(())
    }),
];

const DISTRIBUTIONS: &[(&str, taffy::AlignContent)] = &[
    ("flex-start", taffy::AlignContent::FLEX_START),
    ("flex-end", taffy::AlignContent::FLEX_END),
    ("start", taffy::AlignContent::START),
    ("end", taffy::AlignContent::END),
    ("center", taffy::AlignContent::CENTER),
    ("stretch", taffy::AlignContent::STRETCH),
    ("space-between", taffy::AlignContent::SPACE_BETWEEN),
    ("space-around", taffy::AlignContent::SPACE_AROUND),
    ("space-evenly", taffy::AlignContent::SPACE_EVENLY),
];

/// The value as CSS text; a number is written out.
fn css_text(value: &StyleValue) -> std::borrow::Cow<'_, str> {
    match value {
        StyleValue::Number(n) => n.to_string().into(),
        StyleValue::Text(text) => text.as_str().into(),
    }
}

/// Parses a value in which a plain number isn't a length.
fn value<T>(
    value: &StyleValue,
    parser: impl FnOnce(&mut Parser<'_>) -> Result<T, ValueError>,
) -> Result<T, ValueError> {
    parse(&css_text(value), parser)
}

fn keyword<T: Copy>(v: &StyleValue, keywords: &[(&str, T)]) -> Result<T, ValueError> {
    value(v, |p| p.keyword(keywords))
}

/// A length, or `None` for `auto`.
type LengthOrAuto = Option<Length>;

fn px(number: f64) -> LengthOrAuto {
    Some(Length::Px(number as f32))
}

fn read(p: &mut Parser<'_>) -> Result<LengthOrAuto, ValueError> {
    if p.eat_keyword("auto") {
        Ok(None)
    } else {
        p.length().map(Some)
    }
}

/// A single length; `convert` turns it into the type the style needs.
fn one<T>(
    v: &StyleValue,
    convert: impl Fn(LengthOrAuto) -> Result<T, ValueError>,
) -> Result<T, ValueError> {
    match v {
        StyleValue::Number(n) => convert(px(*n)),
        StyleValue::Text(text) => convert(parse(text, read)?),
    }
}

/// One or two lengths; one counts for both.
fn pair<T: Copy>(
    v: &StyleValue,
    convert: impl Fn(LengthOrAuto) -> Result<T, ValueError>,
) -> Result<[T; 2], ValueError> {
    match v {
        StyleValue::Number(n) => convert(px(*n)).map(|value| [value; 2]),
        StyleValue::Text(text) => parse(text, |p| {
            let first = convert(read(p)?)?;
            let second = if p.is_at_end() {
                first
            } else {
                convert(read(p)?)?
            };
            Ok([first, second])
        }),
    }
}

/// One to four lengths, for the top, right, bottom and left side.
fn sides<T: Copy>(
    v: &StyleValue,
    convert: impl Fn(LengthOrAuto) -> Result<T, ValueError>,
) -> Result<[T; 4], ValueError> {
    match v {
        StyleValue::Number(n) => convert(px(*n)).map(|value| [value; 4]),
        StyleValue::Text(text) => parse(text, |p| four(p, |p| convert(read(p)?))),
    }
}

/// One to four values. Missing ones copy the opposite side, as in CSS.
fn four<'a, T: Copy>(
    p: &mut Parser<'a>,
    value: impl Fn(&mut Parser<'a>) -> Result<T, ValueError>,
) -> Result<[T; 4], ValueError> {
    let mut values = vec![value(p)?];
    while values.len() < 4 && !p.is_at_end() && !p.is_at('/') {
        values.push(value(p)?);
    }
    let top = values[0];
    let right = values.get(1).copied().unwrap_or(top);
    let bottom = values.get(2).copied().unwrap_or(top);
    let left = values.get(3).copied().unwrap_or(right);
    Ok([top, right, bottom, left])
}

fn rect<T>([top, right, bottom, left]: [T; 4]) -> taffy::Rect<T> {
    taffy::Rect {
        left,
        right,
        top,
        bottom,
    }
}

fn is_negative(length: Length) -> bool {
    matches!(length, Length::Px(n) | Length::Percent(n) if n < 0.0)
}

fn length_or_auto(length: LengthOrAuto) -> Result<LengthPercentageAuto, ValueError> {
    Ok(match length {
        None => auto(),
        Some(Length::Px(px)) => LengthPercentageAuto::length(px),
        Some(Length::Percent(fraction)) => LengthPercentageAuto::percent(fraction),
    })
}

/// A length that is neither negative nor `auto`.
fn size(length: LengthOrAuto) -> Result<LengthPercentage, ValueError> {
    match length {
        None => Err(ValueError::new("auto isn't possible here")),
        Some(length) if is_negative(length) => Err(ValueError::new("a size can't be negative")),
        Some(Length::Px(px)) => Ok(LengthPercentage::length(px)),
        Some(Length::Percent(fraction)) => Ok(LengthPercentage::percent(fraction)),
    }
}

fn dimension(length: LengthOrAuto) -> Result<Dimension, ValueError> {
    match length {
        None => Ok(auto()),
        Some(length) if is_negative(length) => Err(ValueError::new("a size can't be negative")),
        Some(Length::Px(px)) => Ok(Dimension::length(px)),
        Some(Length::Percent(fraction)) => Ok(Dimension::percent(fraction)),
    }
}

/// A minimum or maximum size; `auto` means no limit.
fn limit(length: LengthOrAuto) -> Result<LengthPercentageAuto, ValueError> {
    if length.is_some_and(is_negative) {
        return Err(ValueError::new("a size can't be negative"));
    }
    length_or_auto(length)
}

fn border_width(length: LengthOrAuto) -> Result<LengthPercentage, ValueError> {
    match length {
        Some(Length::Percent(_)) => Err(ValueError::new("a border width can't be a percentage")),
        length => size(length),
    }
}

fn radius(length: LengthOrAuto) -> Result<Length, ValueError> {
    match length {
        Some(length) if !is_negative(length) => Ok(length),
        _ => Err(ValueError::new("a radius must be 0 or more")),
    }
}

fn corner(p: &mut Parser<'_>) -> Result<Length, ValueError> {
    let length = p.length()?;
    radius(Some(length))
}

/// `none`, or a width, `solid` and a colour, in any order.
fn border(p: &mut Parser<'_>) -> Result<(LengthPercentage, Color), ValueError> {
    if p.eat_keyword("none") {
        return Ok((LengthPercentage::length(0.0), Color::BLACK));
    }
    let mut width = None;
    let mut color = None;
    let mut solid = false;
    while !p.is_at_end() || (width.is_none() && color.is_none() && !solid) {
        if width.is_none() && p.is_at_number() {
            width = Some(p.px()?);
        } else if !solid && p.eat_keyword("solid") {
            solid = true;
        } else if color.is_none()
            && let Some(found) = p.eat_color()
        {
            color = Some(found);
        } else {
            return Err(p.expected("a border such as 2px solid red"));
        }
    }
    // CSS draws 3 pixels when a border has no width.
    let width = border_width(Some(Length::Px(width.unwrap_or(3.0))))?;
    Ok((width, color.unwrap_or(Color::BLACK)))
}

fn flex_factor(p: &mut Parser<'_>) -> Result<f32, ValueError> {
    let factor = p.number()?;
    if factor < 0.0 {
        return Err(ValueError::new("a flex factor can't be negative"));
    }
    Ok(factor as f32)
}

/// `none`, `auto`, or grow, shrink and basis, with the defaults CSS gives them.
fn flex(p: &mut Parser<'_>) -> Result<(f32, f32, Dimension), ValueError> {
    if p.eat_keyword("none") {
        return Ok((0.0, 0.0, auto()));
    }
    let grow = flex_factor(p).ok();
    let shrink = grow.and_then(|_| flex_factor(p).ok());
    let basis = if p.is_at_end() && grow.is_some() {
        Dimension::length(0.0)
    } else {
        dimension(read(p)?)?
    };
    Ok((grow.unwrap_or(1.0), shrink.unwrap_or(1.0), basis))
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-scene`
Expected: 33 tests pass.

- [ ] **Step 5: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml Cargo.lock crates/oxmotion-scene
git commit -m "feat(scene): resolve styles from a table of supported properties"
```

---

### Task 5: Fonts and text

`FontLibrary` holds the fonts and checks `fontFamily`. `TextEngine` shapes each `<Text>` once; the resulting `Paragraph` can be broken into lines again for every width that layout tries.

**Files:**
- Create: `tests/fonts/Quicksand.ttf`, `tests/fonts/OFL.txt`, `crates/oxmotion-scene/src/error.rs`, `src/fonts.rs`, `src/text.rs`, `src/testing.rs`
- Modify: `Cargo.toml`, `crates/oxmotion-scene/Cargo.toml`, `crates/oxmotion-scene/src/lib.rs`

**Interfaces:**
- Consumes: `Style`, `TextStyle`, `StyleResolver` (Task 4); `FontRegistration`, `FontData`, `GlyphRun` (Task 1).
- Produces:
  - Public: `FontLibrary::without_system_fonts()`, `FontLibrary::with_system_fonts()`, `register(&mut self, font: &FontRegistration, bytes: Vec<u8>) -> Result<(), SceneError>`. It is `Clone`, and clones share the font bytes.
  - Public: `SceneError::{InvalidTree(TreeError), FontNotFound { family, available, source_location }, InvalidFontFamily { list, source_location }, InvalidFont { family, src, source_location }}`
  - In the crate: `TextEngine::new(fonts)`, `paragraphs(&mut self, tree, styles) -> Result<Vec<Option<Paragraph>>, SceneError>` with one entry per node
  - In the crate: `Paragraph::measure(known: taffy::Size<Option<f32>>, available: taffy::Size<AvailableSpace>) -> taffy::Size<f32>`, `first_baseline() -> Option<f32>`, `break_lines(width: f32)`, `glyph_runs(origin: Point) -> (Vec<GlyphRun>, String)`, where the string holds the characters without a glyph
  - For tests: `testing::{test_fonts, test_font, test_font_bytes, tree, styles}`

- [ ] **Step 1: Get the test font**

Quicksand is a variable font (weights 300 to 700) under the SIL Open Font License. The commit is pinned so the snapshots stay valid.

```bash
mkdir -p tests/fonts
BASE=https://raw.githubusercontent.com/google/fonts/ba5b6e57f9ba58c967fbe54dafb5eaa12fcc77c9/ofl/quicksand
curl -fL -o tests/fonts/Quicksand.ttf "$BASE/Quicksand%5Bwght%5D.ttf"
curl -fL -o tests/fonts/OFL.txt "$BASE/OFL.txt"
sha256sum tests/fonts/*
```

Expected:

```text
14d28541780d90f6577bb7abcc6f005bf6969614294e75c82abb8758a696ad46  tests/fonts/OFL.txt
39c9b64223561f56aaff6062a6f04063c4fc86809ad6768722c06614d977e1cc  tests/fonts/Quicksand.ttf
```

- [ ] **Step 2: Write the failing tests**

`Cargo.toml`:

```diff
@@ -22,4 +22,5 @@ color = "0.3.3"
 # Layout, text and drawing. All of them still change their APIs between minor versions.
 taffy = { version = "=0.17.0", default-features = false, features = ["std", "taffy_tree", "flexbox"] }
+parley = "=0.14.0"
 serde = { version = "1", features = ["derive"] }
 serde_json = "1"
```

`crates/oxmotion-scene/Cargo.toml`:

```diff
@@ -11,7 +11,11 @@ repository.workspace = true
 oxmotion-core.workspace = true
 color.workspace = true
+parley.workspace = true
 taffy.workspace = true
 thiserror.workspace = true
 
+[dev-dependencies]
+serde_json.workspace = true
+
 [lints]
 workspace = true
```

Replace the whole of `crates/oxmotion-scene/src/lib.rs` with:

`crates/oxmotion-scene/src/lib.rs`:

```rust
//! Turns an element tree into a display list: CSS values, flexbox layout and text.
//! It draws nothing and reads no files.

// Most of the crate has no users until the display list is built.
#![allow(dead_code)]

mod css;
mod error;
mod fonts;
mod style;
#[cfg(test)]
mod testing;
mod text;

pub use error::SceneError;
pub use fonts::FontLibrary;
```

`crates/oxmotion-scene/src/testing.rs`:

```rust
//! Helpers shared by this crate's unit tests.

use oxmotion_core::{ElementTree, FontRegistration, FrameOutput};

use crate::FontLibrary;
use crate::style::{Style, StyleResolver};

/// The repository's test font under the name "Test", without any system fonts.
pub(crate) fn test_fonts() -> FontLibrary {
    let mut fonts = FontLibrary::without_system_fonts();
    fonts
        .register(&test_font("Test"), test_font_bytes())
        .unwrap();
    fonts
}

pub(crate) fn test_font(family: &str) -> FontRegistration {
    FontRegistration {
        family: family.into(),
        src: "fonts/Quicksand.ttf".into(),
        weight: None,
        style: None,
        source: None,
    }
}

pub(crate) fn test_font_bytes() -> Vec<u8> {
    include_bytes!("../../../tests/fonts/Quicksand.ttf").to_vec()
}

/// A tree from the JSON node array JS would produce.
pub(crate) fn tree(nodes: &str) -> ElementTree {
    let output: FrameOutput = serde_json::from_str(&format!("{{\"nodes\":{nodes}}}")).unwrap();
    output.tree.validate().unwrap();
    output.tree
}

/// The styles of every node. Panics if any of them causes a warning.
pub(crate) fn styles(tree: &ElementTree) -> Vec<Style> {
    let mut warnings = Vec::new();
    let styles = StyleResolver::default().resolve_tree(tree, &mut warnings);
    assert_eq!(warnings, []);
    styles
}
```

`crates/oxmotion-scene/src/error.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn not_found(available: &[&str]) -> String {
        SceneError::FontNotFound {
            family: "Intre".into(),
            available: available.iter().map(|s| (*s).to_string()).collect(),
            source_location: Some(SourceLocation {
                file: "src/Intro.tsx".into(),
                line: 12,
                column: 7,
            }),
        }
        .to_string()
    }

    #[test]
    fn missing_fonts_list_what_is_available() {
        assert_eq!(
            not_found(&["Inter", "Arial"]),
            "src/Intro.tsx:12:7: there is no font family \"Intre\"; available: Inter, Arial"
        );
        assert_eq!(
            not_found(&[]),
            "src/Intro.tsx:12:7: there is no font family \"Intre\"; no fonts are available, so load one with loadFont()"
        );
        assert!(not_found(&["A"; 32]).ends_with("A, A and 2 more"));
    }
}
```

`crates/oxmotion-scene/src/fonts.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{test_font, test_font_bytes, test_fonts};

    fn check(list: &str) -> Result<(), String> {
        let mut fonts = test_fonts();
        fonts
            .register(&test_font("Other Font"), test_font_bytes())
            .unwrap();
        fonts.check(list, None).map_err(|e| e.to_string())
    }

    #[test]
    fn families_use_the_registered_name() {
        assert_eq!(check("Test"), Ok(()));
        assert_eq!(check("test, 'Other Font'"), Ok(()));
        assert_eq!(check("Other Font"), Ok(()));
        // The name inside the file doesn't count.
        assert_eq!(
            check("Quicksand"),
            Err("there is no font family \"Quicksand\"; available: Test, Other Font".into())
        );
    }

    #[test]
    fn every_family_in_a_list_must_exist() {
        assert_eq!(
            check("Test, Missing"),
            Err("there is no font family \"Missing\"; available: Test, Other Font".into())
        );
        assert_eq!(
            check("sans-serif"),
            Err("there is no font family \"sans-serif\"; available: Test, Other Font".into())
        );
        assert_eq!(
            check("Test,,"),
            Err("\"Test,,\" isn't a valid fontFamily; write names like \"Inter\" or \"Inter, sans-serif\"".into())
        );
    }

    #[test]
    fn files_that_are_not_fonts_are_errors() {
        let error = FontLibrary::without_system_fonts()
            .register(&test_font("Test"), b"wOF2 not a font".to_vec())
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "can't load the font \"Test\": fonts/Quicksand.ttf isn't a TrueType or OpenType font (WOFF and WOFF2 files aren't supported)"
        );
    }
}
```

`crates/oxmotion-scene/src/text.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{styles, test_fonts, tree};
    use taffy::prelude::{TaffyMaxContent, TaffyMinContent};

    /// The paragraph of a `<Text>` given as the JSON nodes JS would produce.
    fn paragraph(nodes: &str) -> Result<Paragraph, SceneError> {
        let tree = tree(nodes);
        TextEngine::new(test_fonts()).paragraph(&tree, 0, &styles(&tree))
    }

    /// A `<Text>` with `style` (JSON) around one string.
    fn simple(style: &str, text: &str) -> Paragraph {
        paragraph(&format!(
            r#"[{{"kind":"Text","parent":null,"style":{style}}},{{"kind":"Run","parent":0,"text":{text:?}}}]"#
        ))
        .unwrap()
    }

    /// The text of each line, after breaking at `width`.
    fn lines(paragraph: &mut Paragraph, width: f32) -> Vec<String> {
        paragraph.break_lines(width);
        paragraph
            .layout
            .lines()
            .map(|line| paragraph.text[line.text_range()].trim_end().to_string())
            .collect()
    }

    fn runs(paragraph: &mut Paragraph, width: f32) -> Vec<String> {
        paragraph.break_lines(width);
        let (runs, _) = paragraph.glyph_runs(Point::new(0.0, 0.0));
        runs.iter().map(ToString::to_string).collect()
    }

    const FREE: Size<Option<f32>> = Size {
        width: None,
        height: None,
    };

    #[test]
    fn text_measured_without_a_limit_fits_on_one_line_in_that_width() {
        let mut p = simple(r#"{"fontFamily":"Test","fontSize":33}"#, "one two three");
        let size = p.measure(FREE, Size::MAX_CONTENT);
        assert_eq!(lines(&mut p, size.width), ["one two three"]);
        assert_eq!(lines(&mut p, size.width - 1.0), ["one two", "three"]);
        let narrow = p.measure(FREE, Size::MIN_CONTENT);
        assert_eq!(lines(&mut p, narrow.width), ["one", "two", "three"]);
        assert_eq!(narrow.height, 3.0 * size.height);
    }

    #[test]
    fn white_space_controls_collapsing_and_wrapping() {
        let p = |white_space: &str| {
            let style = format!(r#"{{"fontFamily":"Test","whiteSpace":"{white_space}"}}"#);
            lines(&mut simple(&style, "a  b\nc"), 1.0)
        };
        assert_eq!(p("normal"), ["a", "b", "c"]);
        assert_eq!(p("nowrap"), ["a b c"]);
        assert_eq!(p("pre"), ["a  b", "c"]);
    }

    #[test]
    fn line_height_sets_the_distance_between_lines() {
        let height = |style: &str| {
            simple(
                &format!(r#"{{"fontFamily":"Test","fontSize":20{style}}}"#),
                "x",
            )
            .measure(FREE, Size::MAX_CONTENT)
            .height
        };
        assert_eq!(height(r#","lineHeight":1.5"#), 30.0);
        assert_eq!(height(r#","lineHeight":"44px""#), 44.0);
        // Quicksand asks for 1.25 times the font size.
        assert_eq!(height(""), 25.0);
    }

    #[test]
    fn spans_split_the_text_into_runs() {
        let mut p = paragraph(
            r##"[
                {"kind":"Text","parent":null,"style":{"fontFamily":"Test","fontSize":20}},
                {"kind":"Run","parent":0,"text":"one "},
                {"kind":"Span","parent":0,"style":{"color":"red"}},
                {"kind":"Run","parent":2,"text":"two "},
                {"kind":"Span","parent":2,"style":{"fontSize":40}},
                {"kind":"Run","parent":4,"text":"three"},
                {"kind":"Run","parent":0,"text":" four"}
            ]"##,
        )
        .unwrap();
        let runs: Vec<String> = runs(&mut p, 1000.0)
            .iter()
            .map(|run| {
                let (text, rest) = run[6..].split_once("\"  ").unwrap();
                format!("{text}|{}", &rest[rest.find("size").unwrap()..])
            })
            .collect();
        assert_eq!(
            runs,
            [
                "one |size=20  #000000",
                "two |size=20  #ff0000",
                "three|size=40  #ff0000",
                " four|size=20  #000000",
            ]
        );
    }

    #[test]
    fn alignment_moves_lines_inside_the_box() {
        let first_x = |align: &str| {
            let style = format!(r#"{{"fontFamily":"Test","textAlign":"{align}"}}"#);
            let mut p = simple(&style, "x");
            p.break_lines(100.0);
            p.glyph_runs(Point::new(10.0, 0.0)).0[0].glyphs[0].x
        };
        let width = simple(r#"{"fontFamily":"Test"}"#, "x")
            .layout
            .calculate_content_widths()
            .max;
        assert_eq!(first_x("left"), 10.0);
        assert!((first_x("right") - (110.0 - width)).abs() < 0.01);
        assert!((first_x("center") - (110.0 + 10.0 - width) / 2.0).abs() < 0.01);
    }

    #[test]
    fn weights_come_from_the_variable_font_and_italics_are_synthesised() {
        let run = |style: &str| {
            let mut p = simple(style, "x");
            p.break_lines(100.0);
            p.glyph_runs(Point::default()).0.remove(0)
        };
        let regular = run(r#"{"fontFamily":"Test"}"#);
        let bold = run(r#"{"fontFamily":"Test","fontWeight":700}"#);
        assert_ne!(regular.variations, bold.variations);
        assert!(!bold.synthetic_bold);
        assert_eq!(regular.synthetic_slant, None);
        let italic = run(r#"{"fontFamily":"Test","fontStyle":"italic"}"#);
        assert!(italic.synthetic_slant.is_some_and(|degrees| degrees > 0.0));
    }

    #[test]
    fn characters_without_a_glyph_are_reported() {
        let mut p = simple(r#"{"fontFamily":"Test"}"#, "a漢b字");
        p.break_lines(1000.0);
        assert_eq!(p.glyph_runs(Point::default()).1, "漢字");
    }

    #[test]
    fn an_unknown_family_names_the_element() {
        let error = paragraph(
            r#"[
                {"kind":"Text","parent":null,"style":{"fontFamily":"Test"}},
                {"kind":"Span","parent":0,"style":{"fontFamily":"Tset"},
                 "source":{"file":"src/A.tsx","line":4,"column":9}},
                {"kind":"Run","parent":1,"text":"x"}
            ]"#,
        )
        .err()
        .unwrap();
        assert_eq!(
            error.to_string(),
            "src/A.tsx:4:9: there is no font family \"Tset\"; available: Test"
        );
    }

    #[test]
    fn empty_and_invisible_text_draws_nothing() {
        assert_eq!(
            runs(&mut simple(r#"{"fontFamily":"Test"}"#, " "), 100.0),
            [""; 0]
        );
        assert_eq!(
            runs(
                &mut simple(r#"{"fontFamily":"Test","fontSize":0}"#, "x"),
                100.0
            )
            .len(),
            1
        );
        assert_eq!(
            runs(
                &mut simple(r#"{"fontFamily":"Test","color":"transparent"}"#, "x"),
                100.0
            ),
            [""; 0]
        );
    }
}
```

- [ ] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-scene`
Expected: it doesn't compile: `unresolved import 'error::SceneError'` and `'fonts::FontLibrary'`.

- [ ] **Step 4: Implement fonts and text**

Above the tests in each file:

`crates/oxmotion-scene/src/error.rs`, above the tests:

```rust
use oxmotion_core::{SourceLocation, TreeError};

/// Why a frame can't be laid out. Problems that only change how a frame looks are
/// warnings instead.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SceneError {
    #[error("invalid element tree: {0}")]
    InvalidTree(#[from] TreeError),

    #[error(
        "{}there is no font family \"{family}\"; {}",
        prefix(source_location.as_ref()),
        list_families(available)
    )]
    FontNotFound {
        family: String,
        /// Fonts from `loadFont()` first, then the installed ones.
        available: Vec<String>,
        source_location: Option<SourceLocation>,
    },

    #[error(
        "{}\"{list}\" isn't a valid fontFamily; write names like \"Inter\" or \"Inter, sans-serif\"",
        prefix(source_location.as_ref())
    )]
    InvalidFontFamily {
        list: String,
        source_location: Option<SourceLocation>,
    },

    #[error(
        "{}can't load the font \"{family}\": {src} isn't a TrueType or OpenType font (WOFF and WOFF2 files aren't supported)",
        prefix(source_location.as_ref())
    )]
    InvalidFont {
        family: String,
        src: String,
        source_location: Option<SourceLocation>,
    },
}

/// `src/Intro.tsx:12:7: `, or nothing when the location is unknown.
fn prefix(location: Option<&SourceLocation>) -> String {
    location.map(|l| format!("{l}: ")).unwrap_or_default()
}

/// How many families an error lists. A desktop can have hundreds installed.
const MAX_LISTED: usize = 30;

fn list_families(available: &[String]) -> String {
    if available.is_empty() {
        return "no fonts are available, so load one with loadFont()".to_string();
    }
    let shown = available.len().min(MAX_LISTED);
    let mut list = format!("available: {}", available[..shown].join(", "));
    if available.len() > shown {
        list.push_str(&format!(" and {} more", available.len() - shown));
    }
    list
}
```

`crates/oxmotion-scene/src/fonts.rs`, above the tests:

```rust
use oxmotion_core::{FontRegistration, FontSlant, SourceLocation};
use parley::fontique::{Blob, Collection, CollectionOptions, FontInfoOverride, SourceCache};
use parley::{FontContext, FontFamilyName, FontStyle, FontWeight};

use crate::SceneError;

/// The fonts a project can use: files registered with `loadFont()` and, if wanted, the
/// fonts installed on this machine. Clones share the font files' bytes, so each render
/// thread can have its own.
#[derive(Clone)]
pub struct FontLibrary {
    pub(crate) context: FontContext,
    /// Names from `loadFont()`, in call order.
    loaded: Vec<String>,
}

impl FontLibrary {
    /// Only fonts added with `register`. Tests use this, so their output doesn't depend
    /// on the machine.
    pub fn without_system_fonts() -> Self {
        Self::new(false)
    }

    /// Installed fonts, and the ones added with `register`.
    pub fn with_system_fonts() -> Self {
        Self::new(true)
    }

    fn new(system_fonts: bool) -> Self {
        FontLibrary {
            context: FontContext {
                collection: Collection::new(CollectionOptions {
                    shared: false,
                    system_fonts,
                }),
                source_cache: SourceCache::new_shared(),
            },
            loaded: Vec::new(),
        }
    }

    /// Adds a font file under the family name the user chose. `bytes` is the content of
    /// `font.src`.
    pub fn register(&mut self, font: &FontRegistration, bytes: Vec<u8>) -> Result<(), SceneError> {
        let overrides = FontInfoOverride {
            family_name: Some(&font.family),
            weight: font.weight.map(FontWeight::new),
            style: font.style.map(font_style),
            ..FontInfoOverride::default()
        };
        let added = self
            .context
            .collection
            .register_fonts(Blob::from(bytes), Some(overrides));
        if added.is_empty() {
            return Err(SceneError::InvalidFont {
                family: font.family.clone(),
                src: font.src.clone(),
                source_location: font.source.clone(),
            });
        }
        if !self.loaded.contains(&font.family) {
            self.loaded.push(font.family.clone());
        }
        Ok(())
    }

    /// Checks a `fontFamily` list. Every family in it must exist, even the ones after
    /// the first: falling back silently would make the video look different on a
    /// machine with other fonts.
    pub(crate) fn check(
        &mut self,
        list: &str,
        source: Option<&SourceLocation>,
    ) -> Result<(), SceneError> {
        let names: Result<Vec<_>, _> = FontFamilyName::parse_css_list(list).collect();
        let names = names
            .ok()
            .filter(|names| !names.is_empty())
            .ok_or_else(|| SceneError::InvalidFontFamily {
                list: list.to_string(),
                source_location: source.cloned(),
            })?;
        for name in names {
            let (found, family) = match &name {
                FontFamilyName::Named(family) => (
                    self.context.collection.family_id(family).is_some(),
                    family.to_string(),
                ),
                FontFamilyName::Generic(generic) => {
                    let mut families = self.context.collection.generic_families(*generic);
                    (families.next().is_some(), generic.to_string())
                }
            };
            if !found {
                return Err(SceneError::FontNotFound {
                    family,
                    available: self.available(),
                    source_location: source.cloned(),
                });
            }
        }
        Ok(())
    }

    fn available(&mut self) -> Vec<String> {
        let mut installed: Vec<String> = self
            .context
            .collection
            .family_names()
            .map(str::to_string)
            .filter(|name| !self.loaded.iter().any(|l| l.eq_ignore_ascii_case(name)))
            .collect();
        installed.sort_unstable();
        installed.dedup();
        let mut names = self.loaded.clone();
        names.extend(installed);
        names
    }
}

pub(crate) fn font_style(slant: FontSlant) -> FontStyle {
    match slant {
        FontSlant::Normal => FontStyle::Normal,
        FontSlant::Italic => FontStyle::Italic,
    }
}
```

`crates/oxmotion-scene/src/text.rs`, above the tests:

```rust
use std::collections::HashSet;
use std::sync::Arc;

use oxmotion_core::{Color, ElementKind, ElementTree, FontData, Glyph, GlyphRun, Point};
use parley::{
    Alignment, AlignmentOptions, FontFamily, FontWeight, LayoutContext, PositionedLayoutItem,
    TextWrapMode, WhiteSpaceCollapse,
};
use taffy::{AvailableSpace, Size};

use crate::fonts::font_style;
use crate::style::{LineHeight, Style, TextAlign, TextStyle, WhiteSpace};
use crate::{FontLibrary, SceneError};

/// What parley carries along with each piece of text.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TextBrush(Color);

impl Default for TextBrush {
    fn default() -> Self {
        TextBrush(Color::BLACK)
    }
}

/// Shapes `<Text>` elements.
pub(crate) struct TextEngine {
    fonts: FontLibrary,
    layouts: LayoutContext<TextBrush>,
    /// `fontFamily` lists that were already found to be fine.
    checked: HashSet<Arc<str>>,
}

/// The shaped text of one `<Text>`. It can be broken into lines again for each width
/// layout tries.
pub(crate) struct Paragraph {
    layout: parley::Layout<TextBrush>,
    /// The text after white space was collapsed; glyph positions refer to it.
    text: String,
}

impl TextEngine {
    pub(crate) fn new(fonts: FontLibrary) -> Self {
        TextEngine {
            fonts,
            layouts: LayoutContext::new(),
            checked: HashSet::new(),
        }
    }

    /// Shapes every `<Text>` of the tree. `styles` and the result have one entry per node.
    pub(crate) fn paragraphs(
        &mut self,
        tree: &ElementTree,
        styles: &[Style],
    ) -> Result<Vec<Option<Paragraph>>, SceneError> {
        (0..tree.nodes.len())
            .map(|index| {
                (tree.nodes[index].kind == ElementKind::Text)
                    .then(|| self.paragraph(tree, index, styles))
                    .transpose()
            })
            .collect()
    }

    /// Shapes the `<Text>` at `index`.
    fn paragraph(
        &mut self,
        tree: &ElementTree,
        index: usize,
        styles: &[Style],
    ) -> Result<Paragraph, SceneError> {
        // The nodes are in pre-order, so the element's content follows it directly.
        let end = tree.nodes[index + 1..]
            .iter()
            .position(|node| node.parent.is_none_or(|parent| (parent as usize) < index))
            .map_or(tree.nodes.len(), |length| index + 1 + length);
        let elements = || tree.nodes.iter().zip(styles).enumerate().take(end);
        for (_, (node, style)) in elements().skip(index) {
            let family = &style.text.family;
            if node.text.is_none() && !self.checked.contains(family) {
                self.fonts.check(family, node.source.as_ref())?;
                self.checked.insert(family.clone());
            }
        }

        let root = &styles[index].text;
        let mut builder =
            self.layouts
                .tree_builder(&mut self.fonts.context, 1.0, true, &parley_style(root));
        let mut open = vec![index];
        for (i, (node, style)) in elements().skip(index + 1) {
            while open.last().copied() != node.parent.map(|p| p as usize) {
                open.pop();
                builder.pop_style_span();
            }
            if let Some(text) = &node.text {
                builder.push_text(text);
            } else {
                builder.push_style_span(parley_style(&style.text));
                open.push(i);
            }
        }
        let (mut layout, text) = builder.build();
        let alignment = match root.align {
            TextAlign::Start => Alignment::Start,
            TextAlign::End => Alignment::End,
            TextAlign::Left => Alignment::Left,
            TextAlign::Center => Alignment::Center,
            TextAlign::Right => Alignment::Right,
            TextAlign::Justify => Alignment::Justify,
        };
        layout.set_alignment(alignment, AlignmentOptions::default());
        Ok(Paragraph { layout, text })
    }
}

fn parley_style(style: &TextStyle) -> parley::TextStyle<'_, 'static, TextBrush> {
    parley::TextStyle {
        font_family: FontFamily::Source((&*style.family).into()),
        font_size: style.size,
        font_weight: FontWeight::new(style.weight),
        font_style: font_style(style.slant),
        brush: TextBrush(style.color),
        line_height: match style.line_height {
            LineHeight::Normal => parley::LineHeight::NORMAL,
            LineHeight::Factor(factor) => parley::LineHeight::FontSizeRelative(factor),
            LineHeight::Px(px) => parley::LineHeight::Absolute(px),
        },
        letter_spacing: style.letter_spacing,
        text_wrap_mode: match style.white_space {
            WhiteSpace::Normal => TextWrapMode::Wrap,
            WhiteSpace::NoWrap | WhiteSpace::Pre => TextWrapMode::NoWrap,
        },
        white_space_collapse: match style.white_space {
            WhiteSpace::Normal | WhiteSpace::NoWrap => WhiteSpaceCollapse::Collapse,
            WhiteSpace::Pre => WhiteSpaceCollapse::Preserve,
        },
        ..parley::TextStyle::default()
    }
}

impl Paragraph {
    /// The size of the text for the constraints layout tries.
    pub(crate) fn measure(
        &mut self,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
    ) -> Size<f32> {
        let width = known.width.or(match available.width {
            AvailableSpace::Definite(width) => Some(width),
            AvailableSpace::MinContent => Some(self.layout.calculate_content_widths().min),
            AvailableSpace::MaxContent => None,
        });
        self.layout.break_all_lines(width);
        Size {
            // Layout adds and subtracts paddings from this width. Rounding it up (to
            // 1/64 pixel, like browsers) keeps float errors from wrapping the last word.
            width: ((self.layout.width() + 0.001) * 64.0).ceil() / 64.0,
            height: self.layout.height(),
        }
    }

    pub(crate) fn first_baseline(&self) -> Option<f32> {
        self.layout.first_baseline()
    }

    /// Breaks and aligns the lines for the final width of the text box.
    pub(crate) fn break_lines(&mut self, width: f32) {
        self.layout.break_all_lines(Some(width));
    }

    /// The glyphs to draw when the text box starts at `origin`, and the characters no
    /// font has a glyph for.
    pub(crate) fn glyph_runs(&self, origin: Point) -> (Vec<GlyphRun>, String) {
        let mut runs = Vec::new();
        let mut missing = String::new();
        for line in self.layout.lines() {
            // A parley run can hold several glyph runs that differ in colour. Walking the
            // run's clusters alongside them finds the text of each glyph run.
            let mut run_index = None;
            let mut clusters = Vec::new();
            let mut next = 0;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let run = glyph_run.run();
                if run_index != Some(run.index()) {
                    run_index = Some(run.index());
                    clusters = run.visual_clusters().collect();
                    next = 0;
                }
                let glyphs: Vec<Glyph> = glyph_run
                    .positioned_glyphs()
                    .map(|g| Glyph {
                        id: g.id,
                        x: g.x + origin.x as f32,
                        y: g.y + origin.y as f32,
                    })
                    .collect();
                let mut start = usize::MAX;
                let mut end = 0;
                let mut covered = 0;
                while let Some(cluster) = clusters.get(next) {
                    let count = cluster.glyphs().count();
                    // The rest of a ligature has no glyphs of its own.
                    if covered == glyphs.len() && count > 0 {
                        break;
                    }
                    covered += count;
                    next += 1;
                    let range = cluster.text_range();
                    if cluster.glyphs().any(|g| g.id == 0) {
                        missing.push_str(&self.text[range.clone()]);
                    }
                    start = start.min(range.start);
                    end = end.max(range.end);
                }
                let color = glyph_run.style().brush.0;
                if color.a == 0 || glyphs.is_empty() {
                    continue;
                }
                let font = run.font().clone();
                let (bytes, id) = font.data.into_raw_parts();
                runs.push(GlyphRun {
                    font: FontData {
                        bytes,
                        id,
                        index: font.index,
                    },
                    size: run.font_size(),
                    variations: run
                        .normalized_coords()
                        .iter()
                        .map(|c| c.to_bits())
                        .collect(),
                    synthetic_bold: run.synthesis().embolden(),
                    synthetic_slant: run.synthesis().skew(),
                    color,
                    glyphs,
                    text: self.text[start..end].to_string(),
                });
            }
        }
        (runs, missing)
    }
}
```

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-scene`
Expected: 46 tests pass.

- [ ] **Step 6: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 7: Commit**

```bash
git add Cargo.toml Cargo.lock crates/oxmotion-scene tests/fonts
git commit -m "feat(scene): load fonts and shape text with parley"
```

---

### Task 6: Layout

Every element becomes a taffy node, and a `<Text>` is measured by its paragraph. Boxes end on whole pixels so that straight edges stay sharp, but text wraps at the exact width: rounding that down could push the last word onto a new line.

**Files:**
- Create: `crates/oxmotion-scene/src/layout.rs`
- Modify: `crates/oxmotion-scene/src/lib.rs`

**Interfaces:**
- Consumes: `Style` (Task 4), `Paragraph`, `TextEngine` (Task 5).
- Produces, for this crate only:
  - `layout(tree: &ElementTree, styles: &[Style], paragraphs: &mut [Option<Paragraph>], width: u32, height: u32) -> Vec<LayoutBox>`, with one box per node. It also breaks each paragraph's lines at the final width.
  - `LayoutBox { rect: Rect, border: [f64; 4], padding: [f64; 4] }` in frame coordinates, with `padding_box()` and `content_box()`

- [ ] **Step 1: Write the failing tests**

`crates/oxmotion-scene/src/lib.rs`:

```diff
@@ -8,4 +8,5 @@ mod css;
 mod error;
 mod fonts;
+mod layout;
 mod style;
 #[cfg(test)]
```

`crates/oxmotion-scene/src/layout.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{styles, test_fonts, tree};
    use crate::text::TextEngine;

    /// Lays out JSON nodes in a 200×100 frame.
    fn boxes(nodes: &str) -> Vec<LayoutBox> {
        let tree = tree(nodes);
        let styles = styles(&tree);
        let mut paragraphs = TextEngine::new(test_fonts())
            .paragraphs(&tree, &styles)
            .unwrap();
        layout(&tree, &styles, &mut paragraphs, 200, 100)
    }

    fn rects(nodes: &str) -> Vec<String> {
        boxes(nodes).iter().map(|b| b.rect.to_string()).collect()
    }

    #[test]
    fn a_fill_covers_the_frame_and_stacks_its_children() {
        assert_eq!(
            rects(
                r#"[
                    {"kind":"Fill","parent":null,"style":{"alignItems":"center","justifyContent":"center","gap":10}},
                    {"kind":"Box","parent":0,"style":{"width":50,"height":20}},
                    {"kind":"Box","parent":0,"style":{"width":100,"height":30}},
                    {"kind":"Fill","parent":null}
                ]"#
            ),
            ["0 0 200x100", "75 20 50x20", "50 50 100x30", "0 0 200x100"]
        );
    }

    #[test]
    fn a_box_places_its_children_in_a_row() {
        assert_eq!(
            rects(
                r#"[
                    {"kind":"Box","parent":null,"style":{"padding":"10px 5%","gap":"0 8px"}},
                    {"kind":"Box","parent":0,"style":{"flex":1,"height":20}},
                    {"kind":"Box","parent":0,"style":{"width":32}}
                ]"#
            ),
            ["0 0 200x40", "10 10 140x20", "158 10 32x20"]
        );
    }

    #[test]
    fn absolute_children_refer_to_their_parent() {
        assert_eq!(
            rects(
                r#"[
                    {"kind":"Box","parent":null,"style":{"margin":20,"height":50,"border":"2px solid red"}},
                    {"kind":"Box","parent":0,"style":{"position":"absolute","right":0,"bottom":"10%","width":10,"height":10}}
                ]"#
            ),
            ["20 20 160x50", "168 53 10x10"]
        );
    }

    #[test]
    fn boxes_end_on_whole_pixels() {
        assert_eq!(
            rects(
                r#"[
                    {"kind":"Box","parent":null,"style":{"width":100,"height":10}},
                    {"kind":"Box","parent":0,"style":{"flex":1}},
                    {"kind":"Box","parent":0,"style":{"flex":1}},
                    {"kind":"Box","parent":0,"style":{"flex":1}}
                ]"#
            ),
            ["0 0 100x10", "0 0 33x10", "33 0 34x10", "67 0 33x10"]
        );
    }

    #[test]
    fn text_sizes_its_box_and_wraps_at_the_width_it_gets() {
        let text = |style: &str| {
            boxes(&format!(
                r#"[
                    {{"kind":"Fill","parent":null,"style":{{"alignItems":"flex-start"}}}},
                    {{"kind":"Text","parent":0,"style":{{"fontFamily":"Test","fontSize":20,"padding":5{style}}}}},
                    {{"kind":"Run","parent":1,"text":"one two three"}}
                ]"#
            ))[1]
        };
        let free = text("");
        assert_eq!(free.rect.height, 35.0);
        assert_eq!(free.content_box().height, 25.0);
        let wrapped = text(r#","width":80"#);
        assert_eq!(wrapped.rect.width, 80.0);
        assert_eq!(wrapped.rect.height, 60.0);
    }

    #[test]
    fn text_of_different_sizes_can_share_a_baseline() {
        let boxes = boxes(
            r#"[
                {"kind":"Box","parent":null,"style":{"alignItems":"baseline"}},
                {"kind":"Text","parent":0,"style":{"fontFamily":"Test","fontSize":40}},
                {"kind":"Run","parent":1,"text":"A"},
                {"kind":"Text","parent":0,"style":{"fontFamily":"Test","fontSize":20,"paddingTop":3}},
                {"kind":"Run","parent":3,"text":"b"}
            ]"#,
        );
        // Quicksand's baseline is 1 font size below the top: 40 = y + 3 + 20.
        assert_eq!(boxes[1].rect.y, 0.0);
        assert_eq!(boxes[3].rect.y, 17.0);
    }
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-scene layout`
Expected: it doesn't compile: `cannot find type 'LayoutBox' in this scope`.

- [ ] **Step 3: Implement layout**

Above the tests:

`crates/oxmotion-scene/src/layout.rs`, above the tests:

```rust
use oxmotion_core::{ElementTree, Rect};
use taffy::prelude::length;
use taffy::{AvailableSpace, Baselines, NodeId, ResolveOrZero, Size, TaffyTree};

use crate::style::Style;
use crate::text::Paragraph;

/// Where layout put one element, in frame pixels before any transform.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct LayoutBox {
    /// The border box: everything but the margin. Its edges are whole pixels, so
    /// straight edges stay sharp.
    pub(crate) rect: Rect,
    /// Border widths: `[top, right, bottom, left]`.
    pub(crate) border: [f64; 4],
    /// Padding widths, in the same order.
    pub(crate) padding: [f64; 4],
}

impl LayoutBox {
    /// Inside the border.
    pub(crate) fn padding_box(&self) -> Rect {
        self.rect.inset(self.border)
    }

    /// Inside the border and the padding.
    pub(crate) fn content_box(&self) -> Rect {
        self.padding_box().inset(self.padding)
    }
}

/// Lays out the tree in a frame of `width` × `height` pixels. `styles` and `paragraphs`
/// have one entry per node; a `<Text>` has a paragraph. The result has one box per node.
/// `<Span>` and text nodes, which have no box of their own, keep an empty one.
pub(crate) fn layout(
    tree: &ElementTree,
    styles: &[Style],
    paragraphs: &mut [Option<Paragraph>],
    width: u32,
    height: u32,
) -> Vec<LayoutBox> {
    let mut taffy: TaffyTree<usize> = TaffyTree::with_capacity(tree.nodes.len() + 1);
    let node_added = "a new taffy tree accepts every node";
    let frame = taffy
        .new_leaf(taffy::Style {
            size: Size {
                width: length(width as f32),
                height: length(height as f32),
            },
            flex_direction: taffy::FlexDirection::Column,
            position: taffy::Position::Relative,
            ..taffy::Style::default()
        })
        .expect(node_added);
    let mut ids: Vec<Option<NodeId>> = Vec::with_capacity(tree.nodes.len());
    for (index, (node, style)) in tree.nodes.iter().zip(styles).enumerate() {
        if node.kind.is_inline() {
            ids.push(None);
            continue;
        }
        let id = taffy
            .new_leaf_with_context(style.layout.clone(), index)
            .expect(node_added);
        let parent = node.parent.and_then(|p| ids[p as usize]).unwrap_or(frame);
        taffy.add_child(parent, id).expect(node_added);
        ids.push(Some(id));
    }

    taffy
        .compute_layout_with_measure(
            frame,
            Size {
                width: AvailableSpace::Definite(width as f32),
                height: AvailableSpace::Definite(height as f32),
            },
            |inputs, _, index, style| {
                let no_calc = |_, _| 0.0;
                let mut paragraph = index.and_then(|index| paragraphs[*index].as_mut());
                let mut output =
                    taffy::compute_leaf_layout(inputs, style, no_calc, |known, available| {
                        paragraph
                            .as_mut()
                            .map_or(Size::ZERO, |p| p.measure(known, available))
                    });
                // For `alignItems: baseline`.
                if let Some(baseline) = paragraph.and_then(|p| p.first_baseline()) {
                    let above = |side: taffy::LengthPercentage| {
                        side.resolve_or_zero(inputs.parent_size.width, no_calc)
                    };
                    let top = above(style.border.top) + above(style.padding.top);
                    output.baselines = Baselines::from_first(Some(top + baseline));
                }
                output
            },
        )
        .expect("the frame is part of the taffy tree");

    let sides = |r: taffy::Rect<f32>| [r.top, r.right, r.bottom, r.left].map(f64::from);
    let mut boxes: Vec<LayoutBox> = Vec::with_capacity(tree.nodes.len());
    for (index, id) in ids.iter().enumerate() {
        let Some(id) = *id else {
            boxes.push(LayoutBox::default());
            continue;
        };
        let origin = tree.nodes[index]
            .parent
            .map_or(Rect::default(), |parent| boxes[parent as usize].rect);
        let placed = taffy.layout(id).expect("the node is part of the tree");
        boxes.push(LayoutBox {
            rect: Rect::new(
                origin.x + f64::from(placed.location.x),
                origin.y + f64::from(placed.location.y),
                f64::from(placed.size.width),
                f64::from(placed.size.height),
            ),
            border: sides(placed.border),
            padding: sides(placed.padding),
        });
        if let Some(paragraph) = &mut paragraphs[index] {
            // The rounded width could be too narrow for the last word.
            let exact = taffy.unrounded_layout(id);
            let edges = [exact.border, exact.padding].map(|r| r.left + r.right);
            paragraph.break_lines(exact.size.width - edges[0] - edges[1]);
        }
    }
    boxes
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-scene`
Expected: 52 tests pass.

- [ ] **Step 5: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 6: Commit**

```bash
git add crates/oxmotion-scene
git commit -m "feat(scene): lay out elements with taffy"
```

---

### Task 7: Painting and `SceneBuilder`

`paint` walks the tree in order and writes display items. An element's layers stay open while its children are drawn:

```
push group        opacity, mixBlendMode
  push filter     the last filter function is the outermost
    shadows, background colour, gradients, border
    push clip     overflow: hidden
      children or glyphs
    pop
  pop
pop
```

A hidden element, a `<Span>` and a text node open no layers. The walk must skip them *before* it closes finished layers. Otherwise it looks for a parent that was never opened, and closes everything around it. `hidden_elements_and_spans_leave_the_layers_around_them_open` covers this.

**Files:**
- Create: `crates/oxmotion-scene/src/paint.rs`, `src/scene.rs`
- Modify: `crates/oxmotion-scene/src/lib.rs`

**Interfaces:**
- Consumes: everything in Tasks 3 to 6.
- Produces, re-exported from `oxmotion_scene`:
  - `SceneBuilder::new(fonts: FontLibrary)`, `build(&mut self, tree: &ElementTree, width: u32, height: u32) -> Result<Scene, SceneError>`
  - `Scene { display_list: DisplayList, warnings: Vec<Warning> }`

- [ ] **Step 1: Write the failing tests**

The crate now has users for all its code, so `lib.rs` loses its `allow`.

`crates/oxmotion-scene/src/lib.rs`:

```diff
@@ -2,11 +2,10 @@
 //! It draws nothing and reads no files.
 
-// Most of the crate has no users until the display list is built.
-#![allow(dead_code)]
-
 mod css;
 mod error;
 mod fonts;
 mod layout;
+mod paint;
+mod scene;
 mod style;
 #[cfg(test)]
@@ -16,2 +15,3 @@ mod text;
 pub use error::SceneError;
 pub use fonts::FontLibrary;
+pub use scene::{Scene, SceneBuilder};
```

`crates/oxmotion-scene/src/scene.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{test_fonts, tree};

    /// The display list of JSON nodes in a 200×100 frame, without its first line.
    fn list(nodes: &str) -> String {
        let scene = SceneBuilder::new(test_fonts())
            .build(&tree(nodes), 200, 100)
            .unwrap();
        assert_eq!(scene.warnings, []);
        let text = scene.display_list.to_text();
        text.strip_prefix("frame 200x100\n").unwrap().to_string()
    }

    /// The display list of one 100×50 `<Box>` at the top left with `style` (JSON).
    fn single(style: &str) -> String {
        list(&format!(
            r#"[{{"kind":"Box","parent":null,"style":{{"alignSelf":"flex-start","width":100,"height":50,{style}}}}}]"#
        ))
    }

    #[test]
    fn a_box_paints_shadows_background_gradients_and_border_in_css_order() {
        assert_eq!(
            single(
                r#""background":"radial-gradient(circle 9px, red, blue), linear-gradient(red, blue), white",
                   "boxShadow":"0 0 4px red, 1px 2px 0 3px blue","border":"2px solid black","borderRadius":8"#
            ),
            "\
shadow -2 -1 106x56 r=11  blur=0  #0000ff  outside 0 0 100x50 r=8
shadow 0 0 100x50 r=8  blur=2  #ff0000  outside 0 0 100x50 r=8
fill 0 0 100x50 r=8  #ffffff
fill 0 0 100x50 r=8  linear(50 2 to 50 48, #ff0000 0, #0000ff 1)
fill 0 0 100x50 r=8  radial(9x9 at 50 25, #ff0000 0, #0000ff 1)
fill ring(0 0 100x50 r=8 minus 2 2 96x46 r=6)  #000000
"
        );
    }

    #[test]
    fn invisible_parts_are_left_out() {
        assert_eq!(single(r#""borderRadius":4"#), "");
        assert_eq!(single(r#""background":"transparent""#), "");
        for hidden in [
            r#""opacity":0"#,
            r#""display":"none""#,
            r#""transform":"scale(0)""#,
        ] {
            assert_eq!(
                list(&format!(
                    r#"[
                        {{"kind":"Box","parent":null,"style":{{{hidden}}}}},
                        {{"kind":"Box","parent":0,"style":{{"width":9,"height":9,"background":"red"}}}},
                        {{"kind":"Box","parent":null,"style":{{"height":9,"background":"blue"}}}}
                    ]"#
                ))
                .lines()
                .count(),
                1,
                "{hidden}"
            );
        }
    }

    #[test]
    fn radii_shrink_to_fit() {
        assert_eq!(
            single(r#""background":"red","borderRadius":999"#),
            "fill 0 0 100x50 r=25  #ff0000\n"
        );
        assert_eq!(
            single(r#""background":"red","borderRadius":"50%""#),
            "fill 0 0 100x50 r=[50/25 50/25 50/25 50/25]  #ff0000\n"
        );
    }

    #[test]
    fn borders_of_one_colour_are_a_single_ring() {
        assert_eq!(
            single(r#""borderBottom":"3px solid red""#),
            "fill ring(0 0 100x50 minus 0 0 100x47)  #ff0000\n"
        );
    }

    #[test]
    fn borders_of_different_colours_are_split_at_the_corners() {
        assert_eq!(
            single(r#""borderTop":"10px solid red","borderLeft":"10px solid blue""#),
            "\
push clip polygon(0 0, 100 0, 100 50, 50 50)
  fill ring(0 0 100x50 minus 10 10 90x40)  #ff0000
pop
push clip polygon(0 50, 0 0, 50 50, 50 50)
  fill ring(0 0 100x50 minus 10 10 90x40)  #0000ff
pop
"
        );
    }

    #[test]
    fn effects_wrap_the_element_and_its_children() {
        assert_eq!(
            list(
                r#"[
                    {"kind":"Box","parent":null,"style":{
                        "height":40,"background":"red","borderRadius":4,"border":"1px solid blue","overflow":"hidden",
                        "opacity":0.5,"mixBlendMode":"screen","filter":"blur(2px) drop-shadow(1px 1px 4px black)"}},
                    {"kind":"Box","parent":0,"style":{"flex":1,"background":"lime"}},
                    {"kind":"Box","parent":null,"style":{"height":10,"background":"white"}}
                ]"#
            ),
            "\
push group opacity=0.5 blend=Screen
  push drop-shadow 1 1  blur=4  #000000
    push blur 2
      fill 0 0 200x40 r=4  #ff0000
      fill ring(0 0 200x40 r=4 minus 1 1 198x38 r=3)  #0000ff
      push clip 1 1 198x38 r=3
        fill 1 1 198x38  #00ff00
      pop
    pop
  pop
pop
fill 0 40 200x10  #ffffff
"
        );
    }

    #[test]
    fn hidden_elements_and_spans_leave_the_layers_around_them_open() {
        let text = list(
            r#"[
                {"kind":"Box","parent":null,"style":{"opacity":0.5,"flexDirection":"column"}},
                {"kind":"Box","parent":0,"style":{"display":"none"}},
                {"kind":"Box","parent":1},
                {"kind":"Text","parent":0,"style":{"fontFamily":"Test"}},
                {"kind":"Span","parent":3},
                {"kind":"Run","parent":4,"text":"x"},
                {"kind":"Box","parent":0,"style":{"height":9,"background":"red"}}
            ]"#,
        );
        assert_eq!(
            text,
            "\
push group opacity=0.5
  text \"x\"  x=0 y=16  size=16  #000000
  fill 0 20 200x9  #ff0000
pop
"
        );
    }

    #[test]
    fn transforms_nest_and_isolate_blend_modes() {
        let nodes = |blend: &str| {
            list(&format!(
                r#"[
                    {{"kind":"Box","parent":null,"style":{{"width":100,"height":100,"transform":"translateX(10px) scale(2)","transformOrigin":"0 0"}}}},
                    {{"kind":"Box","parent":0,"style":{{"width":50,"height":50,"background":"red","transform":"translateX(100%)"{blend}}}}}
                ]"#
            ))
        };
        assert_eq!(
            nodes(""),
            "fill 0 0 50x50  #ff0000  matrix(2 0 0 2 110 0)\n"
        );
        assert_eq!(
            nodes(r#","mixBlendMode":"multiply""#),
            "\
push group  matrix(2 0 0 2 10 0)
  push group blend=Multiply  matrix(2 0 0 2 110 0)
    fill 0 0 50x50  #ff0000  matrix(2 0 0 2 110 0)
  pop
pop
"
        );
    }

    #[test]
    fn text_is_drawn_inside_padding_and_border() {
        let text = list(
            r##"[
                {"kind":"Text","parent":null,"style":{"fontFamily":"Test","fontSize":20,"padding":"5px 7px",
                    "border":"1px solid red","background":"#eee","color":"#123"}},
                {"kind":"Run","parent":0,"text":"Hi "},
                {"kind":"Span","parent":0,"style":{"color":"blue"}},
                {"kind":"Run","parent":2,"text":"you"}
            ]"##,
        );
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], "fill 0 0 200x37  #eeeeee");
        // 1 border + 5 padding + 20 down to the baseline.
        assert_eq!(lines[2], "text \"Hi \"  x=8 y=26  size=20  #112233");
        assert!(lines[3].starts_with("text \"you\"  x="), "{}", lines[3]);
        assert!(lines[3].ends_with("y=26  size=20  #0000ff"), "{}", lines[3]);
    }

    #[test]
    fn missing_glyphs_are_warnings() {
        let nodes = r#"[
            {"kind":"Text","parent":null,"style":{"fontFamily":"Test"},"source":{"file":"src/A.tsx","line":3,"column":7}},
            {"kind":"Run","parent":0,"text":"漢"}
        ]"#;
        let scene = SceneBuilder::new(test_fonts())
            .build(&tree(nodes), 200, 100)
            .unwrap();
        assert_eq!(
            scene.warnings[0].message,
            "<Text>: no available font has a glyph for \"漢\""
        );
        assert_eq!(scene.warnings[0].source.as_ref().unwrap().line, 3);
    }

    #[test]
    fn a_builder_gives_the_same_scene_every_time() {
        let nodes = tree(
            r#"[
                {"kind":"Text","parent":null,"style":{"fontFamily":"Test","transform":"rotate(3deg)"}},
                {"kind":"Run","parent":0,"text":"again"}
            ]"#,
        );
        let mut builder = SceneBuilder::new(test_fonts());
        let first = builder.build(&nodes, 200, 100).unwrap();
        assert_eq!(builder.build(&nodes, 200, 100).unwrap(), first);
    }
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-scene scene`
Expected: it doesn't compile: `file not found for module 'paint'` and `unresolved imports 'scene::Scene', 'scene::SceneBuilder'`.

- [ ] **Step 3: Implement painting and the builder**

`crates/oxmotion-scene/src/paint.rs`:

```rust
use oxmotion_core::{
    BlendMode, Color, DisplayItem, ElementTree, Layer, Paint, Point, Radius, Rect, RoundedRect,
    Shape, Transform, Warning,
};

use crate::css::BoxShadow;
use crate::layout::LayoutBox;
use crate::style::Style;
use crate::text::Paragraph;

/// Writes the display items of a laid-out tree, in paint order.
pub(crate) fn paint(
    tree: &ElementTree,
    styles: &[Style],
    boxes: &[LayoutBox],
    paragraphs: &[Option<Paragraph>],
    warnings: &mut Vec<Warning>,
) -> Vec<DisplayItem> {
    let mut painter = Painter { items: Vec::new() };
    let blends_inside = blends_inside(tree, styles);
    // What each node passes on to its children; `None` when nothing in it is visible.
    let mut transforms: Vec<Option<Transform>> = Vec::with_capacity(tree.nodes.len());
    // The elements around the current one, with the layers each of them has to close.
    let mut open: Vec<(usize, usize)> = Vec::new();
    for (index, node) in tree.nodes.iter().enumerate() {
        let parent = node.parent.map(|parent| parent as usize);
        let inherited = parent.map_or(Some(Transform::IDENTITY), |parent| transforms[parent]);
        let style = &styles[index];
        let transform = inherited.and_then(|t| element_transform(style, &boxes[index], &t));
        transforms.push(transform);
        // `<Span>` and text nodes are drawn with their `<Text>`.
        let Some(transform) = transform.filter(|_| !node.kind.is_inline()) else {
            continue;
        };
        while open.last().is_some_and(|(o, _)| Some(*o) != parent) {
            painter.pop(open.pop().map_or(0, |(_, layers)| layers));
        }
        let layers = painter.element(style, &boxes[index], transform, blends_inside[index]);
        if let Some(paragraph) = &paragraphs[index] {
            let content = boxes[index].content_box();
            let (runs, missing) = paragraph.glyph_runs(Point::new(content.x, content.y));
            let glyphs = runs
                .into_iter()
                .map(|run| DisplayItem::Glyphs { run, transform });
            painter.items.extend(glyphs);
            if !missing.is_empty() {
                warnings.push(Warning {
                    message: format!("<Text>: no available font has a glyph for {missing:?}"),
                    source: node.source.clone(),
                });
            }
        }
        open.push((index, layers));
    }
    while let Some((_, layers)) = open.pop() {
        painter.pop(layers);
    }
    painter.items
}

/// For each node, whether an element inside it uses `mixBlendMode`.
fn blends_inside(tree: &ElementTree, styles: &[Style]) -> Vec<bool> {
    let mut inside = vec![false; tree.nodes.len()];
    // Children come after their parents, so going backwards sees them first.
    for index in (0..tree.nodes.len()).rev() {
        if let Some(parent) = tree.nodes[index].parent {
            inside[parent as usize] |= inside[index] || styles[index].blend != BlendMode::Normal;
        }
    }
    inside
}

/// The transform for an element's own drawing and its children, or `None` when they
/// can't be seen at all.
fn element_transform(
    style: &Style,
    layout: &LayoutBox,
    inherited: &Transform,
) -> Option<Transform> {
    if style.layout.display == taffy::Display::None || style.opacity == 0.0 {
        return None;
    }
    let own = style.transform.resolve(layout.rect, style.transform_origin);
    let [a, b, c, d, ..] = own.0;
    // `scale(0)` squashes everything into a line or a point. Springs often start there.
    let area = a * d - b * c;
    (area.abs() > 1e-12).then(|| inherited.then_inner(&own))
}

struct Painter {
    items: Vec<DisplayItem>,
}

impl Painter {
    fn push(&mut self, layer: Layer, transform: Transform) {
        self.items.push(DisplayItem::Push { layer, transform });
    }

    fn pop(&mut self, layers: usize) {
        self.items
            .extend(std::iter::repeat_n(DisplayItem::Pop, layers));
    }

    fn fill(&mut self, shape: Shape, paint: Paint, transform: Transform) {
        self.items.push(DisplayItem::Fill {
            shape,
            paint,
            transform,
        });
    }

    /// Draws an element without its content. Returns how many layers it left open for
    /// the content.
    fn element(
        &mut self,
        style: &Style,
        layout: &LayoutBox,
        transform: Transform,
        blends_inside: bool,
    ) -> usize {
        let mut layers = 0;
        // As in CSS, blend modes don't reach out of a transformed element.
        let isolates = blends_inside && !style.transform.is_empty();
        if style.opacity < 1.0 || style.blend != BlendMode::Normal || isolates {
            let layer = Layer::Group {
                opacity: style.opacity,
                blend: style.blend,
            };
            self.push(layer, transform);
            layers += 1;
        }
        // The first filter applies first, so it is the innermost layer.
        for filter in style.filters.iter().rev() {
            self.push(Layer::Filter(*filter), transform);
            layers += 1;
        }

        let border_box = RoundedRect {
            rect: layout.rect,
            radii: corner_radii(style, layout.rect),
        };
        let padding_box = shrink(&border_box, layout.border);
        // The first shadow and the first gradient are on top.
        for shadow in style.shadows.iter().rev() {
            self.shadow(shadow, border_box, transform);
        }
        if !border_box.rect.is_empty() {
            if let Some(color) = style.background_color
                && color.a > 0
            {
                self.fill(Shape::Rounded(border_box), Paint::Solid(color), transform);
            }
            for image in style.background.images.iter().rev() {
                let paint = image.resolve(padding_box.rect);
                self.fill(Shape::Rounded(border_box), paint, transform);
            }
            self.border(style, layout, border_box, padding_box, transform);
        }

        if style.layout.overflow.x != taffy::Overflow::Visible {
            self.push(Layer::Clip(Shape::Rounded(padding_box)), transform);
            layers += 1;
        }
        layers
    }

    fn shadow(&mut self, shadow: &BoxShadow, caster: RoundedRect, transform: Transform) {
        let mut shape = grow(&caster, f64::from(shadow.spread));
        shape.rect.x += f64::from(shadow.x);
        shape.rect.y += f64::from(shadow.y);
        if shadow.color.a == 0 || shape.rect.is_empty() {
            return;
        }
        self.items.push(DisplayItem::Shadow {
            shape,
            std_dev: shadow.blur / 2.0,
            color: shadow.color,
            cutout: caster,
            transform,
        });
    }

    fn border(
        &mut self,
        style: &Style,
        layout: &LayoutBox,
        outer: RoundedRect,
        inner: RoundedRect,
        transform: Transform,
    ) {
        let ring = Shape::Ring { outer, inner };
        let visible: Vec<usize> = (0..4)
            .filter(|side| layout.border[*side] > 0.0 && style.border_colors[*side].a > 0)
            .collect();
        let Some(first) = visible.first() else {
            return;
        };
        let color = style.border_colors[*first];
        let drawn = (0..4).filter(|side| layout.border[*side] > 0.0);
        if drawn
            .map(|side| style.border_colors[side])
            .all(|c: Color| c == color)
        {
            self.fill(ring, Paint::Solid(color), transform);
            return;
        }
        // Sides of different colours meet along the lines from the outer to the inner
        // corners, so each side is the part of the ring between two of these lines.
        for side in visible {
            let area = border_side(layout, side);
            self.push(Layer::Clip(Shape::Polygon(area)), transform);
            let color = style.border_colors[side];
            self.fill(ring.clone(), Paint::Solid(color), transform);
            self.pop(1);
        }
    }
}

/// The part of the box that belongs to the border on `side`.
fn border_side(layout: &LayoutBox, side: usize) -> Vec<Point> {
    let rect = layout.rect;
    let [top, right, bottom, left] = layout.border;
    // Rounded corners reach past the inner corners, so the lines go on until two meet.
    let steps = |size: f64, widths: f64| {
        if widths > 0.0 {
            size / widths
        } else {
            f64::INFINITY
        }
    };
    let t = steps(rect.width, left + right).min(steps(rect.height, top + bottom));
    let outer = [
        Point::new(rect.x, rect.y),
        Point::new(rect.right(), rect.y),
        Point::new(rect.right(), rect.bottom()),
        Point::new(rect.x, rect.bottom()),
    ];
    let inner = [
        Point::new(rect.x + left * t, rect.y + top * t),
        Point::new(rect.right() - right * t, rect.y + top * t),
        Point::new(rect.right() - right * t, rect.bottom() - bottom * t),
        Point::new(rect.x + left * t, rect.bottom() - bottom * t),
    ];
    let next = (side + 1) % 4;
    vec![outer[side], outer[next], inner[next], inner[side]]
}

/// The corner radii in pixels. Radii that don't fit are all scaled down by the same
/// factor, as in CSS, so `borderRadius: 999` makes a pill.
fn corner_radii(style: &Style, rect: Rect) -> [Radius; 4] {
    let radii = style.radii.map(|[x, y]| Radius {
        x: x.resolve(rect.width),
        y: y.resolve(rect.height),
    });
    let [tl, tr, br, bl] = radii;
    let scale = [
        (rect.width, tl.x + tr.x),
        (rect.width, bl.x + br.x),
        (rect.height, tl.y + bl.y),
        (rect.height, tr.y + br.y),
    ]
    .into_iter()
    .filter(|(_, needed)| *needed > 0.0)
    .map(|(size, needed)| size / needed)
    .fold(1.0, f64::min);
    radii.map(|r| {
        let scaled = Radius {
            x: r.x * scale,
            y: r.y * scale,
        };
        // A corner needs both radii to be round.
        if scaled.x > 0.0 && scaled.y > 0.0 {
            scaled
        } else {
            Radius::default()
        }
    })
}

/// The rounded rectangle inside a border with these widths.
fn shrink(outer: &RoundedRect, border: [f64; 4]) -> RoundedRect {
    let [top, right, bottom, left] = border;
    let [tl, tr, br, bl] = outer.radii;
    let radius = |r: Radius, x: f64, y: f64| Radius {
        x: (r.x - x).max(0.0),
        y: (r.y - y).max(0.0),
    };
    RoundedRect {
        rect: outer.rect.inset(border),
        radii: [
            radius(tl, left, top),
            radius(tr, right, top),
            radius(br, right, bottom),
            radius(bl, left, bottom),
        ],
    }
}

/// The shape of a shadow with this spread. Sharp corners stay sharp.
fn grow(caster: &RoundedRect, spread: f64) -> RoundedRect {
    RoundedRect {
        rect: caster.rect.inset([-spread; 4]),
        radii: caster.radii.map(|r| {
            if r.x > 0.0 {
                Radius {
                    x: (r.x + spread).max(0.0),
                    y: (r.y + spread).max(0.0),
                }
            } else {
                r
            }
        }),
    }
}
```

Above the tests in `scene.rs`:

`crates/oxmotion-scene/src/scene.rs`, above the tests:

```rust
use oxmotion_core::{DisplayList, ElementTree, Warning};

use crate::layout::layout;
use crate::paint::paint;
use crate::style::StyleResolver;
use crate::text::TextEngine;
use crate::{FontLibrary, SceneError};

/// One frame, ready to be drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub display_list: DisplayList,
    /// Styles that had no effect and characters without a glyph.
    pub warnings: Vec<Warning>,
}

/// Turns element trees into display lists. It keeps fonts, parsed CSS and scratch
/// memory between frames, so each render thread should reuse its own.
pub struct SceneBuilder {
    styles: StyleResolver,
    text: TextEngine,
}

impl SceneBuilder {
    pub fn new(fonts: FontLibrary) -> Self {
        SceneBuilder {
            styles: StyleResolver::default(),
            text: TextEngine::new(fonts),
        }
    }

    /// Lays out `tree` in a frame of `width` × `height` pixels.
    pub fn build(
        &mut self,
        tree: &ElementTree,
        width: u32,
        height: u32,
    ) -> Result<Scene, SceneError> {
        tree.validate()?;
        let mut warnings = Vec::new();
        let styles = self.styles.resolve_tree(tree, &mut warnings);
        let mut paragraphs = self.text.paragraphs(tree, &styles)?;
        let boxes = layout(tree, &styles, &mut paragraphs, width, height);
        let items = paint(tree, &styles, &boxes, &paragraphs, &mut warnings);
        Ok(Scene {
            display_list: DisplayList {
                width,
                height,
                items,
            },
            warnings,
        })
    }
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-scene`
Expected: 63 tests pass.

- [ ] **Step 5: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean. A dead-code warning here means something from an earlier task isn't used: find out why instead of silencing it.

- [ ] **Step 6: Commit**

```bash
git add crates/oxmotion-scene
git commit -m "feat(scene): build display lists from element trees"
```

---

### Task 8: The CPU rasterizer

`convert.rs` translates display-list types to vello's, and `cpu.rs` draws. The tests check single pixels of 40×40 frames.

Three things about vello_cpu 0.5 shape this code:
- Filters panic when drawing uses several threads, so frames that need one are drawn on the calling thread.
- A clip *path* cuts each shape before a filter runs. While a filter is open, the clip paths around it are therefore turned into clip *layers*.
- Where the two outlines of a border coincide, the even-odd rule leaves a faint line. `without` winds the inner outline the other way and uses the non-zero rule instead.

**Files:**
- Create: `crates/oxmotion-raster/Cargo.toml`, `src/lib.rs`, `src/convert.rs`, `src/cpu.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: the display list and `FrameBuffer` (Task 1); `tests/fonts/Quicksand.ttf` (Task 5), in tests.
- Produces, from `oxmotion_raster`:
  - `trait Rasterizer { fn render(&mut self, list: &DisplayList) -> Result<FrameBuffer, RasterError>; }`
  - `CpuRasterizer::new(threads: u16)`, where 0 draws on the calling thread
  - `RasterError::{FrameSize { width, height }, Glyphs { text, reason }}`

- [ ] **Step 1: Add the crate with failing tests**

`Cargo.toml`:

```diff
@@ -23,4 +23,7 @@ color = "0.3.3"
 taffy = { version = "=0.17.0", default-features = false, features = ["std", "taffy_tree", "flexbox"] }
 parley = "=0.14.0"
+vello_cpu = { version = "=0.5.0", default-features = false, features = ["std", "text", "png", "u8_pipeline", "multithreading"] }
+# vello_cpu's glyph renderer, for the one type vello_cpu doesn't re-export (FontEmbolden).
+glifo = { version = "=0.6.0", default-features = false }
 serde = { version = "1", features = ["derive"] }
 serde_json = "1"
```

`crates/oxmotion-raster/Cargo.toml`:

```toml
[package]
name = "oxmotion-raster"
description = "Draws oxmotion display lists into pixels"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true

[dependencies]
oxmotion-core.workspace = true
glifo.workspace = true
thiserror.workspace = true
vello_cpu.workspace = true

[lints]
workspace = true
```

`crates/oxmotion-raster/src/lib.rs`:

```rust
//! Turns display lists into pixels. It reads no files and knows nothing about layout.

mod convert;
mod cpu;

use oxmotion_core::{DisplayList, FrameBuffer};

pub use cpu::CpuRasterizer;

/// Draws display lists. A rasterizer keeps memory and glyph outlines between frames, so
/// reuse one for all the frames of a thread.
pub trait Rasterizer {
    /// Draws one frame. Where the list draws nothing, the result is transparent.
    fn render(&mut self, list: &DisplayList) -> Result<FrameBuffer, RasterError>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RasterError {
    #[error(
        "a frame of {width}x{height} pixels can't be drawn; each side must be from 1 to {}",
        u16::MAX
    )]
    FrameSize { width: u32, height: u32 },

    #[error("can't draw the text {text:?}: {reason}")]
    Glyphs { text: String, reason: String },
}
```

`crates/oxmotion-raster/src/cpu.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use oxmotion_core::{
        BlendMode, Color, FontData, Gradient, GradientKind, GradientStop, Point, Radius, Rect,
    };
    use std::sync::Arc;

    const RED: Color = Color::rgba(255, 0, 0, 255);
    const BLUE: Color = Color::rgba(0, 0, 255, 255);
    const WHITE: Color = Color::rgba(255, 255, 255, 255);

    fn sharp(x: f64, y: f64, width: f64, height: f64) -> RoundedRect {
        RoundedRect::sharp(Rect::new(x, y, width, height))
    }

    fn round(shape: RoundedRect, radii: [f64; 4]) -> RoundedRect {
        RoundedRect {
            radii: radii.map(|r| Radius { x: r, y: r }),
            ..shape
        }
    }

    fn fill(shape: Shape, paint: Paint) -> DisplayItem {
        DisplayItem::Fill {
            shape,
            paint,
            transform: Transform::IDENTITY,
        }
    }

    fn solid(shape: RoundedRect, color: Color) -> DisplayItem {
        fill(Shape::Rounded(shape), Paint::Solid(color))
    }

    fn push(layer: Layer) -> DisplayItem {
        DisplayItem::Push {
            layer,
            transform: Transform::IDENTITY,
        }
    }

    fn list(items: Vec<DisplayItem>) -> DisplayList {
        DisplayList {
            width: 40,
            height: 40,
            items,
        }
    }

    /// Draws a 40×40 frame.
    fn draw(items: Vec<DisplayItem>) -> FrameBuffer {
        CpuRasterizer::new(0).render(&list(items)).unwrap()
    }

    fn assert_close(actual: [u8; 4], expected: [u8; 4]) {
        let close = actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 2);
        assert!(close, "{actual:?} isn't close to {expected:?}");
    }

    #[test]
    fn empty_areas_are_transparent_and_pixels_are_premultiplied() {
        let frame = draw(vec![solid(
            sharp(10.0, 10.0, 10.0, 10.0),
            Color::rgba(255, 0, 0, 128),
        )]);
        assert_eq!(frame.pixel(9, 10), [0; 4]);
        assert_eq!(frame.pixel(10, 10), [128, 0, 0, 128]);
        assert_eq!(frame.pixel(19, 19), [128, 0, 0, 128]);
        assert_eq!(frame.pixel(20, 19), [0; 4]);
    }

    #[test]
    fn frames_must_fit_vello() {
        for (width, height) in [(0, 10), (10, 65_536)] {
            let list = DisplayList {
                width,
                height,
                items: Vec::new(),
            };
            assert_eq!(
                CpuRasterizer::new(0).render(&list),
                Err(RasterError::FrameSize { width, height })
            );
        }
    }

    #[test]
    fn each_corner_has_its_own_radius() {
        let shape = round(sharp(0.0, 0.0, 40.0, 40.0), [20.0, 0.0, 20.0, 0.0]);
        let frame = draw(vec![solid(shape, RED)]);
        assert_eq!(frame.pixel(0, 0), [0; 4]);
        assert_eq!(frame.pixel(39, 0), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(39, 39), [0; 4]);
        assert_eq!(frame.pixel(0, 39), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(20, 20), [255, 0, 0, 255]);
    }

    #[test]
    fn a_ring_leaves_its_inside_empty() {
        let ring = |inner| Shape::Ring {
            outer: sharp(0.0, 0.0, 40.0, 40.0),
            inner,
        };
        let frame = draw(vec![fill(
            ring(sharp(5.0, 5.0, 30.0, 30.0)),
            Paint::Solid(RED),
        )]);
        assert_eq!(frame.pixel(4, 20), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(5, 20), [0; 4]);
        // Where a side has no border, both outlines are the same: nothing may show there.
        let one_sided = draw(vec![fill(
            Shape::Ring {
                outer: round(sharp(0.0, 0.0, 40.0, 40.0), [15.0; 4]),
                inner: RoundedRect {
                    rect: Rect::new(5.0, 0.0, 35.0, 40.0),
                    radii: [(10.0, 15.0), (15.0, 15.0), (15.0, 15.0), (10.0, 15.0)]
                        .map(|(x, y)| Radius { x, y }),
                },
            },
            Paint::Solid(RED),
        )]);
        assert_eq!(one_sided.pixel(2, 20), [255, 0, 0, 255]);
        let right_half = (0..40).flat_map(|y| (20..40).map(move |x| (x, y)));
        for (x, y) in right_half {
            assert!(one_sided.pixel(x, y)[3] <= 1, "({x}, {y})");
        }
        // Borders thicker than the box leave no inside.
        let full = draw(vec![fill(
            ring(sharp(30.0, 30.0, 0.0, 0.0)),
            Paint::Solid(RED),
        )]);
        assert_eq!(full.pixel(20, 20), [255, 0, 0, 255]);
    }

    fn two_stops(kind: GradientKind) -> Paint {
        let stop = |offset, color| GradientStop { offset, color };
        Paint::Gradient(Gradient {
            kind,
            stops: vec![stop(0.0, RED), stop(1.0, BLUE)],
        })
    }

    #[test]
    fn gradients_run_between_their_ends() {
        let linear = two_stops(GradientKind::Linear {
            start: Point::new(0.0, 0.0),
            end: Point::new(40.0, 0.0),
        });
        let frame = draw(vec![fill(
            Shape::Rounded(sharp(0.0, 0.0, 40.0, 40.0)),
            linear,
        )]);
        assert_close(frame.pixel(0, 20), [252, 0, 3, 255]);
        assert_close(frame.pixel(20, 20), [126, 0, 129, 255]);

        let radial = two_stops(GradientKind::Radial {
            center: Point::new(20.0, 20.0),
            radius_x: 20.0,
            radius_y: 10.0,
        });
        // The paint transform of the ellipse must not leak into the next item.
        let frame = draw(vec![
            fill(Shape::Rounded(sharp(0.0, 0.0, 40.0, 40.0)), radial),
            solid(sharp(0.0, 0.0, 2.0, 2.0), WHITE),
        ]);
        let along_x = frame.pixel(30, 20);
        let along_y = frame.pixel(20, 25);
        assert_close(along_x, [121, 0, 134, 255]);
        assert!(along_y[0].abs_diff(along_x[0]) < 12, "{along_y:?}");
        assert_eq!(frame.pixel(20, 32), [0, 0, 255, 255]);
        assert_eq!(frame.pixel(1, 1), [255; 4]);
    }

    fn shadow(shape: RoundedRect, std_dev: f32) -> DisplayItem {
        DisplayItem::Shadow {
            shape,
            std_dev,
            color: Color::BLACK,
            cutout: sharp(10.0, 10.0, 20.0, 20.0),
            transform: Transform::IDENTITY,
        }
    }

    #[test]
    fn shadows_are_blurred_and_never_drawn_under_the_box() {
        let shape = sharp(10.0, 10.0, 20.0, 20.0);
        let blurred = draw(vec![shadow(shape, 3.0)]);
        assert_eq!(blurred.pixel(20, 20), [0; 4]);
        // Pixel centres 0.5 and 4.5 pixels from the edge: a Gaussian with a standard
        // deviation of 3 has 43% and 7% of its weight beyond them.
        assert_close(blurred.pixel(9, 20), [0, 0, 0, 111]);
        assert_close(blurred.pixel(5, 20), [0, 0, 0, 17]);

        let mut moved = shape;
        moved.rect.x += 5.0;
        let sharp_shadow = draw(vec![shadow(moved, 0.0)]);
        assert_eq!(sharp_shadow.pixel(32, 20), [0, 0, 0, 255]);
        assert_eq!(sharp_shadow.pixel(20, 20), [0; 4]);
        assert_eq!(sharp_shadow.pixel(36, 20), [0; 4]);
    }

    #[test]
    fn a_group_fades_as_a_whole() {
        let square = || solid(sharp(0.0, 0.0, 40.0, 40.0), RED);
        let frame = draw(vec![
            push(Layer::Group {
                opacity: 0.5,
                blend: BlendMode::Normal,
            }),
            square(),
            square(),
            DisplayItem::Pop,
        ]);
        assert_close(frame.pixel(20, 20), [128, 0, 0, 128]);
    }

    #[test]
    fn blend_modes_see_through_clips_but_not_through_groups() {
        let blended = |around: Layer| {
            draw(vec![
                solid(sharp(0.0, 0.0, 40.0, 40.0), RED),
                push(around),
                push(Layer::Group {
                    opacity: 1.0,
                    blend: BlendMode::Multiply,
                }),
                solid(sharp(0.0, 0.0, 40.0, 40.0), BLUE),
                DisplayItem::Pop,
                DisplayItem::Pop,
            ])
            .pixel(20, 20)
        };
        // Red times blue is black.
        let clip = Layer::Clip(Shape::Rounded(sharp(0.0, 0.0, 30.0, 30.0)));
        assert_eq!(blended(clip), [0, 0, 0, 255]);
        let group = Layer::Group {
            opacity: 1.0,
            blend: BlendMode::Normal,
        };
        assert_eq!(blended(group), [0, 0, 255, 255]);
    }

    #[test]
    fn clips_hide_what_is_outside_and_end_with_their_pop() {
        let frame = draw(vec![
            push(Layer::Clip(Shape::Rounded(round(
                sharp(0.0, 0.0, 20.0, 20.0),
                [10.0; 4],
            )))),
            solid(sharp(0.0, 0.0, 40.0, 40.0), RED),
            DisplayItem::Pop,
            solid(sharp(30.0, 30.0, 10.0, 10.0), BLUE),
        ]);
        assert_eq!(frame.pixel(0, 0), [0; 4]);
        assert_eq!(frame.pixel(10, 10), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(25, 10), [0; 4]);
        assert_eq!(frame.pixel(35, 35), [0, 0, 255, 255]);
    }

    #[test]
    fn filters_blur_and_cast_shadows() {
        let filtered = |filter, threads| {
            CpuRasterizer::new(threads)
                .render(&list(vec![
                    push(Layer::Filter(filter)),
                    solid(sharp(10.0, 10.0, 10.0, 10.0), RED),
                    DisplayItem::Pop,
                ]))
                .unwrap()
        };
        let blur = filtered(Filter::Blur { std_dev: 2.0 }, 0);
        assert!((90..160).contains(&blur.pixel(10, 15)[3]));
        assert!(blur.pixel(8, 15)[3] > 0);
        // vello_cpu panics when it has to filter on several threads.
        assert_eq!(filtered(Filter::Blur { std_dev: 2.0 }, 4), blur);

        let shadow = filtered(
            Filter::DropShadow {
                x: 12.0,
                y: 12.0,
                std_dev: 0.0,
                color: BLUE,
            },
            0,
        );
        assert_eq!(shadow.pixel(15, 15), [255, 0, 0, 255]);
        assert_eq!(shadow.pixel(30, 30), [0, 0, 255, 255]);
    }

    #[test]
    fn a_blur_stays_inside_the_clips_around_it() {
        let clip = || push(Layer::Clip(Shape::Rounded(sharp(10.0, 10.0, 20.0, 20.0))));
        let multiply = Layer::Group {
            opacity: 1.0,
            blend: BlendMode::Multiply,
        };
        let frame = draw(vec![
            solid(sharp(0.0, 0.0, 40.0, 40.0), RED),
            clip(),
            push(Layer::Filter(Filter::Blur { std_dev: 3.0 })),
            solid(sharp(10.0, 10.0, 20.0, 10.0), WHITE),
            DisplayItem::Pop,
            // The clip still works after the filter, and still doesn't make a group.
            push(multiply),
            solid(sharp(0.0, 25.0, 40.0, 15.0), BLUE),
            DisplayItem::Pop,
            DisplayItem::Pop,
        ]);
        assert_eq!(frame.pixel(9, 15), [255, 0, 0, 255]);
        // Blurred: the white is only about half as strong at its edge.
        assert!((90..165).contains(&frame.pixel(10, 15)[1]));
        assert!(frame.pixel(20, 22)[1] > 20);
        assert_eq!(frame.pixel(9, 35), [255, 0, 0, 255]);
        assert!(frame.pixel(20, 28)[0] < 10, "{:?}", frame.pixel(20, 28));
    }

    #[test]
    fn transforms_move_shapes() {
        let frame = draw(vec![DisplayItem::Fill {
            shape: Shape::Rounded(sharp(0.0, 0.0, 10.0, 10.0)),
            paint: Paint::Solid(RED),
            transform: Transform::translate(20.0, 5.0),
        }]);
        assert_eq!(frame.pixel(5, 6), [0; 4]);
        assert_eq!(frame.pixel(25, 6), [255, 0, 0, 255]);
    }

    /// The glyph of the letter `l` in the test font.
    const LETTER_L: u32 = 351;

    /// An `l`: a single vertical stem.
    fn letter(bold: bool, slant: Option<f32>) -> DisplayItem {
        let bytes = include_bytes!("../../../tests/fonts/Quicksand.ttf");
        DisplayItem::Glyphs {
            run: GlyphRun {
                font: FontData {
                    bytes: Arc::new(bytes.as_slice()),
                    id: u64::MAX,
                    index: 0,
                },
                size: 40.0,
                variations: Arc::from([]),
                synthetic_bold: bold,
                synthetic_slant: slant,
                color: Color::BLACK,
                glyphs: vec![oxmotion_core::Glyph {
                    id: LETTER_L,
                    x: 15.0,
                    y: 35.0,
                }],
                text: "l".into(),
            },
            transform: Transform::IDENTITY,
        }
    }

    /// The painted columns of row `y`.
    fn columns(frame: &FrameBuffer, y: u32) -> Vec<u32> {
        (0..frame.width)
            .filter(|x| frame.pixel(*x, y)[3] > 127)
            .collect()
    }

    #[test]
    fn glyphs_can_be_drawn_bold_and_slanted() {
        let plain = draw(vec![letter(false, None)]);
        let stem = columns(&plain, 20);
        assert!(!stem.is_empty() && stem.len() < 8, "{stem:?}");
        let bold = draw(vec![letter(true, None)]);
        assert!(columns(&bold, 20).len() > stem.len());
        let italic = draw(vec![letter(false, Some(14.0))]);
        // The top leans right, and the baseline stays where it was.
        assert!(columns(&italic, 10)[0] > columns(&plain, 10)[0]);
        assert_eq!(columns(&italic, 34)[0], columns(&plain, 34)[0]);
    }

    #[test]
    fn several_threads_draw_the_same_pixels_as_one() {
        let items = || {
            vec![
                solid(sharp(0.0, 0.0, 40.0, 40.0), WHITE),
                solid(round(sharp(3.3, 4.7, 30.0, 30.0), [9.0; 4]), RED),
                letter(false, None),
            ]
        };
        let single = draw(items());
        let mut threaded = CpuRasterizer::new(3);
        // Twice, to cover the reused context.
        for _ in 0..2 {
            assert!(threaded.render(&list(items())).unwrap() == single);
        }
    }
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-raster`
Expected: it doesn't compile: `file not found for module 'convert'` and `unresolved import 'cpu::CpuRasterizer'`.

- [ ] **Step 3: Implement the rasterizer**

`crates/oxmotion-raster/src/convert.rs`:

```rust
//! Display-list types in vello's vocabulary.

use oxmotion_core::{
    BlendMode, Color, Filter, FontData, Gradient, GradientKind, RoundedRect, Shape, Transform,
};
use vello_cpu::color::{AlphaColor, Srgb};
use vello_cpu::filter_effects::{self, EdgeMode, FilterPrimitive};
use vello_cpu::kurbo::{Affine, BezPath, Rect};
use vello_cpu::peniko::{self, Blob, ColorStop, Mix};

/// How far a Bézier curve's control points lie along the tangents when it stands in for
/// a quarter of an ellipse: 4/3 · (√2 − 1).
const KAPPA: f64 = 0.552_284_749_830_793_4;

pub(crate) fn affine(transform: &Transform) -> Affine {
    Affine::new(transform.0)
}

pub(crate) fn color(c: Color) -> AlphaColor<Srgb> {
    AlphaColor::from_rgba8(c.r, c.g, c.b, c.a)
}

pub(crate) fn rect(rounded: &RoundedRect) -> Rect {
    let r = &rounded.rect;
    Rect::new(r.x, r.y, r.right(), r.bottom())
}

/// The outline of a shape. It must be filled with the non-zero rule.
pub(crate) fn outline(shape: &Shape) -> BezPath {
    match shape {
        Shape::Rounded(outer) => rounded(outer),
        Shape::Ring { outer, inner } => without(rounded(outer), inner),
        Shape::Polygon(points) => {
            let mut path = BezPath::new();
            for (i, p) in points.iter().enumerate() {
                if i == 0 {
                    path.move_to((p.x, p.y));
                } else {
                    path.line_to((p.x, p.y));
                }
            }
            path.close_path();
            path
        }
    }
}

/// A clockwise path with a hole in it.
///
/// The hole runs the other way round, so where its edge lies on the path's edge the two
/// cancel out exactly. The even-odd rule would leave a faint line there, because it sees
/// a half-covered pixel twice.
pub(crate) fn without(mut path: BezPath, hole: &RoundedRect) -> BezPath {
    if !hole.rect.is_empty() {
        path.extend(rounded(hole).reverse_subpaths());
    }
    path
}

/// A rounded rectangle, clockwise.
pub(crate) fn rounded(shape: &RoundedRect) -> BezPath {
    let r = &shape.rect;
    let (left, top, right, bottom) = (r.x, r.y, r.right(), r.bottom());
    let [tl, tr, br, bl] = shape.radii;
    // Where each curve starts, the corner it cuts off, and where it ends.
    let corners = [
        ((left, top + tl.y), (left, top), (left + tl.x, top)),
        ((right - tr.x, top), (right, top), (right, top + tr.y)),
        (
            (right, bottom - br.y),
            (right, bottom),
            (right - br.x, bottom),
        ),
        ((left + bl.x, bottom), (left, bottom), (left, bottom - bl.y)),
    ];
    let mut path = BezPath::new();
    for (i, (from, corner, to)) in corners.into_iter().enumerate() {
        if i == 0 {
            path.move_to(from);
        } else {
            path.line_to(from);
        }
        if from != to {
            let control = |p: (f64, f64)| {
                (
                    p.0 + (corner.0 - p.0) * KAPPA,
                    p.1 + (corner.1 - p.1) * KAPPA,
                )
            };
            path.curve_to(control(from), control(to), to);
        }
    }
    path.close_path();
    path
}

/// The gradient, and the transform that turns its circle into the right ellipse.
pub(crate) fn gradient(gradient: &Gradient) -> (peniko::Gradient, Affine) {
    let stops: Vec<ColorStop> = gradient
        .stops
        .iter()
        .map(|stop| ColorStop::from((stop.offset, color(stop.color))))
        .collect();
    let (geometry, transform) = match gradient.kind {
        GradientKind::Linear { start, end } => (
            peniko::Gradient::new_linear((start.x, start.y), (end.x, end.y)),
            Affine::IDENTITY,
        ),
        GradientKind::Radial {
            center,
            radius_x,
            radius_y,
        } => (
            peniko::Gradient::new_radial((0.0, 0.0), radius_x as f32),
            Affine::translate((center.x, center.y))
                * Affine::scale_non_uniform(1.0, radius_y / radius_x),
        ),
    };
    (geometry.with_stops(stops.as_slice()), transform)
}

pub(crate) fn font(font: &FontData) -> peniko::FontData {
    // Keeping the id lets vello find the glyphs it already prepared.
    let blob = Blob::from_raw_parts(font.bytes.clone(), font.id);
    peniko::FontData::new(blob, font.index)
}

pub(crate) fn filter(filter: Filter) -> filter_effects::Filter {
    filter_effects::Filter::from_primitive(match filter {
        Filter::Blur { std_dev } => FilterPrimitive::GaussianBlur {
            std_deviation_x: std_dev,
            std_deviation_y: std_dev,
            edge_mode: EdgeMode::None,
        },
        Filter::DropShadow {
            x,
            y,
            std_dev,
            color: c,
        } => FilterPrimitive::DropShadow {
            dx: x,
            dy: y,
            std_deviation: std_dev,
            color: color(c),
            edge_mode: EdgeMode::None,
        },
    })
}

pub(crate) fn blend(mode: BlendMode) -> peniko::BlendMode {
    let mix = match mode {
        BlendMode::Normal => Mix::Normal,
        BlendMode::Multiply => Mix::Multiply,
        BlendMode::Screen => Mix::Screen,
        BlendMode::Overlay => Mix::Overlay,
        BlendMode::Darken => Mix::Darken,
        BlendMode::Lighten => Mix::Lighten,
        BlendMode::ColorDodge => Mix::ColorDodge,
        BlendMode::ColorBurn => Mix::ColorBurn,
        BlendMode::HardLight => Mix::HardLight,
        BlendMode::SoftLight => Mix::SoftLight,
        BlendMode::Difference => Mix::Difference,
        BlendMode::Exclusion => Mix::Exclusion,
        BlendMode::Hue => Mix::Hue,
        BlendMode::Saturation => Mix::Saturation,
        BlendMode::Color => Mix::Color,
        BlendMode::Luminosity => Mix::Luminosity,
    };
    mix.into()
}
```

Above the tests in `cpu.rs`:

`crates/oxmotion-raster/src/cpu.rs`, above the tests:

```rust
use glifo::FontEmbolden;
use oxmotion_core::{
    DisplayItem, DisplayList, Filter, FrameBuffer, GlyphRun, Layer, Paint, RoundedRect, Shape,
    Transform,
};
use vello_cpu::kurbo::{Affine, Diagonal2, Shape as _};
use vello_cpu::{Glyph, PixmapMut, RenderContext, RenderSettings, Resources};

use crate::convert::{
    affine, blend, color, filter, font, gradient, outline, rect, rounded, without,
};
use crate::{RasterError, Rasterizer};

/// Draws with vello_cpu.
pub struct CpuRasterizer {
    threads: u16,
    /// Reused while the frame size and the number of threads stay the same.
    context: Option<RenderContext>,
    resources: Resources,
}

impl CpuRasterizer {
    /// `threads` extra threads share the work of one frame; 0 draws on the calling
    /// thread. Frames with blurs or blurred shadows always use the calling thread only,
    /// because vello_cpu 0.5 can't filter on several.
    pub fn new(threads: u16) -> Self {
        CpuRasterizer {
            threads,
            context: None,
            resources: Resources::new(),
        }
    }

    /// An empty context for this frame.
    fn context(&mut self, width: u16, height: u16, threads: u16) -> RenderContext {
        if let Some(mut context) = self.context.take()
            && (context.width(), context.height()) == (width, height)
            && context.render_settings().num_threads == threads
        {
            context.reset();
            return context;
        }
        let settings = RenderSettings {
            num_threads: threads,
            ..RenderSettings::default()
        };
        RenderContext::new_with(width, height, settings)
    }
}

impl Rasterizer for CpuRasterizer {
    fn render(&mut self, list: &DisplayList) -> Result<FrameBuffer, RasterError> {
        let side = |pixels: u32| u16::try_from(pixels).ok().filter(|pixels| *pixels > 0);
        let (Some(width), Some(height)) = (side(list.width), side(list.height)) else {
            return Err(RasterError::FrameSize {
                width: list.width,
                height: list.height,
            });
        };
        let threads = if list.items.iter().any(needs_filter) {
            0
        } else {
            self.threads
        };
        let mut context = self.context(width, height, threads);
        let mut painter = Painter {
            context: &mut context,
            resources: &mut self.resources,
            open: Vec::new(),
            clips: Vec::new(),
        };
        for item in &list.items {
            painter.draw(item)?;
        }
        context.flush();
        let mut frame = FrameBuffer::new(list.width, list.height);
        let target = PixmapMut::new(width, height, &mut frame.pixels)
            .expect("the buffer holds 4 bytes for each pixel");
        context.render(target, &mut self.resources);
        self.context = Some(context);
        Ok(frame)
    }
}

/// Whether drawing this item needs one of vello's filter layers.
fn needs_filter(item: &DisplayItem) -> bool {
    match item {
        DisplayItem::Push { layer, .. } => matches!(layer, Layer::Filter(_)),
        DisplayItem::Shadow { std_dev, .. } => *std_dev > 0.0,
        _ => false,
    }
}

/// What a `Pop` has to undo.
enum Open<'a> {
    Clip,
    Group,
    /// With the clips that became layers when the filter started.
    Filter(Vec<Clip<'a>>),
}

/// The shape of a clip and its transform.
type Clip<'a> = (&'a Shape, &'a Transform);

struct Painter<'a, 'list> {
    context: &'a mut RenderContext,
    resources: &'a mut Resources,
    open: Vec<Open<'list>>,
    /// The clip paths in effect, outermost first.
    clips: Vec<Clip<'list>>,
}

impl<'list> Painter<'_, 'list> {
    fn draw(&mut self, item: &'list DisplayItem) -> Result<(), RasterError> {
        match item {
            DisplayItem::Fill {
                shape,
                paint,
                transform,
            } => {
                self.context.set_transform(affine(transform));
                self.set_paint(paint);
                self.fill(shape);
            }
            DisplayItem::Shadow {
                shape,
                std_dev,
                color: c,
                cutout,
                transform,
            } => {
                self.context.set_transform(affine(transform));
                self.context.set_paint(color(*c));
                self.shadow(shape, *std_dev, cutout, transform);
            }
            DisplayItem::Glyphs { run, transform } => self.glyphs(run, transform)?,
            DisplayItem::Push { layer, transform } => self.push(layer, transform),
            DisplayItem::Pop => self.pop(),
        }
        Ok(())
    }

    fn set_paint(&mut self, paint: &Paint) {
        match paint {
            Paint::Solid(c) => self.context.set_paint(color(*c)),
            Paint::Gradient(g) => {
                let (gradient, transform) = gradient(g);
                self.context.set_paint(gradient);
                self.context.set_paint_transform(transform);
            }
        }
    }

    fn fill(&mut self, shape: &Shape) {
        self.context.fill_path(&outline(shape));
        self.context.reset_paint_transform();
    }

    /// Draws a blurred shape with the current paint, except inside `cutout`.
    ///
    /// vello can also draw a blurred rounded rectangle directly, without a filter. That
    /// isn't faster, and its falloff differs visibly from the Gaussian CSS asks for.
    fn shadow(
        &mut self,
        shape: &RoundedRect,
        std_dev: f32,
        cutout: &RoundedRect,
        transform: &Transform,
    ) {
        // A Gaussian is close to 0 after 3 standard deviations.
        let reach = f64::from(std_dev) * 3.0 + 1.0;
        let area = rect(shape).inflate(reach, reach);
        let outside = without(area.union(rect(cutout)).to_path(0.1), cutout);
        let path = rounded(shape);
        if std_dev == 0.0 {
            self.context.push_clip_path(&outside);
            self.context.fill_path(&path);
            self.context.pop_clip();
            return;
        }
        let clips = self.clips_to_layers();
        self.context.set_transform(affine(transform));
        self.context.push_clip_layer(&outside);
        self.context
            .push_filter_layer(filter(Filter::Blur { std_dev }));
        self.context.fill_path(&path);
        self.context.pop_layer();
        self.context.pop_layer();
        self.layers_to_clips(clips);
    }

    fn glyphs(&mut self, run: &GlyphRun, transform: &Transform) -> Result<(), RasterError> {
        self.context.set_transform(affine(transform));
        self.context.set_paint(color(run.color));
        let mut builder = self
            .context
            .glyph_run(self.resources, &font(&run.font))
            .font_size(run.size)
            // Hinting moves outlines to whole pixels, so text would wobble while it
            // scales or moves.
            .hint(false)
            .normalized_coords(&run.variations);
        if run.synthetic_bold {
            // Both sides of every stem together get 1/24 of the font size.
            let amount = f64::from(run.size) / 48.0;
            builder = builder.font_embolden(FontEmbolden::new(Diagonal2::new(amount, amount)));
        }
        if let Some(degrees) = run.synthetic_slant {
            let slant = f64::from(degrees).to_radians().tan();
            builder = builder.glyph_transform(Affine::skew(-slant, 0.0));
        }
        let glyphs = run.glyphs.iter().map(|g| Glyph {
            id: g.id,
            x: g.x,
            y: g.y,
        });
        builder
            .fill_glyphs(glyphs)
            .map_err(|error| RasterError::Glyphs {
                text: run.text.clone(),
                reason: error.to_string(),
            })
    }

    fn push(&mut self, layer: &'list Layer, transform: &'list Transform) {
        self.context.set_transform(affine(transform));
        let open = match layer {
            Layer::Group {
                opacity,
                blend: mode,
            } => {
                self.context
                    .push_layer(None, Some(blend(*mode)), Some(*opacity), None, None);
                Open::Group
            }
            Layer::Filter(f) => {
                let clips = self.clips_to_layers();
                self.context.set_transform(affine(transform));
                self.context.push_filter_layer(filter(*f));
                Open::Filter(clips)
            }
            Layer::Clip(shape) => {
                self.push_clip((shape, transform));
                Open::Clip
            }
        };
        self.open.push(open);
    }

    fn pop(&mut self) {
        match self.open.pop() {
            Some(Open::Clip) => {
                self.context.pop_clip();
                self.clips.pop();
            }
            Some(Open::Group) => self.context.pop_layer(),
            Some(Open::Filter(clips)) => {
                self.context.pop_layer();
                self.layers_to_clips(clips);
            }
            None => {}
        }
    }

    /// Replaces the clip paths in effect with clip layers, and returns them.
    ///
    /// vello applies a clip path to each shape when it is drawn, which is before a
    /// filter: a blur would then spill over the clip's edge. A clip layer applies to the
    /// filtered result. It can't be used everywhere, because blend modes inside it don't
    /// see what is below.
    fn clips_to_layers(&mut self) -> Vec<Clip<'list>> {
        let clips = std::mem::take(&mut self.clips);
        for _ in &clips {
            self.context.pop_clip();
        }
        for (shape, transform) in &clips {
            self.context.set_transform(affine(transform));
            self.context.push_clip_layer(&outline(shape));
        }
        clips
    }

    /// Undoes `clips_to_layers`, once the filter's own layer is closed.
    fn layers_to_clips(&mut self, clips: Vec<Clip<'list>>) {
        for _ in &clips {
            self.context.pop_layer();
        }
        for clip in clips {
            self.push_clip(clip);
        }
    }

    fn push_clip(&mut self, (shape, transform): Clip<'list>) {
        self.context.set_transform(affine(transform));
        self.context.push_clip_path(&outline(shape));
        self.clips.push((shape, transform));
    }
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-raster`
Expected: 14 tests pass.

- [ ] **Step 5: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml Cargo.lock crates/oxmotion-raster
git commit -m "feat(raster): draw display lists with vello_cpu"
```

---

### Task 9: Project files and `FrameRenderer`

`read_asset` is the one way to read a file that a project names. It walks the folders name by name, so `inter.ttf` for `Inter.ttf` fails on Windows and macOS too, and no path can leave the project. Images will use it in milestone 3. `FrameRenderer` is everything one thread needs to render frames.

**Files:**
- Create: `crates/oxmotion-media/Cargo.toml`, `src/lib.rs`, `src/asset.rs`
- Create: `crates/oxmotion-render/Cargo.toml`, `src/lib.rs`, `src/error.rs`, `src/frame.rs`, `src/image.rs`, `src/warnings.rs`
- Modify: `Cargo.toml`
- Test: `crates/oxmotion-render/tests/render.rs`

**Interfaces:**
- Consumes: `QuickJsEngine`, `JsEngine`, `LoadOptions`, `JsError` (plan 1a, Task 2), `SceneBuilder`, `FontLibrary` (Tasks 5 and 7), `CpuRasterizer` (Task 8).
- Produces:
  - `oxmotion_media::read_asset(root: &Path, path: &str) -> Result<Vec<u8>, AssetError>`
  - From `oxmotion_render`:
    - `FrameRenderer::load(root: &Path, entry: &str, options: RenderOptions) -> Result<Self, RenderError>`, `compositions()`, `load_warnings()`, `render(&mut self, composition: &str, frame: u32) -> Result<RenderedFrame, RenderError>`, `scene(…) -> Result<(ElementTree, Scene), RenderError>`
    - `RenderOptions { js: LoadOptions, system_fonts: bool, raster_threads: u16 }`, `RenderedFrame { pixels: FrameBuffer, warnings: Vec<Warning> }`
    - `on_render_thread<T: Send>(work: impl FnOnce() -> T + Send) -> T`, a thread with a 16 MiB stack
    - `encode_png(&FrameBuffer) -> Vec<u8>`, `WarningLog` with `add` and `Display`, `RenderError`, and the re-exports `JsError` and `LoadOptions`

- [ ] **Step 1: Add the crates with failing tests**

`Cargo.toml`:

```diff
@@ -12,4 +12,8 @@ repository = "https://github.com/ezrabrilliant/oxmotion"
 [workspace.dependencies]
 oxmotion-core = { path = "crates/oxmotion-core" }
+oxmotion-js = { path = "crates/oxmotion-js" }
+oxmotion-media = { path = "crates/oxmotion-media" }
+oxmotion-raster = { path = "crates/oxmotion-raster" }
+oxmotion-scene = { path = "crates/oxmotion-scene" }
 # oxc and rquickjs change their APIs between minor versions, so they are pinned exactly.
 oxc = { version = "=0.162.0", features = ["transformer", "semantic", "codegen"] }
@@ -26,4 +30,5 @@ vello_cpu = { version = "=0.5.0", default-features = false, features = ["std", "
 # vello_cpu's glyph renderer, for the one type vello_cpu doesn't re-export (FontEmbolden).
 glifo = { version = "=0.6.0", default-features = false }
+png = "0.18"
 serde = { version = "1", features = ["derive"] }
 serde_json = "1"
```

`crates/oxmotion-media/Cargo.toml`:

```toml
[package]
name = "oxmotion-media"
description = "Reads the files an oxmotion project uses"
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

`crates/oxmotion-media/src/lib.rs`:

```rust
//! Reads the files a project uses. For now these are fonts; images, SVGs and media
//! clips will use the same rules.

mod asset;

pub use asset::{AssetError, read_asset};
```

`crates/oxmotion-media/src/asset.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("public/fonts")).unwrap();
        fs::write(dir.path().join("public/fonts/Inter.ttf"), "font").unwrap();
        dir
    }

    fn error(path: &str) -> String {
        read_asset(project().path(), path).unwrap_err().to_string()
    }

    #[test]
    fn reads_files_inside_the_project() {
        let dir = project();
        for path in ["public/fonts/Inter.ttf", "./public//fonts/Inter.ttf"] {
            assert_eq!(read_asset(dir.path(), path).unwrap(), b"font");
        }
    }

    #[test]
    fn missing_files_are_named() {
        assert_eq!(
            error("public/fonts/Arial.ttf"),
            "public/fonts/Arial.ttf doesn't exist"
        );
        assert_eq!(error("nope/Inter.ttf"), "nope/Inter.ttf doesn't exist");
        assert_eq!(
            error("public/fonts/Inter.ttf/x"),
            "public/fonts/Inter.ttf/x doesn't exist"
        );
        assert_eq!(error("."), ". doesn't exist");
    }

    #[test]
    fn upper_and_lower_case_must_match_on_every_platform() {
        assert_eq!(
            error("Public/fonts/inter.TTF"),
            "Public/fonts/inter.TTF doesn't exist, but public/fonts/Inter.ttf does; upper and lower case must match"
        );
    }

    #[test]
    fn paths_cannot_leave_the_project() {
        for path in [
            "../secret.ttf",
            "public/../../secret.ttf",
            "/etc/passwd",
            "C:/Windows/Fonts/arial.ttf",
            "public\\fonts\\Inter.ttf",
        ] {
            assert_eq!(
                error(path),
                format!(
                    "{path} isn't a path inside the project; write it relative to the project folder, with forward slashes"
                )
            );
        }
        assert_eq!(
            error("https://example.com/Inter.ttf"),
            "https://example.com/Inter.ttf is a web address; download the file into public/ and use staticFile()"
        );
    }

    #[test]
    fn folders_are_not_files() {
        assert!(error("public/fonts").starts_with("can't read public/fonts: "));
    }
}
```

`crates/oxmotion-render/Cargo.toml`:

```toml
[package]
name = "oxmotion-render"
description = "Renders the frames of an oxmotion project; the Rust API for embedding oxmotion"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true

[dependencies]
oxmotion-core.workspace = true
oxmotion-js.workspace = true
oxmotion-media.workspace = true
oxmotion-raster.workspace = true
oxmotion-scene.workspace = true
png.workspace = true
thiserror.workspace = true

[dev-dependencies]
tempfile.workspace = true

[lints]
workspace = true
```

`crates/oxmotion-render/src/lib.rs`:

````rust
//! Renders the frames of an oxmotion project.
//!
//! ```no_run
//! use std::path::Path;
//! use oxmotion_render::{FrameRenderer, RenderOptions, encode_png, on_render_thread};
//!
//! let png = on_render_thread(|| {
//!     let mut renderer =
//!         FrameRenderer::load(Path::new("my-video"), "src/index.tsx", RenderOptions::default())?;
//!     let frame = renderer.render("Intro", 45)?;
//!     Ok::<_, oxmotion_render::RenderError>(encode_png(&frame.pixels))
//! })?;
//! # Ok::<(), oxmotion_render::RenderError>(())
//! ```

mod error;
mod frame;
mod image;
mod warnings;

pub use error::RenderError;
pub use frame::{FrameRenderer, RenderOptions, RenderedFrame, on_render_thread};
pub use image::encode_png;
pub use oxmotion_js::{JsError, LoadOptions};
pub use warnings::WarningLog;
````

`crates/oxmotion-render/src/image.rs`, at the end:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_divided_by_their_alpha() {
        assert_eq!(unpremultiply([128, 0, 64, 128]), [255, 0, 128, 128]);
        assert_eq!(unpremultiply([10, 20, 30, 255]), [10, 20, 30, 255]);
        assert_eq!(unpremultiply([0, 0, 0, 0]), [0; 4]);
    }

    #[test]
    fn the_file_decodes_to_the_same_image() {
        let mut frame = FrameBuffer::new(2, 1);
        frame.pixels = vec![255, 0, 0, 255, 0, 64, 0, 128];
        let file = encode_png(&frame);
        let mut reader = png::Decoder::new(std::io::Cursor::new(file))
            .read_info()
            .unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut decoded).unwrap();
        assert_eq!((info.width, info.height), (2, 1));
        assert_eq!(decoded, [255, 0, 0, 255, 0, 128, 0, 128]);
    }
}
```

`crates/oxmotion-render/src/warnings.rs`, at the end:

```rust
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
```

`crates/oxmotion-render/tests/render.rs`:

```rust
use std::path::Path;

use oxmotion_core::CompositionInfo;
use oxmotion_render::{FrameRenderer, RenderError, RenderOptions, on_render_thread};

const ENTRY: &str = r#"import { Composition } from "oxmotion";
import { Main } from "./Main";
export default <Composition id="Main" component={Main} width={40} height={30} fps={30} durationInFrames={30} />;
"#;

/// Writes a project whose `src/Main.tsx` is `main`, with a font in `public/`.
fn project(main: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, contents: &[u8]| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    };
    write("src/index.tsx", ENTRY.as_bytes());
    write("src/Main.tsx", main.as_bytes());
    write(
        "public/Quicksand.ttf",
        include_bytes!("../../../tests/fonts/Quicksand.ttf"),
    );
    write("public/broken.ttf", b"not a font");
    dir
}

fn load(root: &Path) -> Result<FrameRenderer, RenderError> {
    let options = RenderOptions {
        system_fonts: false,
        ..RenderOptions::default()
    };
    FrameRenderer::load(root, "src/index.tsx", options)
}

/// The error of rendering frame 3 of a project.
fn error(main: &str) -> String {
    let dir = project(main);
    on_render_thread(|| {
        load(dir.path())
            .and_then(|mut renderer| renderer.render("Main", 3))
            .unwrap_err()
            .to_string()
    })
}

#[test]
fn renders_a_frame_from_tsx_to_pixels() {
    let dir = project(
        "import { Fill, Box, useCurrentFrame } from \"oxmotion\";\n\
         export const Main = () => (\n\
           <Fill style={{ background: \"white\" }}>\n\
             <Box style={{ width: useCurrentFrame() * 10, height: 10, background: \"#f00\", zIndex: 1 }} />\n\
           </Fill>\n\
         );\n",
    );
    on_render_thread(|| {
        let mut renderer = load(dir.path()).unwrap();
        let ids: Vec<&CompositionInfo> = renderer.compositions().iter().collect();
        assert_eq!(ids[0].id, "Main");
        // Any order works.
        let frame = renderer.render("Main", 2).unwrap();
        assert_eq!((frame.pixels.width, frame.pixels.height), (40, 30));
        assert_eq!(frame.pixels.pixel(19, 5), [255, 0, 0, 255]);
        assert_eq!(frame.pixels.pixel(20, 5), [255; 4]);
        assert_eq!(frame.warnings.len(), 1);
        assert_eq!(
            frame.warnings[0].message,
            "<Box> style.zIndex isn't supported, so it has no effect"
        );
        let first = renderer.render("Main", 0).unwrap();
        assert_eq!(first.pixels.pixel(0, 5), [255; 4]);
    });
}

#[test]
fn loaded_fonts_can_be_used_by_their_family_name() {
    let dir = project(
        "import { Text, loadFont, staticFile } from \"oxmotion\";\n\
         loadFont({ family: \"Brand\", src: staticFile(\"Quicksand.ttf\") });\n\
         export const Main = () => <Text style={{ fontFamily: \"Brand\", fontSize: 30 }}>H</Text>;\n",
    );
    on_render_thread(|| {
        let frame = load(dir.path()).unwrap().render("Main", 0).unwrap();
        assert!(frame.pixels.pixels.iter().any(|byte| *byte > 0));
        assert!(frame.warnings.is_empty());
    });
}

#[test]
fn font_problems_point_at_the_load_font_call() {
    let with_src = |src: &str| {
        error(&format!(
            "import {{ loadFont, staticFile }} from \"oxmotion\";\n\
             loadFont({{ family: \"Brand\", src: staticFile(\"{src}\") }});\n\
             export const Main = () => null;\n"
        ))
    };
    for (src, expected) in [
        (
            "quicksand.ttf",
            "can't load the font \"Brand\": public/quicksand.ttf doesn't exist, but public/Quicksand.ttf does; upper and lower case must match",
        ),
        (
            "missing.ttf",
            "can't load the font \"Brand\": public/missing.ttf doesn't exist",
        ),
        (
            "broken.ttf",
            "can't load the font \"Brand\": public/broken.ttf isn't a TrueType or OpenType font (WOFF and WOFF2 files aren't supported)",
        ),
    ] {
        let error = with_src(src);
        assert!(error.starts_with("src/Main.tsx:2:"), "{error}");
        assert!(error.ends_with(&format!(": {expected}")), "{error}");
    }
}

#[test]
fn an_unknown_family_names_the_frame_and_the_element() {
    assert_eq!(
        error(
            "import { Text } from \"oxmotion\";\n\
             export const Main = () => (\n  <Text style={{ fontFamily: \"Intre\" }}>Hi</Text>\n);\n"
        ),
        "frame 3: src/Main.tsx:3:3: there is no font family \"Intre\"; no fonts are available, so load one with loadFont()"
    );
}

#[test]
fn js_errors_pass_through() {
    let error = error("export const Main = () => { throw new Error(\"boom\"); };\n");
    assert!(
        error.starts_with("frame 3 · <Main>\nError: boom"),
        "{error}"
    );
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion-media -p oxmotion-render`
Expected: it doesn't compile: `unresolved imports 'asset::AssetError', 'asset::read_asset'`.

- [ ] **Step 3: Implement reading files**

Above the tests in `asset.rs`:

`crates/oxmotion-media/src/asset.rs`, above the tests:

```rust
use std::fs;
use std::path::{Path, PathBuf};

/// Why a file named in the project's code can't be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AssetError {
    #[error("{path} is a web address; download the file into public/ and use staticFile()")]
    Url { path: String },

    #[error(
        "{path} isn't a path inside the project; write it relative to the project folder, with forward slashes"
    )]
    OutsideProject { path: String },

    #[error("{path} doesn't exist")]
    NotFound { path: String },

    /// Windows and macOS would open the file anyway, but Linux wouldn't.
    #[error("{path} doesn't exist, but {actual} does; upper and lower case must match")]
    WrongCase { path: String, actual: String },

    #[error("can't read {path}: {message}")]
    Unreadable { path: String, message: String },
}

/// Reads a file of the project at `root`. `path` is relative to `root` and uses forward
/// slashes, like the paths `staticFile()` returns.
pub fn read_asset(root: &Path, path: &str) -> Result<Vec<u8>, AssetError> {
    let file = locate(root, path)?;
    fs::read(&file).map_err(|error| unreadable(path, &error))
}

fn unreadable(path: &str, error: &std::io::Error) -> AssetError {
    AssetError::Unreadable {
        path: path.to_string(),
        message: error.to_string(),
    }
}

/// Finds the file by walking down from `root` one name at a time, comparing each name
/// with what the folder really contains.
fn locate(root: &Path, path: &str) -> Result<PathBuf, AssetError> {
    let owned = || path.to_string();
    if path.contains("://") {
        return Err(AssetError::Url { path: owned() });
    }
    let names: Vec<&str> = path
        .split('/')
        .filter(|n| !matches!(*n, "" | "."))
        .collect();
    // `\` and `:` could name another folder or drive on Windows.
    let escapes = |name: &&str| *name == ".." || name.contains(['\\', ':', '\0']);
    if path.starts_with('/') || names.iter().any(escapes) {
        return Err(AssetError::OutsideProject { path: owned() });
    }
    if names.is_empty() {
        return Err(AssetError::NotFound { path: owned() });
    }

    let mut file = root.to_path_buf();
    let mut actual = Vec::with_capacity(names.len());
    for name in &names {
        let Ok(entries) = fs::read_dir(&file) else {
            return Err(AssetError::NotFound { path: owned() });
        };
        let mut other_case = None;
        let mut exact = false;
        for entry in entries.flatten() {
            let entry = entry.file_name();
            let Some(entry) = entry.to_str() else {
                continue;
            };
            if entry == *name {
                exact = true;
                break;
            }
            if entry.to_lowercase() == name.to_lowercase() {
                other_case = Some(entry.to_string());
            }
        }
        let found = match other_case {
            _ if exact => (*name).to_string(),
            Some(other) => other,
            None => return Err(AssetError::NotFound { path: owned() }),
        };
        file.push(&found);
        actual.push(found);
    }
    if actual != names {
        return Err(AssetError::WrongCase {
            path: owned(),
            actual: actual.join("/"),
        });
    }
    Ok(file)
}
```

- [ ] **Step 4: Implement the renderer**

`crates/oxmotion-render/src/error.rs`:

```rust
use oxmotion_core::SourceLocation;
use oxmotion_js::JsError;
use oxmotion_media::AssetError;
use oxmotion_raster::RasterError;
use oxmotion_scene::SceneError;

/// Why a project can't be loaded or a frame can't be rendered.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error(transparent)]
    Js(#[from] JsError),

    #[error("{}can't load the font \"{family}\": {error}", prefix(location.as_ref()))]
    FontFile {
        family: String,
        location: Option<SourceLocation>,
        error: AssetError,
    },

    /// A font file that isn't a font.
    #[error(transparent)]
    Font(SceneError),

    #[error("frame {frame}: {error}")]
    Scene { frame: u32, error: SceneError },

    #[error("frame {frame}: {error}")]
    Raster { frame: u32, error: RasterError },
}

fn prefix(location: Option<&SourceLocation>) -> String {
    location.map(|l| format!("{l}: ")).unwrap_or_default()
}
```

`crates/oxmotion-render/src/frame.rs`:

```rust
use std::path::Path;

use oxmotion_core::{CompositionInfo, ElementTree, FontRegistration, FrameBuffer, Warning};
use oxmotion_js::{JsEngine, JsError, LoadOptions, QuickJsEngine};
use oxmotion_raster::{CpuRasterizer, Rasterizer};
use oxmotion_scene::{FontLibrary, Scene, SceneBuilder};

use crate::RenderError;

/// The stack of a render thread. The JS engine uses up to 8 MiB of it by default.
const STACK_BYTES: usize = 16 << 20;

#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub js: LoadOptions,
    /// Whether `fontFamily` can name fonts installed on this machine.
    pub system_fonts: bool,
    /// Extra threads that share the drawing of one frame; 0 draws on the calling thread.
    pub raster_threads: u16,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            js: LoadOptions::default(),
            system_fonts: true,
            raster_threads: 0,
        }
    }
}

/// One frame's pixels, and what is worth telling the user about it.
#[derive(Debug)]
pub struct RenderedFrame {
    pub pixels: FrameBuffer,
    pub warnings: Vec<Warning>,
}

/// Renders any frame of a project, in any order. It isn't `Send`: each thread that
/// renders has its own. Use `on_render_thread` for a thread with enough stack.
pub struct FrameRenderer {
    engine: QuickJsEngine,
    scenes: SceneBuilder,
    rasterizer: CpuRasterizer,
}

impl FrameRenderer {
    /// Loads the project at `root`, whose compositions are registered in `entry` (such as
    /// `src/index.tsx`), and its fonts.
    pub fn load(root: &Path, entry: &str, options: RenderOptions) -> Result<Self, RenderError> {
        let engine = QuickJsEngine::load(root, entry, options.js)?;
        let fonts = load_fonts(root, engine.fonts(), options.system_fonts)?;
        Ok(FrameRenderer {
            engine,
            scenes: SceneBuilder::new(fonts),
            rasterizer: CpuRasterizer::new(options.raster_threads),
        })
    }

    pub fn compositions(&self) -> &[CompositionInfo] {
        self.engine.compositions()
    }

    /// Problems found while loading that didn't stop it.
    pub fn load_warnings(&self) -> &[Warning] {
        self.engine.load_warnings()
    }

    pub fn render(&mut self, composition: &str, frame: u32) -> Result<RenderedFrame, RenderError> {
        let (_, scene) = self.scene(composition, frame)?;
        let pixels = self
            .rasterizer
            .render(&scene.display_list)
            .map_err(|error| RenderError::Raster { frame, error })?;
        Ok(RenderedFrame {
            pixels,
            warnings: scene.warnings,
        })
    }

    /// A frame's elements and what they draw, without drawing it. The warnings are the
    /// ones `render` returns.
    pub fn scene(
        &mut self,
        composition: &str,
        frame: u32,
    ) -> Result<(ElementTree, Scene), RenderError> {
        let output = self.engine.render_frame(composition, frame)?;
        let (width, height) = self
            .compositions()
            .iter()
            .find(|c| c.id == composition)
            .map(|c| (c.width, c.height))
            .ok_or_else(|| {
                JsError::Internal(format!("{composition} was rendered but isn't listed"))
            })?;
        let mut scene = self
            .scenes
            .build(&output.tree, width, height)
            .map_err(|error| RenderError::Scene { frame, error })?;
        let mut warnings = output.warnings;
        warnings.append(&mut scene.warnings);
        scene.warnings = warnings;
        Ok((output.tree, scene))
    }
}

/// Reads the files of every `loadFont()` call.
fn load_fonts(
    root: &Path,
    registrations: &[FontRegistration],
    system_fonts: bool,
) -> Result<FontLibrary, RenderError> {
    let mut fonts = if system_fonts {
        FontLibrary::with_system_fonts()
    } else {
        FontLibrary::without_system_fonts()
    };
    for font in registrations {
        let bytes =
            oxmotion_media::read_asset(root, &font.src).map_err(|error| RenderError::FontFile {
                family: font.family.clone(),
                location: font.source.clone(),
                error,
            })?;
        fonts.register(font, bytes).map_err(RenderError::Font)?;
    }
    Ok(fonts)
}

/// Runs `work` on a thread whose stack is large enough for deeply nested components,
/// and waits for it.
pub fn on_render_thread<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("oxmotion-render".into())
            .stack_size(STACK_BYTES)
            .spawn_scoped(scope, work)
            .expect("the system can start a thread");
        thread
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}
```

Above the tests in `image.rs` and `warnings.rs`:

`crates/oxmotion-render/src/image.rs`, above the tests:

```rust
use oxmotion_core::FrameBuffer;

/// Encodes a frame as a PNG file. Transparent areas stay transparent.
pub fn encode_png(frame: &FrameBuffer) -> Vec<u8> {
    let mut pixels = frame.pixels.clone();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        *pixel = unpremultiply(*pixel);
    }
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, frame.width, frame.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixels))
        .expect("writing to memory can't fail, and the data fits the header");
    file
}

/// PNG stores colours that aren't multiplied by their alpha.
fn unpremultiply([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    if a == 0 {
        return [0; 4];
    }
    let [wide_a, half] = [u16::from(a), u16::from(a) / 2];
    let [r, g, b] = [r, g, b].map(|c| ((u16::from(c) * 255 + half) / wide_a).min(255) as u8);
    [r, g, b, a]
}
```

`crates/oxmotion-render/src/warnings.rs`, above the tests:

```rust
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
```

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-media -p oxmotion-render`
Expected: 14 tests pass: 5 in media, 8 in render, and 1 documentation test.

- [ ] **Step 6: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 7: Commit**

```bash
git add Cargo.toml Cargo.lock crates/oxmotion-media crates/oxmotion-render
git commit -m "feat(render): render frames of a project from TSX to pixels"
```

---

### Task 10: `oxmotion still`

The project is the current folder, and its entry is `src/index.tsx`. The image goes to `out/<composition>.png` unless `-o` says otherwise. The path is printed on stdout, and warnings and errors go to stderr.

**Files:**
- Create: `crates/oxmotion/Cargo.toml`, `src/main.rs`, `src/still.rs`
- Modify: `Cargo.toml`
- Test: `crates/oxmotion/tests/still.rs`

**Interfaces:**
- Consumes: `FrameRenderer`, `RenderOptions`, `LoadOptions`, `on_render_thread`, `encode_png`, `WarningLog`, `RenderError`, `JsError` (Task 9).
- Produces: the `oxmotion` binary: `oxmotion still <composition> [--frame <n>] [-o <file.png>] [--props <json|file>]`. `CliError::{Usage, Render}` maps to exit codes 2 and 1, and plan 1c's `render` command uses it too.

- [ ] **Step 1: Write the failing tests**

`Cargo.toml`:

```diff
@@ -15,4 +15,5 @@ oxmotion-js = { path = "crates/oxmotion-js" }
 oxmotion-media = { path = "crates/oxmotion-media" }
 oxmotion-raster = { path = "crates/oxmotion-raster" }
+oxmotion-render = { path = "crates/oxmotion-render" }
 oxmotion-scene = { path = "crates/oxmotion-scene" }
 # oxc and rquickjs change their APIs between minor versions, so they are pinned exactly.
@@ -30,4 +31,5 @@ vello_cpu = { version = "=0.5.0", default-features = false, features = ["std", "
 # vello_cpu's glyph renderer, for the one type vello_cpu doesn't re-export (FontEmbolden).
 glifo = { version = "=0.6.0", default-features = false }
+clap = { version = "4.6", features = ["derive"] }
 png = "0.18"
 serde = { version = "1", features = ["derive"] }
```

`crates/oxmotion/Cargo.toml`:

```toml
[package]
name = "oxmotion"
description = "Programmatic video in TSX, rendered natively: no browser, no Node.js"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true

[dependencies]
clap.workspace = true
oxmotion-render.workspace = true
serde_json.workspace = true

[dev-dependencies]
png.workspace = true
tempfile.workspace = true

[lints]
workspace = true
```

Create `crates/oxmotion/src/main.rs` with only `fn main() {}`, so that the tests have a binary to run.

`crates/oxmotion/tests/still.rs`:

```rust
use std::path::Path;
use std::process::Command;

const INDEX: &str = r#"import { Box, Composition, Fill, useCurrentFrame } from "oxmotion";

function Main({ color }: { color: string }) {
  return (
    <Fill style={{ background: color }}>
      <Box style={{ width: useCurrentFrame(), height: 5, background: "blue", zIndex: 1 }} />
      <Box style={{ zIndex: 1 }} />
    </Fill>
  );
}

export default (
  <Composition id="Main" component={Main} width={20} height={10} fps={30} durationInFrames={30}
    defaultProps={{ color: "red" }} />
);
"#;

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/index.tsx"), INDEX).unwrap();
    dir
}

struct Output {
    code: i32,
    stdout: String,
    stderr: String,
}

/// Runs `oxmotion` in `folder`.
fn oxmotion(folder: &Path, args: &[&str]) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_oxmotion"))
        .current_dir(folder)
        .args(args)
        .output()
        .unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap().replace('\\', "/");
    Output {
        code: output.status.code().unwrap(),
        stdout: text(output.stdout),
        stderr: text(output.stderr),
    }
}

/// The RGBA pixel at (x, y) of a PNG file.
fn pixel(path: &Path, x: usize, y: usize) -> [u8; 4] {
    let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (20, 10));
    pixels[(y * 20 + x) * 4..][..4].try_into().unwrap()
}

#[test]
fn writes_a_png_and_lists_each_warning_once() {
    let dir = project();
    let output = oxmotion(dir.path(), &["still", "Main", "--frame", "8"]);
    assert_eq!(output.stdout, "out/Main.png (20x10, frame 8)\n");
    assert_eq!(
        output.stderr,
        "\
warning: src/index.tsx:6:7: <Box> style.zIndex isn't supported, so it has no effect
warning: src/index.tsx:7:7: <Box> style.zIndex isn't supported, so it has no effect
"
    );
    assert_eq!(output.code, 0);
    let image = dir.path().join("out/Main.png");
    assert_eq!(pixel(&image, 7, 2), [0, 0, 255, 255]);
    assert_eq!(pixel(&image, 8, 2), [255, 0, 0, 255]);
}

#[test]
fn props_come_from_json_or_a_file() {
    let dir = project();
    std::fs::write(dir.path().join("props.json"), r#"{ "color": "lime" }"#).unwrap();
    for (props, expected) in [
        (r#"{"color":"white"}"#, [255, 255, 255, 255]),
        ("props.json", [0, 255, 0, 255]),
    ] {
        let args = ["still", "Main", "--props", props, "-o", "a/b/still.PNG"];
        let output = oxmotion(dir.path(), &args);
        assert_eq!(output.code, 0, "{}", output.stderr);
        assert_eq!(pixel(&dir.path().join("a/b/still.PNG"), 15, 8), expected);
    }
}

#[test]
fn wrong_arguments_exit_with_2() {
    let dir = project();
    for (args, message) in [
        (
            &["still", "Intro"][..],
            "error: there is no composition \"Intro\"; available: Main\n",
        ),
        (
            &["still", "Main", "--frame", "30"],
            "error: composition \"Main\" has 30 frames, so frame 30 doesn't exist\n",
        ),
        (
            &["still", "Main", "-o", "still.jpg"],
            "error: a still is a PNG image, so still.jpg must end in .png\n",
        ),
        (
            &["still", "Main", "--props", "{color}"],
            "error: --props isn't valid JSON: key must be a string at line 1 column 2\n",
        ),
    ] {
        let output = oxmotion(dir.path(), args);
        assert_eq!((output.code, output.stderr.as_str()), (2, message));
        assert_eq!(output.stdout, "");
    }
    assert!(!dir.path().join("out").exists());

    let missing = oxmotion(dir.path(), &["still", "Main", "--props", "none.json"]);
    assert_eq!(missing.code, 2);
    let expected = "error: can't read the props file none.json: ";
    assert!(missing.stderr.starts_with(expected), "{}", missing.stderr);

    let elsewhere = oxmotion(&dir.path().join("src"), &["still", "Main"]);
    assert_eq!(elsewhere.code, 2);
    let expected = "error: there is no src/index.tsx in ";
    assert!(
        elsewhere.stderr.starts_with(expected),
        "{}",
        elsewhere.stderr
    );
}

#[test]
fn a_project_that_fails_to_render_exits_with_1() {
    let dir = project();
    std::fs::write(dir.path().join("src/index.tsx"), "export default 5 +;").unwrap();
    let output = oxmotion(dir.path(), &["still", "Main"]);
    assert_eq!(output.code, 1);
    let expected = "error: src/index.tsx:1:19: ";
    assert!(output.stderr.starts_with(expected), "{}", output.stderr);
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p oxmotion`
Expected: 4 tests fail, because the empty program prints nothing and always exits with 0.

- [ ] **Step 3: Implement the command**

Replace `crates/oxmotion/src/main.rs` with:

`crates/oxmotion/src/main.rs`:

```rust
//! The `oxmotion` command.

mod still;

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use oxmotion_render::{JsError, RenderError};

/// Programmatic video in TSX, rendered natively.
#[derive(Parser)]
#[command(version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Render one frame as a PNG image
    Still(still::StillArgs),
}

/// Why a command failed, which decides the exit code.
enum CliError {
    /// Something in the command or on this machine has to change: exit code 2, the same
    /// as clap uses for bad flags.
    Usage(String),
    /// The project couldn't be rendered: exit code 1.
    Render(String),
}

impl From<RenderError> for CliError {
    fn from(error: RenderError) -> Self {
        let message = error.to_string();
        match error {
            RenderError::Js(
                JsError::UnknownComposition { .. }
                | JsError::FrameOutOfRange { .. }
                | JsError::InvalidInputProps { .. },
            ) => CliError::Usage(message),
            _ => CliError::Render(message),
        }
    }
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Still(args) => still::run(&args),
    };
    let (message, code) = match result {
        Ok(()) => return ExitCode::SUCCESS,
        Err(CliError::Render(message)) => (message, 1),
        Err(CliError::Usage(message)) => (message, 2),
    };
    eprintln!("error: {message}");
    ExitCode::from(code)
}
```

`crates/oxmotion/src/still.rs`:

```rust
use std::path::{Path, PathBuf};

use clap::Args;
use oxmotion_render::{
    FrameRenderer, LoadOptions, RenderError, RenderOptions, WarningLog, encode_png,
    on_render_thread,
};

use crate::CliError;

/// The file that registers the compositions.
const ENTRY: &str = "src/index.tsx";

#[derive(Args)]
pub struct StillArgs {
    /// The id of the <Composition> to render
    composition: String,

    /// The frame to render; the first one is 0
    #[arg(long, default_value_t = 0)]
    frame: u32,

    /// Where to write the image [default: out/<composition>.png]
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Props that override defaultProps: a JSON object, or a file that contains one
    #[arg(long, value_name = "JSON|FILE")]
    props: Option<String>,
}

pub fn run(args: &StillArgs) -> Result<(), CliError> {
    let output = match &args.output {
        Some(path) => path.clone(),
        None => Path::new("out").join(format!("{}.png", args.composition)),
    };
    let is_png = |extension: &std::ffi::OsStr| extension.eq_ignore_ascii_case("png");
    if !output.extension().is_some_and(is_png) {
        return Err(CliError::Usage(format!(
            "a still is a PNG image, so {} must end in .png",
            output.display()
        )));
    }
    let root = std::env::current_dir()
        .map_err(|e| CliError::Usage(format!("can't find the current folder: {e}")))?;
    if !root.join(ENTRY).is_file() {
        return Err(CliError::Usage(format!(
            "there is no {ENTRY} in {}; run oxmotion in your project's folder",
            root.display()
        )));
    }
    let options = RenderOptions {
        js: LoadOptions {
            input_props: args.props.as_deref().map(read_props).transpose()?,
            ..LoadOptions::default()
        },
        raster_threads: extra_threads(),
        ..RenderOptions::default()
    };

    let mut warnings = WarningLog::default();
    let pixels = on_render_thread(|| {
        let mut renderer = FrameRenderer::load(&root, ENTRY, options)?;
        warnings.add(renderer.load_warnings().iter().cloned());
        let frame = renderer.render(&args.composition, args.frame)?;
        warnings.add(frame.warnings);
        Ok::<_, RenderError>(frame.pixels)
    })?;
    eprint!("{warnings}");

    write(&output, &encode_png(&pixels))
        .map_err(|e| CliError::Render(format!("can't write {}: {e}", output.display())))?;
    println!(
        "{} ({}x{}, frame {})",
        output.display(),
        pixels.width,
        pixels.height,
        args.frame
    );
    Ok(())
}

/// One frame can use every core: this thread and one more for each of the others.
fn extra_threads() -> u16 {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    u16::try_from(cores - 1).unwrap_or(u16::MAX)
}

/// `--props` is JSON when it starts with `{`, and a file name otherwise.
fn read_props(props: &str) -> Result<serde_json::Value, CliError> {
    let (json, origin) = if props.trim_start().starts_with('{') {
        (props.to_string(), "--props".to_string())
    } else {
        let json = std::fs::read_to_string(props)
            .map_err(|e| CliError::Usage(format!("can't read the props file {props}: {e}")))?;
        (json, props.to_string())
    };
    serde_json::from_str(&json)
        .map_err(|e| CliError::Usage(format!("{origin} isn't valid JSON: {e}")))
}

fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, bytes)
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p oxmotion`
Expected: 4 tests pass.

- [ ] **Step 5: Check formatting and lints**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings`
Expected: clean.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml Cargo.lock crates/oxmotion
git commit -m "feat(cli): add oxmotion still"
```

---

### Task 11: Scene snapshots, `cargo xtask bless`, CI and docs

Nine small scenes, each about one feature. For every listed frame the test compares the element tree and display list as text, and the pixels with a PNG. The comparison is exact on x86-64 and allows ±1 per channel elsewhere.

**Files:**
- Create: `tests/scenes/setup.tsx` and nine scenes, `tests/snapshots/*`, `crates/oxmotion-render/tests/scenes.rs`, `xtask/Cargo.toml`, `xtask/src/main.rs`, `.cargo/config.toml`
- Modify: `Cargo.toml`, `crates/oxmotion-render/Cargo.toml`, `.gitignore`, `.github/workflows/ci.yml`, `README.md`, `docs/superpowers/specs/2026-12-10-oxmotion-design.md`

**Interfaces:**
- Consumes: `FrameRenderer::scene`, `FrameRenderer::render`, `encode_png` (Task 9).
- Produces: `cargo xtask bless`. Plan 1d compares GPU output with the same PNGs.

- [ ] **Step 1: Make room for a shared cargo configuration**

`cargo xtask` is an alias, so `.cargo/config.toml` has to be committed. Settings for one machine move to `.cargo/local.toml`, which the shared file includes when it exists. In a checkout that already has a local, untracked `.cargo/config.toml`:

```bash
if [ -f .cargo/config.toml ] && ! git ls-files --error-unmatch .cargo/config.toml 2>/dev/null; then
  mv .cargo/config.toml .cargo/local.toml
fi
sed -i '/^\.cargo\/$/d' .git/info/exclude
```

`.cargo/config.toml`:

```toml
# Settings for one machine, such as build.target-dir, go in .cargo/local.toml, which git
# ignores.
include = [{ path = "local.toml", optional = true }]

[alias]
xtask = "run --package xtask --"
```

`.gitignore`:

```diff
@@ -2,4 +2,7 @@
 /target/
 
+# Cargo settings for one machine (see .cargo/config.toml)
+/.cargo/local.toml
+
 # JS tooling (types package, examples)
 node_modules/
```

Run: `git status --short .cargo`
Expected: `?? .cargo/`, which holds only `config.toml`. `git check-ignore .cargo/local.toml` prints `.cargo/local.toml`.

- [ ] **Step 2: Add `xtask`, the scenes and the test**

`Cargo.toml`:

```diff
@@ -1,5 +1,5 @@
 [workspace]
 resolver = "3"
-members = ["crates/*"]
+members = ["crates/*", "xtask"]
 
 [workspace.package]
```

`xtask/Cargo.toml`:

```toml
[package]
name = "xtask"
description = "Development tasks: cargo xtask <task>"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish = false

[lints]
workspace = true
```

`xtask/src/main.rs`:

```rust
//! Development tasks, run with `cargo xtask <task>`.

use std::process::{Command, ExitCode};

const USAGE: &str = "\
Usage: cargo xtask <task>

Tasks:
  bless    accept the current output of tests/scenes/ as the new tests/snapshots/";

fn main() -> ExitCode {
    let task = std::env::args().nth(1);
    match task.as_deref() {
        Some("bless") => bless(),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Runs the scene tests in a mode where they write snapshots instead of comparing.
fn bless() -> ExitCode {
    let status = Command::new(env!("CARGO"))
        .args(["test", "--package", "oxmotion-render", "--test", "scenes"])
        .env("OXMOTION_BLESS", "1")
        .env("INSTA_UPDATE", "always")
        .env("INSTA_FORCE_PASS", "1")
        .status();
    match status {
        Ok(status) if status.success() => {
            println!("Review the changes with: git diff --stat tests/snapshots");
            ExitCode::SUCCESS
        }
        Ok(_) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("can't run cargo: {error}");
            ExitCode::FAILURE
        }
    }
}
```

`crates/oxmotion-render/Cargo.toml`:

```diff
@@ -18,4 +18,5 @@ thiserror.workspace = true
 
 [dev-dependencies]
+insta.workspace = true
 tempfile.workspace = true
 
```

`crates/oxmotion-render/tests/scenes.rs`:

```rust
//! Renders every scene in `tests/scenes/` and compares it with `tests/snapshots/`: the
//! element tree and the display list as text, and the pixels as a PNG.
//!
//! `cargo xtask bless` accepts the current output as the new snapshots.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use oxmotion_core::FrameBuffer;
use oxmotion_render::{FrameRenderer, RenderOptions, encode_png, on_render_thread};

/// How far a colour channel may be from the snapshot. The snapshots come from x86-64;
/// other processors use other SIMD instructions, which may round differently.
const TOLERANCE: u8 = if cfg!(target_arch = "x86_64") { 0 } else { 1 };

fn tests_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests")
}

macro_rules! scenes {
    ($($name:ident)*) => {
        const SCENES: &[&str] = &[$(stringify!($name)),*];
        $(
            #[test]
            fn $name() {
                on_render_thread(|| check(stringify!($name)));
            }
        )*
    };
}

scenes! { animation backgrounds blend borders effects layout shadows text transforms }

#[test]
fn every_scene_file_is_listed() {
    let files: BTreeSet<String> = std::fs::read_dir(tests_folder().join("scenes"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| path.file_stem().unwrap().to_str().unwrap().to_string())
        .filter(|name| name != "setup")
        .collect();
    let listed: BTreeSet<String> = SCENES.iter().map(|name| (*name).to_string()).collect();
    assert_eq!(files, listed);
}

fn check(name: &str) {
    let options = RenderOptions {
        system_fonts: false,
        ..RenderOptions::default()
    };
    let entry = format!("scenes/{name}.tsx");
    let mut renderer = FrameRenderer::load(&tests_folder(), &entry, options).unwrap();
    let frames: Vec<u32> = renderer.compositions()[0].default_props["frames"]
        .as_array()
        .unwrap()
        .iter()
        .map(|frame| frame.as_u64().unwrap() as u32)
        .collect();
    let mut problems = Vec::new();
    for frame in frames {
        let (tree, scene) = renderer.scene("Scene", frame).unwrap();
        assert_eq!(scene.warnings, [], "frame {frame}");
        let text = format!("{}\n{}", tree.to_text(), scene.display_list.to_text());
        let snapshot = format!("{name}-{frame}");
        insta::with_settings!({
            snapshot_path => tests_folder().join("snapshots"),
            prepend_module_to_snapshot => false,
            omit_expression => true,
        }, {
            insta::assert_snapshot!(snapshot.as_str(), text);
        });
        let pixels = renderer.render("Scene", frame).unwrap().pixels;
        problems.extend(compare(&snapshot, &pixels));
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// Compares a frame with its PNG. Returns what is wrong, if anything.
fn compare(name: &str, actual: &FrameBuffer) -> Option<String> {
    let expected_path = tests_folder().join(format!("snapshots/{name}.png"));
    let file = encode_png(actual);
    if std::env::var_os("OXMOTION_BLESS").is_some() {
        std::fs::write(&expected_path, &file).unwrap();
        return None;
    }
    // Next to cargo's own output, wherever that is.
    let results = Path::new(env!("CARGO_TARGET_TMPDIR")).with_file_name("snapshots");
    std::fs::create_dir_all(&results).unwrap();
    let actual_path = results.join(format!("{name}.actual.png"));
    let diff_path = results.join(format!("{name}.diff.png"));

    let actual = decode(&file);
    let Ok(expected) = std::fs::read(&expected_path) else {
        std::fs::write(&actual_path, &file).unwrap();
        return Some(format!(
            "{name}: there is no snapshot yet; the output is {}",
            actual_path.display()
        ));
    };
    let expected = decode(&expected);
    if (expected.width, expected.height) != (actual.width, actual.height) {
        std::fs::write(&actual_path, &file).unwrap();
        return Some(format!("{name}: the size changed to {actual:?}"));
    }
    let mut diff = actual.clone();
    let mut different = 0;
    let mut largest = 0;
    let pairs = actual.pixels.chunks(4).zip(expected.pixels.chunks(4));
    for (output, (a, e)) in diff.pixels.chunks_mut(4).zip(pairs) {
        let distance = a.iter().zip(e).map(|(a, e)| a.abs_diff(*e)).max().unwrap();
        largest = largest.max(distance);
        if distance > TOLERANCE {
            different += 1;
            output.copy_from_slice(&[255, 0, 255, 255]);
        } else {
            // Faded, so the magenta stands out.
            for (output, a) in output.iter_mut().zip(&a[..3]) {
                *output = 192 + a / 4;
            }
        }
    }
    if different == 0 {
        return None;
    }
    std::fs::write(&actual_path, &file).unwrap();
    std::fs::write(&diff_path, encode_png(&diff)).unwrap();
    Some(format!(
        "{name}: {different} pixels differ, by up to {largest}; see {}",
        diff_path.display()
    ))
}

/// Reads a PNG that `encode_png` wrote. The scenes are opaque, so its colours are the
/// frame's colours.
fn decode(file: &[u8]) -> FrameBuffer {
    let mut reader = png::Decoder::new(std::io::Cursor::new(file))
        .read_info()
        .unwrap();
    let (width, height) = reader.info().size();
    let mut frame = FrameBuffer::new(width, height);
    reader.next_frame(&mut frame.pixels).unwrap();
    frame
}
```

`tests/scenes/setup.tsx`:

```tsx
// Shared by the scenes in this folder. Each scene exports one composition, whose
// `frames` are the ones the tests render.
import { Composition, loadFont } from "oxmotion";

loadFont({ family: "Quicksand", src: "fonts/Quicksand.ttf" });

export const scene = (component: () => unknown, frames: number[] = [0]) => (
  <Composition id="Scene" component={component} width={320} height={180} fps={30}
    durationInFrames={Math.max(...frames) + 1} defaultProps={{ frames }} />
);
```

`tests/scenes/animation.tsx`:

```tsx
import { Box, Easing, Fill, interpolate, Sequence, spring, Text, useCurrentFrame, useVideoConfig } from "oxmotion";
import { scene } from "./setup";

// The snapshots print these values, and the last digits of a spring depend on the
// platform's maths library, so they are rounded.

const Badge = () => {
  const frame = useCurrentFrame();
  const x = interpolate(frame, [0, 15], [-60, 0], { easing: Easing.out(Easing.cubic), extrapolateRight: "clamp" });
  return (
    <Box style={{ padding: "6px 14px", borderRadius: 999, background: "#f472b6", transform: `translateX(${x.toFixed(2)}px)` }}>
      <Text style={{ fontFamily: "Quicksand", fontSize: 16, color: "white" }}>local frame {frame}</Text>
    </Box>
  );
};

export default scene(() => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const pop = spring({ frame, fps, config: { damping: 10 } });
  return (
    <Fill style={{ background: "#0f172a", alignItems: "center", justifyContent: "center", gap: 14 }}>
      <Text style={{ fontFamily: "Quicksand", fontSize: 48, fontWeight: 700, color: "white", transform: `scale(${pop.toFixed(3)})`, opacity: interpolate(frame, [0, 10], [0, 1], { extrapolateRight: "clamp" }) }}>
        frame {frame}
      </Text>
      <Sequence from={10}>
        <Badge />
      </Sequence>
    </Fill>
  );
}, [0, 5, 15, 40]);
```

`tests/scenes/backgrounds.tsx`:

```tsx
import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const Swatch = ({ background }: { background: string }) => (
  <Box style={{ width: 90, height: 70, background }} />
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", padding: 12, gap: 13 }}>
    <Swatch background="linear-gradient(135deg, #0f172a, #7c5cff)" />
    <Swatch background="linear-gradient(to top right, red 20%, gold 20% 60%, teal)" />
    <Swatch background="radial-gradient(circle at 30% 30%, white, hsl(210, 80%, 40%) 70%, black)" />
    <Swatch background="radial-gradient(closest-side, #ff0000, #ff000000)" />
    <Swatch background="radial-gradient(circle 20px at top left, black 50%, transparent 50%), linear-gradient(90deg, #7c5cff80 -20%, #22c55e 120%)" />
    <Swatch background="rgba(124, 92, 255, 0.4)" />
  </Fill>
));
```

`tests/scenes/blend.tsx`:

```tsx
import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const MODES = [
  "normal", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn",
  "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity",
];

export default scene(() => (
  <Fill style={{ background: "linear-gradient(90deg, #1e3a8a, #f97316, #fef9c3)", flexDirection: "row", flexWrap: "wrap", padding: 8, gap: 8 }}>
    {MODES.map((mixBlendMode) => (
      <Box style={{ width: 31, height: 78, background: "linear-gradient(#22c55e, #a21caf)", mixBlendMode }} />
    ))}
    {/* A transform keeps the blend mode inside the element. */}
    <Box style={{ position: "absolute", left: 140, top: 70, transform: "rotate(10deg)" }}>
      <Box style={{ width: 40, height: 40, background: "white", mixBlendMode: "difference" }} />
    </Box>
  </Fill>
));
```

`tests/scenes/borders.tsx`:

```tsx
import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const Frame = ({ style }: { style: Record<string, string | number> }) => (
  <Box style={{ width: 88, height: 68, background: "#e0e7ff", ...style }} />
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", padding: 14, gap: 14 }}>
    <Frame style={{ border: "4px solid #4338ca", borderRadius: 16 }} />
    <Frame style={{ borderRadius: "50%", border: "2px solid black" }} />
    <Frame style={{ borderRadius: "30px 0 30px 10px / 20px", borderLeft: "10px solid #f472b6" }} />
    <Frame style={{ borderWidth: "12px 6px", borderColor: "red green blue orange" }} />
    <Frame style={{ borderWidth: 10, borderColor: "red green blue orange", borderRadius: 30 }} />
    <Frame style={{ borderRadius: 999, border: "6px solid #00000040" }} />
  </Fill>
));
```

`tests/scenes/effects.tsx`:

```tsx
import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const Pair = () => (
  <>
    <Box style={{ position: "absolute", left: 8, top: 8, width: 40, height: 40, background: "#ef4444" }} />
    <Box style={{ position: "absolute", left: 24, top: 24, width: 40, height: 40, background: "#3b82f6" }} />
  </>
);

const Tile = ({ style }: { style: Record<string, string | number> }) => (
  <Box style={{ width: 72, height: 72, background: "#fde68a", ...style }}>
    <Pair />
  </Box>
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", padding: 12, gap: "12px 24px" }}>
    <Tile style={{ opacity: 0.5 }} />
    <Tile style={{ filter: "blur(4px)" }} />
    <Tile style={{ background: "none", filter: "drop-shadow(4px 6px 6px black)" }} />
    <Tile style={{ overflow: "hidden", borderRadius: 24, border: "3px solid black" }} />
    <Box style={{ width: 72, height: 72, overflow: "hidden", borderRadius: 36, background: "#fde68a" }}>
      <Box style={{ position: "absolute", inset: -10, filter: "blur(6px)" }}>
        <Pair />
      </Box>
    </Box>
    <Tile style={{ opacity: 0.8, filter: "blur(1px) drop-shadow(0 0 4px red)", transform: "scale(0.8)" }} />
  </Fill>
));
```

`tests/scenes/layout.tsx`:

```tsx
import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const Item = ({ style = {} }: { style?: Record<string, string | number> }) => (
  <Box style={{ minWidth: 14, minHeight: 14, background: "#4338ca", ...style }} />
);
const Panel = ({ style, children }: { style: Record<string, string | number>; children?: unknown }) => (
  <Box style={{ width: 92, height: 74, padding: 6, background: "#e0e7ff", gap: 4, ...style }}>{children}</Box>
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", padding: 10, gap: 12 }}>
    <Panel style={{ justifyContent: "space-between", alignItems: "center" }}>
      <Item /><Item style={{ height: 40 }} /><Item />
    </Panel>
    <Panel style={{ flexDirection: "column" }}>
      <Item style={{ flex: 1 }} /><Item style={{ flex: 2, alignSelf: "flex-end" }} /><Item style={{ width: "50%" }} />
    </Panel>
    <Panel style={{ flexWrap: "wrap", alignContent: "center", justifyContent: "center" }}>
      {[1, 2, 3, 4, 5, 6].map(() => <Item style={{ width: 20 }} />)}
    </Panel>
    <Panel style={{}}>
      <Item style={{ position: "absolute", right: 6, bottom: "10%" }} />
      <Item style={{ width: 30, aspectRatio: "3 / 2", margin: "auto" }} />
    </Panel>
    <Panel style={{ flexDirection: "row-reverse", alignItems: "flex-end" }}>
      <Item /><Item style={{ flexGrow: 1, maxWidth: 30 }} /><Item style={{ marginRight: 10 }} />
    </Panel>
    <Panel style={{ padding: "10% 20px" }}>
      <Item style={{ width: 200, flexShrink: 1 }} /><Item style={{ width: 30, flexShrink: 0 }} />
      <Item style={{ display: "none", width: 50 }} />
    </Panel>
  </Fill>
));
```

`tests/scenes/shadows.tsx`:

```tsx
import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const Card = ({ style }: { style: Record<string, string | number> }) => (
  <Box style={{ width: 70, height: 50, background: "white", ...style }} />
);

export default scene(() => (
  <Fill style={{ background: "#cbd5e1", flexDirection: "row", flexWrap: "wrap", padding: 20, gap: 35, alignContent: "space-between" }}>
    <Card style={{ boxShadow: "0 8px 24px #7c5cff" }} />
    <Card style={{ boxShadow: "6px 6px 0 black", borderRadius: 12 }} />
    <Card style={{ boxShadow: "0 0 0 6px #7c5cff, 0 0 12px 10px gold", borderRadius: 10 }} />
    <Card style={{ boxShadow: "0 0 16px black", background: "#ffffff80", borderRadius: "25px 0 25px 0" }} />
    <Card style={{ boxShadow: "0 14px 10px -8px black" }} />
    <Card style={{ boxShadow: "4px 4px 8px red, -4px -4px 8px blue", borderRadius: "50%" }} />
  </Fill>
));
```

`tests/scenes/text.tsx`:

```tsx
import { Box, Fill, Span, Text } from "oxmotion";
import { scene } from "./setup";

const P = ({ style = {}, children }: { style?: Record<string, string | number>; children?: unknown }) => (
  <Text style={{ fontFamily: "Quicksand", fontSize: 15, color: "#1e1b4b", background: "#e0e7ff", ...style }}>{children}</Text>
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", padding: 8, gap: 8 }}>
    <Box style={{ flexDirection: "column", width: 148, gap: 6 }}>
      <P>Wraps at the width it gets, like a paragraph.</P>
      <P style={{ textAlign: "center", lineHeight: 1.6 }}>centred, with taller lines</P>
      <P style={{ textAlign: "right", padding: "4px 10px" }}>right</P>
      <P style={{ textAlign: "justify" }}>Justified text fills every line but the last one.</P>
    </Box>
    <Box style={{ flexDirection: "column", width: 148, gap: 6 }}>
      <P>Mixed <Span style={{ fontWeight: 700 }}>bold, <Span style={{ color: "#db2777", fontSize: 24 }}>big</Span></Span> and <Span style={{ fontStyle: "italic" }}>italic</Span></P>
      <P style={{ fontWeight: 300 }}>light 300</P>
      <P style={{ letterSpacing: 4 }}>spaced</P>
      <P style={{ whiteSpace: "nowrap", overflow: "hidden" }}>never wraps, and is cut off</P>
      <P style={{ whiteSpace: "pre", fontSize: 11 }}>{"keeps   spaces\n  and lines"}</P>
      <Box style={{ alignItems: "baseline", gap: 6 }}>
        <P style={{ fontSize: 30 }}>Ag</P><P>baseline</P>
      </Box>
    </Box>
  </Fill>
));
```

`tests/scenes/transforms.tsx`:

```tsx
import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const Tile = ({ transform, transformOrigin = "center" }: { transform: string; transformOrigin?: string }) => (
  <Box style={{ width: 60, height: 40, margin: 14, background: "#c7d2fe" }}>
    <Box style={{ width: 60, height: 40, background: "linear-gradient(90deg, #4338ca, #f472b6)", transform, transformOrigin }} />
  </Box>
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", padding: 8 }}>
    <Tile transform="rotate(20deg)" />
    <Tile transform="rotate(20deg)" transformOrigin="top left" />
    <Tile transform="scale(0.5, 1.3)" />
    <Tile transform="translate(25%, -10px) skewX(-20deg)" />
    <Tile transform="skew(10deg, 5deg)" transformOrigin="0 100%" />
    <Tile transform="matrix(0.8, 0.2, -0.3, 0.9, 5, 0)" />
  </Fill>
));
```

- [ ] **Step 3: Run the tests to verify they fail**

Run: `INSTA_UPDATE=no cargo test -p oxmotion-render --test scenes`
Expected: `every_scene_file_is_listed` passes, and the 9 scene tests fail because there are no snapshots yet.

- [ ] **Step 4: Create the snapshots and check them**

Run: `cargo xtask bless`
Expected: 10 tests pass, and `tests/snapshots/` holds 24 files.

These are the checksums of the output that was reviewed and compared with Chrome. Save them as `target/snapshots.sha256` and run `sha256sum -c target/snapshots.sha256`:

```text
9acfaac8d16c4cb109431b7f1364d5c0783bc76668983b1c2c34e110861086c2  tests/snapshots/animation-0.png
3eef8d814965b16d607f90f3207483088e909e7247c8a0505316265b3fc21d74  tests/snapshots/animation-0.snap
191b0636aa3b2218521c15ccb7df29e4bbb87f1299bfb8357e91beb7b51aefd4  tests/snapshots/animation-15.png
b0a62b1db13a932541eac45a6d7d083cee87ae56d31b2f9f15dd541e3005cb4a  tests/snapshots/animation-15.snap
adb9dd01309fec86a0c750cb5b9a2e5446127d1515d1d0d04ae2a5fda1848ed1  tests/snapshots/animation-40.png
0e1954cc71053fa058fa3aa4b607b09703186e56480013baaec13cb737004c84  tests/snapshots/animation-40.snap
e86b777059ba1ca230a987e7cb247a6b19bea0581659d87b79ec4988cf39dbf3  tests/snapshots/animation-5.png
9aeef7b6a840b853d1a4f902cd6b743f61354f29986e712798c3d202c2c84be6  tests/snapshots/animation-5.snap
87d7215d2a9fd0b3bb88dd763a59535b6e29dfdf49cea6e63a6e382aaead9051  tests/snapshots/backgrounds-0.png
3aeacf3b881989c3047ba35cc1ca15bea5e16fd7486873d80a3a58b7f31525dc  tests/snapshots/backgrounds-0.snap
aade70be76a9515c2401098e1f8365b4cd48cbfc5203ae66341d97d8fbaeaaac  tests/snapshots/blend-0.png
a1d10216d9398ba8a48e64b6ca232b90d3177b7ff41a9c28f5d6e57297fc2198  tests/snapshots/blend-0.snap
c690a62299be5c079fb0d22d25fca5971e38a3ce5b35ed119b595e25c4308003  tests/snapshots/borders-0.png
6663d2de0f5dd0eea470e244c6994a2df10c8ba4219706e2b0f8701e828dfcb5  tests/snapshots/borders-0.snap
dc29836284a17b86b5866383dedabae4a4caefaf4484ba230eeda88394c3b520  tests/snapshots/effects-0.png
648c0d8dc09f75ec39b99a54988406a0e1c7e257c03c1b9080b958c1a61872b1  tests/snapshots/effects-0.snap
f9ea20a5f59d412b8ee0020077186ac7f561b94e01658ab9d9dd02d955f508d9  tests/snapshots/layout-0.png
12f23023795716036afbcf7b242f8bebbce474e834284022ecd2d825976039c2  tests/snapshots/layout-0.snap
a939769043a719f7aa006776ecb9d8afa43f838e0fe495190a58e48913d92b9f  tests/snapshots/shadows-0.png
1af2f5c49508d1144a683ddfc9fc3c2b664f4caacb2b0c0f5f8d1be091a1e21c  tests/snapshots/shadows-0.snap
b9892263a5631ec96f52f11b39ff353f8fe4d44b9564e9461ef57da720055cc1  tests/snapshots/text-0.png
578829820f23496b44f0634f0663667b9dbd88c92da83da8b39fba7c33c76489  tests/snapshots/text-0.snap
71fc5fc71f0385407f7fc2ea331a85d01c374b91b67784f2e7af4dce35413b70  tests/snapshots/transforms-0.png
bbfc9aba19751902b6a7e1c1123b0640e72bdadbbbaf5944f21d53abc3495169  tests/snapshots/transforms-0.snap
```

Expected: every line says `OK`. If one doesn't, the code draws something else than what was reviewed. Compare it with the plan, starting with the `.snap` files, which are text. A newer `png` or `flate2` in `Cargo.lock` could compress the same pixels differently, but nothing excuses a `.snap` file that doesn't match. Don't commit snapshots you can't explain.

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p oxmotion-render --test scenes`
Expected: 10 tests pass.

Then look at the PNGs in `tests/snapshots/` yourself. They should look like what each scene describes.

- [ ] **Step 6: Update CI, the README and the spec**

`.github/workflows/ci.yml`:

```diff
@@ -33,2 +33,9 @@ jobs:
       - uses: Swatinem/rust-cache@v2
       - run: cargo test --workspace --locked
+      # What the scene tests drew when it differs from tests/snapshots/.
+      - uses: actions/upload-artifact@v7
+        if: failure()
+        with:
+          name: snapshots-${{ matrix.os }}
+          path: target/snapshots/
+          if-no-files-found: ignore
```

`README.md`:

````diff
@@ -6,5 +6,5 @@ oxmotion isn't fast because your code becomes Rust.
 It's fast because there's no browser in the way.
 
-> **Status: design phase.** There is nothing to install yet. Star or watch the repo to follow along.
+> **Status: early development.** Single frames render today, on the CPU. Video export, the GPU path and the preview window come next. Star or watch the repo to follow along.
 
 ## The idea
@@ -32,4 +32,40 @@ export function Intro() {
 ```
 
+## Try it
+
+You need [Rust](https://rustup.rs) and a C compiler, which builds the JavaScript engine. In a clone of this repo:
+
+```sh
+cargo install --path crates/oxmotion
+```
+
+Then make a folder with one file, `src/index.tsx`:
+
+```tsx
+import { Composition, Fill, Text, spring, useCurrentFrame, useVideoConfig } from "oxmotion";
+
+function Intro({ title }: { title: string }) {
+  const pop = spring({ frame: useCurrentFrame(), fps: useVideoConfig().fps });
+  return (
+    <Fill style={{ background: "linear-gradient(135deg, #0f172a, #312e81)", alignItems: "center", justifyContent: "center" }}>
+      <Text style={{ fontSize: 160, fontWeight: 700, color: "white", transform: `scale(${pop})` }}>{title}</Text>
+    </Fill>
+  );
+}
+
+export default (
+  <Composition id="Intro" component={Intro} width={1920} height={1080} fps={30} durationInFrames={90}
+    defaultProps={{ title: "Hello" }} />
+);
+```
+
+and render a frame of it from that folder:
+
+```sh
+oxmotion still Intro --frame 12 --props '{ "title": "Hi" }'
+```
+
+The image is `out/Intro.png`. `<Text>` uses this machine's sans-serif font unless you name another. Fonts of your own go in `public/`: `loadFont({ family: "Inter", src: staticFile("Inter.ttf") })`, then `fontFamily: "Inter"`.
+
 ## How it works
 
````

`docs/superpowers/specs/2026-12-10-oxmotion-design.md`:

```diff
@@ -245,4 +245,9 @@ Remotion's source code, which isn't OSI-licensed.
   value that repeats across frames is parsed once.
 - A bare number means pixels. Strings accept `px`, and `%` wherever flexbox accepts it.
+- `<Fill>` is a column and `<Box>` is a row, like `AbsoluteFill` and a flex container in
+  CSS. Sizes include padding and border (`box-sizing: border-box`). Every element is
+  `position: relative` unless it is `absolute`, so absolute children refer to their parent.
+- A longhand such as `paddingTop` wins over its shorthand, in whatever order they are
+  written.
 - Colours can be hex (3/4/6/8 digits), `rgb()`/`rgba()`, `hsl()`/`hsla()` or CSS colour
   names.
@@ -276,5 +281,6 @@ Remotion's source code, which isn't OSI-licensed.
   come from `loadFont()` and from installed system fonts. **A `fontFamily` that matches
   neither is an error**, never a silent fallback, because a silent fallback makes a video look
-  different on another machine.
+  different on another machine. This includes every name in a list such as
+  `"Inter, sans-serif"`. A `<Text>` without a `fontFamily` uses `sans-serif`.
 - **Display list:** layout produces a flat list of draw operations (fill/stroke a path, draw
   glyphs, draw an image) plus layer pushes and pops (opacity, clip, blur, drop shadow, blend
@@ -289,5 +295,6 @@ Remotion's source code, which isn't OSI-licensed.
     because parallelism comes from rendering many frames at once. `oxmotion still` and the
     CPU preview fallback enable vello_cpu's `multithreading` feature so one frame uses every
-    core.
+    core. vello_cpu 0.5 can't filter on several threads, so frames with a blur or a blurred
+    shadow use one.
   - **GPU: `vello_gpu` 0.5** on native wgpu 30: DirectX 12 or Vulkan on Windows, Metal on
     macOS, Vulkan on Linux. **The `webgl` feature stays off.**
@@ -581,6 +588,7 @@ pixel blob.
 - **CPU is the reference.** vello_cpu output is compared with committed PNGs in
   `tests/snapshots/`.
-  - The comparison is exact on Linux x86-64 (CI). On Windows and macOS (ARM) it allows ±1
-    per channel, because different SIMD paths may round differently.
+  - The comparison is exact on x86-64 (Linux and Windows). On other processors, such as
+    macOS on ARM, it allows ±1 per channel, because their SIMD instructions may round
+    differently.
   - If vello_cpu turns out to produce identical pixels on every platform, the tolerance is
     removed.
@@ -767,6 +775,8 @@ Each milestone gets its own implementation plan. The first plan covers milestone
 | `oxc` | 0.162.0 | automatic JSX runtime with `importSource`, source maps |
 | `oxc_resolver` | 11.25.0 | Node-style resolution for npm imports |
-| `taffy` | 0.16.1 | flexbox layout |
+| `taffy` | 0.17.0 | flexbox layout |
 | `parley` | 0.14.0 | text layout and shaping |
+| `color` | 0.3.3 | CSS colour parsing; vello and parley use it too |
+| `png` | 0.18 | writes stills |
 | `usvg` | 0.51.0 | SVG parsing |
 | `image` | 0.25.10 | PNG, JPEG, WebP decoding |
```

- [ ] **Step 7: Try the README's steps**

Copy the README's `src/index.tsx` into a new folder outside the repository. In that folder, run the binary from `cargo build --release -p oxmotion`:

Run: `oxmotion still Intro --frame 12 --props '{ "title": "Hi" }'`
Expected: `out/Intro.png (1920x1080, frame 12)`, and the image shows "Hi" on a dark blue gradient.

- [ ] **Step 8: Run everything CI checks**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked`
Expected: clean, and 265 tests pass.

- [ ] **Step 9: Commit**

```bash
git add .cargo/config.toml .gitignore .github Cargo.toml Cargo.lock README.md crates/oxmotion-render docs tests xtask
git commit -m "test: compare scenes with committed display lists and pixels"
```

---

## Done when

- [ ] `cargo test --workspace --locked` passes 265 tests on Windows.
- [ ] `cargo fmt --all --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` are clean.
- [ ] `oxmotion still Intro` writes a PNG in a project folder, and its exit codes are 0, 1 and 2 as the spec says.
- [ ] The work is on `main` and pushed to GitHub.
- [ ] CI is green on ubuntu, windows and macos. This is the first run of the pixel snapshots on Linux and on ARM. If they differ there, download the `snapshots-<os>` artifact and look at the `.diff.png` files. Find the cause before changing `TOLERANCE`.

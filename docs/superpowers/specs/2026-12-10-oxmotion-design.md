# oxmotion design

**Status:** design approved, 2026-12-10 · **Scope:** v0.1 · **License:** MIT OR Apache-2.0

oxmotion is an open-source engine for programmatic video. You write a video as TSX
components, and a native Rust engine lays out each frame, draws it on the GPU or CPU,
and encodes it with FFmpeg. There is no browser, no Chrome and no Node.js.

> oxmotion isn't fast because your code becomes Rust.
> It's fast because there's no browser in the way.

---

## 1. Goals and non-goals

### Goals

- **Use cases:** motion graphics, animations, showreels and short videos, for anyone.
- **Familiar to Remotion users.** The model is the same (each frame is a pure function of
  the frame number), hooks and helpers have the same names, and styles use CSS syntax. A
  Remotion user should be productive within an hour.
- **Faster export than Remotion,** proven by a benchmark in milestone 1 (section 14).
- **Fast iteration.** After you save a file, the preview shows the new frame in under
  100 ms for typical scenes.
- **The GPU is first-class.** The preview draws on the GPU, and `--gpu` gives a fast export.
  CPU export is the default and the reference for correctness.

### Not in v0.1

- HTML, the DOM, the CSS cascade and React itself. oxmotion's API looks familiar, but it
  is not source-compatible with Remotion.
- `useState`, `useEffect` and any other state that lives between frames.
- 3D transforms and `perspective`.
- Mask layers, and colour filters other than `blur()` and `drop-shadow()`. vello doesn't
  provide them; oxmotion will implement them itself after v0.1.
- npm packages that only ship CommonJS (ESM packages work; see 3.3).
- Video export with alpha, and codecs other than H.264.
- A `playbackRate` that changes during a clip. A constant rate is supported.
- Zero-copy encoding, and distributed or cloud rendering.

---

## 2. How one frame is made

```
 Intro.tsx
    │  oxc: strip types, compile JSX                          (once per save)
    ▼
 JS module ── QuickJS ──▶ element tree + sounds for frame N          (every frame)
                              │
                              ▼   ── Rust from here down ──
                     styles (CSS parse, cached) · layout (taffy) · text (parley)
                              │
                              ▼
                     display list: draw ops + layers (backend-independent)
                              │
               ┌──────────────┴──────────────┐
               ▼                             ▼
        vello_gpu (wgpu)               vello_cpu (SIMD)
        preview, --gpu, GPU tests      default for render and still
               └──────────────┬──────────────┘
                              ▼
               preview window   or   FFmpeg (raw RGBA on stdin) → MP4
```

JS only *describes* a frame. Everything heavy (layout, text shaping, drawing, encoding)
happens in Rust or on the GPU. The frame number is the only input, so frame N always
produces tree N. That purity is what allows parallel rendering, exact scrubbing and
caching.

---

## 3. Authoring model

### 3.1 Compilation (oxc)

- Each `.ts`/`.tsx`/`.js`/`.jsx` file is transformed with oxc: TypeScript types are stripped
  and JSX is compiled. Files are transformed when a runtime loads them: once to load the
  project, once in each render worker, and again when they change in the preview.
- JSX uses oxc's **automatic runtime** with `importSource: "oxmotion"`, in development
  mode. The output imports `jsxDEV` from `oxmotion/jsx-dev-runtime`, so every element
  carries the file and line where it was written. Error messages use this location
  (section 12).
- oxc's source maps are kept so that JS stack traces map back to TSX lines.
- oxmotion does not type-check. Type errors are reported by the editor, using the TypeScript
  types that the program writes into the project (section 15.3).

### 3.2 Execution (QuickJS)

- JS runs in QuickJS through `rquickjs`, behind a `JsEngine` trait so that V8 can replace it
  later if profiling shows a need.
- Each render worker creates **its own runtime inside its own thread**. rquickjs runtimes are
  not `Send` unless its `parallel` feature is on, and oxmotion leaves that feature off.
- Each runtime has a **memory limit** (default 512 MB) and an **interrupt handler** that
  enforces a time budget per frame (section 12). Memory limits only work with QuickJS's own
  allocator, so rquickjs's `rust-alloc`/`allocator` features stay off.
- **`console`:** QuickJS has none, so oxmotion adds `log`, `warn`, `error`, `assert`, and
  `info`, `debug`, `dir`, `table`, `trace` and `group`, which print like `log`. A message keeps its frame and its place in the TSX. Messages are collected in
  Rust, so those of a frame that fails, or of a project that doesn't load, aren't lost. They
  go to stderr in frame order (`[log] src/Intro.tsx:12:3: frame 45: hello`). What a project
  prints while it loads is shown once, not once per worker. A frame keeps its first 1,000
  messages, and a message its first 10,000 characters. `console.warn` and `console.error`
  aren't oxmotion warnings, so `--strict` ignores them.
- **Numbers as text:** QuickJS has no `Intl`, so oxmotion adds `toLocaleString()` for numbers.
  It formats like `en-US` (`1,234,567.5`) and gives the same as Node.js. Another language is an
  error.

### 3.3 Modules

- The entry point is `src/index.tsx`.
- Relative imports of `.ts`, `.tsx`, `.js`, `.jsx` and `.json` files work.
- The built-in modules are `oxmotion`, `oxmotion/jsx-runtime` and `oxmotion/jsx-dev-runtime`.
- Bare imports such as `import { scaleLinear } from "d3-scale"` are resolved from
  `node_modules` with `oxc_resolver`. **In v0.1 these packages must be ESM.** A CommonJS
  package fails with an error that names the package. Node built-ins (`fs`, `path`, …) are
  not available; importing one is an error, and so is React.
  - A package's `exports` are read with the conditions `module`, `import` and `default`. Without
    `exports`, its `module` field comes before `main`.
  - Whether a file is an ES module is read from its code, as bundlers do, and not from the `type`
    in its package.json, which many packages for bundlers leave out.
  - `process.env.NODE_ENV` is `"production"`, as in a bundle.
  - Packages in folders above the project work too, and so do the links of pnpm and of
    workspaces. In messages, their files are named by the path from the project
    (`../../node_modules/d3-scale/src/linear.js`). Yarn's Plug'n'Play isn't supported.
- `setTimeout` and `setInterval` exist for packages that start a timer while they are set up,
  such as d3-force and GSAP, but their functions are never called: a frame is drawn at once. In a
  project's own code, they are an error that says so.

### 3.4 JSX runtime and the expand pass

- `jsx()`/`jsxDEV()` only create lightweight element objects. **Components are not called
  when the JSX is created.**
- An **expand pass** walks the tree from the composition's root and calls function components
  with their props. It keeps a **timeline stack**:
  - `<Sequence from={45} durationInFrames={60}>` pushes an offset of 45. Its children see
    frame 0 when the global frame is 45. Outside frames 45–104 the children are not
    rendered.
  - `<Series>` gives its `<Series.Sequence>` children consecutive offsets. `offset` moves one
    and all that follow.
  - `<Loop durationInFrames={30}>` gives its children `local = (frame − start) mod 30`, and
    accepts an optional `times`.
  - `useCurrentFrame()` reads the top of the stack, and `useVideoConfig()` reads the
    composition's settings.
- Hooks are plain functions that read this stack. There is no state between frames.
- **What one frame produces:**
  1. A tree that contains only native elements (`Fill`, `Box`, `Text`, …). It is handed to
     Rust **once per frame as a flat node array** (type, parent index, props), not walked
     object by object across the JS/Rust boundary. The array is JSON, and the pass writes the
     text of each element as soon as it has expanded it. Collecting objects for one
     `JSON.stringify` at the end meant that QuickJS created and read all of them once more:
     with 842 elements, a frame's JavaScript took 7.4 ms instead of 4.4.
  2. **What it plays:** the sounds of every `<Audio>`/`<Video>` in the tree (section 8.3).
  3. Warnings.

### 3.5 Purity

Frames must be pure functions of `(frame, props)`, because workers render frames in any
order and each worker has its own JS runtime.

- `Math.random()` is re-seeded from the frame number at the start of every frame. It returns
  the same values on every worker and every run. Each frame that calls it comes with a hint
  to use `random(seed)` instead, so a frame's output never depends on which frames the same
  worker rendered before. The hint is shown once, and `--strict` ignores it. A package that keeps
  the function when it loads gets the same values.
- The clock stands still. `Date.now()` and `new Date()` are the moment when the render started,
  in every frame and on every worker, and `performance.now()` is 0. A tween that a package starts
  while it loads begins at 0 that way.
- Module-level mutable state is not shared between workers. The docs say so plainly; v0.1
  doesn't try to detect it. This also concerns objects of packages that change while they are
  used, such as a GSAP timeline or a generator of d3-random: a component has to make its own.

---

## 4. TSX API (v0.1)

### 4.1 A new project

`oxmotion new my-video` creates:

```
my-video/
├─ src/index.tsx      registers compositions
├─ src/Intro.tsx      an example scene
├─ public/            assets for staticFile()
├─ tsconfig.json      for the editor: "jsxImportSource": "oxmotion", and where the types are
├─ .gitignore
└─ .oxmotion/types/   the types of "oxmotion"; the folder ignores itself in git
```

There is no `package.json` and no `npm install`: the types come with the program. `oxmotion
preview` writes them again if they differ, so they always belong to the version that renders.
Only a project that imports npm packages needs npm.

### 4.2 Registering compositions (`src/index.tsx`)

```tsx
import { Composition } from "oxmotion";
import { Intro } from "./Intro";

export default (
  <>
    <Composition id="Intro" component={Intro} width={1920} height={1080}
                 fps={30} durationInFrames={150} defaultProps={{ title: "Hello" }} />
  </>
);
```

### 4.3 A scene (`src/Intro.tsx`)

```tsx
import { Fill, Box, Text, Img, Audio, Sequence, staticFile,
         useCurrentFrame, useVideoConfig, spring, interpolate } from "oxmotion";

export function Intro({ title }: { title: string }) {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const pop  = spring({ frame, fps, config: { damping: 12 } });
  const fade = interpolate(frame, [0, 20], [0, 1], { extrapolateRight: "clamp" });

  return (
    <Fill style={{ background: "linear-gradient(135deg, #0f172a, #312e81)",
                   alignItems: "center", justifyContent: "center", gap: 32 }}>
      <Img src={staticFile("logo.png")} style={{ width: 160, transform: `scale(${pop})` }} />
      <Text style={{ fontFamily: "Inter", fontSize: 96, fontWeight: 800,
                     color: "white", opacity: fade }}>{title}</Text>
      <Sequence from={45}>
        <Box style={{ padding: "12px 24px", borderRadius: 999, background: "#7c5cff",
                      boxShadow: "0 8px 24px #7c5cff80" }}>
          <Text style={{ fontSize: 32, color: "white" }}>Now in Rust</Text>
        </Box>
      </Sequence>
      <Audio src={staticFile("whoosh.mp3")} />
    </Fill>
  );
}
```

### 4.4 Elements

These are native elements, not HTML.

| Element | Purpose |
|---|---|
| `<Composition>` | Registers a video: `id`, `component`, `width`, `height`, `fps`, `durationInFrames`, `defaultProps` |
| `<Fill>` | A layer that covers the whole frame (like `AbsoluteFill`) |
| `<Box>` | The one container: flexbox, background, border, radius, shadow, transform, clip, blur, blend |
| `<Text>`, `<Span>` | Text, with mixed styles in one paragraph through nested `<Span>` |
| `<Img>` | PNG, JPEG or WebP image |
| `<Svg>` | An SVG file, parsed with `usvg` and converted to display-list paths |
| `<Path>` | An inline vector path (`d`, `fill`, `stroke`, `strokeWidth`, `strokeDasharray`, `strokeDashoffset` for draw-on effects). `fill` and `stroke` take a colour or a CSS gradient, which covers the outline's bounding box: SVG does that by default, so drawings from elsewhere look the same |
| `<Audio>` | Audio clip: `src`, `volume` (a number or `(f) => number`), `trimBefore`, `trimAfter`, `playbackRate` (constant), `muted`, `loop` |
| `<Video>` | Video clip: the props of `<Audio>`, plus the style of an image |
| `<Sequence>`, `<Series>`, `<Loop>` | Timing (section 3.4) |

### 4.5 Helpers

| Helper | What it does |
|---|---|
| `useCurrentFrame()` | The frame number relative to the enclosing `<Sequence>` |
| `useVideoConfig()` | `{ width, height, fps, durationInFrames, id }` |
| `interpolate(v, input, output, opts)` | Maps ranges; `extrapolateLeft`/`extrapolateRight`: `"extend"`, `"clamp"`, `"identity"`; `easing` |
| `interpolateColors(v, input, colors)` | Interpolates between CSS colour strings, premultiplied and in sRGB, as CSS gradients do |
| `spring({ frame, fps, config })` | Damped spring (`mass`, `damping`, `stiffness`, `overshootClamping`), plus `from`, `to`, `delay`, `durationInFrames` |
| `Easing` | `linear`, `ease`, `in`/`out`/`inOut`, `bezier(x1,y1,x2,y2)`, `quad`, `cubic`, `sin`, `exp`, `circle`, `back`, `elastic`, `bounce` |
| `random(seed)` | Deterministic number in [0, 1). The values never change, not even in a new version |
| `noise2D(seed, x, y)` | Deterministic 2D noise in [−1, 1], with values that never change |
| `staticFile(path)` | Resolves a file in `public/` |
| `loadFont({ family, src, weight?, style? })` | Registers a font file for `fontFamily` |
| `measureText(text, style)` | `{ width, height }` of a `<Text>` with this style, computed by Rust and returned synchronously |
| `fitText(text, style, { width })` | The largest `fontSize` with which the text fits in this width without wrapping |

`interpolate`, `spring` and `Easing` must produce the same numbers as Remotion's versions,
within 1e-6 (tested against values recorded from running Remotion; section 13.1). oxmotion never copies
Remotion's source code, which isn't OSI-licensed.

### 4.6 Styles

- `style` takes CSS syntax: `"0 8px 24px #7c5cff80"`, `"linear-gradient(135deg, …)"`,
  `` `scale(${pop})` ``. Rust parses these strings. For `background`, `boxShadow`,
  `transform` and `filter` it keeps a cache keyed by the string, so a value that repeats
  across frames is parsed once. Short values are cheap to parse, so they aren't cached.
- A bare number means pixels. Strings accept `px`, and `%` wherever flexbox accepts it.
- `<Fill>` is a column and `<Box>` is a row, like `AbsoluteFill` and a flex container in
  CSS. Sizes include padding and border (`box-sizing: border-box`). Every element is
  `position: relative` unless it is `absolute`, so absolute children refer to their parent.
- A longhand such as `paddingTop` wins over its shorthand, in whatever order they are
  written.
- Colours can be hex (3/4/6/8 digits), `rgb()`/`rgba()`, `hsl()`/`hsla()` or CSS colour
  names.

**The v0.1 property list:**

| Group | Properties |
|---|---|
| Layout | `display: flex/none`, `flexDirection`, `flexWrap`, `flex`, `flexGrow`, `flexShrink`, `flexBasis`, `alignItems`, `alignSelf`, `alignContent`, `justifyContent`, `gap`/`rowGap`/`columnGap`, `padding*`, `margin*`, `width`, `height`, `min*`/`max*`, `position: relative/absolute`, `top`/`right`/`bottom`/`left`/`inset`, `aspectRatio` |
| Visuals | `background`/`backgroundColor` (colour, `linear-gradient`, `radial-gradient`), `border*` (width, style `solid`, colour), `borderRadius*`, `boxShadow` (several shadows, outer only), `opacity`, `transform` (`translate`, `translateX/Y`, `scale`, `scaleX/Y`, `rotate`, `skew`, `skewX/Y`, `matrix`), `transformOrigin`, `filter: blur()` and `drop-shadow()`, `backdropFilter: blur()`, `mixBlendMode`, `overflow: hidden`, `clipPath` (`inset()`, `circle()`, `ellipse()`, `polygon()`, `path()`) |
| Text | `fontFamily`, `fontSize`, `fontWeight`, `fontStyle`, `color`, `letterSpacing`, `lineHeight`, `textAlign`, `whiteSpace` (`normal`/`nowrap`/`pre`) |
| Pictures | `objectFit`, `objectPosition` |

- **Unsupported properties or invalid values are never ignored silently.** The preview shows
  a live warning. A render prints each unique warning once with a count, and `--strict` turns
  warnings into errors.
- The TypeScript types autocomplete only the supported properties. They are **generated from
  the Rust property table** (section 15.3), so the parser and the types can't disagree. For a
  property that takes certain words, they list the words.
- Text properties are inherited from `<Text>` to its `<Span>` children. Nothing else
  cascades.
- Paint order follows tree order: later siblings draw on top. There is no `zIndex` in v0.1.

---

## 5. Scene: styles, layout and text (`oxmotion-scene`)

- **Style resolution:** CSS strings are parsed into typed values. The strings that can be
  long (`background`, `boxShadow`, `transform` and `filter`) have a per-worker cache keyed
  by the string.
- **Layout:** `taffy` provides flexbox and absolute positioning. Every native element is a
  taffy node, and `<Text>` nodes are measured by parley during layout. Pictures keep their
  shape as in a browser.
- **Text:** `parley` handles shaping, line breaking, bidi and mixed `<Span>` styles. Fonts
  come from `loadFont()`, from the built-in Inter and from installed system fonts. **A
  `fontFamily` that matches none of them is an error**, never a silent fallback, because a
  silent fallback makes a video look different on another machine. This includes every name
  in a list such as `"Brand, sans-serif"`.
  - A `<Text>` without a `fontFamily` uses **Inter**, which is part of the program (0.9 MB,
    SIL Open Font License), so it looks the same everywhere. `sans-serif` and `system-ui`
    also mean Inter on a machine that has no font of its own for them.
  - A project's own font registered as "Inter" replaces the built-in one, as `@font-face`
    does in CSS.
  - With the built-in Inter, emoji graphemes with U+FE0F prefer a system colour emoji
    family. Warn when borrowing a font or when no colour emoji family is available.
  - A character that the named fonts don't have, such as an emoji, can still come from an
    installed font. That is a warning that names both fonts.
  - Fonts with an optical size axis get the size of the text, as in browsers.
- **Display list:** layout produces a flat list of draw operations (fill/stroke a path, draw
  glyphs, draw an image) plus layer pushes and pops (opacity, clip, blur, drop shadow, blend
  mode). It doesn't depend on which backend draws it, and it contains no time.

---

## 6. Rasterization (`oxmotion-raster`)

- A `Rasterizer` trait turns a display list into pixels. It has two backends:
  - **CPU: `vello_cpu` 0.5.** During export, each worker draws its frame single-threaded,
    because parallelism comes from rendering many frames at once. `oxmotion still` and the
    CPU preview fallback enable vello_cpu's `multithreading` feature so one frame uses every
    core. vello_cpu 0.5 can't filter on several threads, so frames that need a filter use one.
  - **GPU: `vello_gpu` 0.5** on native wgpu 30: DirectX 12 or Vulkan on Windows, Metal on
    macOS, Vulkan on Linux. **The `webgl` feature stays off.** It can't draw glyphs that are
    pictures, as in Apple's emoji font, so oxmotion turns each one into a texture.
- One painter turns display lists into vello's calls. It is written against a small `Canvas`
  trait, which both backends implement, so they can't drift apart.
- Layers that vello provides: clip, blend modes, opacity, Gaussian blur, drop shadow.
- **Box shadows:** if the blur is at least 2 pixels wide (its standard deviation in the
  frame), oxmotion calculates a small picture of the blurred shape and stretches it over the
  shadow's area. A blurred shape has no fine detail, so 4 pixels for each standard deviation
  are enough. That is faster than vello's blur filter, and at most 2.5/255 off the exact
  Gaussian (4/255 in frames larger than 4K). Other shadows use the filter, and on the GPU also
  those whose picture would have more than 200,000 pixels. The GPU's filter is up to 6/255 off.
- **Frosted glass** (`backdropFilter: blur()`): before a list is drawn, each backdrop in it is
  replaced with a picture of what was drawn so far, blurred. The picture is drawn small, with
  vello_cpu and 4 pixels for each standard deviation, and then stretched over the element, as
  for box shadows. It was at most 3/255 off the exact Gaussian in the tests.
  - A filter layer of vello can't do this. It also sees what is outside of the element, while
    the blur has to stop at the element's edges and continue as in a mirror, as browsers do.
    The items behind would have to be in the list twice, so glass behind glass would double
    them each time.
  - The picture is in the element's own coordinates, so its edges stay the edges of the blur
    when the element is turned.
  - **Different from CSS:** a parent with `opacity`, `filter` or a `backdropFilter` of its own
    doesn't limit what is behind the glass. In a browser, the blur vanishes while the parent
    fades, and videos fade all the time. The parent's own effect counts as fully visible when
    the picture is made, and then applies to the finished glass. A parent with `mixBlendMode`
    does limit it, because the frame would blend with itself otherwise.
  - Where the frame is transparent, it counts as black behind the glass, as in the video.
    Otherwise the sharp original would shine through. Beyond the frame, fill missing
    coverage from the nearest opaque edge sample before blurring. Keep real content
    drawn outside the frame.
- Post-v0.1, implemented by oxmotion itself in this crate: mask layers and colour filters
  (`brightness`, `grayscale`, `hue-rotate`, …).
- Output is premultiplied RGBA8. Before encoding to H.264, frames are composited over opaque
  black.
- **Limits of vello_cpu 0.5:** blurs are capped at a standard deviation of 600 frame pixels, and drop shadows thousands of pixels away aren't drawn in the right place. Plan 1b lists the details. On the GPU, extreme blurs are capped earlier if its textures can't be as large.

---

## 7. Export pipeline (`oxmotion-render`)

### 7.1 CPU workers and frame order

```
 frame counter ─▶ next free worker takes the next frame (0, 1, 2, 3 …)
                  W1 W2 W3 … W8   each: own QuickJS · layout · vello_cpu
                        │ finishes out of order: 2, 0, 3, 1 …
                        ▼
 reorder buffer   { 2: ▇  3: ▇ }  ← waiting for 1
                        │ sends strictly 0, 1, 2, 3 …
                        ▼
 FFmpeg stdin (raw RGBA) ─▶ H.264 ─▶ out.mp4.<process id>.part ─▶ out.mp4 on success
```

- **Work distribution:** a shared counter hands out single frames to whichever worker is
  free. Frames are not split into fixed chunks.
- **Window rule:** a worker may only start frame *i* while *i* < (frames already written +
  window). The window is 2 × workers frames, capped at 512 MB of frame data, but always at
  least one frame. At 1080p
  (8.3 MB per frame) with 8 workers, that's 16 frames, about 133 MB. If FFmpeg is the slow
  stage, workers wait instead of filling memory.
- There are never more workers than frames to render, or than frames that fit in the
  window.
- **`--concurrency N`** (the same flag name as Remotion) sets the number of workers. The
  default is logical cores − 1, minimum 1.
- **Shared between workers:** decoded images and font data (read-only), and one video
  decoder per source file (section 8.4). **Per worker:** the JS runtime, the CSS cache,
  layout and text contexts, and the pixel buffer.

### 7.2 GPU export (`--gpu`)

```
time ─▶
worker 1   JS → layout → scene ─▶ wait ─▶ copy   JS → layout → scene ─▶ wait …
worker 2       JS → layout → scene ─▶ wait ─▶ copy   JS → layout → scene …
GPU                              ▇ frame 0  ▇ frame 1            ▇ frame 2 …
FFmpeg                                       frame 0   frame 1 …
```

- The export is the same as in 7.1. Only the rasterizer of each worker is another one, so
  the window, the frame order, cancelling and the `.part` file work the same.
- **All workers share one GPU** (one wgpu device and queue). Each has its own vello renderer,
  texture and copy buffer, which is simpler than handing scenes to a few renderers. While one
  worker waits for its frame, the others keep the GPU busy. The price is GPU memory: every
  renderer has its own bitmaps for blurs, and vello_gpu 0.5 never makes them smaller again.
- **`--concurrency`** is by default the same as in 7.1, but at most 6 for frames up to
  1920x1080, 4 for 2560x1440 and 2 for 3840x2160. On a Ryzen 7 8700F with an RTX 4070 SUPER,
  150 heavy frames in 1080p took 2.6 s with 6 workers and 3.3 s with 15. In 4K, 2 workers
  were as fast as 6. Zoomed blurs took 2.5 GB with 6 workers in 1080p, and in 4K up to 1.9 GB
  with 2 and 6.8 GB with 6.
- **Readback padding:** wgpu copies rows in multiples of 256 bytes. A 1080-wide frame is
  4320 bytes per row, so each row is padded to 4352 bytes and the padding is removed on the
  CPU. A 1920-wide frame (7680 bytes) needs no padding, so tests must cover widths that do.
- **Frame size:** each side can be up to the GPU's texture limit minus 408 pixels, which
  leaves room for blurs. That is 15976 with DirectX 12, and 32360 with Vulkan on an RTX 4070.
- **Choosing the GPU:** wgpu prefers a graphics card to the GPU inside the processor. Of
  several cards it takes the first. The command prints its name.
  `WGPU_BACKEND` can name another interface. With `OXMOTION_GPU=software`, a driver that
  draws on the processor is used, for tests.
- **A GPU that fails** during the render (its driver restarts, its memory is full, or a frame
  takes longer than a minute) ends the render with exit code 2. vello_gpu 0.5 can panic when
  that happens. The panic is caught, but every worker's message is still printed before the
  error.

### 7.3 Output and cancellation

- Video is written to `<out>.<process id>.part` and renamed only when the render succeeds.
  If that file is there already, a counter follows the id (`<out>.<process id>-1.part`), so
  two renders to one output don't damage each other: the last one to finish wins.
- An output that couldn't be replaced (a folder, or on Windows a read-only file or one that
  another program holds) is refused before the first frame.
- If the output can't be replaced after all, because another program took the old video
  during the render, the finished video stays in the `.part` file, and the error names it
  (exit code 2).
- On any error, on Ctrl+C, and on Unix on SIGTERM, oxmotion stops the workers and FFmpeg,
  deletes the `.part` file and exits with a non-zero code, also while FFmpeg is finishing
  the video. A frame that is being drawn is finished first, but its JavaScript and the wait
  for the picture of a video end at once.
- On Windows, FFmpeg and everything it starts belong to a job. So all of it stops, also when
  `ffmpeg.exe` is only a small program that starts the real one (Chocolatey installs it that
  way), and when oxmotion itself is killed.
- SIGHUP isn't caught: `nohup` keeps a render going, and closing the terminal ends it, which
  can leave the `.part` file behind.

---

## 8. Media (`oxmotion-media`)

### 8.1 Images and SVG

- Images are decoded once with the `image` crate into a cache keyed by path and shared by
  all workers.
- The first frame that uses an image blocks only until that image is decoded. There is no
  `delayRender()`: because frames are pure, loading an asset is just a cache miss.
- `<Svg>` files are parsed with `usvg` and converted into display-list paths, then cached
  in the same way. That covers gradients, patterns, clips, masks, blend modes, blurs and
  shadows. Text, animations and other filters aren't drawn and lead to a warning.

### 8.2 Fonts

Font files registered with `loadFont()` are read once and shared by all workers. Each
worker's parley context points to the shared font data.

### 8.3 Audio

**Collecting.** During the expand pass, every `<Audio>` (and every `<Video>` that isn't
muted) in the frame's tree says what it plays:

```
Sound { src, start, end, elapsed, rate, loop, volume, is_of_video, source }
```

- `start` and `end` are the part of the file, and `elapsed` says how much of it has played, all
  in seconds of the file.
- `volume` is the value for this frame. A `(f) => number` volume is evaluated in JS during
  the expand pass.

**Stitching into clips.** The sounds of consecutive frames are joined. A sound goes on if the
next frame has the same file, part and rate, and its `elapsed` has advanced by `rate / fps`.
Elements aren't followed: two sounds that could go on in the same place sound the same. A jump
in time, such as a `<Loop>` restarting, starts a new clip. Example at 30 fps:

```tsx
<Sequence from={45}>
  <Audio src={staticFile("whoosh.mp3")} volume={(f) => interpolate(f, [0, 10], [0, 1])} />
</Sequence>
{frame > 120 && <Audio src={staticFile("outro.mp3")} />}
```

```
whoosh.mp3   frames 45–149 → starts at 1.50 s, volume ramps 0 → 1 over frames 45–55
outro.mp3    frames 121–149 → starts at 4.03 s, at second 4.03 of the file, volume 1
```

**Mixing: FFmpeg decodes, Rust mixes.**
1. FFmpeg decodes only the range of the source that the clips use, to raw PCM: f32, 48 kHz,
   stereo. It finds the range by counting samples (`atrim`), because a seek with `-ss` is up to
   50 ms off. A constant `playbackRate` keeps the pitch; Rust changes the speed while it
   mixes, because `atempo` loses the start of a file.
2. Rust adds the clips together. Volume is set per frame and ramped linearly across that
   frame's samples, so there are no clicks. If several sounds together go above 0 dBFS, oxmotion
   warns and hard-clips.
3. A final FFmpeg pass reads the mix from stdin and adds it to the video with `-c:v copy -c:a
   aac -b:a 192k`, so the video is not re-encoded. A video that plays nothing skips this step.

Mixing happens in Rust, not with FFmpeg's `amix`, for two reasons. FFmpeg can't call a JS
`volume` function. And `amix` normalizes by default, so adding a track lowers the volume of
the others.

**In the preview.** After each reload, a background **timeline pass** runs only the JS and
expand pass for every frame (no layout, no drawing). The result goes through the same
stitcher and mixer into a temporary file, and plays through `cpal`. The sound follows the
clock of the picture.

### 8.4 Video (`<Video>`)

A `<Video>` says for each frame which moment of its file is on. FFmpeg decodes, and all threads
share what it decoded:

```
frame 42 ─▶ clip.mp4 at 1.400 s ─▶ [… 1.335 1.368 1.401 1.435 …]  pictures with their own times
                                                ▲
clip.mp4 ─▶ ffmpeg -ss 0.4 (yuv420p, native frame rate) ─┘ decodes a bit ahead
```

- **The pictures keep the times of the file.** The last one that has begun by then shows, with
  1 ms of tolerance. Nothing is converted to the composition's fps, so files with a changing
  frame rate, any `playbackRate` and any composition work the same way.
- A **run** is one FFmpeg that decodes from some place on. All threads take their pictures from
  it. It stays 12 pictures ahead of the latest request, or fewer if they are large: all runs
  together use at most half of the memory for that. Then it waits, and after 5 seconds without a
  request it ends. A request that is before what is there, or more than 3 seconds after what the
  run was started for or has reached, starts another run a second earlier than needed. If a file
  can only start decoding further back, the next try begins 10 times as far back.
- **A frame asks for all its videos at once.** So 20 of them are decoded at the same time, and not
  one after the other. As many runs as a frame has videos can always decode. Beyond that there
  are at most 12 (24 if that turns out to be too few), so that someone who moves through a video
  quickly doesn't start one after the other.
- **`-copyts` with `showinfo`** gives the time, size and pixel shape of each picture. The times
  are the same wherever a run begins, except in MPEG program streams, which are always decoded
  from their start. They count from the start of the file, for the picture and the sound: in MPEG
  streams FFmpeg would count from the first picture or the first sound.
- **Several recordings in one MPEG transport stream** each have their own clock. The times of the
  packets show that, without decoding them. Such a file is decoded from its start, and FFmpeg
  makes one clock of all.
- Matroska and WebM round times to milliseconds. If the pictures come at a usual rate, the exact
  times are used, so that 29.97 pictures per second don't stutter in 30.
- In videos that are refreshed in strips instead of with whole pictures, the first ones after a
  seek can have mistakes. They are left out, and the run begins further back.
- **A file that ends too early says so:** its last picture stays, with a warning (an error with
  `--strict`). If FFmpeg fails or is stopped, another one goes on where it was. If that gets no
  further, or after four times, it is an error.
- Pictures are kept as YUV. FFmpeg delivers them twice as fast as RGBA, with 3 instead of 8
  bytes for 2 pixels. Rust converts them when a frame draws them. 256 MB of them are kept, and up to
  2 GB if they were forgotten too early.
- **Colours are those that Chrome shows.** Files without colour tags count as BT.601 below 720
  rows and as BT.709 otherwise. The primaries of P3, BT.2020, PAL, NTSC, cinemas and film are
  converted, and the curves of old televisions and of files that contain the light itself. HDR (PQ and
  HLG) is decoded with 10 bits and tone-mapped: 203 nits become half the light of white, and a
  curve brings the rest up to 1000 nits below it.
- A video without `loop` keeps its last picture after its end or `trimAfter`. The rounds of a
  loop are as long as the pictures, also for the sound, which is cut or gets silence. Each has a
  whole number of samples for both, so they stay together for hours.
- VP8 and VP9 with alpha are decoded by libvpx, because FFmpeg's own decoders drop the alpha.
- The audio of a `<Video>` goes through the audio pipeline in 8.3. A file without sound is no
  error.

---

## 9. Encoding (`oxmotion-encode`)

- FFmpeg must be on `PATH`, version **6.0 or newer**. oxmotion checks this before rendering
  frame 0 and prints an install hint for the user's OS if FFmpeg is missing.
- Video input: `-f rawvideo -pix_fmt rgba -s WxH -r FPS -i -` on stdin.
- Video output: H.264 (`libx264`) in MP4, `yuv420p`, CRF 18 by default (`--crf`) and the
  `medium` preset. An odd width or height is an error, because `yuv420p` can't store it.
- **`--encoder nvenc` and `--encoder qsv`** use `h264_nvenc` and `h264_qsv` instead. The frames
  still go through stdin, so this saves x264's time and not the copy.
  - NVENC gets a constant quantizer, CRF + 2. Compared with x264 at CRF 10, 18 and 28 on four
    scenes, that gives nearly the same SSIM, with files of 1.0 to 1.4 times the size. NVENC's
    variable bitrate (`-cq`) was worse for us: at `-cq 18`, files had 1.9 to 2.6 times the size
    of x264's at CRF 18, and a difficult scene was held at 17 Mbit/s without a message.
  - NVENC's preset is p4. p5 took longer and gave the same SSIM and size.
  - `--crf 0` is lossless with x264 and NVENC (`-tune lossless`, checked bit by bit). Quick
    Sync has no such mode, so it is an error there.
  - Quick Sync uses the requested CRF as its constant quantizer. On Intel Iris Xe, adding two
    raised the mean squared error of the grey ramp at CRF 18 from 3.32 to 5.02. The same test
    gave 2.33 with x264. Quick Sync passed the quality check at CRF 10, 18 and 28 without the offset.
  - A chip that is missing or can't take the size is an error (exit code 2), as with `--gpu`:
    falling back to x264 would hide that the export takes longer than it should. FFmpeg opens
    an encoder at the first frame, so the `.part` file is still empty when that fails, which is
    how oxmotion tells this from an error during the video.
- **Colours are converted to BT.709 and tagged as BT.709.** FFmpeg's default is an untagged
  BT.601, which players show with shifted colours in HD: pure green became (0, 215, 0).
- 29.97, 23.976 and 59.94 fps are passed on as 30000/1001, 24000/1001 and 60000/1001.
- Audio is added by the mux step in 8.3.
- If FFmpeg exits with an error, oxmotion shows the last 20 lines of its stderr.

---

## 10. Preview (`oxmotion-preview`)

```
┌ oxmotion preview ── Intro · 1920×1080 · 30fps ───────────────────┐
│ Compositions │                                                   │
│  ▸ Intro     │         [ frame drawn by the GPU ]                │
│    Outro     │                                                   │
│              ├───────────────────────────────────────────────────┤
│              │  warning src/Intro.tsx:12:7 "zIndex" isn't …      │
│              ├───────────────────────────────────────────────────┤
│ GeForce RTX… │  ▶ |◀ ▶|  42 / 149  00:01.40 / 00:04.97  Messages │
│              │  =========●-------------------------------------  │
└──────────────┴───────────────────────────────────────────────────┘
```

- **Window and drawing:** the window is built with eframe/egui 0.38 on wgpu 30. The frames
  come from the same renderers as those of an export with `--gpu`, on several threads, and
  become textures of the window. So the preview shows exactly the pixels of the export. If no
  usable GPU exists, or it fails later, the processor draws, and the window says so.
- **Playback:** threads draw up to a second of video in advance while it plays. Playback
  follows the system's clock, as the sound does (section 8.3), and drops frames rather than
  drifting; a counter shows how many were dropped. Up to 1 GiB of frames stays in memory, so
  a short video is drawn only once.
- **Controls:** a composition list, play/pause (Space), step one frame (← and →), the first
  and the last frame (Home and End), a scrubber and, for videos with sound, mute (M). F5 loads the project again, for folders
  that don't report changes.
- **Messages:** warnings, and what `console.log` prints while the project loads and in the
  frame that is on.

**Hot reload:**

```
save Intro.tsx ─▶ notify (debounced 50 ms) ─▶ load the project again: ~4 ms
   ─▶ fresh JS engines (no stale module state): ~3 ms each
   ─▶ draw the current frame: 5–10 ms            target: save → pixels < 100 ms
```

(Times of the template in 1080p, on the machine of the benchmark.)

- The selected composition, frame number and play state survive a reload. If the selected
  composition no longer exists, the preview selects the first one.
- Everything is loaded again, because it takes less time than one frame of a heavy video.
  From milestone 3 on, decoded images and videos are kept if their files didn't change.
- If the new code fails to compile or throws, the preview keeps the last good frame and
  shows the error over it. The error disappears after the next successful reload.
- The part that loads and draws has no UI code, so it can be tested without a window
  (section 13.4).

---

## 11. CLI (`oxmotion`)

```
oxmotion new <folder>                      make a project in a new or empty folder
oxmotion preview [entry] [--props …]       open the preview (default entry: src/index.tsx)
oxmotion render <composition> [options]    export a video
    -o, --output <file>       default: out/<composition>.mp4
    --gpu                     draw on the GPU (error if no usable GPU)
    --concurrency <n>         number of workers (default: cores − 1, with --gpu 6 or fewer)
    --props <json|file>       override defaultProps
    --frames <a-b>            render frames a to b, inclusive
    --crf <n>                 H.264 quality (default 18)
    --encoder <name>          x264 (default), nvenc or qsv
    --strict                  treat warnings as errors
oxmotion still <composition> [--frame <n>] [-o <file.png>] [--gpu] [--props …]
oxmotion licenses                          print the licences of oxmotion and its fonts
```

Exit codes: `0` success, `1` render error, `2` usage or environment error (bad flag, FFmpeg
missing, no GPU for `--gpu` or one that fails, no chip for `--encoder`, no window for the
preview, output that can't be written, a folder for `new` that isn't empty, unknown composition
or frame, invalid props, missing `src/index.tsx`), `130` a `render` cancelled with Ctrl+C or, on
Unix, SIGTERM.

---

## 12. Error handling

**Principles:**
- A render stops at the first error. The preview stays open.
- Every message points to a TSX line, a frame number and a component path.
- Nothing fails or degrades silently.

| What goes wrong | What the user sees |
|---|---|
| Syntax error | `Intro.tsx:14:9` and the code around it. The preview keeps the last good frame and shows the error over it |
| JS throws during a frame | The message, the stack mapped to TSX lines, and `frame 87 · <Intro> › <Sequence from={45}> › <Badge> (Badge.tsx:12)` |
| Infinite loop or very slow JS | The interrupt handler stops it: "frame 87: JS ran longer than 10 s" (2 s in the preview) |
| JS uses too much memory | "frame 87: JS exceeded the 512 MB memory limit" |
| Unsupported CSS property or invalid value | A live warning in the preview. A render prints each unique warning once with a count; `--strict` turns it into an error. Warnings about the same property at the same place count as one, and the first one is shown |
| Missing asset | Names the element and the path. A case mismatch (`logo.PNG` vs `logo.png`) is reported even on Windows, where it would work, because it breaks on Linux |
| Font family not found | Names the family and the element, and lists the families that are available |
| CommonJS, Node built-in or React import | Names the package or module and the file that imports it, and says what oxmotion supports |
| Package that isn't installed | Names it, with the `npm install` command |
| Import of a name that isn't exported | The place of the import and the code around it |
| An error in a package while it loads | Its place there, and the imports that led to it from the project's files |
| An `await` outside of functions that never ends | Its place |
| FFmpeg missing or too old | Checked before frame 0, with an install hint for the user's OS |
| FFmpeg crashes | Its exit code and the last 20 lines of its stderr |
| `--gpu` with no usable GPU | Error (exit code 2), not a silent fallback, because a hidden slowdown is worse than an error. A driver that draws on the processor doesn't count as a GPU. The preview falls back to the CPU and shows a banner |
| Many simultaneous GPU filters | Workers share a budget of 768 units per device. A blur or soft box shadow costs one, a drop shadow three. A frame above that budget uses the CPU and the CLI reports how many did so |
| The GPU fails during a render | Its name and what went wrong first (exit code 2) |
| A frame too large for the GPU | The size, the GPU's name and its limit (exit code 2) |
| A character from a font that wasn't named | A warning with the character, the named fonts and the font that draws it |
| A character that no tried font has | A warning that names it |
| Output that can't be replaced | Refused before the first frame (exit code 2). If it only shows after the render, the finished video stays in the `.part` file, and the error says so |
| `console.log` | The message with its frame and TSX line, also when that frame fails |
| `Math.random()` used | Works deterministically (3.5), plus a hint to use `random(seed)`, shown once |

The known exceptions to "Nothing fails or degrades silently":
- Warnings about characters are lost when the same frame fails before it is painted.
- A frame's JS warnings are lost if its JS threw.
- The limits of the rasterizers (section 6) are silent.
- Thai, Lao, Khmer and Burmese text, which has no spaces between words, doesn't wrap inside
  such a run and overflows its box, without a warning. parley's dictionaries for these
  scripts (its `complex-scripts` feature) are off. Chinese and Japanese text wraps.

When a render fails, oxmotion runs the cancellation in 7.3.

---

## 13. Testing

```
                ┌────────────────┐  benchmark vs Remotion (manual, real hardware)
               ┌┴────────────────┴┐  real-GPU tests (maintainer's machine, before each release)
              ┌┴──────────────────┴┐  end-to-end: TSX → MP4 → decode it back and check
             ┌┴────────────────────┴┐  pixel snapshots: CPU = reference, GPU with tolerance
            ┌┴──────────────────────┴┐  stage snapshots: element tree, display list (as text)
           ┌┴────────────────────────┴┐  unit tests: pure functions in every crate
```

### 13.1 Unit tests

- **CSS parser:** `"0 8px 24px #7c5cff80"` becomes a `BoxShadow { … }`, and invalid input
  gives an error with its position.
- **Reorder buffer:** property tests check that frames finishing in any order come out
  exactly as 0..N, and that frames in flight never exceed the window.
- **Clip stitcher:** a table of record sequences mapped to their expected clips (Sequence
  offsets, conditional audio, Loop restarts, playbackRate).
- **Readback padding:** widths 1, 7, 1080, 1920 and 3840.
- **`interpolate`, `spring`, `Easing`:** run inside QuickJS and compared with values
  recorded by running Remotion once. Those values are stored as JSON fixtures and
  regenerated with the benchmark's Remotion install.

### 13.2 Stage snapshots

For each test scene, `insta` snapshots the element tree and the display list as readable
text. A layout bug then shows up as a diff like `Text "Hello" x=812 → x=798`, not as a
pixel blob.

### 13.3 Pixel snapshots

- `tests/scenes/*.tsx` holds small scenes that each test one feature (gradients, shadows,
  blur, clipPath, blend modes, text wrapping, `<Span>`, image fit, dashed `<Path>`, …). Each
  scene lists the frames to check.
- **CPU is the reference.** vello_cpu output is compared with committed PNGs in
  `tests/snapshots/`.
  - The comparison is exact on x86-64 (Linux and Windows). On other processors, such as
    macOS on ARM, it allows ±1 per channel, because their SIMD instructions may round
    differently.
  - If vello_cpu turns out to produce identical pixels on every platform, the tolerance is
    removed.
- Tests use only the fonts in `tests/fonts/` (OFL-licensed) and the built-in Inter, with
  system fonts switched off, except where a test runs the program itself. Otherwise
  snapshots would depend on which fonts the machine has.
- When a test fails, it writes `actual.png` and `diff.png` (changed pixels in magenta) to
  `target/snapshots/`. `cargo xtask bless` accepts the new output.
- **GPU:** the same scenes are rendered with vello_gpu and compared with what vello_cpu
  draws. A channel may differ by up to 4/255, and by more than 2/255 on at most 0.5% of the
  pixels: blurs and shadows do. The unit tests of `oxmotion-raster` also draw each frame on
  both, and allow 4/255. These limits hold for the test scenes. Blend modes such as
  `color-dodge` and `hue`, and many layers above each other, enlarge a difference of one
  step, so the CPU and the GPU can differ more there: up to 113/255 at single pixels, seen
  with `color-dodge` above gradients.
- The GPU parts of all tests run only if `OXMOTION_GPU` is `hardware` or `software`. A plain
  `cargo test` needs no GPU.

### 13.4 GPU tests without a GPU, and end-to-end tests

- **Software GPU drivers in CI.** GitHub Actions has no GPU, so the GPU snapshot tests run
  on lavapipe (Vulkan, Linux) and WARP (DX12, Windows), selected with
  `OXMOTION_GPU=software`. These drivers are slow but run the same vello_gpu code, so CI
  catches readback padding bugs, mixed-up frames and shader validation errors.
  `cargo xtask test-gpu` runs the same tests on a real GPU before each release.
- **Frame barcode.** A test scene draws its own frame number as 16 black-and-white blocks.
  CI renders 90 frames with `--concurrency 8` (and `--gpu` on the software drivers), decodes
  the MP4 and reads each barcode back. The result must be exactly 0, 1, 2, …, 89.
- **ffprobe checks:** frame count, fps, size, duration, pixel format, and whether an audio
  stream exists.
- **Audio onset.** The test generates a 1 kHz tone with FFmpeg, so the repo
  has no binary audio fixtures. It places the tone with `<Sequence from={30}>` at 30 fps,
  and the decoded output must start at 1.000 s ± 1 ms with the expected level.
- **Error messages:** the cases in section 12 are snapshotted word for word.
- **Preview:** tests save a file and check that the new picture appears at the same frame, both
  without a window and with one that exists only in memory (`egui_kittest`).

### 13.5 CI (GitHub Actions)

```
lint      cargo fmt --check · clippy -D warnings
types     cargo xtask types: tsc over a new project, all videos in the repo, a list of mistakes
          and the source of the "oxmotion" module
test      ubuntu · windows · macos (ARM): unit, stage snapshots, CPU pixel snapshots
gpu-soft  ubuntu (lavapipe) · windows (WARP): GPU pixel snapshots, barcode test with --gpu
e2e       ubuntu · windows · macOS, with FFmpeg: barcode, ffprobe, audio onset, error messages
package   cargo package: each crate builds from what crates.io would get
```

---

## 14. Benchmark (milestone 1)

The benchmark answers one question with numbers: is oxmotion actually faster than Remotion?

```
bench/
  README.md              what is measured, how it stays fair, how to run it
  oxmotion/src/          the scenes for oxmotion
  remotion/src/          the same scenes for Remotion, with the same numbers
  results/<date>-<machine>.md, .json, and -<scene>.jpg
```

| Scene | Content | Limited by |
|---|---|---|
| `simple-spring` | text with a spring | the encoder |
| `layer-heavy` | 200 boxes with shadows, blur and blend modes | drawing |
| `kinetic-text` | a spring for each word | text and JS |

Each scene has 300 frames in 1080p30. These times are the median of 5 runs, after one warm-up
run that is discarded. For the exports, the tools take turns. Memory is measured in a run of
its own.

| Metric | Remotion | oxmotion CPU | oxmotion `--gpu` |
|---|---|---|---|
| Export: command start → finished MP4 | ✓ | ✓ | ✓ |
| Drawing alone, without the encoder | | ✓ | ✓ |
| x264 alone, with frames from memory | ✓ (the limit for all three) | | |
| Frame 165 as a PNG · most memory used | ✓ | ✓ | ✓ |

**Fairness rules:**
- Resolution, fps, number of frames and x264 settings are the same.
- The benchmark first tries six settings for Remotion (three values of `--concurrency`, two of
  `--gl`) and uses the fastest one for that scene. oxmotion runs with its defaults.
- Remotion's bundling isn't part of its times, and is reported separately.
- The versions of Remotion, Chrome, Node.js and both FFmpegs are recorded.
- Frames 30, 165 and 299 from both tools are saved side by side with the results, so readers
  can check that the scenes match. (Frame 0 is almost empty in two scenes.)

The benchmark doesn't run in CI, because shared runners are too noisy. A maintainer runs
`cargo xtask bench` and commits the results, and the README quotes them.

---

## 15. Repository layout

### 15.1 Folders

```
oxmotion/
├─ Cargo.toml             workspace; pins wgpu 30 and vello_* 0.5 in one place
├─ rust-toolchain.toml
├─ crates/
│  ├─ oxmotion-core/      shared plain types: ElementTree, DisplayList, Sound, FrameBuffer, SourceLocation
│  ├─ oxmotion-js/        oxc transform, module loader (oxc_resolver), JsEngine trait + QuickJS,
│  │  └─ js/              JSX runtime and expand pass; js/ holds the built-in "oxmotion" module in TS
│  ├─ oxmotion-scene/     CSS parsing + cache, styles, taffy layout, parley text → DisplayList
│  ├─ oxmotion-raster/    Rasterizer trait: cpu (vello_cpu), gpu (vello_gpu); the painter both share
│  ├─ oxmotion-ffmpeg/    FFmpeg discovery and version check, starting and stopping it
│  ├─ oxmotion-media/     shared assets: images, SVG, fonts, video decoder per source; clip stitcher,
│  │                      audio decode and mixer
│  ├─ oxmotion-encode/    raw-video sink, final mux
│  ├─ oxmotion-render/    orchestrator and embeddable Rust API: worker pool, reorder window,
│  │                      timeline pass
│  ├─ oxmotion-preview/   the window, the threads that load and draw, the file watcher, cpal playback
│  └─ oxmotion/           the CLI binary: new · preview · render · still   (cargo install oxmotion)
│     └─ template/        what `oxmotion new` writes
├─ examples/              example videos, also run as end-to-end tests
├─ tests/                 scenes/*.tsx · snapshots/*.png · fonts/ · types/
├─ bench/                 Remotion vs oxmotion harness and results/
├─ xtask/                 bless · test-gpu · types · bench
└─ docs/superpowers/specs/
```

### 15.2 Dependencies between crates

```
oxmotion (CLI) ─┬─▶ oxmotion-preview ─▶ oxmotion-render
                └─────────────────────▶ oxmotion-render ─▶ js · scene · raster · media · encode ─▶ core
```

- Only `oxmotion-render` depends on every crate. It is also the Rust API for embedding
  oxmotion, for example in a server that renders personalised videos.
- `oxmotion-scene` and `oxmotion-raster` do no I/O, so their tests use in-memory data.
- Only `oxmotion-media` and `oxmotion-encode` start FFmpeg processes, both through
  `oxmotion-ffmpeg`.
- `oxmotion-core` holds only plain data types and has no heavy dependencies. Crates share
  types through it instead of depending on each other.

### 15.3 Single sources of truth

- **The built-in JS module** is written in TypeScript in `crates/oxmotion-js/js/`. It lives
  inside the crate because `cargo publish` only packages files from the crate's own folder.
  The program makes its `.d.ts` files from the type annotations in this source (oxc's isolated
  declarations). CI checks with `tsc` that the code fits its annotations.
- **Style property types** are made from the Rust property table: the program tries values on
  the setter of every property. Nothing generated is committed.

---

## 16. Milestones

Each milestone gets its own implementation plan. The first plan covers milestone 1.

**Milestone 1: first video, and proof that it's fast**
- The workspace, `oxmotion-core`, and CI with the lint, test, gpu-soft and e2e jobs.
- `oxmotion-js`: oxc transform, QuickJS runtime, JSX runtime, the expand pass,
  `<Composition>`, `<Sequence>`, `useCurrentFrame`, `useVideoConfig`, `interpolate`,
  `spring`, `Easing`.
- `oxmotion-scene`: `<Fill>`, `<Box>`, `<Text>`, `<Span>`. Layout properties; background
  (colour and gradients), border, radius, boxShadow, opacity, 2D transform, `filter: blur()`
  and `drop-shadow()`, mixBlendMode, `overflow: hidden`; the text properties; `loadFont`.
- `oxmotion-raster`: the CPU and GPU backends.
- `oxmotion-encode` (H.264) and `oxmotion-render` (workers, reorder window).
- The CLI's `render` and `still` commands.
- The unit, stage, pixel and barcode tests.
- **The benchmark (section 14), with results committed.**

**Milestone 2: preview**
- `oxmotion-preview`: the window, GPU preview with CPU fallback, scrubber and controls, hot
  reload, the error overlay and the warnings panel.
- `oxmotion preview` and `oxmotion new` with the default template.
- The TypeScript types, which the program writes into the project.

**Milestone 3: media and the rest of the v0.1 API**
- `<Img>`, `<Svg>`, `<Path>`, `clipPath`.
- `<Audio>`: collection, stitching, mixing, muxing and preview playback.
- `<Video>`: the shared decoder.
- `<Series>`, `<Loop>`, `interpolateColors`, `random`, `noise2D`, `measureText`, `fitText`.
- npm ESM imports through `oxc_resolver`.

**v0.1 release**
- README with the benchmark results and the per-frame diagram.
- API docs, examples, and `cargo install oxmotion`.

**After v0.1 (not yet ordered)**
- Mask layers and colour filters.
- CommonJS npm packages.
- Video export with alpha (ProRes 4444, VP9) and other codecs.
- RGBA → YUV conversion on the GPU, to cut readback from 8.3 MB to 3.1 MB per 1080p frame.
- Zero-copy hardware encoding straight from GPU textures.
- The encoders of AMD (AMF) and Apple (VideoToolbox).

---

## 17. Verified dependencies (checked 2026-12-10)

| Crate / tool | Version | Note |
|---|---|---|
| `vello_cpu` | 0.5.0 | `multithreading` feature is optional (rayon) |
| `vello_gpu` | 0.5.0 | depends on wgpu ^30; `webgl` is an optional feature, left off; its cache for glyphs belongs to one renderer, and oxmotion doesn't use it |
| `vello_common`, `glifo` | 0.5.0, 0.6.0 | what both vello backends build on; the versions follow theirs |
| `wgpu` | 30.x | 31.0.1 exists, but vello_gpu 0.5 and egui-wgpu 0.38 both require 30 |
| `egui`, `eframe`, `egui-wgpu` | 0.38.1 | egui-wgpu depends on wgpu ^30 |
| `rquickjs` | 0.15.0 | `Runtime` is `Send` only with `parallel`; memory limit doesn't work with custom allocators |
| `oxc` | 0.162.0 | automatic JSX runtime with `importSource`, source maps |
| `oxc_resolver` | 11.25.1 | Node-style resolution for npm imports |
| `taffy` | 0.17.0 | flexbox layout |
| `parley` | 0.14.0 | text layout and shaping |
| `color` | 0.3.3 | CSS colour parsing; vello and parley use it too |
| `png` | 0.18 | writes stills |
| `usvg` | 0.51.0 | SVG parsing |
| `image` | 0.25.10 | PNG, JPEG, WebP decoding |
| `notify` | 9.0.1 | file watching |
| `cpal` | 0.18.2 | audio playback in the preview |
| `clap` | 4.6.10 | CLI |
| `pollster` | 0.4 | waits for wgpu's futures |
| `process-wrap` | 11.1 | stops FFmpeg together with the programs it started, on Windows |
| `insta` | 1.49.0 | stage snapshots |
| FFmpeg | ≥ 6.0 required | developed against 9.0.1 |

When wgpu is upgraded, vello_gpu and egui-wgpu have to follow, or else the program contains
wgpu twice.

---

## 18. Values calibrated in milestone 1

Milestone 1 measures these values. The ones that aren't marked as measured are still the
first guess.

| Value | Now |
|---|---|
| Default `--concurrency` | logical cores − 1; with `--gpu` at most 6, and fewer above 1920x1080 (measured) |
| Reorder window | 2 × workers, max 512 MB |
| GPU vs CPU snapshot tolerance | ≤ 4/255 per channel, and > 2/255 on ≤ 0.5% of pixels (measured) |
| CPU snapshot tolerance off the reference platform | ±1 per channel |
| JS time budget per frame | 10 s render, 2 s preview |
| JS memory limit per runtime | 512 MB |

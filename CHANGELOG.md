# Changelog

What is new in each version, for people who make videos with oxmotion. [CONTRIBUTING.md](CONTRIBUTING.md#choose-the-version) says which change gets which number.

`oxmotion --version` shows yours. The command that [installs oxmotion](README.md#try-it) also updates it, and `claude plugin update oxmotion@oxmotion` updates the plugin.

## 0.4.8 (2026-12-25)

### Fixed

- Frames with many blurs and shadows could overwhelm the GPU and stop an export. Workers now share a limit on filters in flight. If even one frame exceeds it, oxmotion draws that frame on the CPU and reports the count.
- Frosted glass that slides or zooms past the edge of a solid background no longer picks up a dark rim.
- With the built-in Inter, symbols such as ❤️ can use the system colour emoji font. oxmotion warns when it uses that font or cannot find one. Missing-font suggestions omit hidden system families.
- When FFmpeg rejects the NVENC rate control option, the error explains how to check whether the build includes `h264_nvenc`.
- The FFmpeg tests work with Homebrew builds that have SVT-AV1 in place of libaom and can decode WebP without encoding it.

## 0.4.7 (2026-12-24)

### Faster

- Frosted glass can take less time to blur on x86-64 processors with AVX2. Other processors, including Apple silicon, keep the previous calculation. Both paths use the same rounding.

## 0.4.6 (2026-12-24)

### Fixed

- On the GPU, a blur or drop shadow could look slightly different depending on which frames the same worker drew earlier. Filtered frames now start with the same temporary texture sizes as a still. Resetting those textures can cost time on projects with many filters or shadows.

## 0.4.5 (2026-12-24)

### Faster

- Repeated elements can take less time to prepare. When a project reuses styles or picture props, oxmotion checks their current values before reusing the JSON it sends to Rust. Preparing [800 reused paths](bench/README.md#measure-javascript-frame-preparation) on our test laptop took 7.36 ms per frame, down from 7.96 ms. Rebuilding the paths every frame took about the same time in both versions.

## 0.4.4 (2026-12-24)

### Faster

- Frosted glass over diagrams takes less time to draw. oxmotion skips paths that cannot reach the glass and mirrors only the pixels needed at the edges of the blur. On our test laptop, drawing [12 glass panels over 800 strokes](bench/README.md#measure-drawing-frosted-glass) on the CPU took 21.6 ms per frame, down from 46.9 ms.

## 0.4.3 (2026-12-24)

### Faster

- Large JSON imports load faster. Each worker checks the data without building a second copy of the object tree. On our test laptop, loading a project with [80,000 records](bench/README.md#measure-loading-a-json-import) took 378 ms, down from 611 ms.
- Frames with many paths take less work to prepare. oxmotion now checks picture props while copying them.

## 0.4.2 (2026-12-24)

### Faster

- Frames with many elements take less time to prepare. Reading a frame with 800 paths took 1.21 ms on our test laptop, down from 2.91 ms. Drawing and encoding take additional time.
- GPU exports copy the finished pixels directly into the output buffer. Common widths such as 1920 and 3840 need just one copy per frame.

## 0.4.1 (2026-12-24)

### Fixed

- Quick Sync (`--encoder qsv`) keeps more detail at the default quality. On Intel Iris Xe the files were 23% to 27% larger than in 0.4.0 across three test scenes. Use `--crf 20` to keep the old default. [Choosing an encoder](docs/reference.md#the-encoder)

## 0.4.0 (2026-12-24)

### New

- `backdropFilter: "blur(16px)"` makes frosted glass: it blurs what is behind an element. Unlike in a browser, it goes on doing that while a parent fades in. In our 1080p test with 18 glass cards, the export took a fifth longer than without the blur. [More about it](docs/reference.md#frosted-glass)

## 0.3.0 (2026-12-24)

### New

- The `fill` and `stroke` of a `<Path>` can be a `linear-gradient()` or a `radial-gradient()`, for example for the area below the line of a chart. [More about it](docs/reference.md#path)

## 0.2.0 (2026-12-24)

### New

- `oxmotion render --encoder nvenc` encodes with the chip in NVIDIA graphics cards, and `--encoder qsv` with the one in Intel processors. The processor is free for drawing then: 300 frames with many blurs take 2.0 s instead of 3.9 with `--gpu`, and 4.2 s instead of 6.4 without. The quality is about the same, and the files were between 15% smaller and 40% larger in our videos. x264 stays the default. [More about it](docs/reference.md#the-encoder)

## 0.1.1 (2026-12-24)

### New

- A [plugin for Claude Code](plugin/README.md), whose four skills other agents can read too: make a video, make videos from data, add captions to a clip, and move a Remotion project to oxmotion.

### Faster

- Frames with many elements. In a video with 842 elements in each frame, running its code takes 4.4 ms per frame instead of 7.4. Exporting 900 frames of it takes 5.0 s instead of 5.1 on the CPU, where drawing takes longer than the code, and 5.5 s instead of 6.1 with `--gpu`.

## 0.1.0 (2026-12-23)

The first version.

- **Commands:** `new` makes a project, `preview` shows it and follows every change, `render` makes an MP4 with H.264 and AAC on the CPU or with `--gpu`, and `still` makes a PNG.
- **Timing and animation:** `<Sequence>`, `<Series>`, `<Loop>`, `interpolate`, `interpolateColors`, `spring`, easing curves, `random` and `noise2D`.
- **Styles** with the names of CSS: flexbox, gradients, borders, shadows, transforms, clip paths, filters and blend modes.
- **Text** with your own fonts, installed ones or Inter, and `measureText` and `fitText`.
- **Files:** images, SVG, `<Path>`, `<Video>`, `<Audio>`, JSON, and npm packages that are ES modules.

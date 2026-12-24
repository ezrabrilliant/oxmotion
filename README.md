# oxmotion

**Write motion graphics in TSX. Render them natively, on your CPU or GPU.**

oxmotion isn't fast because your code becomes Rust.
It's fast because there's no browser in the way.

[![The chart, the captions and the logo of the examples next to each other, and the words "Made of code"](docs/examples.webp)](examples/)

These are the [example videos](examples/) of this repo: a chart from a JSON file, captions for a vertical video, and a logo that draws itself.

> **Status: early development.** Everything on this page works. oxmotion isn't on crates.io yet, and until 1.0, the API can still change. The [changelog](CHANGELOG.md) says what is new in each version.

## The idea

Writing video as code is great: components, props, version control, and templates that turn data into a thousand videos. But the usual way to render it is to load every frame as a web page in a headless browser and capture the result. Most of each frame's time goes into the browser itself: updating the DOM, resolving CSS, layout, paint and capture.

oxmotion keeps the part developers like, writing scenes as TSX components with `useCurrentFrame()`, `spring()` and `<Sequence>`. It replaces the browser with a native engine written in Rust.

```tsx
import { Fill, Text, useCurrentFrame, useVideoConfig, spring } from "oxmotion";

export function Intro() {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const pop = spring({ frame, fps });

  return (
    <Fill style={{ background: "#0f172a", alignItems: "center", justifyContent: "center" }}>
      <Text style={{ fontSize: 96, color: "white", transform: `scale(${pop})` }}>
        Hello
      </Text>
    </Fill>
  );
}
```

## How fast is it?

Three videos of 300 frames in 1920×1080, written once for oxmotion and once for [Remotion](https://www.remotion.dev), which draws with a browser. The times go from the start of the command to the finished MP4, on an 8-core Ryzen 7 8700F with an RTX 4070 SUPER:

| | Remotion | oxmotion | oxmotion `--gpu` |
|---|---|---|---|
| A title card | 5.6 s | **1.2 s** (4.5×) | 1.6 s (3.4×) |
| 200 turning boxes with shadows and blurs | 12.0 s | 6.3 s (1.9×) | **3.9 s** (3.1×) |
| Sentences that spring in word by word | 5.6 s | **1.4 s** (4.0×) | 1.8 s (3.1×) |

Remotion ran with the fastest of six settings that we tried for each video, and the time it needs to bundle a project isn't counted. Encoding is part of every time: x264 alone takes 1.1 s of the first video. These are three videos on one machine, so yours may give other numbers. [How it was measured](bench/README.md), [all results](bench/results/2026-12-23-ryzen-8700f-rtx-4070s.md), and `cargo xtask bench` runs it on your machine.

## Try it

You need [Rust](https://rustup.rs) 1.99 or newer (`rustup update` gets it), a C compiler, which builds the JavaScript engine, and [FFmpeg](https://ffmpeg.org) 6 or newer. On Linux, you also need the headers of ALSA, the sound system: `sudo apt install libasound2-dev pkg-config` on Debian and Ubuntu.

```sh
cargo install --locked --git https://github.com/ezrabrilliant/oxmotion oxmotion
```

That takes a few minutes, because it compiles everything. Then make a project and open the preview:

```sh
oxmotion new my-video
cd my-video
oxmotion preview
```

![The preview window: a list of compositions, the video, and the controls to play it](docs/preview.png)

Change `src/Intro.tsx` and save it: the window shows the new version right away, at the same frame. If there is a mistake in the code, it says where, and the last good picture stays. Space plays and stops, the arrow keys go frame by frame, and M switches the sound off.

To make the video, as `out/Intro.mp4`:

```sh
oxmotion render Intro
```

One composition makes many videos: `--props props.json` gives it other props. For a single frame as a PNG image, there is `oxmotion still Intro --frame 12`.

Editors such as VS Code know every element, style and function of oxmotion, without `npm install`: each command writes the program's own types into `.oxmotion/`, which git ignores.

## Let an agent write it

There is a [plugin for Claude Code](plugin/) that teaches it to make videos with oxmotion: it plans the scenes, writes them, looks at the rendered video, and improves what isn't good yet.

```sh
claude plugin marketplace add ezrabrilliant/oxmotion
claude plugin install oxmotion@oxmotion
```

Then ask for a video in your own words. For other agents, `npx skills add ezrabrilliant/oxmotion` installs the same skills.

## What it can do

The [reference](docs/reference.md) has all of it, with examples.

- **Timing**: `useCurrentFrame()`, `<Sequence>`, `<Series>` and `<Loop>`.
- **Animation**: `interpolate` and `spring`, which return the same numbers as Remotion's, `interpolateColors`, easing curves, and `random` and `noise2D`, which are the same in every render.
- **Layout and style**: flexbox, gradients, borders, shadows, transforms, clip paths, blur, frosted glass and blend modes, all with the names of CSS.
- **Text**: your own fonts, installed ones or the built-in Inter. `fitText` finds the size with which a title fits.
- **Pictures**: PNG, JPEG, WebP and SVG files, and `<Path>` for shapes and lines that draw themselves.
- **Video and sound**: any file that FFmpeg can read, also faster or slower at the same pitch. Transparent WebM and MOV files stay transparent, and HDR videos, as phones record them, become normal ones.
- **Packages from npm**: those that are ES modules and don't need a browser, Node.js or React, such as D3.
- **Export**: MP4 with H.264 and AAC, on all cores of the processor, or on the GPU with `--gpu`. `--encoder nvenc` and `--encoder qsv` leave the encoding to a chip of NVIDIA or Intel, respectively. [Compare export times and file sizes](docs/reference.md#the-encoder).

When you use a style that oxmotion can't draw, a warning names it and the line in your code. Some things are still missing: other formats for the export, such as transparent videos, CSS masks and colour filters, line breaks in Thai, Lao, Khmer and Burmese, and npm packages in the older format CommonJS, unless you [convert them](docs/reference.md#files-and-packages).

## How it works

```
 your .tsx ──▶ built-in JavaScript engine ──▶ a description of the frame
                                                     │
                 Rust: layout · text · layers ◀──────┘
                                │
                 vello: GPU (wgpu) or CPU ──▶ pixels ──▶ FFmpeg ──▶ MP4
```

- Your TSX runs as JavaScript inside oxmotion. It only *describes* each frame and is never compiled to Rust.
- Layout, text shaping and drawing happen in Rust, on the CPU. With `--gpu`, the GPU does the drawing. FFmpeg encodes the video.
- On the GPU, oxmotion uses DirectX 12, Vulkan or Metal through wgpu. No WebGL and no browser are involved.
- You need one binary plus FFmpeg: no Chrome, and no Node.js.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) says how to build and test oxmotion, and where things are.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

The built-in font Inter (`crates/oxmotion-scene/assets/Inter.ttf`) is licensed under the [SIL Open Font License 1.1](crates/oxmotion-scene/assets/Inter-OFL.txt). The preview shows code in the font Hack, which has [its own licence](crates/oxmotion-preview/assets/Hack-LICENSE.txt). The easing curves follow code of [two other projects](crates/oxmotion-js/THIRD-PARTY-LICENSES.txt) with the MIT license. `oxmotion licenses` prints all of these. The font and the data of the examples are listed [with them](examples/README.md).

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in oxmotion by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

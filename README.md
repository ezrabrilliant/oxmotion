# oxmotion

**Write motion graphics in TSX. Render them natively, on your CPU or GPU.**

oxmotion isn't fast because your code becomes Rust.
It's fast because there's no browser in the way.

> **Status: early development.** Videos made of shapes, text, images, SVG files and sound work today, with a live preview and export on the CPU or the GPU. Video files come next. Star or watch the repo to follow along.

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

You need [Rust](https://rustup.rs), a C compiler, which builds the JavaScript engine, and [FFmpeg](https://ffmpeg.org) 6 or newer. On Linux, you also need the headers of ALSA, the sound system: `sudo apt install libasound2-dev pkg-config` on Debian and Ubuntu. In a clone of this repo:

```sh
cargo install --locked --path crates/oxmotion
```

Then make a project and open the preview:

```sh
oxmotion new my-video
cd my-video
oxmotion preview
```

![The preview window: a list of compositions, the video, and the controls to play it](docs/preview.png)

Change `src/Intro.tsx` and save it: the window shows the new version right away, at the same frame. If there is a mistake in the code, it says where, and the last good picture stays. Space plays and stops, the arrow keys go frame by frame, and M switches the sound off.

To make the video:

```sh
oxmotion render Intro
```

It is `out/Intro.mp4`. For a single frame as a PNG image, use `oxmotion still Intro --frame 12`.

Editors such as VS Code know every element, style and function of oxmotion, without `npm install`: each command writes the program's own types into `.oxmotion/`, which git ignores.

All three commands take `--props`, so one composition makes many videos: `--props '{ "title": "Hi" }'`. Windows shells treat the quotes in inline JSON differently, so there, put the props in a file and pass its name: `--props props.json`.

`<Text>` uses the built-in font Inter unless you name another, so it looks the same on every machine. Fonts of your own go in `public/`: `loadFont({ family: "Brand", src: staticFile("Brand.ttf") })`, then `fontFamily: "Brand"`. Installed fonts work by their name too (on Linux, they're found through fontconfig). oxmotion warns when a character comes from a font you didn't name.

For titles of any length, `fitText(title, style, { width: 1600 })` returns the largest `fontSize` with which the text fits in one line, and `measureText(text, style)` how wide and high a text is.

Images and SVG files go in `public/` as well: `<Img src={staticFile("photo.jpg")} />` and `<Svg src={staticFile("logo.svg")} style={{ width: 200 }} />`. SVG files stay sharp at any size, and `color` in their style sets what they draw in `currentColor`. oxmotion draws their shapes, gradients, patterns, clips, masks, blurs and shadows. For what it can't draw, such as text that wasn't turned into paths, it prints a warning.

Music and other sounds are elements too. They play while they are there, so a `<Sequence>` starts and ends them:

```tsx
<Audio src={staticFile("music.mp3")} volume={(frame) => interpolate(frame, [0, 30], [0, 0.6])} />
<Sequence from={45}>
  <Audio src={staticFile("whoosh.wav")} />
</Sequence>
```

`trimBefore` and `trimAfter` play only a part of a file, `playbackRate` changes the speed but not the pitch, and `loop` starts it again. Any file works that FFmpeg can read, also the sound of a video.

Videos work the same way, and take a style like images do:

```tsx
<Video src={staticFile("clip.mp4")} style={{ width: 960, borderRadius: 24 }} />
<Video src={staticFile("background.webm")} loop muted style={{ width: "100%", height: "100%", objectFit: "cover" }} />
```

They play their sound too, unless they are `muted`. After its end, a video keeps showing its last picture. A video can have any frame rate, WebM and MOV files can be transparent, and HDR videos, as phones record them, become normal ones. GIFs are videos as well.

Packages from npm work if they are ES modules and don't need a browser, Node.js or React. D3 does, for example, so `npm install d3-scale @types/d3-scale` in the project's folder is all it takes for this:

```tsx
import { scaleLinear } from "d3-scale";

const x = scaleLinear().domain([0, 40]).range([0, 1600]);
```

Each frame is drawn at once, so timers never end. Animation libraries work if they can jump to a time, such as GSAP with a paused timeline: `timeline.seek(frame / fps)`. Make the timeline within the component, because frames are drawn in no fixed order, and what one frame changes outside of it would show up in others. If a package is CommonJS, which is the older format, oxmotion says so. Most of them can be converted: `npx esbuild svgpath --bundle --format=esm --outfile=src/svgpath.js`, and then `import svgpath from "./svgpath"`.

The preview draws on the GPU if there is one. With `--gpu`, the other two commands do too: `oxmotion render Intro --gpu`. That can pay off for heavy frames with many blurs and shadows. Simple videos are as fast or faster without it, because there FFmpeg or your own code takes most of the time. `--gpu` needs a graphics card or a built-in GPU, with a driver for DirectX 12 or Vulkan on Windows, for Vulkan on Linux, or for Metal on macOS. Virtual machines, containers and servers often have none; there, leave `--gpu` out.

`console.log` prints to the messages of the preview, and to the terminal when you render, with the frame and the line in your code: `[log] src/Intro.tsx:8:3: frame 12: 0.8`.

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

## Planned for v0.1

Today: `useCurrentFrame`, `interpolate`, `interpolateColors`, `spring`, `random`, `noise2D`, `measureText` and `fitText`; `<Sequence>`, `<Series>` and `<Loop>`; `<Fill>`, `<Box>`, `<Text>`, `<Img>`, `<Svg>`, `<Path>`, `<Audio>` and `<Video>`; flexbox, gradients, shadows, transforms, clip paths, blur and blend modes; packages from npm; the preview; and MP4 export on the CPU or the GPU.

What is left is the release itself.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

The built-in font Inter (`crates/oxmotion-scene/assets/Inter.ttf`) is licensed under the [SIL Open Font License 1.1](crates/oxmotion-scene/assets/Inter-OFL.txt). The preview shows code in the font Hack, which has [its own licence](crates/oxmotion-preview/assets/Hack-LICENSE.txt). `oxmotion licenses` prints both.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in oxmotion by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

# oxmotion

**Write motion graphics in TSX. Render them natively, on your CPU or GPU.**

oxmotion isn't fast because your code becomes Rust.
It's fast because there's no browser in the way.

> **Status: early development.** Silent videos made of shapes and text render today, on the CPU or the GPU. The preview window, images and audio come next. Star or watch the repo to follow along.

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

You need [Rust](https://rustup.rs), a C compiler, which builds the JavaScript engine, and [FFmpeg](https://ffmpeg.org) 6 or newer. In a clone of this repo:

```sh
cargo install --locked --path crates/oxmotion
```

Then make a folder with one file, `src/index.tsx`:

```tsx
import { Composition, Fill, Text, spring, useCurrentFrame, useVideoConfig } from "oxmotion";

function Intro({ title }: { title: string }) {
  const pop = spring({ frame: useCurrentFrame(), fps: useVideoConfig().fps });
  return (
    <Fill style={{ background: "linear-gradient(135deg, #0f172a, #312e81)", alignItems: "center", justifyContent: "center" }}>
      <Text style={{ fontSize: 160, fontWeight: 700, color: "white", transform: `scale(${pop})` }}>{title}</Text>
    </Fill>
  );
}

export default (
  <Composition id="Intro" component={Intro} width={1920} height={1080} fps={30} durationInFrames={90}
    defaultProps={{ title: "Hello" }} />
);
```

and render it from that folder:

```sh
oxmotion render Intro
```

The video is `out/Intro.mp4`. For a single frame as a PNG image, use `oxmotion still Intro --frame 12`.

Both commands take `--props`, so one composition makes many videos: `--props '{ "title": "Hi" }'`. Windows shells treat the quotes in inline JSON differently, so there, put the props in a file and pass its name: `--props props.json`.

`<Text>` uses the built-in font Inter unless you name another, so it looks the same on every machine. Fonts of your own go in `public/`: `loadFont({ family: "Brand", src: staticFile("Brand.ttf") })`, then `fontFamily: "Brand"`. Installed fonts work by their name too (on Linux, they're found through fontconfig). oxmotion warns when a character comes from a font you didn't name.

With `--gpu`, both commands draw on the GPU: `oxmotion render Intro --gpu`. That can pay off for heavy frames with many blurs and shadows. Simple videos are as fast or faster without it, because there FFmpeg or your own code takes most of the time. `--gpu` needs a graphics card or a built-in GPU, with a driver for DirectX 12 or Vulkan on Windows, for Vulkan on Linux, or for Metal on macOS. Virtual machines, containers and servers often have none; there, leave `--gpu` out.

`console.log` prints to the terminal, with the frame and the line in your code: `[log] src/index.tsx:4:11: frame 12: 0.8`. To look at one frame only, use `oxmotion still Intro --frame 12`.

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
- Rendering needs one binary plus FFmpeg: no Chrome, and no Node.js.

## Planned for v0.1

Today: `useCurrentFrame`, `interpolate`, `spring` and `<Sequence>`; `<Fill>`, `<Box>` and `<Text>`; flexbox, gradients, shadows, transforms, blur and blend modes; and MP4 export on the CPU or the GPU.

- `<Series>`
- `<Img>`, `<Svg>`, `<Path>`, `<Audio>`, `<Video>`
- Clip paths
- A preview window that reloads instantly on save, drawn on the GPU

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

The built-in font Inter (`crates/oxmotion-scene/assets/Inter.ttf`) is licensed under the [SIL Open Font License 1.1](crates/oxmotion-scene/assets/Inter-OFL.txt). `oxmotion licenses` prints that licence.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in oxmotion by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

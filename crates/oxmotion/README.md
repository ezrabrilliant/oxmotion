# oxmotion

**Write motion graphics in TSX. Render them natively, on your CPU or GPU.**

[![Three example videos next to each other: a chart, captions and a logo](https://raw.githubusercontent.com/ezrabrilliant/oxmotion/main/docs/examples.webp)](https://github.com/ezrabrilliant/oxmotion/tree/main/examples)

You write scenes as components, with `useCurrentFrame()`, `spring()` and `<Sequence>`. oxmotion runs them in a built-in JavaScript engine, does the layout and the drawing in Rust, and encodes the video with FFmpeg. There is no browser and no Node.js.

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

You need [Rust](https://rustup.rs) 1.99 or newer, a C compiler and [FFmpeg](https://ffmpeg.org) 6 or newer, and on Linux the headers of ALSA (`sudo apt install libasound2-dev pkg-config`).

```sh
cargo install --locked oxmotion
oxmotion new my-video
cd my-video
oxmotion preview
oxmotion render Intro
```

The first command takes a few minutes, because it compiles everything.

- [What it can do, and how fast it is](https://github.com/ezrabrilliant/oxmotion#readme)
- [Reference](https://github.com/ezrabrilliant/oxmotion/blob/main/docs/reference.md)
- [Examples](https://github.com/ezrabrilliant/oxmotion/tree/main/examples)

Licensed under MIT or Apache-2.0, at your option. The fonts and some of the code in it have their own licences, which `oxmotion licenses` prints.

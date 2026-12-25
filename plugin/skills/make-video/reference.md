# Reference

Everything that a project can import from `"oxmotion"`, all styles, and the commands. Editors show the same descriptions while you type.

This is the reference of version 0.4.8. `oxmotion --version` shows yours, and the [changelog](https://github.com/ezrabrilliant/oxmotion/blob/main/CHANGELOG.md) what is new.

- [A project](#a-project)
- [Timing](#timing)
- [Elements](#elements)
- [Animating](#animating)
- [Text](#text)
- [Files and packages](#files-and-packages)
- [Styles](#styles)
- [Types](#types)
- [Commands](#commands)

## A project

`oxmotion new my-video` makes one. `src/index.tsx` is where it starts: its default export lists the videos.

```tsx
import { Composition } from "oxmotion";
import { Intro } from "./Intro";
import { Outro } from "./Outro";

export default (
  <>
    <Composition id="Intro" component={Intro} width={1920} height={1080} fps={30} durationInFrames={150} defaultProps={{ title: "Hello" }} />
    <Composition id="Outro" component={Outro} width={1080} height={1920} fps={60} durationInFrames={300} />
  </>
);
```

### `<Composition>`

| Prop | |
|---|---|
| `id` | The name of the video in commands: letters, digits, `-` and `_` |
| `component` | The component that draws it |
| `width`, `height` | The size in pixels. For an MP4, both have to be even |
| `fps` | Frames per second |
| `durationInFrames` | How long it is |
| `defaultProps` | The props of the component. `--props` on the command line overrides them |

oxmotion calls the component once for each frame, and draws what it returns. Frames are drawn in no fixed order and on several threads, so a component can only depend on the frame number and its props. There is no state, there are no effects, and timers never end. `new Date()` is the moment when the render started, in every frame.

Where nothing is drawn, a video is black, and an image from `oxmotion still` is transparent.

Code outside of components runs once for each thread, before its first frame. That is the place for fonts, data and all that stays as it is. What changes while it is used, such as a counter, has to be made within the component. Otherwise a frame would depend on those that its thread drew before.

`console.log` prints to the messages of the preview, and to the terminal when you render, with the frame and the line in your code: `[log] src/Intro.tsx:8:3: frame 12: 0.8`.

A component returns elements, texts, numbers, arrays of them, or `null`. It can be made of other components, and `<>…</>` (`Fragment`) groups elements without adding one. That is as in React, but it isn't React.

## Timing

### `useCurrentFrame()`

The number of the frame, from 0. Within a `<Sequence>`, `<Series>` or `<Loop>`, it counts from the start of that part.

### `useVideoConfig()`

`{ id, width, height, fps, durationInFrames }` of the composition.

### `<Sequence>`

Shows its children for a part of the time. They see frame 0 when it starts. It adds nothing to the layout.

```tsx
<Sequence from={30} durationInFrames={60}>
  <Text style={{ color: "white" }}>Frames 30 to 89</Text>
</Sequence>
```

| Prop | |
|---|---|
| `from` | The first frame. It can be negative, which leaves out the start [default: 0] |
| `durationInFrames` | How many frames [default: all that follow] |

### `<Series>`

Shows one part after the other, so nobody has to add up frame numbers.

```tsx
<Series>
  <Series.Sequence durationInFrames={45}>
    <Text style={{ color: "white" }}>First</Text>
  </Series.Sequence>
  <Series.Sequence offset={-10}>
    <Text style={{ color: "white" }}>Starts 10 frames before the first one ends</Text>
  </Series.Sequence>
</Series>
```

`<Series.Sequence>` takes `durationInFrames`, which only the last one can go without, and `offset`, which moves it and all that follow.

### `<Loop>`

Shows its children again and again. Their frame number starts at 0 in every round.

```tsx
<Loop durationInFrames={20} times={3}>
  <Text style={{ color: "white" }}>Three times</Text>
</Loop>
```

| Prop | |
|---|---|
| `durationInFrames` | How long a round is |
| `times` | How many rounds. 1.5 ends in the middle of the second one [default: no end] |

## Elements

These are oxmotion's own elements, and not those of HTML. All take a [`style`](#styles).

### `<Fill>`

A layer that covers its parent. At the top of a video, that is the whole frame. It is a flex container with the direction `column`.

### `<Box>`

The one container, for everything else: a flex container with the direction `row`.

```tsx
<Box style={{ padding: "12px 24px", borderRadius: 24, background: "#7c5cff", gap: 16 }}>
  <Text style={{ color: "white" }}>One</Text>
  <Text style={{ color: "white" }}>Two</Text>
</Box>
```

### `<Text>` and `<Span>`

A paragraph, which wraps if it is wider than its place, and a part of it with another style. Without a style, a text is black, 16 pixels large, and has the weight 400.

```tsx
<Text style={{ fontSize: 48, color: "white" }}>
  Up by <Span style={{ color: "#22c55e", fontWeight: 700 }}>{12}%</Span> since May
</Text>
```

### `<Img>`

An image: PNG, JPEG or WebP. Without a `width` or `height`, it is as large as the file says.

```tsx
<Img src={staticFile("photo.jpg")} style={{ width: 400, height: 300, objectFit: "cover", borderRadius: 16 }} />
```

### `<Svg>`

A drawing from an SVG file. It stays sharp at any size. `color` in the style is the colour of all that the file draws in `currentColor`. oxmotion draws shapes, gradients, patterns, clips, masks, blurs and shadows. For the rest, such as text that wasn't turned into paths, it prints a warning.

```tsx
<Svg src={staticFile("logo.svg")} style={{ width: 200, color: "white" }} />
```

### `<Path>`

A shape or a line, in the notation of SVG paths.

```tsx
<Path d="M10 80 C40 10 65 10 95 80 S150 150 180 80" fill="none" stroke="#f59e0b" strokeWidth={6} pathLength={1} strokeDasharray={1} strokeDashoffset={0.25} />
```

| Prop | |
|---|---|
| `d` | The outline |
| `fill` | The inside: a colour, `linear-gradient()`, `radial-gradient()` or `none` [default: black] |
| `fillRule` | `nonzero` or `evenodd` [default: nonzero] |
| `stroke`, `strokeWidth` | A line along the outline, in a colour or a gradient, and its width [default: none, and 1] |
| `strokeLinecap` | `butt`, `round` or `square` [default: butt] |
| `strokeLinejoin`, `strokeMiterlimit` | `miter`, `round` or `bevel` [default: miter, and 4] |
| `strokeDasharray`, `strokeDashoffset` | The lengths of dashes and gaps, and where they start |
| `pathLength` | How long the outline counts as for the dashes. With `pathLength={1}` and `strokeDasharray={1}`, a `strokeDashoffset` from 1 to 0 draws the line |
| `viewBox` | The part of the drawing that fills the element. Without it, a unit is a pixel |

A gradient is written as for `background`, without `<defs>` or an id. It covers the smallest rectangle around the outline, as in SVG, and lengths in it are units of the path. This is an area that fades out below its line:

```tsx
<Path d="M0 120 L50 60 L100 80 L180 10 V150 H0 Z" fill="linear-gradient(#10b981, transparent)" />
```

### `<Video>`

A video with its sound: any file that FFmpeg can read, also a GIF. It can have any frame rate. After its end, its last picture stays. WebM and MOV files can be transparent, and HDR videos become normal ones.

```tsx
<Sequence from={15}>
  <Video src={staticFile("clip.mp4")} trimBefore={10} volume={0.5} style={{ width: 640 }} />
</Sequence>
```

### `<Audio>`

A sound, which plays while the element is there. It takes no space.

```tsx
<Audio src={staticFile("music.mp3")} volume={(f) => interpolate(f, [0, 30], [0, 0.6], { extrapolateRight: "clamp" })} />
```

`<Video>` and `<Audio>` take these props:

| Prop | |
|---|---|
| `src` | The file |
| `volume` | From 0 to 1, or a function of the frame number [default: 1] |
| `trimBefore` | How many frames to leave out at the start of the file [default: 0] |
| `trimAfter` | At which frame of the file to stop |
| `playbackRate` | The speed, from 0.0625 to 16. The pitch stays. It can't change while the file plays [default: 1] |
| `muted` | Leaves the sound out |
| `loop` | Starts again after the end |

## Animating

### `interpolate(input, inputRange, outputRange, options?)`

Maps a number from one range to another.

```tsx
const shown = interpolate(frame, [0, 20, 100, 120], [0, 1, 1, 0], {
  easing: Easing.out(Easing.cubic),
  extrapolateLeft: "clamp",
  extrapolateRight: "clamp",
});
```

| Option | |
|---|---|
| `easing` | A curve for the way between two values [default: `Easing.linear`] |
| `extrapolateLeft`, `extrapolateRight` | What happens outside of the input range: `extend` goes on, `clamp` stops, and `identity` returns the input [default: extend] |

### `interpolateColors(input, inputRange, colors, options?)`

The same for colours. Outside of the input range, the first and the last colour stay.

```tsx
const color = interpolateColors(frame, [0, 30], ["#0ea5e9", "rgb(244 63 94)"]);
```

### `spring(options)`

A number that moves from 0 to 1 like a spring.

```tsx
const pop = spring({ frame, fps, delay: 10, config: { damping: 12 } });
```

| Option | |
|---|---|
| `frame`, `fps` | From `useCurrentFrame()` and `useVideoConfig()` |
| `config` | `damping`, `stiffness`, `mass` and `overshootClamping` [default: 10, 100, 1 and false] |
| `from`, `to` | Where it starts, and where it comes to rest [default: 0 and 1] |
| `delay` | Frames to wait before it starts [default: 0] |
| `durationInFrames` | Stretches it, so that it comes to rest after this many frames |
| `durationRestThreshold` | How close to the end counts as rest for that [default: 0.005] |
| `reverse` | Runs it backwards |

`measureSpring({ fps, config, threshold })` returns how many frames a spring needs to come to rest.

### `Easing`

Curves for `interpolate`: `linear`, `ease`, `quad`, `cubic`, `poly(n)`, `sin`, `circle`, `exp`, `bounce`, `back(s?)`, `elastic(bounciness?)` and `bezier(x1, y1, x2, y2)`. `Easing.in`, `Easing.out` and `Easing.inOut` turn a curve around: `Easing.out(Easing.exp)`.

### `random(seed)`

A number from 0 to 1 that only depends on the seed, so it is the same in each frame.

```tsx
const stars = Array.from({ length: 50 }, (_, i) => ({ x: random(`x${i}`) * width, y: random(`y${i}`) * height }));
```

`Math.random()` returns other values in each frame, but the same ones in each render.

### `noise2D(seed, x, y)`

Smooth noise from -1 to 1, for slow and organic movements.

```tsx
const shake = noise2D("shake", frame / 30, 0) * 10;
```

## Text

`<Text>` uses the built-in font Inter unless its style names another one. Installed fonts work by their name too (on Linux, they're found through fontconfig). oxmotion warns when a character comes from a font that you didn't name.

For symbols with two presentations, use `❤` for text and `❤️` (with U+FE0F) for emoji. With the built-in Inter, oxmotion looks for Apple Color Emoji, Segoe UI Emoji or Noto Color Emoji. It warns if it uses a system font or cannot find a colour emoji font. A custom font named Inter keeps its own behaviour.

### `loadFont(options)`

Makes a font file available to `fontFamily`. Call it outside of components.

```tsx
import { loadFont, staticFile } from "oxmotion";

loadFont({ family: "Brand", src: staticFile("Brand.ttf") });

export const font = "Brand";
```

| Option | |
|---|---|
| `family` | The name for `fontFamily` |
| `src` | The file |
| `weight`, `style` | Override what the file says. For a variable font, leave them out |

### `fitText(text, style, { width })`

The largest `fontSize` with which a text fits in this width without wrapping. Like `measureText`, it only works within a component.

```tsx
const fontSize = Math.min(120, fitText("Any title", { fontWeight: 800 }, { width: 1600 }));
```

### `measureText(text, style?)`

`{ width, height }` of a text with this style.

```tsx
const { width: textWidth } = measureText("Any title", { fontSize: 80 });
```

### Numbers and dates

`(1234.5).toLocaleString()` is `1,234.5`, and `new Date().toLocaleDateString()` is like `12/24/2026`: always as in the United States. `minimumFractionDigits`, `maximumFractionDigits` and `useGrouping` work for numbers. There is no `Intl`, so for other languages, change the separators with `replaceAll()`, and put dates together with `getDate()`, `getMonth()` and `getFullYear()`, or use a package such as date-fns.

## Files and packages

Images, sounds, videos and fonts are in the folder `public`. `staticFile("logo.png")` is `public/logo.png`.

JSON files can be imported:

```tsx
import prices from "./prices.json";

export const highest = Math.max(...prices);
```

So can packages from npm. After `npm install d3-scale @types/d3-scale` in the project's folder:

```tsx
import { scaleLinear } from "d3-scale";

export const x = scaleLinear().domain([0, 40]).range([0, 1600]);
```

- A package has to be an ES module. Most of those in the older format, CommonJS, can be converted: `npx esbuild svgpath --bundle --format=esm --outfile=src/svgpath.js`, and then `import svgpath from "./svgpath"`.
- It can't use React, the DOM or Node.js.
- Timers never end, because each frame is drawn at once. Animation libraries work if they can jump to a time, such as GSAP with a paused timeline: `timeline.seek(frame / fps)`. Make the timeline within the component, because it changes when it jumps. The same goes for the generators of d3-random.

## Styles

`style` takes CSS values. A number is in pixels where CSS takes a length, and lengths can also be strings, such as `"50%"` or `"12px 24px"`. The units are `px` and `%`: there is no `em`, `rem`, `vw` or `calc()`, but your code can calculate. A property or a value that oxmotion can't draw gives a warning, with its line in your code.

Some things differ from a web page:

- Every element is a flex container or flex item, or `position: "absolute"`. There are no blocks, no grid and no tables.
- Sizes include the padding and the border, as with `box-sizing: border-box`.
- `position: "absolute"` refers to the parent, whatever its position is.
- Later elements are above earlier ones. There is no `zIndex`.
- Only a `<Span>` inherits, from its `<Text>`.

| | For all elements but `<Span>` |
|---|---|
| Place | `position` (`relative`, `absolute`), `top`, `right`, `bottom`, `left`, `inset`, `display` (`flex`, `none`) |
| Size | `width`, `height`, `minWidth`, `minHeight`, `maxWidth`, `maxHeight`, `aspectRatio` |
| Space | `margin`, `marginTop`, `marginRight`, `marginBottom`, `marginLeft`, `padding`, `paddingTop`, `paddingRight`, `paddingBottom`, `paddingLeft` |
| In its container | `alignSelf`, `flex`, `flexGrow`, `flexShrink`, `flexBasis` |
| Background | `background` (a colour, `linear-gradient()` or `radial-gradient()`), `backgroundColor` |
| Border | `border`, `borderWidth`, `borderColor`, `borderStyle` (`solid`, `none`), and the same for one side: `borderTop`, `borderRight`, `borderBottom`, `borderLeft`, `borderTopWidth`, `borderRightWidth`, `borderBottomWidth`, `borderLeftWidth`, `borderTopColor`, `borderRightColor`, `borderBottomColor`, `borderLeftColor` |
| Corners | `borderRadius`, `borderTopLeftRadius`, `borderTopRightRadius`, `borderBottomRightRadius`, `borderBottomLeftRadius` |
| Effects | `opacity`, `boxShadow`, `filter` (`blur()`, `drop-shadow()`), `backdropFilter` (`blur()`; see [frosted glass](#frosted-glass)), `mixBlendMode` |
| Movement | `transform` (`translate()`, `scale()`, `rotate()`, `skew()`, `matrix()` and their X and Y forms), `transformOrigin` |
| Cutting off | `overflow` (`visible`, `hidden`), `clipPath` (`inset()`, including `inset(10px round 32px)`, `circle()`, `ellipse()`, `polygon()`, `path()`) |

| | For some elements |
|---|---|
| `<Fill>`, `<Box>` | `flexDirection`, `flexWrap`, `justifyContent`, `alignItems`, `alignContent`, `gap`, `rowGap`, `columnGap` |
| `<Text>` | `textAlign` |
| `<Text>`, `<Span>` | `fontFamily`, `fontSize`, `fontWeight`, `fontStyle`, `color`, `letterSpacing`, `lineHeight`, `whiteSpace` (`normal`, `nowrap`, `pre`) |
| `<Img>`, `<Svg>`, `<Path>`, `<Video>` | `objectFit` (`fill`, `contain`, `cover`, `none`, `scale-down`; without it, `<Img>` has `fill`, and the others have `contain`), `objectPosition` |
| `<Svg>` | `color` |

### Frosted glass

`backdropFilter` blurs what is behind an element, and nothing else:

```tsx
<Box
  style={{
    backdropFilter: "blur(16px)",
    background: "rgba(255, 255, 255, 0.2)",
    border: "1px solid rgba(255, 255, 255, 0.4)",
    borderRadius: 24,
    padding: 32,
  }}
>
  <Text style={{ color: "white" }}>Easy to read</Text>
</Box>
```

- What is behind is everything that is drawn before the element. Its own `background` is above the blur, so it has to be transparent, at least a little.
- `blur()` is the only function so far. A value such as `blur(20px) saturate(180%)` gives a warning, and then nothing is blurred.
- In a browser, glass in a parent that fades, has a `filter` or is glass itself doesn't blur what is behind the parent. Here it does, so a card can fade in and look the same all the time. Only a parent with a `mixBlendMode` still limits it.
- A card that crosses the frame edge can still blur objects outside the frame. Where the background ends at the frame, its opaque edge colour continues under the blur.
- The cost depends on the processor, area and blur radius. A small blur over the whole frame can be expensive. In one test, `blur(4px)` nearly doubled export time and `blur(12px)` added a fifth.

## Types

For props and helpers of your own, `"oxmotion"` also exports the types of all that is above:

- What a component returns: `Node`.
- Styles: `BoxStyle`, `TextStyle`, `SpanStyle`, `PictureStyle` and `SvgStyle`.
- Props: `CompositionProps`, `SequenceProps`, `SeriesProps`, `SeriesSequenceProps`, `LoopProps`, `ImgProps`, `SvgProps`, `PathProps`, `VideoProps` and `AudioProps`.
- Options and results: `VideoConfig`, `InterpolateOptions`, `ExtrapolateType`, `InterpolateColorsOptions`, `EasingFn`, `SpringOptions`, `SpringConfig`, `MeasureSpringOptions`, `FitTextLimits`, `TextSize` and `FontOptions`.

```tsx
import { Box, Text, type Node, type TextStyle } from "oxmotion";

const label: TextStyle = { fontSize: 32, color: "white" };

export function Card({ title, children }: { title: string; children?: Node }) {
  return (
    <Box style={{ flexDirection: "column", padding: 32, background: "#1e293b" }}>
      <Text style={label}>{title}</Text>
      {children}
    </Box>
  );
}
```

## Commands

| | |
|---|---|
| `oxmotion new <folder>` | Makes a project |
| `oxmotion preview [entry]` | Plays the project in a window that follows every change |
| `oxmotion render <id>` | Makes the video as an MP4 |
| `oxmotion still <id>` | Makes an image of one frame |
| `oxmotion licenses` | Shows the licences of oxmotion and of what it contains |

| Option | Command | |
|---|---|---|
| `-o`, `--output` | `render`, `still` | The file to write [default: `out/<id>.mp4` or `out/<id>.png`] |
| `--props` | `preview`, `render`, `still` | Props that override `defaultProps`: a JSON object, such as `'{ "title": "Hi" }'`, or a file with one. Windows shells treat the quotes in JSON differently, so there, use a file |
| `--gpu` | `render`, `still` | Draws on the GPU, [see below](#the-gpu) |
| `--frames A-B` | `render` | Only the frames from A to B, both included |
| `--crf` | `render` | The quality, from 0 (lossless) to 51 [default: 18] |
| `--encoder` | `render` | What encodes the video: `x264`, `nvenc` or `qsv` [default: `x264`], [see below](#the-encoder) |
| `--concurrency` | `render` | How many frames to draw at once [default: one for each core of the processor but one, and with `--gpu` at most 6] |
| `--strict` | `render` | Treats warnings as errors |
| `--frame` | `still` | Which frame [default: 0] |

`preview`, `render` and `still` run in the folder of the project, and FFmpeg has to be in the `PATH`. Only `still` works without it, if there is no video in the frame. A command ends with exit code 1 if something in the project is wrong, with 2 if it can't start, for example without FFmpeg, and with 130 after Ctrl+C.

Your code may take up to 10 seconds for a frame, and use up to 512 MB of memory in each thread. More is an error, so that a loop without an end doesn't block everything.

### Keys of the preview

| | |
|---|---|
| Space | Plays and stops |
| Left, Right | One frame back or forward |
| Home, End | The first and the last frame |
| M | Switches the sound off and on |
| F5 | Loads the project again |

### The GPU

The preview draws on the GPU if there is one. `render` and `still` do so with `--gpu`. Try a short export with and without `--gpu`. The faster choice depends on the scene, the GPU and how much time goes to FFmpeg or your own code.

When many blurs or shadows would run at once, some workers wait for others to finish drawing. If a single frame exceeds the filter limit, oxmotion draws it on the processor and reports how many frames needed this. The next frame can still use the GPU. If the driver stops working, try `--concurrency 1` or omit `--gpu`.

It needs a graphics card or a built-in GPU, with a driver for DirectX 12 or Vulkan on Windows, for Vulkan on Linux, or for Metal on macOS. Virtual machines, containers and servers often have none.

### The encoder

x264 encodes the video on the processor, next to the drawing. Many graphics cards and processors have a part that does nothing but encode, so all cores are free for the drawing:

| `--encoder` | What it is | What it needs |
|---|---|---|
| `x264` | A program on the processor | Nothing |
| `nvenc` | NVENC | An NVIDIA graphics card, and a video of at least 146×50 and at most 4096×4096 pixels |
| `qsv` | Quick Sync | A processor or graphics card from Intel. It can't do `--crf 0` |

It works with and without `--gpu`. These are 300 frames of 1920×1080 on a Ryzen 7 8700F with an RTX 4070 SUPER:

| | `x264` | `nvenc` | `--gpu`, `x264` | `--gpu`, `nvenc` |
|---|---|---|---|---|
| A title card | 1.3 s | 1.0 s | 1.6 s | 1.3 s |
| 200 turning boxes with shadows and blurs | 6.4 s | 4.2 s | 3.9 s | 2.0 s |
| Sentences that spring in word by word | 1.4 s | 0.9 s | 1.8 s | 1.3 s |

The same `--crf` aims for similar quality across encoders. File sizes vary with the scene and the chip. In our tests, `nvenc` files ranged from 15% smaller to 40% larger than `x264` files.

We also tested Quick Sync on Intel Iris Xe with FFmpeg 9.0.2. At `--crf 18`, the three scenes above produced files about 10%, 60% and 75% larger than `x264`, respectively. To get the previous Quick Sync setting from oxmotion 0.4.0, add two to your old `--crf` value, up to 51. For example, use `--encoder qsv --crf 20` for the old default.

If the chip can't encode the video, the command ends with an error that says why. It doesn't switch to `x264` on its own.

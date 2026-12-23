# Reference

Everything that a project can import from `"oxmotion"`, all styles, and the commands. Editors show the same descriptions while you type.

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
| `width`, `height` | The size in pixels |
| `fps` | Frames per second |
| `durationInFrames` | How long it is |
| `defaultProps` | The props of the component. `--props` on the command line overrides them |

oxmotion calls the component once for each frame, and draws what it returns. Frames are drawn in no fixed order and on several threads, so a component can only depend on the frame number and its props. There is no state, there are no effects, and timers never end. `new Date()` is the moment when the render started, in every frame.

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

A layer that covers the whole frame. It is a flex container with the direction `column`.

### `<Box>`

The one container, for everything else: a flex container with the direction `row`.

```tsx
<Box style={{ padding: "12px 24px", borderRadius: 24, background: "#7c5cff", gap: 16 }}>
  <Text style={{ color: "white" }}>One</Text>
  <Text style={{ color: "white" }}>Two</Text>
</Box>
```

### `<Text>` and `<Span>`

A paragraph, which wraps if it is wider than its place, and a part of it with another style.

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
| `fill` | The colour of the inside, or `none` [default: black] |
| `fillRule` | `nonzero` or `evenodd` [default: nonzero] |
| `stroke`, `strokeWidth` | The colour and the width of a line along the outline [default: none, and 1] |
| `strokeLinecap` | `butt`, `round` or `square` [default: butt] |
| `strokeLinejoin`, `strokeMiterlimit` | `miter`, `round` or `bevel` [default: miter, and 4] |
| `strokeDasharray`, `strokeDashoffset` | The lengths of dashes and gaps, and where they start |
| `pathLength` | How long the outline counts as for the dashes. With `pathLength={1}` and `strokeDasharray={1}`, a `strokeDashoffset` from 1 to 0 draws the line |
| `viewBox` | The part of the drawing that fills the element. Without it, a unit is a pixel |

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

`<Text>` uses the built-in font Inter unless its style names another one, so it looks the same on every machine. Installed fonts work by their name too (on Linux, they're found through fontconfig). oxmotion warns when a character comes from a font that you didn't name.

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

The largest `fontSize` with which a text fits in this width without wrapping.

```tsx
const fontSize = Math.min(120, fitText("Any title", { fontWeight: 800 }, { width: 1600 }));
```

### `measureText(text, style?)`

`{ width, height }` of a text with this style.

```tsx
const { width: textWidth } = measureText("Any title", { fontSize: 80 });
```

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

`style` takes CSS values. A number is in pixels where CSS takes a length, and lengths can also be strings, such as `"50%"` or `"12px 24px"`. A property or a value that oxmotion can't draw gives a warning, with its line in your code.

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
| Effects | `opacity`, `boxShadow`, `filter` (`blur()`, `drop-shadow()`), `mixBlendMode` |
| Movement | `transform` (`translate()`, `scale()`, `rotate()`, `skew()`, `matrix()` and their X and Y forms), `transformOrigin` |
| Cutting off | `overflow` (`visible`, `hidden`), `clipPath` (`inset()`, `circle()`, `ellipse()`, `polygon()`, `path()`) |

| | For some elements |
|---|---|
| `<Fill>`, `<Box>` | `flexDirection`, `flexWrap`, `justifyContent`, `alignItems`, `alignContent`, `gap`, `rowGap`, `columnGap` |
| `<Text>` | `textAlign` |
| `<Text>`, `<Span>` | `fontFamily`, `fontSize`, `fontWeight`, `fontStyle`, `color`, `letterSpacing`, `lineHeight`, `whiteSpace` (`normal`, `nowrap`, `pre`) |
| `<Img>`, `<Svg>`, `<Path>`, `<Video>` | `objectFit` (`fill`, `contain`, `cover`, `none`, `scale-down`), `objectPosition` |
| `<Svg>` | `color` |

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
| `oxmotion licenses` | Shows the licences of oxmotion and of the fonts in it |

| Option | Command | |
|---|---|---|
| `-o`, `--output` | `render`, `still` | The file to write [default: `out/<id>.mp4` or `out/<id>.png`] |
| `--props` | `preview`, `render`, `still` | Props that override `defaultProps`: a JSON object, such as `'{ "title": "Hi" }'`, or a file with one. Windows shells treat the quotes in JSON differently, so there, use a file |
| `--gpu` | `render`, `still` | Draws on the GPU, [see below](#the-gpu) |
| `--frames A-B` | `render` | Only the frames from A to B, both included |
| `--crf` | `render` | The quality, from 0 (lossless) to 51 [default: 18] |
| `--concurrency` | `render` | How many frames to draw at once |
| `--strict` | `render` | Treats warnings as errors |
| `--frame` | `still` | Which frame [default: 0] |

All commands but `new` run in the folder of the project, and FFmpeg has to be in the `PATH`. A command ends with exit code 1 if something in the project is wrong, with 2 if it can't start, for example without FFmpeg, and with 130 after Ctrl+C.

### The GPU

The preview draws on the GPU if there is one. `render` and `still` do so with `--gpu`. That can pay off for heavy frames with many blurs and shadows. Simple videos are as fast or faster without it, because there FFmpeg or your own code takes most of the time.

It needs a graphics card or a built-in GPU, with a driver for DirectX 12 or Vulkan on Windows, for Vulkan on Linux, or for Metal on macOS. Virtual machines, containers and servers often have none.

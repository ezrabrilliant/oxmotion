---
name: port-from-remotion
description: Use when a Remotion project, composition or component is moved, ported or converted to oxmotion, or when TSX that imports from "remotion" has to render with oxmotion, or when a ported video looks different from its original.
license: MIT OR Apache-2.0
compatibility: Needs the oxmotion program and FFmpeg 6 or newer, and Node.js with the original project to compare with
---

# From Remotion to oxmotion

Both make videos from TSX, and many names are the same. So a port soon renders without an error, and still looks different: some things have the same name and do something else. Only the original shows that, frame by frame.

## Steps

1. **Render the original first**, in its own project and with its own version of Remotion. `npx remotion compositions` lists the names.

   ```sh
   npx remotion render <id> out/original.mp4 --color-space=bt709
   ```

   oxmotion always writes the colours of BT.709. Without that option, Remotion 4 uses others, and every frame looks different to the comparison.

   If that isn't possible here, go on, and say when you hand over that nothing was compared.
2. **Read all that the composition uses**: components, CSS files, `public/`, fonts, and `calculateMetadata`. Note each thing from the table below that you find.
3. **Write the port** into its own folder, made with `oxmotion new <folder>`. Copy the files that it needs into its `public/`. Keep the id, the size, the frame rate, the length and the names of the components.
4. **Render it**, and fix every warning.
5. **Compare all frames.** The first command puts the original and the port side by side, two frames of each second. The second one writes for each frame how alike the two are.

   ```sh
   ffmpeg -v error -y -i out/original.mp4 -i <folder>/out/<id>.mp4 -filter_complex "[0:v][1:v]hstack,fps=2,scale=480:-2,tile=4x6" compare-%d.png
   ffmpeg -hide_banner -i out/original.mp4 -i <folder>/out/<id>.mp4 -lavfi "[0:v][1:v]psnr=stats_file=psnr.txt" -f null -
   ```

   Two videos that look the same have a `psnr_avg` of about 35 or more in every frame, or a bit less if things are scattered with `random()`. `n:1` in the file is frame 0. Look at the frames with the lowest numbers, large and side by side, find the cause, and go back to step 4. A few frames far below the others are something that starts, ends or fades at another time. What differs in the whole video is in the layout, a colour or a font.
6. **Hand it over** with the lowest and the average number, and with what is still different and why.

## The same name, and something else

| In Remotion | In oxmotion |
|---|---|
| `useVideoConfig().durationInFrames` within a `<Sequence>` is the length of that sequence | It's always the length of the whole video. Give the component the length of its scene as a prop, or its fade at the end is gone |
| `<Sequence>` puts its children into a layer that fills the frame, unless it has `layout="none"` | It adds nothing. Write `<Sequence><Fill>…</Fill></Sequence>` |
| `<p>`, `<h1>`, `<ul>` and others have margins from the browser: a `<p>` 1em above and below, also when it is `position: "absolute"`. Tailwind and other CSS files may remove them | `<Text>` has none. Add them to `margin`, or to `top` and `bottom` |
| `position: "absolute"` refers to the next element around it that has a `position` | It always refers to the parent. Move the element up to the one that it refers to |
| A `<div>` puts its children below each other | `<Box>` puts them side by side. Add `flexDirection: "column"` |
| `random("a")` | It gives other values, so that scattered things are in other places |
| Text without a font is in the browser's serif font | It is in Inter |

## Other names

| Remotion | oxmotion |
|---|---|
| `<AbsoluteFill>` | `<Fill>`, which also lies over what is before it |
| `<div>`; text of any kind; `<span>` within a text | `<Box>`; `<Text>`; `<Span>` |
| `<OffthreadVideo>`, `<Video>`, `<Html5Audio>`; `startFrom`, `endAt` | `<Video>`, `<Audio>`; `trimBefore`, `trimAfter` |
| `registerRoot` and a root component | The default export of `src/index.tsx`, with the `<Composition>` elements |
| `calculateMetadata` | Code in `src/index.tsx` that calculates the props of `<Composition>` |
| `delayRender` with `fetch` or `useEffect` | `import data from "./data.json"`, or a value in the props |
| `useState`, `useMemo`, `useRef` | A normal variable, calculated from the frame |
| `<TransitionSeries>` | `<Series>` with `offset={-15}`, and the movement written with `interpolate` |
| `@remotion/google-fonts`, `@font-face` | The font file in `public/`, and `loadFont` |
| CSS classes, CSS files, Tailwind | `style` |
| `rem`; `letterSpacing: "0.05em"` | × 16; × the font size |
| `display: "grid"` | Rows and columns of `<Box>` |
| `zIndex` | The order of the elements: later ones are above |
| `textTransform: "uppercase"` | `text.toUpperCase()` |
| `textShadow: "0 4px 20px black"` | `filter: "drop-shadow(0 4px 10px black)"`, with half of the blur, as in CSS |
| `filter: "brightness(0.7)"` | A black `<Box>` over it with an opacity of 0.3 |

The types in `.oxmotion/types/` and [the reference](https://github.com/ezrabrilliant/oxmotion/blob/main/docs/reference.md) have all elements and styles.

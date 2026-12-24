---
name: make-video
description: Use when a video, animation, intro, promo, title card or other motion graphic is to be made, changed or fixed and the user asks for no other tool than oxmotion, when TSX files import from "oxmotion", or when an `oxmotion` command prints an error or a warning. Not for cutting or converting existing videos.
license: MIT OR Apache-2.0
compatibility: Needs the oxmotion program and FFmpeg 6 or newer
---

# Making a video with oxmotion

oxmotion makes MP4 files from TSX. A component says what one frame looks like, and `oxmotion render` draws all of them, without a browser. Rendering takes seconds, so the way to a good video is to render it, look at all of it, and improve it, several times.

Three more skills go with this one: `videos-from-data` for charts and tables, `caption-video` for clips with speech, and `port-from-remotion` for Remotion projects.

## Steps

1. **Start.** `oxmotion --version` shows if the program is there. If it isn't, show the user [how to install it](https://github.com/ezrabrilliant/oxmotion#try-it), and stop. If its version is lower than the one at the top of [reference.md](reference.md), tell the user that the same command updates it, and go on with what it has. `oxmotion new <folder>` makes a project. If there already is a `src/index.tsx` that imports from "oxmotion", work in that one.
2. **Plan.** Write this table in your answer before you write any code, with one row for each scene:

   | Seconds | Words on screen | Largest words, and how much of the frame they fill | Place | Background | What moves while it is read | What goes on into the next scene |
   |---|---|---|---|---|---|---|
   | 0–2.5 | Night Market | The name in two lines, 85% of the width | Top left | Deep red | A lantern swings below it | The light of the lantern fills the frame |

   Compare each word with what the user wrote, and each row with the list below.
3. **Write it.** The types in `.oxmotion/types/` are exactly those of the installed program. [reference.md](reference.md) explains everything with examples; read its part on styles before you write the first one.
4. **Render all of it**, with `oxmotion render <id>`. Fix every warning: it names something that isn't drawn.
5. **Look at both kinds of images**: the whole video with two frames of each second, and one large frame of each scene when it is complete, with a grid over it. The second command gets the numbers of those frames. A long video gives several images, `sheet-1.png` and so on.

   ```sh
   ffmpeg -v error -y -i out/Intro.mp4 -vf "fps=2,scale=240:-2,tile=8x5" out/sheet-%d.png
   ffmpeg -v error -y -i out/Intro.mp4 -vf "select='eq(n,50)+eq(n,120)+eq(n,200)',drawgrid=w=iw/10:h=ih/10:t=2:c=invert,scale=640:-2,tile=3x2" out/scenes-%d.png
   ```
6. **Judge each scene** by these images, not by what the code should do. Write this table into the file `out/review.md`. The grid has 10 columns and 10 rows, so count between which of its lines the largest words are: from 1 to 3.5 is 25% of the width. Only the smallest `fontSize` comes from the code:

   | Scene | Layout and background | Largest words: 70 to 90% | Smallest `fontSize`: 36 or more | Half with nothing in it: none | Cut off, covered, stretched, hard to read | Stands still | To change |
   |---|---|---|---|---|---|---|---|
   | 2 | centred, black, both like 1 | 1 to 3.5: 25% | 20 | the right one | the g in "Night" has no lower part | from 3 to 5 s | Make it anew: deep red, words from 0.7 to 9 at the top, a lantern below |

   Whatever is against the list below goes into the last column, such as words that fill 60%, a `fontSize` of 30, a second centred scene, or only dark backgrounds. Change it, go back to step 4, and add the table of the new images to the file. The video is ready when the newest table has "nothing" in its last column for every scene, and you changed nothing after it. The first version never is, so there are at least two tables.
7. **Hand it over**: the path, the length and the size, what you decided yourself, and whether it has sound.

## What a good video has

| | |
|---|---|
| Size | The largest words of each scene, or its number, fill 70 to 90% of the width, or of the height that they can use. `fitText` finds the size: limit it only by the height that is free, because `Math.min(150, fitText(…))` keeps the text small. No `fontSize` is below 36 in a frame of 1080×1920 or 1920×1080, also not that of a label |
| Space | Something that belongs to the subject is in each half of the frame, the upper and the lower, the left and the right: words, a picture, a drawing. A glow or a gradient isn't enough |
| Layout | Neighbouring scenes are laid out differently: large type at the left edge, a number that fills the frame, a picture beside a text. At most one scene is a centred column |
| Colour | Two or three plain, strong colours that belong to the subject or the brand, and they are backgrounds too. Of three scenes, at least one is light or in a full colour: black, navy and dark grey look the same |
| Whole | Letters are whole, with the lower parts of g, j, p and y, and nothing covers a text. A label's background is only as wide as its words |
| Connection | Something goes on from each scene to the next: a shape that grows into the new background, a word that moves to a new place, a camera that travels |
| Life | Two neighbouring frames of the sheet are never the same. While a text is being read, it or something behind it still moves slowly |
| Rhythm | Scenes have different lengths. A text stays complete for at least 1 second, and 0.3 seconds for each word |
| Start | The first second shows what the video is about. The first frame isn't empty, because many players show it until somebody presses play |
| End | The last scene stays complete for at least 2 seconds, and says what to do or where to go |
| Truth | Names, dates and numbers are as the user wrote them. What is still to come isn't "now". Nothing is made up: no prices, quotes, ratings, web addresses, commands or features |
| Vertical | For Reels, TikTok and Shorts in 1080×1920, all text is between y 270 and 1250, and x 65 and 1015, because the app covers the rest. Pictures and drawings go on to the edges, and fill the part below the text |

## Movement

```tsx
import { Box, Easing, Fill, Text, fitText, interpolate, spring, useCurrentFrame, useVideoConfig } from "oxmotion";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const big = { fontWeight: 800, letterSpacing: -4, lineHeight: 1 } as const;

/** Short lines that come up from behind an edge, beside a circle that grows into the next scene. */
export function Opening({ lines = ["Doors", "open", "at nine"] }: { lines?: string[] }) {
  const frame = useCurrentFrame();
  const { fps, width, height } = useVideoConfig();
  // As large as fits beside the circle in a horizontal frame, and above it in a vertical one.
  const [spaceX, spaceY] = width > height ? [width * 0.6, height * 0.7] : [width * 0.8, height * 0.5];
  const fontSize = Math.min(spaceY / lines.length / 1.2, ...lines.map((line) => fitText(line, big, { width: spaceX })));
  const open = interpolate(frame, [70, 90], [0, 1], { easing: Easing.inOut(Easing.cubic), ...clamp });
  const radius = Math.min(width, height) * (0.5 + frame / 900) + Math.hypot(width, height) * open;

  return (
    <Fill style={{ background: "#ffd447" }}>
      <Fill style={{ padding: `${height * 0.15}px ${width * 0.07}px`, transform: `scale(${1 + frame / 1500})`, transformOrigin: "0% 50%" }}>
        {lines.map((line, i) => {
          const up = spring({ frame, fps, delay: i * 5, config: { damping: 16 } });
          return (
            // Higher than the line, or it would cut off the lower part of g, j, p and y.
            <Box key={line} style={{ height: fontSize * 1.2, overflow: "hidden" }}>
              <Text style={{ ...big, fontSize, whiteSpace: "nowrap", color: "#171204", transform: `translateY(${(1 - up) * 120}%)` }}>{line}</Text>
            </Box>
          );
        })}
      </Fill>
      <Fill style={{ background: "#e8432e", clipPath: `circle(${radius}px at ${width}px ${height}px)` }} />
    </Fill>
  );
}
```

- Things come in with `spring` or `Easing.out`, 3 to 6 frames one after the other, and go faster than they came. A movement of a part's own size looks better than one of 20 pixels.
- Scenes overlap with `<Series.Sequence offset={-15}>`, so that one can move over the other.

## What is different from React and the web

- There are only `Fill`, `Box`, `Text`, `Span`, `Img`, `Svg`, `Path`, `Video` and `Audio`: no `div`, no CSS classes, and no hooks but `useCurrentFrame` and `useVideoConfig`. Everything is calculated from the frame number.
- Every element is a flex item, or `position: "absolute"` within its parent. In a column, items are stretched to its width: a label with a background needs `alignSelf: "flex-start"`. No grid, no `zIndex`: later elements are above earlier ones.
- Only numbers (pixels), `px` and `%`. No `em`, `rem`, `vw`, `calc()`, `textTransform` or `Intl`.
- The font is Inter unless a style names another one. Fonts that are installed here may be missing elsewhere, so put the file into `public/` and use `loadFont`.
- An emoji looks different on each computer. Draw it with `<Path>` or `<Svg>`.

## Sound

If there is music or a voice in the user's folder, use it, and let the cuts fall on its beats. Otherwise, the video is silent: say so when you hand it over, and that `public/music.mp3` with `<Audio>` adds it. Don't download music, because it belongs to somebody.

---
name: videos-from-data
description: Use when numbers or a table are to become a video, such as an animated chart, a counter or the content of a CSV or JSON file, or when the same video is needed many times, once for each row, person, product or city, and the user asks for no other tool than oxmotion.
license: MIT OR Apache-2.0
compatibility: Needs the oxmotion program and FFmpeg 6 or newer
---

# Videos from data with oxmotion

**Load the skill `make-video` now, before anything else** ([here](https://github.com/ezrabrilliant/oxmotion/blob/main/plugin/skills/make-video/SKILL.md), if it isn't installed). Its steps hold here: the plan, the two images, the review in `out/review.md`, and the second version. This page adds what goes wrong with data: a number on screen that isn't the one in the file, and a layout that only fits the row that you looked at.

## Numbers

- A number on screen has exactly the digits that it has in the data: 340 is 340, and 7.25 is 7.25, not 7.3. A column in which numbers have more than two decimals is the exception: round all of its numbers to two, and say so when you hand the video over.
- A counter has the decimals of its number from the start, ends exactly at it, and then stays for at least 1 second. Its width changes while it counts, so `whiteSpace: "nowrap"` keeps the unit beside it.
- Years aren't amounts: 2025, not 2,025. Numbers are written as in the United States, 1,234.5. For other languages, `value.toLocaleString()` needs `replaceAll()`, because there is no `Intl`.
- What you calculate, such as a sum or a change in percent, calculate in the code from the data, not in your head.
- Read the text for the smallest values too: "1 rides" and "0 km in January" need words of their own.

## A chart

- **Title**: what the data shows, such as "Rye bread sold a third less". The line under it says what is measured, where and when.
- **Labels**: names and values are beside what they belong to, so that nobody has to look for them in a legend. The list of `make-video` holds for them too: no text is smaller than 36 in a frame of 1920×1080.
- **Colour**: one strong colour for what the title is about, and grey for the rest.
- **Form**: bars from 0 for amounts, lines for many points in time. Two or three points in time for each name are easier to compare as a line from the first to the last, or as the change alone, than as groups of bars.
- **Time**: the chart is complete after a third of the video, and then stays. People read it only when nothing moves any more, so the row "Life" in `make-video` doesn't hold for it.

```tsx
import { Box, Easing, Fill, Text, interpolate, useCurrentFrame, useVideoConfig } from "oxmotion";

type Row = { name: string; value: number };

const rows: Row[] = [
  { name: "Sourdough", value: 8412 },
  { name: "Whole grain rye", value: 5120 },
  { name: "Baguette", value: 4873 },
  { name: "Spelt", value: 2210 },
  { name: "Brioche", value: 968 },
];

// With `|| 1`, zeros don't become NaN.
const all = rows.reduce((sum, row) => sum + row.value, 0) || 1;
const most = Math.max(...rows.map((row) => row.value)) || 1;
const first = rows.reduce((a, b) => (b.value > a.value ? b : a));

export function Bars() {
  const frame = useCurrentFrame();
  const { width, height } = useVideoConfig();
  const unit = Math.min(width, height) / 100;
  // In a vertical video, the app covers the top and the lowest third.
  const top = height > width ? height * 0.15 : unit * 8;

  return (
    <Fill style={{ background: "#f7f5f0", padding: `${top}px ${unit * 8}px`, gap: unit * 7 }}>
      <Box style={{ flexDirection: "column", gap: unit * 1.5 }}>
        <Text style={{ fontSize: unit * 7, fontWeight: 800, letterSpacing: -unit * 0.15, lineHeight: 1.1, color: "#1c1b19" }}>
          {first.name} is {Math.round((first.value / all) * 100)}% of all bread sold
        </Text>
        <Text style={{ fontSize: unit * 3.4, color: "#6d6a63" }}>Loaves sold in the bakery in November, by kind</Text>
      </Box>
      <Box style={{ flexDirection: "column", gap: unit * 3 }}>
        {rows.map((row, i) => {
          const grown = interpolate(frame, [15 + i * 4, 50 + i * 4], [0, 1], { easing: Easing.out(Easing.cubic), extrapolateLeft: "clamp", extrapolateRight: "clamp" });
          return (
            <Box key={row.name} style={{ flexDirection: "column", gap: unit * 0.8 }}>
              <Box style={{ justifyContent: "space-between" }}>
                <Text style={{ fontSize: unit * 3.4, fontWeight: 600, color: "#1c1b19" }}>{row.name}</Text>
                <Text style={{ fontSize: unit * 3.4, fontWeight: 600, color: "#1c1b19", opacity: grown }}>{row.value.toLocaleString("en-US", { maximumFractionDigits: 20 })}</Text>
              </Box>
              <Box style={{ width: `${(row.value / most) * grown * 100}%`, height: unit * 3.6, borderRadius: unit * 0.5, background: row === first ? "#d9431e" : "#b9b4a9" }} />
            </Box>
          );
        })}
      </Box>
    </Fill>
  );
}
```

Up to 6 rows fit like this. With more, show the largest ones and add up the rest as "Others", or put the names beside thinner bars.

## One video for each row

The type of the component's props is one row of the table, and `defaultProps` is the row that is hardest to fit. Look at the one with the longest word and at the one with the most words: each is hard in another way.

```tsx
import { Composition, Easing, Fill, Path, Text, fitText, interpolate, useCurrentFrame } from "oxmotion";

type City = { name: string; rides: number; km: number };

const heavy = { fontWeight: 800, letterSpacing: -3, lineHeight: 1.1 } as const;
const fit = (text: string, largest: number) => Math.min(largest, fitText(text, heavy, { width: 920 }));

/** As many decimals as the number has, also while it is counting. */
function counted(value: number, part: number) {
  const digits = String(value).split(".")[1]?.length ?? 0;
  return (value * part).toLocaleString("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits });
}

function Year({ name, rides, km }: City) {
  const words = name.split(" ");
  const frame = useCurrentFrame();
  const part = interpolate(frame, [15, 90], [0, 1], { easing: Easing.out(Easing.cubic), extrapolateLeft: "clamp", extrapolateRight: "clamp" });
  const kmSize = fit(`${counted(km, 1)} km`, 260);

  return (
    <Fill style={{ background: "#0d3b2e", padding: "270px 80px" }}>
      {words.map((word, i) => (
        <Text key={i} style={{ ...heavy, fontSize: fit(word, Math.min(150, 450 / words.length)), color: "#f4f1de" }}>{word}</Text>
      ))}
      <Text style={{ ...heavy, fontSize: kmSize, marginTop: 40, whiteSpace: "nowrap", color: "#f2cc8f" }}>{counted(km, part)} km</Text>
      <Text style={{ fontSize: 64, color: "#f4f1de" }}>
        in {counted(rides, 1)} {rides === 1 ? "ride" : "rides"}
      </Text>
      {/* The road grows with the number, and goes on below the part that the app covers. */}
      <Fill style={{ transform: `translateY(${-frame / 3}px)` }}>
        <Path d="M-100 1500 C 250 1150 550 1950 800 1600 S 1050 1150 1250 1350" fill="none" stroke="#e07a5f" strokeWidth={150} pathLength={1} strokeDasharray={1} strokeDashoffset={1 - part} />
      </Fill>
    </Fill>
  );
}

const hardest: City = { name: "Santiago de Compostela", rides: 2306, km: 8140.5 };

export default <Composition id="Year" component={Year} width={1080} height={1920} fps={30} durationInFrames={240} defaultProps={hardest} />;
```

1. Read the table with a real parser, because a field in quotes can contain a comma. Write the props of each row to a file of their own, such as `props/oslo.json`: JSON on the command line needs other quotes in each shell. Parsers return texts, so turn the numbers into JSON numbers: `"km": 1204.9`, not `"1204.9"`.
2. Render one after the other, since each render already uses all of the processor:

   ```sh
   oxmotion render Year --props props/oslo.json -o out/oslo.mp4
   ```

3. Look at the sheet of **every** video, not only of the first one:

   ```sh
   ffmpeg -v error -y -i out/oslo.mp4 -vf "fps=1,scale=200:-2,tile=8x2" out/oslo-%d.png
   ```

   With more than 20 videos, look at those with the longest and the shortest name, the largest and the smallest number, a 0, and an empty field. Compare the numbers on screen with the table.
4. When you hand them over, say which file belongs to which row, and which rows had something missing.

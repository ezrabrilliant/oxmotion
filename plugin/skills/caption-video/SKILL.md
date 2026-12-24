---
name: caption-video
description: Use when a video or a sound recording with speech needs captions or subtitles that are drawn into the picture, such as words that appear while they are said, as in TikTok, Reels and Shorts, and the user asks for no other tool than oxmotion, or when such captions come too early or too late, are too small, or are covered by the app.
license: MIT OR Apache-2.0
compatibility: Needs the oxmotion program, FFmpeg 6 or newer, and a program for speech recognition such as Whisper
---

# Captions with oxmotion

The words and their times come from speech recognition, and oxmotion draws them over the clip. You can't hear the result, so the times are checked against the pauses in the sound, and the words against their meaning.

If the skill `make-video` is there, its steps hold here too: render all of it, look at the sheets, write down what is wrong, and make a second version.

## Steps

1. **Look at the clip.** Make sheets of it, and see where faces and texts are: captions cover neither.

   ```sh
   ffprobe -v error -show_entries stream=codec_type,width,height,avg_frame_rate:format=duration -of default=nw=1 clip.mp4
   ffmpeg -v error -y -i clip.mp4 -vf "fps=1,scale=240:-2,tile=8x5" sheet-%d.png
   ```

   The composition gets the clip's frame rate, rounded to a usual one such as 30, its size as the sheet shows it (many phones store vertical clips sideways, with a note to turn them), and `Math.ceil(duration * fps)` frames. The clip goes into `public/`.

   Without a video stream, it's a sound recording: choose a size and a background, and use `<Audio>`. Without an audio stream there is nothing to hear: ask the user for the text and its times.
2. **Get the words with their times.** If there already is an SRT or VTT file, take its texts and times instead, and divide the time of each entry among its words by their length. If no program for speech recognition is installed, ask before you install one.

   ```sh
   whisper clip.mp4 --model small --word_timestamps True --output_format json --output_dir words
   ```

   The result has `segments[].words[]` with `word`, `start`, `end` and `probability`. Turn it into `src/words.json`, a list of `{ text, start, end }`. A `word` that doesn't start with a space is the rest of the one before. Languages without spaces, such as Japanese, have none anywhere: there, put 2 to 4 characters together that belong together, and join them without a space in the component.
3. **Read the whole text**, and correct what was heard wrong: names, numbers, and words that make no sense there. Make one entry of a number and its unit, such as "5 kg", so that they stay together. Look at those with a `probability` below 0.6 first. Don't make the sentences better: people read what they hear.
4. **Compare the times with the sound.** Speech recognition often lets the first word after a pause start too early.

   ```sh
   ffmpeg -hide_banner -i clip.mp4 -af silencedetect=n=-35dB:d=0.3 -f null -
   ```

   A word whose `start` is between a `silence_start` and its `silence_end` gets that `silence_end` as its `start`, if the word ends later than that. If hardly any word changes and nobody ever pauses, there is music or noise: try a higher level, such as `-25dB`. If most words change, the recording is quiet: try a lower one, such as `-50dB`.
5. **Draw them** as below, and render.
6. **Check** three things: a sheet with the frames in which a page is complete (`fps=2` finds most), one large frame of the longest and one of the shortest page, and with `ffprobe` that the new file has the sound and the length of the clip.
7. **Hand it over**, with the words that you corrected and those that you aren't sure of.

## What good captions look like

| | |
|---|---|
| Pages | 2 to 4 words that belong together. What is said without a pause is divided evenly, so that no single word is left over. A page ends at a pause or at the end of a sentence, and stays until the next one or for half a second. A single "is" or "of" says nothing |
| Words | Each comes up when it is said, in the place where it stays, so that nothing jumps. The one that is being said has another colour |
| Size | Each line fills up to 80% of the width, with one or two short lines on a page |
| Place | In a vertical clip, the lowest line ends above 65% of the height, because the app covers what is below. In a horizontal clip, it ends at about 90% |
| Contrast | White with a dark shadow can be read on light and on dark pictures. Look at the brightest frame |

```tsx
import { Box, Fill, Text, Video, fitText, spring, staticFile, useCurrentFrame, useVideoConfig } from "oxmotion";
import words from "./words.json";

type Word = { text: string; start: number; end: number };

const heavy = { fontWeight: 900, letterSpacing: -2, lineHeight: 1.1 } as const;

const textOf = (words: Word[]) => words.map((word) => word.text).join(" ");

/** What is said without a pause. */
const phrases: Word[][] = [];
for (const word of words as Word[]) {
  const last = phrases.at(-1)?.at(-1);
  if (!last || word.start - last.end > 0.3 || /[.!?]$/.test(last.text)) phrases.push([]);
  phrases.at(-1)!.push(word);
}

/** What is on screen together: a page has up to 4 words, in one or two lines. */
const pages: Word[][][] = phrases.flatMap((phrase) => {
  // All pages of a phrase are about as long, so that no word is left over for the last one.
  const count = Math.min(phrase.length, Math.max(Math.ceil(phrase.length / 4), Math.ceil(textOf(phrase).length / 28)));
  const from = (page: number) => Math.round((page * phrase.length) / count);
  return Array.from({ length: count }, (_, i) => inLines(phrase.slice(from(i), from(i + 1))));
});

/** Two lines that are about as long, or one if it is short. */
function inLines(words: Word[]) {
  const longest = (lines: Word[][]) => Math.max(...lines.map((line) => textOf(line).length));
  const cuts = words.slice(1).map((_, i) => [words.slice(0, i + 1), words.slice(i + 1)]);
  return longest([words]) <= 12 ? [words] : cuts.reduce((a, b) => (longest(b) < longest(a) ? b : a), [words]);
}

export function Captions() {
  const frame = useCurrentFrame();
  const { fps, width, height } = useVideoConfig();
  const page = pages.findLast((page) => page[0]![0]!.start * fps <= frame);
  const isOver = !page || frame > (page.at(-1)!.at(-1)!.end + 0.5) * fps;

  return (
    <Fill>
      <Video src={staticFile("clip.mp4")} style={{ position: "absolute", inset: 0, width: "100%", height: "100%", objectFit: "cover" }} />
      {!isOver && (
        <Box style={{ position: "absolute", left: 0, right: 0, bottom: height > width ? "36%" : "9%", flexDirection: "column", alignItems: "center", filter: "drop-shadow(0 4px 10px rgba(0, 0, 0, 0.7))" }}>
          {page.map((line) => (
            <Line key={line[0]!.start} words={line} />
          ))}
        </Box>
      )}
    </Fill>
  );
}

function Line({ words }: { words: Word[] }) {
  const frame = useCurrentFrame();
  const { fps, width, height } = useVideoConfig();
  const text = words.map((word) => word.text).join(" ");
  const fontSize = Math.min(height * 0.1, fitText(text, heavy, { width: width * 0.8 }));

  return (
    <Box style={{ gap: fontSize * 0.25 }}>
      {words.map((word) => {
        const up = spring({ frame: frame - word.start * fps, fps, config: { damping: 14, stiffness: 220, mass: 0.6 } });
        const isSaid = frame >= word.start * fps && frame < word.end * fps;
        return (
          <Text key={word.start} style={{ ...heavy, fontSize, whiteSpace: "nowrap", color: isSaid ? "#ffe14d" : "white", opacity: Math.min(1, up * 2), transform: `translateY(${(1 - up) * 40}%) scale(${0.8 + up * 0.2})` }}>
            {word.text}
          </Text>
        );
      })}
    </Box>
  );
}
```

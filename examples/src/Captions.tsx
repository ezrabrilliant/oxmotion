// Captions for a vertical video, from words with times, as speech recognition returns them.
import { Box, Easing, Fill, Text, type TextStyle, fitText, interpolate, spring, useCurrentFrame, useVideoConfig } from "oxmotion";
import words from "./captions.json";

type Word = (typeof words)[number];

const themes = [
  { background: "#ff4b2b", ink: "#170804" },
  { background: "#ffd447", ink: "#171204" },
  { background: "#2f4bff", ink: "#ffffff" },
  { background: "#f3eee3", ink: "#141210" },
];
const heavy: TextStyle = { fontWeight: 900, lineHeight: 1, letterSpacing: -4 };
const wide = 920;

/** A page is what is said between two pauses. */
const pages: Word[][] = [];
for (const word of words) {
  const before = pages.at(-1)?.at(-1);
  if (before && word.start - before.end < 0.2) {
    pages.at(-1)!.push(word);
  } else {
    pages.push([word]);
  }
}

/** Lines of at most `limit` characters, or of one longer word. */
function lines(page: Word[], limit: number): Word[][] {
  const lines: Word[][] = [[]];
  for (const word of page) {
    const length = [...lines.at(-1)!, word].map((word) => word.text).join(" ").length;
    if (length > limit && lines.at(-1)!.length > 0) {
      lines.push([]);
    }
    lines.at(-1)!.push(word);
  }
  return lines;
}

export function Captions() {
  const frame = useCurrentFrame();
  const { fps, durationInFrames, height } = useVideoConfig();
  const starts = pages.map((page) => Math.round((page[0]!.start - 0.2) * fps));

  return (
    <Fill>
      {pages.map((page, index) => {
        const start = index === 0 ? 0 : starts[index]!;
        // The next page slides over this one within 8 frames.
        const end = (starts[index + 1] ?? durationInFrames) + 8;
        if (frame < start || frame >= end) {
          return null;
        }
        const theme = themes[index % themes.length]!;
        const slide = index === 0 ? 1 : interpolate(frame, [start, start + 8], [0, 1], { easing: Easing.out(Easing.cubic), extrapolateRight: "clamp" });
        return (
          <Fill key={index} style={{ background: theme.background, justifyContent: "center", alignItems: "center", gap: 8, transform: `translateY(${(1 - slide) * height}px)` }}>
            {lines(page, 9).map((line, i) => (
              <Line key={i} words={line} ink={theme.ink} />
            ))}
          </Fill>
        );
      })}
      <Progress ink={themes[starts.findLastIndex((start, i) => i === 0 || frame >= start + 4) % themes.length]!.ink} />
    </Fill>
  );
}

/** One line, as large as fits. Its words come up when they are said. */
function Line({ words, ink }: { words: Word[]; ink: string }) {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const text = words.map((word) => word.text).join(" ");
  const fontSize = Math.min(300, fitText(text, heavy, { width: wide }));

  return (
    <Box style={{ gap: fontSize * 0.22 }}>
      {words.map((word) => {
        const pop = spring({ frame: frame - word.start * fps, fps, config: { damping: 13, stiffness: 220, mass: 0.7 } });
        return (
          <Text key={word.start} style={{ ...heavy, fontSize, color: ink, opacity: Math.min(1, pop * 2), transform: `translateY(${(1 - pop) * fontSize * 0.35}px) scale(${0.8 + pop * 0.2})` }}>
            {word.text}
          </Text>
        );
      })}
    </Box>
  );
}

function Progress({ ink }: { ink: string }) {
  const frame = useCurrentFrame();
  const { durationInFrames } = useVideoConfig();
  return (
    <Box style={{ position: "absolute", left: 80, right: 80, top: 100, height: 10, borderRadius: 5, overflow: "hidden" }}>
      <Fill style={{ background: ink, opacity: 0.2 }} />
      <Box style={{ width: `${(frame / (durationInFrames - 1)) * 100}%`, background: ink }} />
    </Box>
  );
}

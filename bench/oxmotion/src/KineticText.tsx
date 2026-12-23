import { Fill, Sequence, Text, spring, useCurrentFrame, useVideoConfig } from "oxmotion";

const sentences = [
  "Every word of this sentence arrives with a spring of its own",
  "It moves and grows and fades in a moment after the one before",
  "Nothing here is an image so the text is shaped for every frame",
  "After ten seconds of this the last word has found its place",
];

/** Four sentences one after the other. Every word has its own spring. */
export function KineticText() {
  return (
    <Fill style={{ background: "#111827" }}>
      {sentences.map((sentence, i) => (
        <Sequence key={i} from={i * 75} durationInFrames={75}>
          <Words words={sentence.split(" ")} />
        </Sequence>
      ))}
    </Fill>
  );
}

function Words({ words }: { words: string[] }) {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  return (
    <Fill style={{ flexDirection: "row", flexWrap: "wrap", alignContent: "center", justifyContent: "center", gap: 32, padding: 120 }}>
      {words.map((word, i) => {
        const pop = spring({ frame: frame - i * 3, fps, config: { damping: 14 } });
        return (
          <Text
            key={i}
            style={{
              fontFamily: "Inter",
              fontSize: 120,
              lineHeight: 1.2,
              fontWeight: 800,
              color: i % 4 === 0 ? "#fbbf24" : "white",
              opacity: Math.min(1, pop),
              transform: `translateY(${(1 - pop) * 80}px) scale(${0.5 + pop / 2})`,
            }}
          >
            {word}
          </Text>
        );
      })}
    </Fill>
  );
}

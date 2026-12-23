import { Box, Fill, Text, fitText, measureText, useCurrentFrame, type TextStyle } from "oxmotion";
import { scene } from "./setup";

const WIDTH = 288;

/** A text as wide as the frame allows, on a box of exactly that width. */
const Fitted = ({ children, style }: { children: string; style: TextStyle }) => (
  <Box style={{ width: WIDTH, background: "#e2e8f0" }}>
    <Text style={{ ...style, lineHeight: 1.1, fontSize: Math.min(28, fitText(children, style, { width: WIDTH })) }}>{children}</Text>
  </Box>
);

/** Words side by side, each placed by the widths of those before it. */
const Words = ({ words, style }: { words: string[]; style: TextStyle }) => {
  const frame = useCurrentFrame();
  const space = measureText("a b", style).width - measureText("ab", style).width;
  let left = 0;
  return (
    <Box style={{ height: measureText("x", style).height }}>
      {words.map((word, i) => {
        const { width, height } = measureText(word, style);
        const start = left;
        left += width + space;
        return (
          <Box key={i} style={{ position: "absolute", left: start, top: 2 * frame * i / 5, width, height, background: i % 2 ? "#fecdd3" : "#bbf7d0" }}>
            <Text style={style}>{word}</Text>
          </Box>
        );
      })}
    </Box>
  );
};

// In the second frame, the texts are longer and the words fall down.
const Scene = () => {
  const more = useCurrentFrame() > 0 ? ", and it is longer now" : "";
  const quote = { fontSize: 12, maxWidth: 200, padding: 5, border: "1px solid #64748b" } as const;
  const text = "The box around this text is as high as measureText() says.";
  return (
    <Fill style={{ background: "white", padding: 16, gap: 7, alignItems: "flex-start" }}>
      <Fitted style={{ fontWeight: 800, letterSpacing: -1 }}>{`A title that fits${more}`}</Fitted>
      <Fitted style={{ fontFamily: "Quicksand", fontWeight: 600, padding: "0 10px" }}>{`Short${more}`}</Fitted>
      <Words words={["Every", "word", "has", "its", "own", "box"]} style={{ fontSize: 22, fontFamily: "Quicksand" }} />
      <Box style={{ ...measureText(text, quote), background: "#fef3c7" }}>
        <Text style={quote}>{text}</Text>
      </Box>
    </Fill>
  );
};

export default scene(Scene, [0, 5]);

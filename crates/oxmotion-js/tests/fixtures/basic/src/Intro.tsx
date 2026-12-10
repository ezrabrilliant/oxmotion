import { Fill, Text, Span, Sequence, useCurrentFrame, useVideoConfig } from "oxmotion";
import { Badge } from "./Badge";
import theme from "./theme.json";

export function Intro({ title }: { title: string }) {
  const frame = useCurrentFrame();
  const { width } = useVideoConfig();
  return (
    <Fill style={{ background: theme.background, alignItems: "center", justifyContent: "center" }}>
      <Text style={{ fontSize: 96, color: theme.text }}>
        {title} <Span style={{ fontWeight: 800 }}>frame {frame}</Span>
      </Text>
      <Sequence from={45} durationInFrames={60}>
        <Badge label={`width ${width}`} />
      </Sequence>
    </Fill>
  );
}

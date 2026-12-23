import { Box, Fill, Sequence, Text, interpolate, spring, useCurrentFrame, useVideoConfig } from "oxmotion";

// oxmotion calls a component once for every frame. It says what the frame looks like.
export function Intro({ title }: { title: string }) {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  // Goes from 0 to 1, a bit beyond it, and back.
  const pop = spring({ frame, fps, config: { damping: 12 } });
  const scale = interpolate(pop, [0, 1], [0.7, 1]);

  return (
    <Fill
      style={{
        background: "linear-gradient(135deg, #0f172a, #312e81)",
        alignItems: "center",
        justifyContent: "center",
        gap: 48,
      }}
    >
      <Text style={{ fontSize: 160, fontWeight: 800, color: "white", transform: `scale(${scale})` }}>{title}</Text>
      <Box style={{ height: 96 }}>
        {/* Inside a <Sequence>, frame 0 is the frame on which it starts. */}
        <Sequence from={30}>
          <Badge>Change src/Intro.tsx and save it</Badge>
        </Sequence>
      </Box>
    </Fill>
  );
}

function Badge({ children }: { children: string }) {
  const frame = useCurrentFrame();
  const shown = interpolate(frame, [0, 15], [0, 1], { extrapolateRight: "clamp" });

  return (
    <Box
      style={{
        alignItems: "center",
        padding: "0 48px",
        borderRadius: 48,
        background: "#6366f1",
        boxShadow: "0 16px 48px #6366f180",
        opacity: shown,
        transform: `translateY(${(1 - shown) * 40}px)`,
      }}
    >
      <Text style={{ fontSize: 40, fontWeight: 600, color: "white" }}>{children}</Text>
    </Box>
  );
}

import { Box, Easing, Fill, interpolate, Sequence, spring, Text, useCurrentFrame, useVideoConfig } from "oxmotion";
import { scene } from "./setup";

// The snapshots print these values, and the last digits of a spring depend on the
// platform's maths library, so they are rounded.

const Badge = () => {
  const frame = useCurrentFrame();
  const x = interpolate(frame, [0, 15], [-60, 0], { easing: Easing.out(Easing.cubic), extrapolateRight: "clamp" });
  return (
    <Box style={{ padding: "6px 14px", borderRadius: 999, background: "#f472b6", transform: `translateX(${x.toFixed(2)}px)` }}>
      <Text style={{ fontFamily: "Quicksand", fontSize: 16, color: "white" }}>local frame {frame}</Text>
    </Box>
  );
};

export default scene(() => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const pop = spring({ frame, fps, config: { damping: 10 } });
  return (
    <Fill style={{ background: "#0f172a", alignItems: "center", justifyContent: "center", gap: 14 }}>
      <Text style={{ fontFamily: "Quicksand", fontSize: 48, fontWeight: 700, color: "white", transform: `scale(${pop.toFixed(3)})`, opacity: interpolate(frame, [0, 10], [0, 1], { extrapolateRight: "clamp" }) }}>
        frame {frame}
      </Text>
      <Sequence from={10}>
        <Badge />
      </Sequence>
    </Fill>
  );
}, [0, 5, 15, 40]);

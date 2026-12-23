import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const MODES = [
  "normal", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn",
  "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity",
] as const;

export default scene(() => (
  <Fill style={{ background: "linear-gradient(90deg, #1e3a8a, #f97316, #fef9c3)", flexDirection: "row", flexWrap: "wrap", padding: 8, gap: 8 }}>
    {MODES.map((mixBlendMode) => (
      <Box style={{ width: 31, height: 78, background: "linear-gradient(#22c55e, #a21caf)", mixBlendMode }} />
    ))}
    {/* A transform keeps the blend mode inside the element. */}
    <Box style={{ position: "absolute", left: 140, top: 70, transform: "rotate(10deg)" }}>
      <Box style={{ width: 40, height: 40, background: "white", mixBlendMode: "difference" }} />
    </Box>
  </Fill>
));

import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const Pair = () => (
  <>
    <Box style={{ position: "absolute", left: 8, top: 8, width: 40, height: 40, background: "#ef4444" }} />
    <Box style={{ position: "absolute", left: 24, top: 24, width: 40, height: 40, background: "#3b82f6" }} />
  </>
);

const Tile = ({ style }: { style: Record<string, string | number> }) => (
  <Box style={{ width: 72, height: 72, background: "#fde68a", ...style }}>
    <Pair />
  </Box>
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", padding: 12, gap: "12px 24px" }}>
    <Tile style={{ opacity: 0.5 }} />
    <Tile style={{ filter: "blur(4px)" }} />
    <Tile style={{ background: "none", filter: "drop-shadow(4px 6px 6px black)" }} />
    <Tile style={{ overflow: "hidden", borderRadius: 24, border: "3px solid black" }} />
    <Box style={{ width: 72, height: 72, overflow: "hidden", borderRadius: 36, background: "#fde68a" }}>
      <Box style={{ position: "absolute", inset: -10, filter: "blur(6px)" }}>
        <Pair />
      </Box>
    </Box>
    <Tile style={{ opacity: 0.8, filter: "blur(1px) drop-shadow(0 0 4px red)", transform: "scale(0.8)" }} />
  </Fill>
));

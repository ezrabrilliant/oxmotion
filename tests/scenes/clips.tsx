import { Box, Fill, Path } from "oxmotion";
import { scene } from "./setup";

const Tile = ({ clipPath, style }: { clipPath: string; style?: Record<string, string | number> }) => (
  <Box style={{ width: 56, height: 48, background: "linear-gradient(135deg, #4338ca, #f472b6)", border: "4px solid #fbbf24", clipPath, ...style }}>
    <Box style={{ position: "absolute", left: 20, top: 20, width: 40, height: 40, background: "#22d3ee" }} />
  </Box>
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", alignContent: "flex-start", padding: 8, gap: 4 }}>
    <Tile clipPath="circle()" />
    <Tile clipPath="circle(20px at 0 100%)" />
    <Tile clipPath="ellipse(farthest-side closest-side at 30% 50%)" />
    <Tile clipPath="inset(8px 4px 0 round 12px 0)" />
    <Tile clipPath="polygon(50% 0, 100% 100%, 0 100%)" />
    <Tile clipPath="polygon(evenodd, 50% 0, 80% 100%, 0 35%, 100% 35%, 20% 100%)" />
    <Tile clipPath={'path("M4 24 Q16 0 28 24 T52 24 V44 H4 Z")'} />
    <Tile clipPath="circle(40%)" style={{ filter: "drop-shadow(4px 4px 2px black)" }} />
    <Tile clipPath="circle(40%)" style={{ opacity: 0.5, transform: "rotate(30deg) scale(1.2, 0.8)" }} />
    <Tile clipPath="circle(70%)" style={{ overflow: "hidden", borderRadius: 16 }} />
    <Box style={{ filter: "drop-shadow(4px 4px 2px black)" }}>
      <Tile clipPath="polygon(0 0, 100% 50%, 0 100%)" />
    </Box>
    <Path d="M24 4 L36 42 L4 18 H44 L12 42 Z" viewBox="0 0 48 48" fill="#f59e0b"
      style={{ width: 48, height: 48, background: "#1e293b", clipPath: "circle(20px)" }} />
    <Tile clipPath="circle(0)" />
    <Tile clipPath="none" />
  </Fill>
));

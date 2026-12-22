import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const Tile = ({ transform, transformOrigin = "center" }: { transform: string; transformOrigin?: string }) => (
  <Box style={{ width: 60, height: 40, margin: 14, background: "#c7d2fe" }}>
    <Box style={{ width: 60, height: 40, background: "linear-gradient(90deg, #4338ca, #f472b6)", transform, transformOrigin }} />
  </Box>
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", padding: 8 }}>
    <Tile transform="rotate(20deg)" />
    <Tile transform="rotate(20deg)" transformOrigin="top left" />
    <Tile transform="scale(0.5, 1.3)" />
    <Tile transform="translate(25%, -10px) skewX(-20deg)" />
    <Tile transform="skew(10deg, 5deg)" transformOrigin="0 100%" />
    <Tile transform="matrix(0.8, 0.2, -0.3, 0.9, 5, 0)" />
  </Fill>
));

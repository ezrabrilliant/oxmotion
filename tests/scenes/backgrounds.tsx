import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const Swatch = ({ background }: { background: string }) => (
  <Box style={{ width: 90, height: 70, background }} />
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", padding: 12, gap: 13 }}>
    <Swatch background="linear-gradient(135deg, #0f172a, #7c5cff)" />
    <Swatch background="linear-gradient(to top right, red 20%, gold 20% 60%, teal)" />
    <Swatch background="radial-gradient(circle at 30% 30%, white, hsl(210, 80%, 40%) 70%, black)" />
    <Swatch background="radial-gradient(closest-side, #ff0000, #ff000000)" />
    <Swatch background="radial-gradient(circle 20px at top left, black 50%, transparent 50%), linear-gradient(90deg, #7c5cff80 -20%, #22c55e 120%)" />
    <Swatch background="rgba(124, 92, 255, 0.4)" />
  </Fill>
));

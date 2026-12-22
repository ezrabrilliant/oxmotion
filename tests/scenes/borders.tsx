import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const Frame = ({ style }: { style: Record<string, string | number> }) => (
  <Box style={{ width: 88, height: 68, background: "#e0e7ff", ...style }} />
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", padding: 14, gap: 14 }}>
    <Frame style={{ border: "4px solid #4338ca", borderRadius: 16 }} />
    <Frame style={{ borderRadius: "50%", border: "2px solid black" }} />
    <Frame style={{ borderRadius: "30px 0 30px 10px / 20px", borderLeft: "10px solid #f472b6" }} />
    <Frame style={{ borderWidth: "12px 6px", borderColor: "red green blue orange" }} />
    <Frame style={{ borderWidth: 10, borderColor: "red green blue orange", borderRadius: 30 }} />
    <Frame style={{ borderRadius: 999, border: "6px solid #00000040" }} />
  </Fill>
));

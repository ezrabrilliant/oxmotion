import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const Card = ({ style }: { style: Record<string, string | number> }) => (
  <Box style={{ width: 70, height: 50, background: "white", ...style }} />
);

export default scene(() => (
  <Fill style={{ background: "#cbd5e1", flexDirection: "row", flexWrap: "wrap", padding: 20, gap: 35, alignContent: "space-between" }}>
    <Card style={{ boxShadow: "0 8px 24px #7c5cff" }} />
    <Card style={{ boxShadow: "6px 6px 0 black", borderRadius: 12 }} />
    <Card style={{ boxShadow: "0 0 0 6px #7c5cff, 0 0 12px 10px gold", borderRadius: 10 }} />
    <Card style={{ boxShadow: "0 0 16px black", background: "#ffffff80", borderRadius: "25px 0 25px 0" }} />
    <Card style={{ boxShadow: "0 14px 10px -8px black" }} />
    <Card style={{ boxShadow: "4px 4px 8px red, -4px -4px 8px blue", borderRadius: "50%" }} />
  </Fill>
));

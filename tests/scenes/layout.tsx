import { Box, Fill } from "oxmotion";
import { scene } from "./setup";

const Item = ({ style = {} }: { style?: Record<string, string | number> }) => (
  <Box style={{ minWidth: 14, minHeight: 14, background: "#4338ca", ...style }} />
);
const Panel = ({ style, children }: { style: Record<string, string | number>; children?: unknown }) => (
  <Box style={{ width: 92, height: 74, padding: 6, background: "#e0e7ff", gap: 4, ...style }}>{children}</Box>
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", padding: 10, gap: 12 }}>
    <Panel style={{ justifyContent: "space-between", alignItems: "center" }}>
      <Item /><Item style={{ height: 40 }} /><Item />
    </Panel>
    <Panel style={{ flexDirection: "column" }}>
      <Item style={{ flex: 1 }} /><Item style={{ flex: 2, alignSelf: "flex-end" }} /><Item style={{ width: "50%" }} />
    </Panel>
    <Panel style={{ flexWrap: "wrap", alignContent: "center", justifyContent: "center" }}>
      {[1, 2, 3, 4, 5, 6].map(() => <Item style={{ width: 20 }} />)}
    </Panel>
    <Panel style={{}}>
      <Item style={{ position: "absolute", right: 6, bottom: "10%" }} />
      <Item style={{ width: 30, aspectRatio: "3 / 2", margin: "auto" }} />
    </Panel>
    <Panel style={{ flexDirection: "row-reverse", alignItems: "flex-end" }}>
      <Item /><Item style={{ flexGrow: 1, maxWidth: 30 }} /><Item style={{ marginRight: 10 }} />
    </Panel>
    <Panel style={{ padding: "10% 20px" }}>
      <Item style={{ width: 200, flexShrink: 1 }} /><Item style={{ width: 30, flexShrink: 0 }} />
      <Item style={{ display: "none", width: 50 }} />
    </Panel>
  </Fill>
));

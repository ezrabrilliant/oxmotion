import { Box, Fill, Span, Text, type Node, type TextStyle } from "oxmotion";
import { scene } from "./setup";

const P = ({ style = {}, children }: { style?: TextStyle; children?: Node }) => (
  <Text style={{ fontFamily: "Quicksand", fontSize: 11, flexShrink: 0, color: "#1e1b4b", background: "#e0e7ff", ...style }}>{children}</Text>
);

export default scene(() => (
  <Fill style={{ background: "white", flexDirection: "row", padding: 8, gap: 8 }}>
    <Box style={{ flexDirection: "column", width: 148, gap: 4 }}>
      <P>Wraps at the width it gets, like a paragraph.</P>
      <P style={{ textAlign: "center", lineHeight: 1.6 }}>centred, with taller lines</P>
      <P style={{ textAlign: "right", padding: "4px 10px" }}>right</P>
      <P style={{ textAlign: "justify" }}>Justified text fills every line but the last one.</P>
    </Box>
    <Box style={{ flexDirection: "column", width: 148, gap: 4 }}>
      <P>Mixed <Span style={{ fontWeight: 700 }}>bold, <Span style={{ color: "#db2777", fontSize: 18 }}>big</Span></Span> and <Span style={{ fontStyle: "italic" }}>italic</Span></P>
      <P style={{ fontWeight: 300 }}>light 300</P>
      <P style={{ letterSpacing: 4 }}>spaced</P>
      <P style={{ whiteSpace: "nowrap", overflow: "hidden" }}>never wraps, and is cut off at the edge</P>
      <P style={{ whiteSpace: "pre", fontSize: 9 }}>{"keeps   spaces\n  and lines"}</P>
      <Box style={{ alignItems: "baseline", gap: 6 }}>
        <P style={{ fontSize: 24 }}>Ag</P><P>baseline</P>
      </Box>
    </Box>
  </Fill>
));

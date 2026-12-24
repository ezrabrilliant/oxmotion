import { Box, Fill, Path, Text } from "oxmotion";
import { scene } from "./setup";

const Behind = () => (
  <>
    {["#ef4444", "#f59e0b", "#22c55e", "#3b82f6", "#a855f7", "#ec4899"].map((background, i) => (
      <Box style={{ position: "absolute", left: 10 + i * 50, top: 0, width: 24, height: "100%", background }} />
    ))}
    <Text style={{ position: "absolute", left: 8, top: 26, fontSize: 40, fontWeight: 800 }}>What is behind</Text>
    <Path d="M0 150 C80 90 240 210 320 150" fill="none" stroke="#0f172a" strokeWidth={10} style={{ position: "absolute", inset: 0 }} />
  </>
);

const Glass = ({ blur = 6, children, ...style }: { blur?: number; children?: any; [name: string]: any }) => (
  <Box
    style={{
      position: "absolute",
      width: 84,
      height: 70,
      borderRadius: 14,
      background: "rgba(255, 255, 255, 0.25)",
      border: "1px solid rgba(255, 255, 255, 0.7)",
      backdropFilter: `blur(${blur}px)`,
      ...style,
    }}
  >
    {children}
  </Box>
);

export default scene(() => (
  <Fill style={{ background: "#e2e8f0" }}>
    <Behind />
    <Glass left={12} top={12} blur={3} />
    <Glass left={112} top={12} blur={12} boxShadow="0 6px 14px rgba(0, 0, 0, 0.5)" />
    {/* Fading, by itself and with its parent. */}
    <Glass left={212} top={12} opacity={0.5} />
    <Box style={{ position: "absolute", left: 212, top: 104, opacity: 0.5 }}>
      <Glass />
    </Box>
    {/* Turned, and with glass on it. */}
    <Glass left={16} top={104} transform="rotate(-12deg) scale(0.9)">
      <Glass left={24} top={24} width={70} height={30} blur={8} background="rgba(15, 23, 42, 0.4)" />
    </Glass>
    <Glass left={112} top={104} blur={10} clipPath="circle(34px)" border="none" />
  </Fill>
));

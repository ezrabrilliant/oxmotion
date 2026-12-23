import { AbsoluteFill, interpolate, spring, useCurrentFrame, useVideoConfig } from "remotion";

/** What most title cards look like: a gradient, two lines of text and a bar. */
export function SimpleSpring() {
  const frame = useCurrentFrame();
  const { fps, durationInFrames } = useVideoConfig();
  const pop = spring({ frame, fps, config: { damping: 12 } });
  const fade = interpolate(frame, [20, 50], [0, 1], { extrapolateLeft: "clamp", extrapolateRight: "clamp" });
  const bar = interpolate(frame, [0, durationInFrames - 1], [0, 1920]);
  return (
    <AbsoluteFill style={{ background: "linear-gradient(135deg, #0f172a, #312e81)", alignItems: "center", justifyContent: "center" }}>
      <div style={{ fontFamily: "Inter", fontSize: 160, lineHeight: 1.2, fontWeight: 700, color: "white", transform: `scale(${pop})` }}>
        Hello, video
      </div>
      <div style={{ fontFamily: "Inter", fontSize: 48, lineHeight: 1.2, color: "#c7d2fe", opacity: fade, transform: `translateY(${(1 - fade) * 40}px)` }}>
        Three hundred frames of it
      </div>
      <div style={{ position: "absolute", left: 0, bottom: 0, width: bar, height: 12, background: "#818cf8" }} />
    </AbsoluteFill>
  );
}

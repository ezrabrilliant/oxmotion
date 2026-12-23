import { AbsoluteFill, useCurrentFrame } from "remotion";

const boxes = Array.from({ length: 200 }, (_, i) => i);

/** 200 turning boxes with shadows and transparency. Many blend, and 20 are blurred. */
export function LayerHeavy() {
  const frame = useCurrentFrame();
  return (
    <AbsoluteFill style={{ background: "linear-gradient(135deg, #0f172a, #312e81)" }}>
      {boxes.map((i) => (
        <div
          key={i}
          style={{
            position: "absolute",
            left: (i % 20) * 95 + 10,
            top: Math.floor(i / 20) * 105 + 20,
            width: 80,
            height: 80,
            borderRadius: 16,
            background: `hsl(${(i * 7 + frame * 3) % 360}, 80%, 60%)`,
            opacity: 0.8,
            mixBlendMode: i % 3 === 0 ? "screen" : "normal",
            filter: i % 10 === 0 ? "blur(6px)" : "none",
            boxShadow: "0 8px 24px rgba(0, 0, 0, 0.5)",
            transform: `rotate(${frame + i}deg)`,
          }}
        />
      ))}
    </AbsoluteFill>
  );
}

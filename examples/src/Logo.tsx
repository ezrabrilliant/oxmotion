// A logo that draws itself, with sound.
import { Audio, Box, Easing, Fill, Path, Sequence, Text, interpolate, random, spring, staticFile, useCurrentFrame, useVideoConfig } from "oxmotion";

const night = "#0d0c0b";
const bone = "#f3ede2";
const ember = "#ff5a2c";

/** An O with two horns. */
const strokes = [
  { d: "M200 110 A70 70 0 1 1 199.9 110", from: 0, to: 45 },
  { d: "M146 122 C92 122 52 96 54 30", from: 30, to: 60 },
  { d: "M254 122 C308 122 348 96 346 30", from: 30, to: 60 },
];
/** The frame on which the horns are complete. */
const hit = 58;

export function Logo() {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const pulse = spring({ frame, fps, delay: hit, config: { damping: 7, stiffness: 240, mass: 0.6 } });
  const scale = frame < hit ? 1 : 1.12 - 0.12 * pulse;
  const open = spring({ frame, fps, delay: hit + 8, config: { damping: 20, stiffness: 120 } });

  return (
    <Fill style={{ background: night, alignItems: "center", justifyContent: "center" }}>
      <Box style={{ alignItems: "center" }}>
        <Box style={{ width: 400, height: 300, transform: `scale(${scale})` }}>
          <Sequence from={hit}>
            <Sparks />
          </Sequence>
          {strokes.map(({ d, from, to }) => (
            <Stroke key={d} d={d} drawn={interpolate(frame, [from, to], [0, 1], { easing: Easing.inOut(Easing.cubic), extrapolateLeft: "clamp", extrapolateRight: "clamp" })} />
          ))}
        </Box>
        {/* The name comes out from behind the mark, which moves aside. */}
        <Box style={{ width: 800 * open, height: 220, overflow: "hidden" }}>
          <Text
            style={{
              position: "absolute",
              left: 40,
              top: 0,
              fontSize: 180,
              lineHeight: 1.15,
              fontWeight: 800,
              letterSpacing: -8,
              whiteSpace: "nowrap",
              color: bone,
              transform: `translateX(${(1 - open) * -300}px)`,
            }}
          >
            oxmotion
          </Text>
        </Box>
      </Box>

      <Audio src={staticFile("sounds/draw.mp3")} volume={0.7} />
      <Sequence from={hit}>
        <Audio src={staticFile("sounds/hit.mp3")} />
      </Sequence>
    </Fill>
  );
}

/** With `pathLength={1}`, one dash is as long as the line, and moving it draws the line. */
function Stroke({ d, drawn }: { d: string; drawn: number }) {
  return drawn === 0 ? null : (
    <Path
      d={d}
      viewBox="0 0 400 300"
      fill="none"
      stroke={bone}
      strokeWidth={36}
      strokeLinecap="round"
      pathLength={1}
      strokeDasharray={1}
      strokeDashoffset={1 - drawn}
      style={{ position: "absolute", inset: 0 }}
    />
  );
}

/** Sparks that fly away from the middle. `random` gives each of them the same way in every frame. */
function Sparks() {
  const frame = useCurrentFrame();
  const flight = interpolate(frame, [0, 40], [0, 1], { easing: Easing.out(Easing.exp), extrapolateRight: "clamp" });
  return (
    <>
      {Array.from({ length: 28 }, (_, i) => {
        const angle = (i / 28 + random(`angle ${i}`) * 0.04) * 360;
        const distance = 170 + (120 + random(`distance ${i}`) * 260) * flight;
        const length = (20 + random(`length ${i}`) * 60) * (1 - flight);
        return (
          <Box
            key={i}
            style={{
              position: "absolute",
              left: 200,
              top: 180,
              width: length,
              height: 8,
              borderRadius: 4,
              background: ember,
              transform: `rotate(${angle}deg) translateX(${distance}px)`,
              transformOrigin: "0 50%",
            }}
          />
        );
      })}
    </>
  );
}

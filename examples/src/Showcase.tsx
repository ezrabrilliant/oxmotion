// Plays the other examples as video files, with music.
import { Audio, Box, Easing, Fill, Sequence, Text, Video, interpolate, spring, staticFile, useCurrentFrame, useVideoConfig } from "oxmotion";
import { serif } from "./fonts";

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

const clips = [
  { file: "clips/chart.mp4", from: 12, left: 158, top: 110, width: 1080, height: 608 },
  { file: "clips/captions.mp4", from: 30, left: 1278, top: 110, width: 484, height: 860 },
  // Its own sounds come on top of the music.
  { file: "clips/logo.mp4", from: 60, left: 861, top: 758, width: 377, height: 212 },
];

export function Showcase() {
  const frame = useCurrentFrame();
  const { durationInFrames } = useVideoConfig();
  const zoom = interpolate(frame, [0, durationInFrames], [1, 1.05]);
  const end = interpolate(frame, [durationInFrames - 20, durationInFrames - 1], [1, 0], clamp);

  return (
    <Fill style={{ background: "#d5cab8" }}>
      <Fill style={{ transform: `scale(${zoom})`, opacity: end }}>
        {clips.map(({ file, from, ...place }) => (
          <Sequence key={file} from={from}>
            <Card file={file} place={place} />
          </Sequence>
        ))}
        <Title />
      </Fill>
      <Audio src={staticFile("sounds/music.mp3")} volume={(f) => interpolate(f, [0, 10, durationInFrames - 40, durationInFrames - 1], [0, 0.8, 0.8, 0], clamp)} />
    </Fill>
  );
}

type Place = { left: number; top: number; width: number; height: number };

/** A video that starts to play when it comes in. After its end, its last picture stays. */
function Card({ file, place }: { file: string; place: Place }) {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const pop = spring({ frame, fps, config: { damping: 15, stiffness: 90 } });
  return (
    <Video
      src={staticFile(file)}
      style={{
        position: "absolute",
        ...place,
        objectFit: "cover",
        borderRadius: 28,
        opacity: Math.min(1, pop * 2),
        transform: `translateY(${(1 - pop) * 300}px) rotate(${(1 - pop) * 6}deg)`,
      }}
    />
  );
}

function Title() {
  const frame = useCurrentFrame();
  return (
    <Box style={{ position: "absolute", left: 158, top: 758, width: 663, height: 212, alignItems: "center", gap: 28 }}>
      {["Made", "of", "code"].map((word, i) => {
        const shown = interpolate(frame, [70 + i * 8, 95 + i * 8], [0, 1], { easing: Easing.out(Easing.exp), ...clamp });
        return (
          // Each word comes up from behind an edge.
          <Box key={word} style={{ height: 170, overflow: "hidden" }}>
            <Text style={{ fontFamily: serif, fontSize: 150, lineHeight: "170px", color: "#1d1a16", transform: `translateY(${(1 - shown) * 170}px)` }}>{word}</Text>
          </Box>
        );
      })}
    </Box>
  );
}

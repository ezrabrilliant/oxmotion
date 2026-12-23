// A line that draws itself, from the numbers in co2.json.
// Data: NOAA Global Monitoring Laboratory, https://gml.noaa.gov/ccgg/trends/
import { Box, Easing, Fill, Path, Text, interpolate, spring, useCurrentFrame, useVideoConfig } from "oxmotion";
import data from "./co2.json";
import { serif } from "./fonts";

const paper = "#f4efe6";
const ink = "#1d1a16";
const quiet = "#7a7368";
const red = "#d9431e";

const plot = { left: 200, right: 1580, top: 330, bottom: 910 };
const last = data.length - 1;
const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

const x = (index: number) => interpolate(index, [0, last], [plot.left, plot.right]);
const y = (ppm: number) => interpolate(ppm, [300, 440], [plot.bottom, plot.top]);

export function Chart() {
  const frame = useCurrentFrame();
  const { fps, width, height } = useVideoConfig();

  // How far the line has come, as an index into the data. It stops between two years, too.
  const now = interpolate(frame, [30, 200], [0, last], { easing: Easing.inOut(Easing.cubic), ...clamp });
  const years = data.map((_, index) => index);
  const ppm = interpolate(now, years, data.map((row) => row.ppm));
  const points = data.slice(0, Math.floor(now) + 1).map((row, index) => `${x(index)} ${y(row.ppm)}`);
  const line = `M${[...points, `${x(now)} ${y(ppm)}`].join(" L")}`;

  const intro = interpolate(frame, [0, 25], [0, 1], { easing: Easing.out(Easing.cubic), ...clamp });
  const pop = spring({ frame, fps, delay: 200, config: { damping: 14 } });
  const growth = Math.round((data[last]!.ppm / data[0]!.ppm - 1) * 100);

  return (
    <Fill style={{ background: paper }}>
      <Box style={{ position: "absolute", left: 120, top: 96, flexDirection: "column", gap: 12, opacity: intro }}>
        <Text style={{ fontFamily: serif, fontSize: 104, lineHeight: 1.1, color: ink }}>Carbon dioxide in the air</Text>
        <Text style={{ fontSize: 32, color: quiet }}>Yearly average at Mauna Loa, Hawaii, in parts per million</Text>
      </Box>

      {[320, 360, 400, 440].map((tick, i) => (
        <Box
          key={tick}
          style={{
            position: "absolute",
            left: plot.left,
            top: y(tick),
            width: (plot.right - plot.left) * interpolate(frame, [i * 4, 30 + i * 4], [0, 1], { easing: Easing.out(Easing.cubic), ...clamp }),
            height: 2,
            background: "#ddd5c7",
          }}
        >
          <Text style={{ position: "absolute", left: -80, top: -18, fontSize: 24, lineHeight: "36px", color: quiet, opacity: intro }}>{tick}</Text>
        </Box>
      ))}
      {data.map(({ year }, index) =>
        year % 10 === 0 ? (
          <Box key={year} style={{ position: "absolute", left: x(index) - 60, top: plot.bottom + 24, width: 120, justifyContent: "center", opacity: intro }}>
            <Text style={{ fontSize: 24, color: quiet }}>{year}</Text>
          </Box>
        ) : null,
      )}

      <Path d={`${line} V${plot.bottom} H${plot.left} Z`} fill={red} style={{ position: "absolute", left: 0, top: 0, width, height, opacity: 0.1 }} />
      <Path
        d={line}
        fill="none"
        stroke={red}
        strokeWidth={7}
        strokeLinecap="round"
        strokeLinejoin="round"
        style={{ position: "absolute", left: 0, top: 0, width, height, opacity: intro }}
      />
      <Box style={{ position: "absolute", left: x(now), top: y(ppm), opacity: intro }}>
        <Box style={{ position: "absolute", left: -17, top: -17, width: 34, height: 34, borderRadius: 17, background: red, border: `6px solid ${paper}` }} />
        <Box style={{ position: "absolute", left: 36, top: -44, flexDirection: "column" }}>
          <Text style={{ fontSize: 56, fontWeight: 700, lineHeight: 1.1, whiteSpace: "nowrap", color: ink }}>{ppm.toFixed(1)}</Text>
          <Text style={{ fontSize: 30, lineHeight: 1.2, color: quiet }}>{data[Math.round(now)]!.year}</Text>
        </Box>
      </Box>

      <Box
        style={{
          position: "absolute",
          left: 280,
          top: 493,
          alignItems: "baseline",
          gap: 24,
          opacity: Math.min(1, pop),
          transform: `translateY(${(1 - pop) * 60}px)`,
        }}
      >
        <Text style={{ fontFamily: serif, fontSize: 180, lineHeight: 1, color: ink }}>+{growth}%</Text>
        <Text style={{ fontSize: 36, color: quiet }}>since {data[0]!.year}</Text>
      </Box>

      <Text style={{ position: "absolute", left: 120, bottom: 48, fontSize: 22, color: quiet, opacity: intro }}>
        Data: NOAA Global Monitoring Laboratory and Scripps Institution of Oceanography
      </Text>
    </Fill>
  );
}

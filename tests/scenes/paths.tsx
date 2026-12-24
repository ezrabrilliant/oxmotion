import { Fill, Path, interpolate, useCurrentFrame, type PathProps } from "oxmotion";
import { scene } from "./setup";

const STAR = "M24 4 L36 42 L4 18 H44 L12 42 Z";
const RING = "M24 4 A20 20 0 1 0 24 44 A20 20 0 1 0 24 4 Z M24 14 A10 10 0 1 0 24 34 A10 10 0 1 0 24 14 Z";
const ZIGZAG = "M8 36 L18 12 L30 36 L40 12";
const WAVE = "M4 24 Q14 4 24 24 T44 24";

const Tile = ({ style, ...props }: PathProps) => (
  <Path viewBox="0 0 48 48" {...props} style={{ width: 40, height: 40, background: "#f1f5f9", ...style }} />
);
const Line = (props: Omit<PathProps, "d"> & { d?: string }) => (
  <Tile d={ZIGZAG} fill="none" stroke="#4338ca" strokeWidth={6} {...props} />
);

export default scene(() => {
  const drawn = interpolate(useCurrentFrame(), [0, 10], [0, 1]);
  return (
    <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", alignContent: "flex-start", padding: 8, gap: 4 }}>
      <Tile d={STAR} fill="#f59e0b" />
      <Tile d={STAR} fill="#f59e0b" fillRule="evenodd" stroke="black" />
      <Tile d={RING} fillRule="evenodd" fill="rgb(16 185 129 / 0.5)" stroke="#065f46" strokeWidth={2} />
      <Line />
      <Line strokeLinecap="round" strokeLinejoin="round" />
      <Line strokeLinecap="square" strokeLinejoin="bevel" />
      <Line strokeMiterlimit={1.5} stroke="rgb(67 56 202 / 0.5)" />
      <Line d={WAVE} strokeWidth={3} strokeDasharray={[6, 3]} />
      <Line d={WAVE} strokeWidth={3} strokeDasharray="0 6" strokeLinecap="round" strokeDashoffset={-2} />
      <Line d={WAVE} strokeWidth={3} strokeDasharray={1} strokeDashoffset={1 - drawn} pathLength={1} strokeLinecap="round" />
      <Line d={RING} strokeWidth={3} strokeDasharray={[5, 2, 1]} />
      <Tile d={STAR} style={{ width: 100, border: "2px solid #94a3b8", padding: 4 }} />
      <Tile d={STAR} style={{ width: 90, objectFit: "fill" }} />
      <Tile d={STAR} style={{ width: 24, objectFit: "cover", objectPosition: "left", overflow: "hidden" }} />
      <Path d={WAVE} fill="none" stroke="red" style={{ transform: "rotate(-20deg) scale(1.5)", opacity: 0.5 }} />
      <Tile d={STAR} fill="linear-gradient(#f59e0b, #dc2626)" />
      <Tile d={RING} fillRule="evenodd" fill="radial-gradient(circle, #fde047 50%, #be185d)" />
      <Line stroke="linear-gradient(90deg, #06b6d4, #a855f7)" strokeLinecap="round" strokeLinejoin="round" />
      <Line d={WAVE} stroke="linear-gradient(to right, rgb(67 56 202 / 0), #4338ca)" strokeDasharray="0 9" strokeLinecap="round" />
      <Tile d="M4 44 L4 30 L16 20 L28 26 L44 8 V44 Z" fill="linear-gradient(rgb(16 185 129 / 0.7), rgb(16 185 129 / 0))" />
    </Fill>
  );
}, [0, 4, 10]);

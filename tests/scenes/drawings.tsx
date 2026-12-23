import { Fill, Svg, useCurrentFrame, type SvgStyle } from "oxmotion";
import { scene } from "./setup";

const Fitted = (style: SvgStyle) => (
  <Svg src="images/cards.svg" style={{ width: 44, height: 44, background: "#fde68a", ...style }} />
);

// The second frame shows everything a bit smaller and turned.
const Scene = () => {
  const isLater = useCurrentFrame() > 0;
  return (
    <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", alignContent: "flex-start", padding: 6, gap: 5, transform: isLater ? "rotate(4deg) scale(0.83)" : "none" }}>
      <Svg src="images/cards.svg" />
      <Svg src="images/badge.svg" style={{ width: 90, color: "#be123c" }} />
      <Svg src="images/badge.svg" style={{ width: 20 }} />
      <Svg src="images/badge.svg" style={{ width: 40, height: 40, padding: 4, border: "2px solid #0f172a", borderRadius: 12, background: "#e2e8f0", color: "white" }} />
      {Fitted({ objectFit: "cover", borderRadius: "50%" })}
      {Fitted({ objectFit: "contain" })}
      {Fitted({ objectFit: "fill", opacity: 0.6 })}
      <Svg src="images/badge.svg" style={{ width: 50, transform: "rotate(20deg)", filter: "drop-shadow(2px 3px 2px rgb(0 0 0 / 0.5))", clipPath: "inset(0 0 10px 0)" }} />
    </Fill>
  );
};

export default scene(Scene, [0, 1]);

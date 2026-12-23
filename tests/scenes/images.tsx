import { Box, Fill, Img, useCurrentFrame, type PictureStyle } from "oxmotion";
import { scene } from "./setup";

const Fitted = (style: PictureStyle) => (
  <Img src="images/photo.jpg" style={{ width: 44, height: 44, background: "#fde68a", ...style }} />
);

// The second frame shows everything a bit smaller and turned.
const Scene = () => {
  const isLater = useCurrentFrame() > 0;
  return (
    <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", alignContent: "flex-start", padding: 6, gap: 5, transform: isLater ? "rotate(4deg) scale(0.83)" : "none" }}>
      <Img src="images/photo.jpg" />
      <Img src="images/photo.webp" style={{ width: 60 }} />
      <Img src="images/turned.jpg" style={{ height: 40, transform: "scaleX(-1)" }} />
      <Img src="images/logo.png" style={{ width: 32, opacity: 0.6 }} />
      <Img src="images/logo.png" style={{ width: 40, height: 40, padding: 4, border: "2px solid #0f172a", borderRadius: 12, background: "#e2e8f0" }} />
      {Fitted({ objectFit: "contain" })}
      {Fitted({ objectFit: "contain", borderRadius: 22 })}
      {Fitted({ objectFit: "cover", borderRadius: "50%" })}
      {Fitted({ objectFit: "cover", objectPosition: "right" })}
      {Fitted({ objectFit: "none", objectPosition: "20% 80%" })}
      {Fitted({ objectFit: "scale-down", padding: 6 })}
      <Img src="images/grid.png" style={{ width: 70 }} />
      <Box style={{ width: 90, height: 50, overflow: "hidden", borderRadius: 10 }}>
        <Img src="images/grid.png" style={{ position: "absolute", left: -20, top: -10, width: 250, filter: "blur(0.5px)" }} />
      </Box>
      <Img src="images/logo.png" style={{ width: 80, height: 40, clipPath: "circle(20px at 30% 50%)" }} />
    </Fill>
  );
};

export default scene(Scene, [0, 1]);

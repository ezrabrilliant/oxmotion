import { Fill, Svg } from "oxmotion";
import { scene } from "./setup";

// What is hard to draw in SVG files. Chrome draws them in the same way.
const Scene = () => (
  <Fill style={{ background: "white", flexDirection: "row", flexWrap: "wrap", alignContent: "center", justifyContent: "center", gap: 6 }}>
    {["masks", "filters", "patterns", "styles"].map((name) => (
      <Svg key={name} src={`images/${name}.svg`} style={{ width: 154 }} />
    ))}
  </Fill>
);

export default scene(Scene);

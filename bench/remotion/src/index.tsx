// The benchmark's scenes for Remotion. bench/oxmotion/src/ has the same scenes with the same
// numbers for oxmotion: change both or neither.
import { loadFont } from "@remotion/fonts";
import { Composition, registerRoot, staticFile } from "remotion";
import { KineticText } from "./KineticText";
import { LayerHeavy } from "./LayerHeavy";
import { SimpleSpring } from "./SimpleSpring";

// oxmotion's built-in font, from crates/oxmotion-scene/assets/ (see --public-dir).
loadFont({ family: "Inter", url: staticFile("Inter.ttf"), weight: "100 900" });

const video = { width: 1920, height: 1080, fps: 30, durationInFrames: 300 };

registerRoot(() => (
  <>
    <Composition id="simple-spring" component={SimpleSpring} {...video} />
    <Composition id="layer-heavy" component={LayerHeavy} {...video} />
    <Composition id="kinetic-text" component={KineticText} {...video} />
  </>
));

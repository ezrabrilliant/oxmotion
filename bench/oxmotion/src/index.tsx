// The benchmark's scenes for oxmotion. bench/remotion/src/ has the same scenes with the same
// numbers for Remotion: change both or neither.
import { Composition } from "oxmotion";
import { KineticText } from "./KineticText";
import { LayerHeavy } from "./LayerHeavy";
import { SimpleSpring } from "./SimpleSpring";

const video = { width: 1920, height: 1080, fps: 30, durationInFrames: 300 };

export default (
  <>
    <Composition id="simple-spring" component={SimpleSpring} {...video} />
    <Composition id="layer-heavy" component={LayerHeavy} {...video} />
    <Composition id="kinetic-text" component={KineticText} {...video} />
  </>
);

// Shared by the scenes in this folder. Each scene exports one composition, whose
// `frames` are the ones the tests render.
import { Composition, loadFont, type Node } from "oxmotion";

loadFont({ family: "Quicksand", src: "fonts/Quicksand.ttf" });

export const scene = (component: () => Node, frames: number[] = [0]) => (
  <Composition id="Scene" component={component} width={320} height={180} fps={30}
    durationInFrames={Math.max(...frames) + 1} defaultProps={{ frames }} />
);

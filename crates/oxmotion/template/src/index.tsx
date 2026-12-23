import { Composition } from "oxmotion";
import { Intro } from "./Intro";

// Every <Composition> is a video. This one is made with `oxmotion render Intro`.
export default (
  <Composition
    id="Intro"
    component={Intro}
    width={1920}
    height={1080}
    fps={30}
    durationInFrames={120}
    defaultProps={{ title: "Hello, video" }}
  />
);

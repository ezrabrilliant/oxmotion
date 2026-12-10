import { Composition } from "oxmotion";
import { Intro } from "./Intro";
import { Card } from "./Card";

export default (
  <>
    <Composition id="Intro" component={Intro} width={1920} height={1080} fps={30}
                 durationInFrames={150} defaultProps={{ title: "Hello" }} />
    <Composition id="Card" component={Card} width={1080} height={1920} fps={60}
                 durationInFrames={90} />
  </>
);

import { Composition } from "oxmotion";
import { Captions } from "./Captions";
import { Chart } from "./Chart";
import { Logo } from "./Logo";
import { Showcase } from "./Showcase";

export default (
  <>
    <Composition id="Chart" component={Chart} width={1920} height={1080} fps={30} durationInFrames={300} />
    <Composition id="Captions" component={Captions} width={1080} height={1920} fps={30} durationInFrames={390} />
    <Composition id="Logo" component={Logo} width={1920} height={1080} fps={60} durationInFrames={210} />
    <Composition id="Showcase" component={Showcase} width={1920} height={1080} fps={30} durationInFrames={330} />
  </>
);

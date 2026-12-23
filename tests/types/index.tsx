// What the types allow, and what they have to refuse. Only the TypeScript compiler reads this
// file: `cargo xtask types`. Each `@ts-expect-error` is an error itself if there is none.

import {
  Audio,
  Box,
  Composition,
  Easing,
  Fill,
  Fragment,
  Img,
  Loop,
  Path,
  Sequence,
  Series,
  Span,
  Svg,
  Text,
  Video,
  fitText,
  interpolate,
  interpolateColors,
  loadFont,
  measureSpring,
  measureText,
  noise2D,
  random,
  spring,
  staticFile,
  type AudioProps,
  type BoxStyle,
  type ImgProps,
  type Node,
  type PathProps,
  type SvgProps,
  type TextStyle,
  type VideoProps,
} from "oxmotion";
// @ts-expect-error only a part of oxmotion, which the engine doesn't import
import { bezier } from "oxmotion/easing";
import { Card, type Size } from "./other.tsx";
import { area } from "./plain.jsx";

const Title = ({ title }: { title: string }) => <Text>{title}</Text>;
const Dot = ({ size = 3 }: { size?: number }) => <Box style={{ width: size }} />;
const Many = ({ children }: { children?: Node }) => (
  <Fill>
    {children}
    {[1, 2].map((i) => <Dot key={i} />)}
    {[1, 2].map((i) => <Fragment key={i}><Dot /><Dot /></Fragment>)}
  </Fill>
);
const row: BoxStyle = { flexDirection: "row", gap: 4 };
const size: Size = { width: 3 };
const Arrow = (props: Omit<PathProps, "d">) => <Path d="M0 0H9" {...props} />;
const Round = ({ src }: ImgProps) => <Img src={src} style={{ borderRadius: "50%", objectFit: "cover" }} />;
const Icon = ({ src, style }: SvgProps) => <Svg src={src} style={{ width: 24, ...style }} />;
const Music = (props: Omit<AudioProps, "src">) => <Audio src={staticFile("a.mp3")} loop {...props} />;
const Clip = ({ src, ...props }: VideoProps) => <Video src={src} muted {...props} />;
const steps = [0, 1] as const;
const heading: TextStyle = { fontWeight: 800, letterSpacing: "-0.02em" };
const Late = async () => <Dot />;
const video = { width: 1, height: 1, fps: 1, durationInFrames: 1 };

export const right = [
  <Many>
    <Title title="a" />
    <Text>one <Span style={{ color: "red" }}>two</Span> {3}</Text>
  </Many>,
  <Many />,
  <Box style={row}>{false && <Dot />}</Box>,
  <Composition id="Dot" component={Dot} {...video} />,
  <Composition id="Title" component={Title} {...video} defaultProps={{ title: "x" }} />,
  <Composition id="Nothing" component={() => null} {...video} />,
  <Sequence from={3} name="x"><Dot /></Sequence>,
  <Card size={size} />,
  <Dot size={area(2, 3)} />,
  interpolate(1, steps, steps, { easing: Easing.bezier(0, 0, 1, 1) }) + measureSpring({ fps: 30 }),
  loadFont({ family: "a", src: staticFile("a.ttf"), weight: 700 }),
  <Series>
    <Series.Sequence durationInFrames={3}><Dot /></Series.Sequence>
    {[1, 2].map((i) => <Series.Sequence key={i} durationInFrames={i} offset={-1}><Dot /></Series.Sequence>)}
    <Series.Sequence><Dot /></Series.Sequence>
  </Series>,
  <Loop durationInFrames={10} times={2}><Dot /></Loop>,
  <Img src={staticFile("a.png")} />,
  <Round src="a.png" />,
  <Icon src={staticFile("a.svg")} style={{ color: "red", objectFit: "fill" }} />,
  <Path d="M0 0H9" />,
  <Path d="M0 0H9" stroke="red" strokeWidth={2} strokeDasharray={[4, 2]} viewBox="0 0 9 9" style={{ width: 90 }} />,
  <Arrow fill="none" strokeLinecap="round" viewBox={[0, 0, 9, 9]} style={{ objectFit: "cover", clipPath: "circle()" }} />,
  <Box style={{ background: interpolateColors(1, [0, 1], ["red", "blue"]), left: random("x") + noise2D(1, 2, 3) }} />,
  <Text style={{ ...heading, fontSize: Math.min(90, fitText("a", heading, { width: 900 })) }}>a</Text>,
  <Box style={{ ...measureText(3), left: measureText("a", heading).width }} />,
  fitText("a", undefined, { width: 900 }).toFixed(1),
  <Audio src={staticFile("a.mp3")} />,
  <Video src={staticFile("a.mp4")} />,
  <Video src="a.mp4" loop trimBefore={3} volume={(frame) => frame / 30} style={{ width: 90, objectFit: "cover", borderRadius: 9 }} />,
  <Clip src="a.webm" playbackRate={0.5} style={{ opacity: 0.5 }} />,
  <Audio src="a.mp3" trimBefore={3} trimAfter={9} playbackRate={2} volume={0.5} muted={false} />,
  <Text>a<Music volume={(frame) => interpolate(frame, [0, 9], [0, 1])} /></Text>,
];
console.log("typed", 1);

export const wrong = [
  // @ts-expect-error unknown property
  <Box style={{ zIndex: 3 }} />,
  // @ts-expect-error unknown word
  <Box style={{ display: "grid" }} />,
  // @ts-expect-error a colour isn't a number
  <Box style={{ background: 3 }} />,
  // @ts-expect-error text can't arrange children
  <Text style={{ alignItems: "center" }}>a</Text>,
  // @ts-expect-error a span has no size
  <Text><Span style={{ width: 3 }}>a</Span></Text>,
  // @ts-expect-error unknown prop
  <Box className="a" />,
  // @ts-expect-error not an element
  <div />,
  // @ts-expect-error missing prop
  <Title />,
  // @ts-expect-error wrong prop
  <Title title={3} />,
  // @ts-expect-error the component needs a title
  <Composition id="Title" component={Title} {...video} />,
  // @ts-expect-error the title has the wrong type
  <Composition id="Title" component={Title} {...video} defaultProps={{ title: 3 }} />,
  // @ts-expect-error a misspelt prop, of a component that needs none
  <Composition id="Dot" component={Dot} {...video} defaultProps={{ sise: 3 }} />,
  // @ts-expect-error a component can't wait
  <Composition id="Late" component={Late} {...video} />,
  // @ts-expect-error a component can't wait
  <Late />,
  // @ts-expect-error elements have no such field
  (<Dot />).size,
  // @ts-expect-error no size
  <Composition id="Dot" component={Dot} fps={1} durationInFrames={1} />,
  // @ts-expect-error objects aren't text
  <Text>{{ a: 1 }}</Text>,
  // @ts-expect-error a frame is a number
  interpolate("a", [0, 1], [0, 1]),
  // @ts-expect-error unknown word
  interpolate(1, [0, 1], [0, 1], { extrapolateLeft: "stop" }),
  // @ts-expect-error a curve has four numbers
  Easing.bezier(0, 0, 1),
  // @ts-expect-error a frame is a number
  <Sequence from="3"><Dot /></Sequence>,
  // @ts-expect-error no such function
  console.clear(),
  // @ts-expect-error no frame
  spring({ fps: 30 }),
  // @ts-expect-error a loop needs a length
  <Loop><Dot /></Loop>,
  // @ts-expect-error no such prop
  <Series.Sequence from={3} />,
  // @ts-expect-error no seed
  random(),
  // @ts-expect-error colours are text
  interpolateColors(1, [0, 1], [1, 2]),
  // @ts-expect-error no width
  fitText("a", heading),
  // @ts-expect-error only a width can be given
  fitText("a", heading, { width: 900, height: 90 }),
  // @ts-expect-error unknown property
  measureText("a", { fontWieght: 800 }),
  // @ts-expect-error elements have no size of their own
  measureText(<Dot />),
  // @ts-expect-error no file
  <Img style={{ width: 90 }} />,
  // @ts-expect-error an image has colours of its own
  <Img src="a.png" style={{ color: "red" }} />,
  // @ts-expect-error the file says what is in it
  <Svg src="a.svg" viewBox="0 0 9 9" />,
  // @ts-expect-error an image has no children
  <Img src="a.png"><Dot /></Img>,
  // @ts-expect-error no file
  <Audio volume={1} />,
  // @ts-expect-error a sound isn't seen
  <Audio src="a.mp3" style={{ width: 90 }} />,
  // @ts-expect-error a volume is a number
  <Audio src="a.mp3" volume={(frame) => `${frame}%`} />,
  // @ts-expect-error a sound has no children
  <Audio src="a.mp3"><Dot /></Audio>,
  // @ts-expect-error no file
  <Video style={{ width: 90 }} />,
  // @ts-expect-error a video has no text
  <Video src="a.mp4" style={{ fontSize: 90 }} />,
  // @ts-expect-error it plays without being told
  <Video src="a.mp4" autoPlay />,
  // @ts-expect-error a video has no children
  <Video src="a.mp4"><Dot /></Video>,
  // @ts-expect-error no outline
  <Path fill="red" />,
  // @ts-expect-error a picture has no children
  <Path d="M0 0H9"><Dot /></Path>,
  // @ts-expect-error unknown word
  <Path d="M0 0H9" strokeLinecap="flat" />,
  // @ts-expect-error a line drawing has no text
  <Path d="M0 0H9" style={{ color: "red" }} />,
  // @ts-expect-error only pictures have a fit
  <Box style={{ objectFit: "cover" }} />,
  // @ts-expect-error no file
  loadFont({ family: "a" }),
];

// The "oxmotion" module: everything a video imports.
import type { NativeElement, OxElement } from "./element.ts";
import type { ImgProps, PathProps, SvgProps, VideoProps } from "./pictures.ts";
// This module has only types and doesn't exist here: Rust writes its declarations from the
// table of style properties (`style_declarations` in oxmotion-scene).
import type { BoxStyle, SpanStyle, TextStyle } from "./style.ts";

export { Fragment } from "./element.ts";
export { Composition } from "./registry.ts";
export { useCurrentFrame, useVideoConfig } from "./expand.ts";
export { Loop, Sequence, Series } from "./timing.ts";
export { Audio } from "./audio.ts";

// Native elements. Rust lays them out and draws them, and knows them by these names.
const native = <Style>(name: string) => name as unknown as NativeElement<Style>;
const picture = <Props>(name: string) => name as unknown as (props: Props) => OxElement;

/** A layer that covers its parent. At the top of a video, that is the whole frame. */
export const Fill: NativeElement<BoxStyle> = native("Fill");
/** The one container: flexbox, background, border, radius, shadow, transform, clip. */
export const Box: NativeElement<BoxStyle> = native("Box");
/** A paragraph of text. */
export const Text: NativeElement<TextStyle> = native("Text");
/** A styled run of text inside <Text>. */
export const Span: NativeElement<SpanStyle> = native("Span");
/** An image file: PNG, JPEG or WebP. */
export const Img: (props: ImgProps) => OxElement = picture("Img");
/** A drawing from an SVG file, which is sharp at any size. */
export const Svg: (props: SvgProps) => OxElement = picture("Svg");
/**
 * A video file, with its sound. It starts with its `<Sequence>`: put it into one to start it
 * later. After its end, its last picture stays.
 */
export const Video: (props: VideoProps) => OxElement = picture("Video");
/** A shape or line from an SVG path. */
export const Path: (props: PathProps) => OxElement = picture("Path");

// Animation helpers. They return the same numbers as Remotion's.
export { interpolate } from "./interpolate.ts";
export { Easing } from "./easing.ts";
export { spring, measureSpring } from "./spring.ts";

export { interpolateColors } from "./colors.ts";
export { noise2D, random } from "./noise.ts";

export { fitText, measureText } from "./text.ts";

// Files and fonts.
export { loadFont, staticFile } from "./fonts.ts";

// Types, for props and helpers of your own.
export type { Node } from "./element.ts";
export type { BoxStyle, PictureStyle, SpanStyle, SvgStyle, TextStyle } from "./style.ts";
export type { ImgProps, PathProps, SvgProps, VideoProps } from "./pictures.ts";
export type { AudioProps } from "./audio.ts";
export type { CompositionProps } from "./registry.ts";
export type { VideoConfig } from "./expand.ts";
export type { LoopProps, SequenceProps, SeriesProps, SeriesSequenceProps } from "./timing.ts";
export type { ExtrapolateType, InterpolateOptions } from "./interpolate.ts";
export type { InterpolateColorsOptions } from "./colors.ts";
export type { EasingFn } from "./easing.ts";
export type { MeasureSpringOptions, SpringConfig, SpringOptions } from "./spring.ts";
export type { FitTextLimits, TextSize } from "./text.ts";
export type { FontOptions } from "./fonts.ts";

// QuickJS has no console, and TypeScript only knows the ones of browsers and Node.js.
declare global {
  interface Console {
    log(...values: unknown[]): void;
    info(...values: unknown[]): void;
    debug(...values: unknown[]): void;
    dir(...values: unknown[]): void;
    table(...values: unknown[]): void;
    trace(...values: unknown[]): void;
    group(...values: unknown[]): void;
    groupCollapsed(...values: unknown[]): void;
    groupEnd(): void;
    warn(...values: unknown[]): void;
    error(...values: unknown[]): void;
    assert(condition: unknown, ...values: unknown[]): void;
  }
  /** Prints to the terminal, with the frame and the place in your code. */
  var console: Console;
}

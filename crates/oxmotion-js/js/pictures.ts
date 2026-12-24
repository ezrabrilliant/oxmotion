// Elements that are pictures. Rust draws them from their props, and they have no children.

import { CLIP_PROPS, type ClipProps } from "./clip.ts";
// Written by Rust, like the other styles (see index.ts).
import type { PictureStyle, SvgStyle } from "./style.ts";

export type ImgProps = {
  /** A PNG, JPEG or WebP file: `staticFile("photo.jpg")` for `public/photo.jpg`. */
  src: string;
  style?: PictureStyle;
};

export type SvgProps = {
  /** An SVG file: `staticFile("logo.svg")` for `public/logo.svg`. */
  src: string;
  /** Its `color` is the colour of everything that the file draws in `currentColor`. */
  style?: SvgStyle;
};

export type VideoProps = ClipProps & {
  /** A file with moving pictures, such as an MP4, MOV, WebM or GIF: `staticFile("clip.mp4")`. */
  src: string;
  style?: PictureStyle;
};

export type PathProps = {
  /** The outline, in the notation of SVG: `M0 0 L10 0 L5 8 Z`. */
  d: string;
  /**
   * The inside: a colour, `linear-gradient()`, `radial-gradient()` or `none` [default: black]. A
   * gradient covers the smallest rectangle around the outline.
   */
  fill?: string;
  /** What is inside when the outline crosses itself or has a hole [default: nonzero]. */
  fillRule?: "nonzero" | "evenodd";
  /** A line along the outline: a colour, a gradient as for `fill`, or `none` [default: none]. */
  stroke?: string;
  /** How wide that line is, in the units of `d` [default: 1]. */
  strokeWidth?: number | string;
  /** The ends of an open line, and of dashes [default: butt]. */
  strokeLinecap?: "butt" | "round" | "square";
  /** The corners of the line [default: miter]. */
  strokeLinejoin?: "miter" | "round" | "bevel";
  /** How far a corner with `miter` can stick out, in line widths, before it is cut off [default: 4]. */
  strokeMiterlimit?: number;
  /** The lengths of dashes and gaps in turn: `[8, 4]` or `"8 4"`. */
  strokeDasharray?: string | number | readonly number[];
  /** Where in this pattern the line starts. An animated value makes the dashes move. */
  strokeDashoffset?: number | string;
  /**
   * How long the outline counts as for the two props above. With `pathLength={1}`,
   * `strokeDasharray={1}` and a `strokeDashoffset` from 1 to 0, the line draws itself.
   */
  pathLength?: number;
  /**
   * The part of the drawing that fills the element: left, top, width and height, such as
   * `0 0 24 24`. Without it, a unit of `d` is always a pixel.
   */
  viewBox?: string | readonly [number, number, number, number];
  style?: PictureStyle;
};

/** An object with every name of `Props` but `style`, so that none can be forgotten. */
type Names<Props> = Record<Exclude<keyof Props, "style">, true>;

const IMG: Names<ImgProps> = { src: true };

const SVG: Names<SvgProps> = { src: true };

const PATH: Names<PathProps> = {
  d: true,
  fill: true,
  fillRule: true,
  stroke: true,
  strokeWidth: true,
  strokeLinecap: true,
  strokeLinejoin: true,
  strokeMiterlimit: true,
  strokeDasharray: true,
  strokeDashoffset: true,
  pathLength: true,
  viewBox: true,
};

/** @internal The names of the picture elements, and of the props that each has besides `style`. */
export const PICTURES: ReadonlyMap<string, readonly string[]> = new Map([
  ["Img", Object.keys(IMG)],
  ["Svg", Object.keys(SVG)],
  ["Path", Object.keys(PATH)],
  ["Video", CLIP_PROPS],
]);

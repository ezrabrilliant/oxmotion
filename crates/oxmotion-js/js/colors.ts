import type { EasingFn } from "./easing.ts";
import { describe } from "./element.ts";
import { interpolateFor } from "./interpolate.ts";
import { native } from "./native.ts";

export type InterpolateColorsOptions = {
  /** Applied between two values of the input range. */
  easing?: EasingFn;
};

/**
 * Like `interpolate`, for colours: `interpolateColors(frame, [0, 30], ["red", "#00f"])` goes
 * from red to blue in 30 frames. Outside of the input range, the first and the last colour
 * stay. The result is a CSS colour, such as `rgba(128, 0, 128, 1)`.
 */
export function interpolateColors(
  input: number,
  inputRange: readonly number[],
  colors: readonly string[],
  options: InterpolateColorsOptions = {},
): string {
  if (!Array.isArray(colors)) throw new Error(`interpolateColors: colors must be an array, got ${describe(colors)}`);
  const parsed = colors.map((color: unknown) => {
    const rgba = typeof color === "string" ? native().parseColor(color.toWellFormed()) : undefined;
    if (!rgba) throw new Error(`interpolateColors: ${describe(color)} isn't a colour`);
    return rgba;
  });
  if (Number.isNaN(input)) throw new Error("interpolateColors: input must be a number, got NaN");
  const mix = (channel: (rgba: number[]) => number) => {
    const value = interpolateFor("interpolateColors", "colors", input, inputRange, parsed.map(channel), {
      ...options,
      extrapolateLeft: "clamp",
      extrapolateRight: "clamp",
    });
    if (Number.isNaN(value)) throw new Error("interpolateColors: the easing returned NaN");
    return value;
  };
  // As in CSS, a colour counts as much as it can be seen. So red fades to "transparent",
  // which is a transparent black, without getting darker.
  const alpha = Math.min(1, Math.max(0, mix((rgba) => rgba[3] / 255)));
  const channel = (i: number): number => {
    if (alpha === 0) return 0;
    const value = mix((rgba) => (rgba[i] * rgba[3]) / 255) / alpha;
    return Math.min(255, Math.max(0, Math.round(value)));
  };
  return `rgba(${channel(0)}, ${channel(1)}, ${channel(2)}, ${Math.round(alpha * 1000) / 1000})`;
}

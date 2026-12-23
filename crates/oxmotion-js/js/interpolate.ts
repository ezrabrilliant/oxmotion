import type { EasingFn } from "./easing.ts";

/** What `interpolate` does outside of the input range. */
export type ExtrapolateType = "extend" | "clamp" | "identity";
export type InterpolateOptions = {
  /** Applied between two values of the input range. */
  easing?: EasingFn;
  /** Below the input range: goes on ("extend", the default), stops ("clamp") or returns the input ("identity"). */
  extrapolateLeft?: ExtrapolateType;
  /** Above the input range. */
  extrapolateRight?: ExtrapolateType;
};

function checkRange(caller: string, name: string, range: readonly number[]): void {
  if (!Array.isArray(range) || range.length < 2) {
    throw new Error(`${caller}: ${name} must have at least 2 values`);
  }
  for (const v of range) {
    if (typeof v !== "number" || !Number.isFinite(v)) {
      throw new Error(`${caller}: ${name} must contain only finite numbers, got ${String(v)}`);
    }
  }
}

/**
 * Maps `input` from one range of numbers to another:
 * `interpolate(frame, [0, 20], [0, 1])` goes from 0 to 1 in the first 20 frames.
 */
export function interpolate(
  input: number,
  inputRange: readonly number[],
  outputRange: readonly number[],
  options: InterpolateOptions = {},
): number {
  return interpolateFor("interpolate", "outputRange", input, inputRange, outputRange, options);
}

/**
 * `interpolate` for another function: `caller` is its name, and `output` that of its values,
 * for messages.
 * @internal
 */
export function interpolateFor(
  caller: string,
  output: string,
  input: number,
  inputRange: readonly number[],
  outputRange: readonly number[],
  options: InterpolateOptions,
): number {
  if (typeof input !== "number") throw new Error(`${caller}: input must be a number, got ${typeof input}`);
  checkRange(caller, "inputRange", inputRange);
  checkRange(caller, output, outputRange);
  if (inputRange.length !== outputRange.length) {
    throw new Error(`${caller}: inputRange (${inputRange.length} values) and ${output} (${outputRange.length} values) must have the same length`);
  }
  for (let i = 1; i < inputRange.length; i++) {
    if (!(inputRange[i] > inputRange[i - 1])) {
      throw new Error(`${caller}: inputRange must be strictly increasing, got [${inputRange.join(", ")}]`);
    }
  }
  const easing = options.easing ?? ((t: number) => t);
  const left = options.extrapolateLeft ?? "extend";
  const right = options.extrapolateRight ?? "extend";

  // Segment i covers [inputRange[i], inputRange[i + 1]]; inputs outside use the first/last segment.
  let i = 1;
  for (; i < inputRange.length - 1; i++) if (inputRange[i] >= input) break;
  i -= 1;
  const inMin = inputRange[i], inMax = inputRange[i + 1];
  const outMin = outputRange[i], outMax = outputRange[i + 1];

  let x = input;
  if (x < inMin) {
    if (left === "identity") return x;
    if (left === "clamp") x = inMin;
  }
  if (x > inMax) {
    if (right === "identity") return x;
    if (right === "clamp") x = inMax;
  }
  if (outMin === outMax) return outMin;
  const progress = easing((x - inMin) / (inMax - inMin));
  return outMin + progress * (outMax - outMin);
}

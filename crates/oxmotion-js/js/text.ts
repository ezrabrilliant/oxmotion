// Measuring text. Rust does it, with the fonts and the layout of <Text>.
import { describe, type Location, type Warning } from "./element.ts";
import { frameWarnings, normalizeStyle } from "./expand.ts";
import { native } from "./native.ts";
// Written by Rust, like the other styles (see index.ts).
import type { TextStyle } from "./style.ts";

export type TextSize = { width: number; height: number };

export type FitTextLimits = {
  /** How wide the text can be, in pixels. Its padding and border count. */
  width: number;
};

/** Rust's answer to a question about a text. */
type Measured<Result> = { result: Result; warnings: Warning[] } | { error: string };

/**
 * The size of `<Text style={style}>{text}</Text>` where nothing around it limits it:
 * `measureText("Hi", { fontSize: 80 }).width`. With a `width` or `maxWidth` in the style, the
 * text wraps, and `height` is that of all lines. Percentages and margins don't count.
 */
export function measureText(text: string | number, style?: TextStyle): TextSize {
  return ask("measureText()", text, style, (text, style) => native().measureText(text, style));
}

/**
 * The largest `fontSize` with which a text fits in a width without wrapping:
 * `fitText(title, { fontWeight: 800 }, { width: 1600 })`. Give the same style to the `<Text>`,
 * with this `fontSize`. `Math.min(120, fitText(…))` keeps short texts from getting too large.
 */
export function fitText(text: string | number, style: TextStyle | undefined, limits: FitTextLimits): number {
  if (typeof limits !== "object" || limits === null) {
    throw new Error(`fitText() needs a width as { width: 1600 }, got ${describe(limits)}`);
  }
  for (const key of Object.keys(limits)) {
    if (key !== "width") throw new Error(`fitText() can only fit a text in a width, not in a ${describe(key)}`);
  }
  const { width } = limits;
  if (typeof width !== "number" || !Number.isFinite(width)) {
    throw new Error(`fitText() width must be a finite number, got ${describe(width)}`);
  }
  return ask("fitText()", text, style, (text, style) => native().fitText(text, style, width));
}

/** Asks Rust about a text, on behalf of `helper`, and passes its warnings on. */
function ask<Result>(
  helper: string,
  text: unknown,
  style: unknown,
  question: (text: string, style: string) => string,
): Result {
  const warnings = frameWarnings(helper);
  if (typeof text !== "string" && typeof text !== "number") {
    throw new Error(`${helper} needs a text, got ${describe(text)}`);
  }
  const before = warnings.length;
  const values = normalizeStyle(style, helper, null);
  const answer = JSON.parse(question(String(text).toWellFormed(), JSON.stringify(values))) as Measured<Result>;
  if ("error" in answer) throw new Error(answer.error);
  warnings.push(...answer.warnings);
  if (warnings.length > before) {
    // A project can change what `stack` is.
    const stack = String(new Error().stack ?? "").toWellFormed();
    const source = JSON.parse(native().locate(stack)) as Location | null;
    if (source !== null) for (const warning of warnings.slice(before)) warning.source = source;
  }
  return answer.result;
}

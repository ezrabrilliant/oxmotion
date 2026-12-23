// Files in public/, and the fonts a project loads.
import { describe } from "./element.ts";

/** A font as Rust's FontRegistration reads it. Rust maps `stack` to a TSX location. */
type RegisteredFont = {
  family: string;
  src: string;
  weight: number | null;
  style: "normal" | "italic" | null;
  stack: string;
};

export type FontOptions = {
  /** The name to use in `fontFamily`. */
  family: string;
  /** The font file, usually `staticFile("Inter.ttf")`. */
  src: string;
  /** Overrides the weight in the file: 1 to 1000, "normal" or "bold". */
  weight?: number | string;
  /** Overrides the style in the file. */
  style?: "normal" | "italic";
};

const OPTION_KEYS = ["family", "src", "weight", "style"];

let fonts: RegisteredFont[] = [];
/** False once Rust has read the list, which is after every module has loaded. */
let open = true;

/**
 * The path of a file in the project's public/ folder: `staticFile("logo.png")` is
 * "public/logo.png".
 */
export function staticFile(path: string): string {
  if (typeof path !== "string" || path === "") {
    throw new Error(`staticFile() needs the name of a file in public/, got ${describe(path)}`);
  }
  if (/^\.{0,2}\/|^public\/|\\|:/.test(path) || path.split("/").includes("..")) {
    throw new Error(
      `staticFile(${describe(path)}): write the path relative to public/, with forward slashes, e.g. staticFile("fonts/Inter.ttf")`,
    );
  }
  return `public/${path}`;
}

/**
 * Makes a font file available to `fontFamily`. Call it at the top level of a module, so
 * the font is known before the first frame. For a variable font, leave `weight` out:
 * every weight in the file works.
 */
export function loadFont(options: FontOptions): void {
  if (!open) {
    throw new Error("loadFont() must be called at the top level of a module, not inside a component");
  }
  if (typeof options !== "object" || options === null || Array.isArray(options)) {
    throw new Error(`loadFont() needs an object with family and src, got ${describe(options)}`);
  }
  for (const key of Object.keys(options)) {
    if (!OPTION_KEYS.includes(key)) {
      throw new Error(`loadFont() doesn't support the option "${key}"; it takes family, src, weight and style`);
    }
  }
  const { family, src, weight, style } = options;
  if (typeof family !== "string" || family.trim() === "") {
    throw new Error(`loadFont() needs a family name, got ${describe(family)}`);
  }
  if (typeof src !== "string" || src === "") {
    throw new Error(`loadFont() needs src, the font file of "${family}", got ${describe(src)}`);
  }
  if (style !== undefined && style !== "normal" && style !== "italic") {
    throw new Error(`loadFont() style must be "normal" or "italic", got ${describe(style)}`);
  }
  fonts.push({
    family: family.trim(),
    src,
    weight: weight === undefined ? null : parseWeight(weight),
    style: style ?? null,
    stack: new Error().stack ?? "",
  });
}

function parseWeight(weight: unknown): number {
  let value = NaN;
  if (typeof weight === "number") value = weight;
  else if (weight === "normal") value = 400;
  else if (weight === "bold") value = 700;
  else if (typeof weight === "string" && weight.trim() !== "") value = Number(weight);
  if (!(value >= 1 && value <= 1000)) {
    throw new Error(
      `loadFont() weight must be a number from 1 to 1000, "normal" or "bold", got ${describe(weight)}. Leave it out for a variable font.`,
    );
  }
  return value;
}

/** @internal Called once by registry.ts, after every module has loaded. */
export function takeFonts(): RegisteredFont[] {
  open = false;
  return fonts;
}

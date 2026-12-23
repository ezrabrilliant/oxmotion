// What the helpers ask Rust for, so that both sides read a value the same way.

/** @internal */
export type Native = {
  /** Red, green, blue and alpha of a CSS colour, 0 to 255 each, or nothing if it isn't one. */
  parseColor(color: string): number[] | undefined;
  /** The size of a text whose style is given as JSON: a `Measured` as JSON. */
  measureText(text: string, style: string): string;
  /** The font size with which a text is at most `width` wide: a `Measured` as JSON. */
  fitText(text: string, style: string, width: number): string;
  /** Where in the project a function was called, given its JS stack: a `Location` as JSON, or null. */
  locate(stack: string): string;
  /** Whether that place is in an npm package. */
  isPackage(stack: string): boolean;
};

let functions: Native | null = null;

/** @internal Called by Rust before any other module runs. */
export function installNative(native: Native): void {
  functions = native;
}

/** @internal */
export function native(): Native {
  if (functions === null) throw new Error("oxmotion's native functions aren't installed");
  return functions;
}

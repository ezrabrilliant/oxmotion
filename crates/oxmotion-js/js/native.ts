// What the helpers ask Rust for, so that both sides read a value the same way.

/** @internal */
export type Native = {
  /** Red, green, blue and alpha of a CSS colour, 0 to 255 each, or nothing if it isn't one. */
  parseColor(color: string): number[] | undefined;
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

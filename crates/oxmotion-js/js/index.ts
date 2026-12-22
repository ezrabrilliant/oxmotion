// The "oxmotion" module: everything a video imports.
export { Composition } from "./registry.ts";
export { Sequence, useCurrentFrame, useVideoConfig } from "./expand.ts";

// Native elements. Rust lays them out and draws them.

/** A layer that covers the whole frame (like Remotion's AbsoluteFill). */
export const Fill = "Fill";
/** The one container: flexbox, background, border, radius, shadow, transform, clip. */
export const Box = "Box";
/** A paragraph of text. */
export const Text = "Text";
/** A styled run of text inside <Text>. */
export const Span = "Span";

// Animation helpers. They return the same numbers as Remotion's.
export { interpolate } from "./interpolate.ts";
export { Easing } from "./easing.ts";
export { spring, measureSpring } from "./spring.ts";

// Files and fonts.
export { loadFont, staticFile } from "./fonts.ts";

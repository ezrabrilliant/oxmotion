// oxmotion compiles each file on its own, so it can't leave out a type that is only passed on.
export { Card } from "./other.tsx";
export type { Size } from "./other.tsx";
// @ts-expect-error a type that isn't marked as one
export { Size as Dimensions } from "./other.tsx";

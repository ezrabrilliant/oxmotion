// Math.random() is replaced by a generator seeded from the frame number, so every
// worker and every render produces the same values for the same frame.

/** mulberry32: a small, fast, deterministic generator returning numbers in [0, 1). */
function generator(seed: number): () => number {
  let state = (Math.imul(seed >>> 0, 0x9e3779b1) ^ 0x85ebca6b) >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// Module code that runs before the first frame gets a deterministic generator too.
let next = generator(0);
let onUse: (() => void) | null = null;

/** Always the same function, because packages such as d3-random keep it when they load. */
function random(): number {
  if (onUse !== null) {
    const callback = onUse;
    onUse = null;
    callback();
  }
  return next();
}
Math.random = random;

/** @internal Seeds Math.random for `frame`. `onFirstUse` runs the first time this frame calls it. */
export function installRandom(frame: number, onFirstUse: () => void): void {
  next = generator(frame);
  onUse = onFirstUse;
  Math.random = random;
}

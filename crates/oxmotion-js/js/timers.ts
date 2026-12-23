// A frame is drawn at once, so there is no later in which a timer could end. Packages that
// start one while they are set up, such as d3-force and GSAP, work without it.
import { native } from "./native.ts";

function timer(name: string): () => number {
  return () => {
    // A project can change what `stack` is.
    if (!native().isPackage(String(new Error().stack ?? "").toWellFormed())) {
      throw new Error(
        `${name}() can't work in oxmotion: each frame is drawn at once, so nothing can happen later. Use useCurrentFrame() for the time`,
      );
    }
    return 1;
  };
}

const timers = {
  setTimeout: timer("setTimeout"),
  setInterval: timer("setInterval"),
  clearTimeout: () => {},
  clearInterval: () => {},
};
for (const [name, value] of Object.entries(timers)) {
  Object.defineProperty(globalThis, name, { value, writable: true, configurable: true });
}

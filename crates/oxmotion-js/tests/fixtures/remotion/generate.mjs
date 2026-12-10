// Records reference values from Remotion's interpolate(), spring(), measureSpring() and
// Easing, so oxmotion's own implementations can be checked against them in
// tests/helpers.rs. oxmotion never copies Remotion's source; it compares outputs.
//
// Usage (from this folder):  npm install && node generate.mjs > helpers.json
import { createRequire } from "node:module";
import { Easing, interpolate, measureSpring, spring } from "remotion";
import { parseEasing } from "./easing-spec.js";

const { version } = createRequire(import.meta.url)("remotion/package.json");

const easing = (spec) => parseEasing(Easing, spec);

const configs = [
  {},
  { damping: 200 },
  { damping: 5 },
  { damping: 12 },
  { stiffness: 50 },
  { mass: 0.5, damping: 15, stiffness: 50 },
  { mass: 2, damping: 20, stiffness: 400 },
  { overshootClamping: true },
];
const variants = [
  {},
  { from: 10, to: -5 },
  { durationInFrames: 40 },
  { durationInFrames: 20, durationRestThreshold: 0.001 },
  { reverse: true },
  { reverse: true, durationInFrames: 30, delay: 7 },
  { delay: 4 },
];

// Slow, lightly damped springs swing through the threshold many times before they stay
// inside it, and at high frame rates some swings stay inside for many frames. They test
// measureSpring's settle rule, which spring() uses for durationInFrames and reverse.
const lightConfigs = [
  { mass: 3, stiffness: 20, damping: 4 },
  { damping: 3 },
  { mass: 5, stiffness: 50, damping: 2 },
  { mass: 4, stiffness: 35, damping: 5 },
  { mass: 3, stiffness: 20, damping: 4, overshootClamping: true },
];

// Low frame rates (below about 15.6 fps) behave differently, so they are covered too.
const springCases = [];
for (const fps of [1, 5, 10, 12, 15, 16, 30, 60])
  for (const config of configs)
    for (const frame of [-3, 0, 1, 2.5, 3, 8, 10.25, 21, 34, 55, 89])
      for (const variant of variants) {
        const args = { frame, fps, config, ...variant };
        springCases.push({ args, value: spring(args) });
      }
for (const fps of [1, 5, 10, 12, 15, 16, 30, 50, 60, 120, 240])
  for (const config of lightConfigs)
    for (const frame of [-3, 0, 1, 1.5, 2.5, 3, 8, 10.25, 21, 34, 55, 89, 144, 233])
      for (const variant of [...variants, { durationInFrames: 13 }]) {
        const args = { frame, fps, config, ...variant };
        springCases.push({ args, value: spring(args) });
      }

const measureCases = [];
for (const fps of [1, 5, 10, 12, 15, 16, 24, 30, 50, 60, 120, 240])
  for (const config of [...configs, ...lightConfigs])
    for (const threshold of [undefined, 0.001, 0.01]) {
      const args = { fps, config, threshold };
      measureCases.push({ args, value: measureSpring(args) });
    }

const easingNames = [
  "linear", "ease", "quad", "cubic", "poly(4)", "sin", "circle", "exp", "elastic(1)", "elastic(2.5)",
  "back(1.70158)", "bounce", "bezier(0.25,0.1,0.25,1)", "bezier(0.68,-0.55,0.27,1.55)",
  "out(cubic)", "inOut(quad)", "inOut(bezier(0.33,1,0.68,1))", "out(bounce)",
];
const easingCases = [];
for (const name of easingNames)
  for (const t of [-0.5, ...Array.from({ length: 21 }, (_, i) => i / 20), 1.5])
    easingCases.push({ name, t, value: easing(name)(t) });

const ranges = [
  [[0, 20], [0, 1]],
  [[0, 10, 30], [0, 100, 50]],
  [[-5, 5], [1, 1]],
  [[10, 20, 40, 41], [3, -7, 2, 9]],
];
const extrapolations = [
  ["extend", "extend"],
  ["clamp", "clamp"],
  ["identity", "identity"],
  ["clamp", "extend"],
  ["extend", "identity"],
];
const interpolateCases = [];
for (const [inputRange, outputRange] of ranges)
  for (const [extrapolateLeft, extrapolateRight] of extrapolations)
    for (const easingName of [null, "ease", "bounce"])
      for (let input = -20; input <= 60; input += 5) {
        const options = { extrapolateLeft, extrapolateRight };
        const value = interpolate(input, inputRange, outputRange, { ...options, easing: easing(easingName) });
        interpolateCases.push({ input, inputRange, outputRange, options, easing: easingName, value });
      }

// One case per line keeps diffs readable when the fixture is regenerated.
const group = (cases) => "[\n" + cases.map((c) => "  " + JSON.stringify(c)).join(",\n") + "\n]";
process.stdout.write(
  `{\n"remotion": ${JSON.stringify(version)},\n` +
    `"spring": ${group(springCases)},\n` +
    `"measureSpring": ${group(measureCases)},\n` +
    `"easing": ${group(easingCases)},\n` +
    `"interpolate": ${group(interpolateCases)}\n}\n`,
);

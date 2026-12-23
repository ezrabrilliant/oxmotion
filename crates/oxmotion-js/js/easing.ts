/** Turns progress from 0 to 1 into another curve. */
export type EasingFn = (t: number) => number;

const clamp01 = (t: number) => (t < 0 ? 0 : t > 1 ? 1 : t);

// Cubic bezier easing. The solver follows gre/bezier-easing (MIT, see
// THIRD-PARTY-LICENSES.txt): an 11-entry Float32Array sample table, then Newton-Raphson or
// binary subdivision.
// Inputs outside [0, 1] clamp to 0 and 1.
function bezier(x1: number, y1: number, x2: number, y2: number): EasingFn {
  if (!(x1 >= 0 && x1 <= 1 && x2 >= 0 && x2 <= 1)) {
    throw new Error(`Easing.bezier: x1 and x2 must be in [0, 1], got ${x1} and ${x2}`);
  }
  if (x1 === y1 && x2 === y2) return (t) => t;
  const a = (p1: number, p2: number) => 1 - 3 * p2 + 3 * p1;
  const b = (p1: number, p2: number) => 3 * p2 - 6 * p1;
  const c = (p1: number) => 3 * p1;
  const calc = (t: number, p1: number, p2: number) => ((a(p1, p2) * t + b(p1, p2)) * t + c(p1)) * t;
  const slope = (t: number, p1: number, p2: number) => 3 * a(p1, p2) * t * t + 2 * b(p1, p2) * t + c(p1);
  const SIZE = 11;
  const STEP = 1 / (SIZE - 1);
  const samples = new Float32Array(SIZE);
  for (let i = 0; i < SIZE; i++) samples[i] = calc(i * STEP, x1, x2);
  const tForX = (x: number): number => {
    let start = 0;
    let cur = 1;
    for (; cur !== SIZE - 1 && samples[cur] <= x; ++cur) start += STEP;
    --cur;
    const dist = (x - samples[cur]) / (samples[cur + 1] - samples[cur]);
    let t = start + dist * STEP;
    const initialSlope = slope(t, x1, x2);
    if (initialSlope >= 0.001) {
      for (let i = 0; i < 4; i++) {
        const s = slope(t, x1, x2);
        if (s === 0) return t;
        t -= (calc(t, x1, x2) - x) / s;
      }
      return t;
    }
    if (initialSlope === 0) return t;
    let lo = start;
    let hi = start + STEP;
    let curT = 0;
    let curX = 0;
    let i = 0;
    do {
      curT = lo + (hi - lo) / 2;
      curX = calc(curT, x1, x2) - x;
      if (curX > 0) hi = curT;
      else lo = curT;
    } while (Math.abs(curX) > 1e-7 && ++i < 10);
    return curT;
  };
  return (x) => (x <= 0 ? 0 : x >= 1 ? 1 : calc(tForX(x), y1, y2));
}

// Curve formulas follow React Native's Easing module (MIT, see THIRD-PARTY-LICENSES.txt).
// `circle` and `bounce` clamp their input to [0, 1]; the other curves extrapolate.
/** Curves for `interpolate`. They start slowly; `Easing.out` makes them end slowly instead. */
export const Easing: {
  /** The same speed all the way. */
  linear: EasingFn;
  /** Starts gently: CSS `ease-in`. */
  ease: EasingFn;
  /** `t` squared: starts slowly. */
  quad: EasingFn;
  /** `t` to the power of 3: starts slower than `quad`. */
  cubic: EasingFn;
  /** `t` to the power of `n`. The larger `n` is, the slower it starts. */
  poly: (n: number) => EasingFn;
  /** A part of a sine wave: starts a bit slowly. */
  sin: EasingFn;
  /** A quarter of a circle: starts slowly and ends very fast. */
  circle: EasingFn;
  /** Doubles its speed again and again: hardly moves at first. */
  exp: EasingFn;
  /** Swings around the start like a rubber band; 1 by default. */
  elastic: (bounciness?: number) => EasingFn;
  /** Goes back a little before it moves on; 1.70158 by default. */
  back: (s?: number) => EasingFn;
  /** Bounces like a ball. `Easing.out(Easing.bounce)` lands and bounces at the end. */
  bounce: EasingFn;
  /** A curve like CSS `cubic-bezier()`. */
  bezier: (x1: number, y1: number, x2: number, y2: number) => EasingFn;
  /** Runs a curve forwards. */
  in: (easing: EasingFn) => EasingFn;
  /** Runs a curve backwards. */
  out: (easing: EasingFn) => EasingFn;
  /** Runs a curve forwards for the first half and backwards for the second. */
  inOut: (easing: EasingFn) => EasingFn;
} = {
  linear: (t: number) => t,
  ease: bezier(0.42, 0, 1, 1),
  quad: (t: number) => t * t,
  cubic: (t: number) => t * t * t,
  poly: (n: number): EasingFn => (t) => Math.pow(t, n),
  sin: (t: number) => 1 - Math.cos((t * Math.PI) / 2),
  circle: (t: number) => {
    const u = clamp01(t);
    return 1 - Math.sqrt(1 - u * u);
  },
  exp: (t: number) => Math.pow(2, 10 * (t - 1)),
  elastic: (bounciness = 1): EasingFn => {
    const p = bounciness * Math.PI;
    return (t) => 1 - Math.pow(Math.cos((t * Math.PI) / 2), 3) * Math.cos(t * p);
  },
  back: (s = 1.70158): EasingFn => (t) => t * t * ((s + 1) * t - s),
  bounce: (t: number): number => {
    const u = clamp01(t);
    if (u < 1 / 2.75) return 7.5625 * u * u;
    if (u < 2 / 2.75) {
      const v = u - 1.5 / 2.75;
      return 7.5625 * v * v + 0.75;
    }
    if (u < 2.5 / 2.75) {
      const v = u - 2.25 / 2.75;
      return 7.5625 * v * v + 0.9375;
    }
    const v = u - 2.625 / 2.75;
    return 7.5625 * v * v + 0.984375;
  },
  bezier,
  in: (e: EasingFn): EasingFn => e,
  out: (e: EasingFn): EasingFn => (t) => 1 - e(1 - t),
  inOut: (e: EasingFn): EasingFn => (t) => (t < 0.5 ? e(t * 2) / 2 : 1 - e((1 - t) * 2) / 2),
};

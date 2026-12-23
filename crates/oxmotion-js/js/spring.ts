// spring() and measureSpring(): a damped spring solved in closed form. The results
// match Remotion's functions of the same name (see tests/fixtures/remotion).

export type SpringConfig = {
  /** How heavy the thing at the spring is. More is slower [default: 1]. */
  mass: number;
  /** What brakes the spring. With more, it swings less [default: 10]. */
  damping: number;
  /** How strongly the spring pulls. More is faster [default: 100]. */
  stiffness: number;
  /** Stops the spring at its target, instead of swinging past it [default: false]. */
  overshootClamping: boolean;
};

const DEFAULT_CONFIG: SpringConfig = { mass: 1, damping: 10, stiffness: 100, overshootClamping: false };

/** The most spring time one frame can advance, in seconds. */
const MAX_FRAME_STEP = 0.064;

/**
 * The spring time at `frame`. Each whole frame advances the spring by 1/fps seconds,
 * but by no more than 64 ms, so below 15.625 fps a spring runs slower than the clock;
 * the fraction of a frame advances by its share of 1/fps, also at most 64 ms. This is
 * what Remotion's outputs show (tests/fixtures/remotion records fps 1 to 60), and it
 * matches React Native's spring (MIT), which advances at most 64 ms per update.
 */
function seconds(frame: number, fps: number): number {
  const whole = Math.floor(frame);
  return whole * Math.min(1 / fps, MAX_FRAME_STEP) + Math.min((frame - whole) / fps, MAX_FRAME_STEP);
}

/**
 * Position of a spring released at rest from 0 and pulled towards 1, after `t` seconds:
 * the solution of m·x'' + d·x' + k·(x − 1) = 0 with x(0) = 0 and x'(0) = 0.
 * Springs with a damping ratio of 1 or more all follow the critically damped curve.
 */
function progress(t: number, c: SpringConfig): number {
  if (t <= 0) return 0;
  const w0 = Math.sqrt(c.stiffness / c.mass);
  const zeta = c.damping / (2 * Math.sqrt(c.stiffness * c.mass));
  if (zeta < 1) {
    const wd = w0 * Math.sqrt(1 - zeta * zeta);
    return 1 - Math.exp(-zeta * w0 * t) * (Math.cos(wd * t) + ((zeta * w0) / wd) * Math.sin(wd * t));
  }
  return 1 - Math.exp(-w0 * t) * (1 + w0 * t);
}

export type MeasureSpringOptions = {
  /** Usually from `useVideoConfig()`. */
  fps: number;
  /** The kind of spring, as for `spring()`. */
  config?: Partial<SpringConfig>;
  /** How close to the end counts as rest [default: 0.005]. */
  threshold?: number;
};

/** Frames a spring must stay within the threshold, after it first gets there, to settle. */
const SETTLE_FRAMES = 20;
/** Where measureSpring gives up on a spring that never settles. */
const MAX_FRAMES = 100_000;

/** How many frames a spring needs to come to rest. */
export function measureSpring({ fps, config, threshold = 0.005 }: MeasureSpringOptions): number {
  if (!(fps > 0)) throw new Error(`measureSpring: fps must be a positive number, got ${fps}`);
  return settleFrames(fps, { ...DEFAULT_CONFIG, ...config }, threshold, "measureSpring: threshold");
}

/**
 * measureSpring's frame count.
 *
 * From the first frame within the threshold, the next 20 frames must stay within it
 * too. A frame outside it restarts the count from the frame after it, which then needs
 * only 19 more frames. So a slow, lightly damped spring counts as settled once one of
 * its swings stays close to the target for about 20 frames, even if a later swing leaves
 * the threshold again. This is the rule Remotion's outputs follow, 20/19 asymmetry
 * included (tests/fixtures/remotion), and like Remotion it ignores overshootClamping.
 *
 * A threshold below 0 is an error (`option` names it), and one of 0 gives Infinity, as a
 * spring never reaches its target exactly; Remotion's outputs do the same.
 */
function settleFrames(fps: number, c: SpringConfig, threshold: number, option: string): number {
  if (threshold < 0) throw new Error(`${option} must be 0 or more, got ${threshold}`);
  if (threshold === 0) return Infinity;
  const inside = (frame: number) => Math.abs(progress(seconds(frame, fps), c) - 1) < threshold;
  let frame = 0;
  while (!inside(frame) && frame < MAX_FRAMES) frame++;
  let settled = frame;
  let needed = SETTLE_FRAMES;
  while (needed > 0 && frame < MAX_FRAMES) {
    frame++;
    if (inside(frame)) {
      needed--;
    } else {
      settled = frame + 1;
      needed = SETTLE_FRAMES - 1;
    }
  }
  return settled;
}

export type SpringOptions = {
  /** Usually `useCurrentFrame()`. */
  frame: number;
  /** Usually from `useVideoConfig()`. */
  fps: number;
  /** The kind of spring: `damping`, `stiffness`, `mass` and `overshootClamping`. */
  config?: Partial<SpringConfig>;
  /** The value at the start [default: 0]. */
  from?: number;
  /** The value at rest [default: 1]. */
  to?: number;
  /** Runs the spring backwards, from `to` to `from` [default: false]. */
  reverse?: boolean;
  /** Frames to wait before the spring starts [default: 0]. */
  delay?: number;
  /** Stretches the spring so that it comes to rest after this many frames. */
  durationInFrames?: number;
  /** How close to the end counts as rest for `durationInFrames` and `reverse` [default: 0.005]. */
  durationRestThreshold?: number;
};

/** A number that moves from `from` to `to` like a spring, 0 to 1 by default. */
export function spring({
  frame,
  fps,
  config,
  from = 0,
  to = 1,
  reverse = false,
  delay = 0,
  durationInFrames,
  durationRestThreshold,
}: SpringOptions): number {
  if (typeof frame !== "number") throw new Error(`spring: frame must be a number, got ${typeof frame}`);
  if (!(fps > 0)) throw new Error(`spring: fps must be a positive number, got ${fps}`);
  const c = { ...DEFAULT_CONFIG, ...config };
  // The curve is stretched, then reversed, then delayed, so the frame number is
  // mapped back through those steps in the opposite order.
  let f = frame - delay;
  const natural =
    durationInFrames !== undefined || reverse
      ? settleFrames(fps, c, durationRestThreshold ?? 0.005, "spring: durationRestThreshold")
      : 0;
  if (reverse) f = (durationInFrames ?? natural) - f;
  // A stretched spring that is past its duration rests exactly on `to`, and one at or
  // before its start rests on `from`, even when it never settles (natural = Infinity).
  if (durationInFrames !== undefined && f > durationInFrames) return to;
  if (durationInFrames !== undefined && f > 0) f = (f * natural) / durationInFrames;
  if (f === Infinity) {
    // Remotion never returns here.
    throw new Error(
      "spring: a durationRestThreshold of 0 never lets the spring settle, so it can't be used with durationInFrames or reverse",
    );
  }
  const value = from + (to - from) * progress(seconds(f, fps), c);
  if (!c.overshootClamping) return value;
  return to >= from ? Math.min(value, to) : Math.max(value, to);
}

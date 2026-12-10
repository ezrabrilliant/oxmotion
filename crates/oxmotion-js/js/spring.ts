// spring() and measureSpring(): a damped spring solved in closed form. The results
// match Remotion's functions of the same name (see tests/fixtures/remotion).

export type SpringConfig = { mass: number; damping: number; stiffness: number; overshootClamping: boolean };

const DEFAULT_CONFIG: SpringConfig = { mass: 1, damping: 10, stiffness: 100, overshootClamping: false };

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

export type MeasureSpringOptions = { fps: number; config?: Partial<SpringConfig>; threshold?: number };

/** How many frames the spring needs until it stays within `threshold` of its target. */
export function measureSpring({ fps, config, threshold = 0.005 }: MeasureSpringOptions): number {
  if (!(fps > 0)) throw new Error(`measureSpring: fps must be a positive number, got ${fps}`);
  const c = { ...DEFAULT_CONFIG, ...config };
  const w0 = Math.sqrt(c.stiffness / c.mass);
  const zeta = c.damping / (2 * Math.sqrt(c.stiffness * c.mass));
  let lastOutside = 0;
  for (let frame = 0; frame <= 100_000; frame++) {
    const t = frame / fps;
    const offset = Math.abs(progress(t, c) - 1);
    if (offset > threshold) lastOutside = frame;
    // The largest offset the spring can still reach from this frame on.
    const reach = zeta < 1 ? Math.exp(-zeta * w0 * t) / Math.sqrt(1 - zeta * zeta) : offset;
    if (reach < threshold && frame > lastOutside) break;
  }
  return lastOutside + 1;
}

export type SpringOptions = {
  frame: number;
  fps: number;
  config?: Partial<SpringConfig>;
  from?: number;
  to?: number;
  reverse?: boolean;
  delay?: number;
  durationInFrames?: number;
  durationRestThreshold?: number;
};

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
      ? measureSpring({ fps, config: c, threshold: durationRestThreshold })
      : 0;
  if (reverse) f = (durationInFrames ?? natural) - f;
  // A stretched spring that is past its duration rests exactly on `to`.
  if (durationInFrames !== undefined && f > durationInFrames) return to;
  if (durationInFrames !== undefined) f = (f * natural) / durationInFrames;
  const value = from + (to - from) * progress(f / fps, c);
  if (!c.overshootClamping) return value;
  return to >= from ? Math.min(value, to) : Math.max(value, to);
}

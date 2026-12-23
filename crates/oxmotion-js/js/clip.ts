// What <Audio> and <Video> have in common: which part of its file each frame plays.
import { at, describe, type Location, type OxElement } from "./element.ts";

export type ClipProps = {
  /**
   * How loud it is, from 0 to 1, which is as loud as the file [default: 1]. A function gets the
   * frame number that `useCurrentFrame()` returns here, and is called in every frame:
   * `volume={(f) => interpolate(f, [0, 30], [0, 1])}`.
   */
  volume?: number | ((frame: number) => number);
  /** How many frames to leave out at the start of the file [default: 0]. */
  trimBefore?: number;
  /** At which frame of the file to stop. With `trimBefore={30} trimAfter={90}`, 60 frames play. */
  trimAfter?: number;
  /**
   * How fast it plays, from 0.0625 to 16. It sounds as high as before. The speed can't change
   * while it plays [default: 1].
   */
  playbackRate?: number;
  /**
   * Whether its sound is left out. A video that plays nothing else has no sound at all then,
   * while `volume={0}` gives it a silent one.
   */
  muted?: boolean;
  /** Whether it starts again after its end. */
  loop?: boolean;
};

/** An object with every prop, so that none can be forgotten. */
const PROPS: Record<keyof ClipProps, true> = {
  volume: true,
  trimBefore: true,
  trimAfter: true,
  playbackRate: true,
  muted: true,
  loop: true,
};

/** @internal */
export const CLIP_PROPS: readonly string[] = ["src", ...Object.keys(PROPS)];

/** @internal What of a file an element plays in one frame. All times are seconds of the file. */
export type Clip = {
  src: string;
  start: number;
  end?: number;
  elapsed: number;
  rate: number;
  isLoop: boolean;
};

/** @internal What a frame plays, as Rust's Sound reads it. */
export type Sound = Clip & { volume: number; isOfVideo: boolean; source?: Location };

/** The slowest and the fastest that browsers play, too. */
const RATES = [0.0625, 16];

/**
 * What `element`, an <Audio> or <Video>, shows and plays in its frame number `frame`. There is
 * no sound if it is muted or over. `hint` is called if its volume is too high.
 * @internal
 */
export function clipOf(
  element: OxElement,
  kind: "Audio" | "Video",
  frame: number,
  fps: number,
  hint: (message: string) => void,
): { clip: Clip; sound: Sound | null } {
  const props = element.props as Partial<Record<keyof ClipProps | "src", unknown>>;
  const fail = (name: keyof ClipProps | "src", expected: string): never => {
    throw new Error(`<${kind}> ${name} must be ${expected}, got ${describe(props[name])}${at(element.source)}`);
  };
  const number = (name: keyof ClipProps, initial: number): number => {
    const value = props[name] ?? initial;
    return typeof value === "number" && Number.isFinite(value) && value >= 0
      ? value
      : fail(name, "a number that isn't negative");
  };
  const { src } = props;
  if (typeof src !== "string" || src === "") return fail("src", "the name of a file");
  const before = number("trimBefore", 0);
  const after = props.trimAfter == null ? Infinity : number("trimAfter", 0);
  if (after <= before) return fail("trimAfter", `more than trimBefore, which is ${before}`);
  const rate = number("playbackRate", 1);
  if (rate < RATES[0] || rate > RATES[1]) return fail("playbackRate", `from ${RATES[0]} to ${RATES[1]}`);

  const { volume = 1 } = props;
  const value: unknown = typeof volume === "function" ? volume(frame) : volume;
  if (typeof value !== "number" || Number.isNaN(value)) {
    const what = typeof volume === "function" ? "volume must return" : "volume must be";
    throw new Error(`<${kind}> ${what} a number, got ${describe(value)}${at(element.source)}`);
  }
  if (value > 1) hint(`<${kind}> volume is ${value}, but it can't be louder than its file, so that counts as 1`);

  const clip: Clip = {
    src: src.toWellFormed(),
    start: before / fps,
    ...(after === Infinity ? {} : { end: after / fps }),
    elapsed: (frame * rate) / fps,
    rate,
    isLoop: Boolean(props.loop),
  };
  const isOver = !props.loop && frame * rate >= after - before;
  if (props.muted || isOver) return { clip, sound: null };
  return { clip, sound: { ...clip, volume: Math.min(Math.max(value, 0), 1), isOfVideo: kind === "Video" } };
}

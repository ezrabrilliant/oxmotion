// <Audio> and what it plays in each frame. It draws nothing: Rust joins the sounds of all frames
// and mixes them.
import { at, describe, type Location, type OxElement } from "./element.ts";

export type AudioProps = {
  /** A file with a sound, such as an MP3, WAV, M4A or MP4: `staticFile("music.mp3")`. */
  src: string;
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
   * Whether it is left out. A video that plays nothing else has no sound at all then, while
   * `volume={0}` gives it a silent one.
   */
  muted?: boolean;
  /** Whether it starts again after its end. */
  loop?: boolean;
};

/**
 * Plays a sound while it is there. It starts with its `<Sequence>`: put it into one to start it
 * later.
 */
export function Audio(_props: AudioProps): OxElement {
  throw new Error("<Audio> can only be used as an element");
}

/** @internal An object with every prop, so that none can be forgotten. */
const PROPS: Record<keyof AudioProps, true> = {
  src: true,
  volume: true,
  trimBefore: true,
  trimAfter: true,
  playbackRate: true,
  muted: true,
  loop: true,
};

/** @internal */
export const AUDIO_PROPS: readonly string[] = Object.keys(PROPS);

/** @internal What an <Audio> plays in one frame, as Rust's Sound reads it. */
export type Sound = {
  src: string;
  start: number;
  end?: number;
  elapsed: number;
  rate: number;
  isLoop: boolean;
  volume: number;
  source?: Location;
};

/** The slowest and the fastest that browsers play, too. */
const RATES = [0.0625, 16];

/**
 * What `element`, an <Audio>, plays in its frame number `frame`, or nothing. `hint` is called if
 * its volume is too high.
 * @internal
 */
export function soundOf(element: OxElement, frame: number, fps: number, hint: (message: string) => void): Sound | null {
  const props = element.props as Partial<Record<keyof AudioProps, unknown>>;
  const fail = (name: string, expected: string): never => {
    const found = describe(props[name as keyof AudioProps]);
    throw new Error(`<Audio> ${name} must be ${expected}, got ${found}${at(element.source)}`);
  };
  const number = (name: keyof AudioProps, initial: number): number => {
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
    throw new Error(`<Audio> ${what} a number, got ${describe(value)}${at(element.source)}`);
  }
  if (value > 1) hint(`<Audio> volume is ${value}, but it can't be louder than its file, so that counts as 1`);

  const elapsed = (frame * rate) / fps;
  const isOver = !props.loop && frame * rate >= after - before;
  if (props.muted || isOver) return null;
  return {
    src: src.toWellFormed(),
    start: before / fps,
    ...(after === Infinity ? {} : { end: after / fps }),
    elapsed,
    rate,
    isLoop: Boolean(props.loop),
    volume: Math.min(Math.max(value, 0), 1),
  };
}

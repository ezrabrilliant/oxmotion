// The elements that decide when their children are shown, and what frame number they see.
// Calling them does nothing: the expand pass knows them and moves the frame number.
import type { Node } from "./element.ts";

const onlyAsElement = (name: string): null => {
  throw new Error(`<${name}> must be used as a JSX element, not called as a function`);
};

export type SequenceProps = {
  /** The first frame that shows the children [default: 0]. */
  from?: number;
  /** How many frames show the children [default: all that follow]. */
  durationInFrames?: number;
  /** A label for the sequence. oxmotion accepts it and doesn't use it yet. */
  name?: string;
  children?: Node;
};

/**
 * Shows its children from frame `from` for `durationInFrames` frames, and shifts their
 * frame numbers so they start at 0. It adds no element of its own to the layout.
 */
export function Sequence(_props: SequenceProps): null {
  return onlyAsElement("Sequence");
}

export type LoopProps = {
  /** How many frames one round takes. */
  durationInFrames: number;
  /** How many rounds there are; after them, the children are gone. 1.5 ends in the middle of the second one [default: no end]. */
  times?: number;
  /** A label for the loop. oxmotion accepts it and doesn't use it yet. */
  name?: string;
  children?: Node;
};

/**
 * Shows its children again and again: their frame number starts at 0 every
 * `durationInFrames` frames.
 */
export function Loop(_props: LoopProps): null {
  return onlyAsElement("Loop");
}

export type SeriesProps = {
  /** Only `<Series.Sequence>`. */
  children?: Node;
};
export type SeriesSequenceProps = {
  /** How many frames show the children. Only the last one of a series can go without: it stays to the end. */
  durationInFrames?: number;
  /** Moves this part and all that follow, in frames. A negative number overlaps it with the one before [default: 0]. */
  offset?: number;
  /** A label for the sequence. oxmotion accepts it and doesn't use it yet. */
  name?: string;
  children?: Node;
};

/** @internal One part of a series. The name is the one that messages show. */
export const SeriesSequence: (props: SeriesSequenceProps) => null = {
  "Series.Sequence": (_props: SeriesSequenceProps): null => onlyAsElement("Series.Sequence"),
}["Series.Sequence"];

/**
 * Shows one `<Series.Sequence>` after the other. Each starts when the one before it is over,
 * so nobody has to add up frame numbers.
 */
export const Series: ((props: SeriesProps) => null) & { Sequence: (props: SeriesSequenceProps) => null } = Object.assign(
  function Series(_props: SeriesProps): null {
    return onlyAsElement("Series");
  },
  { Sequence: SeriesSequence },
);

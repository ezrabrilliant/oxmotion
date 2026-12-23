// <Audio> draws nothing: Rust joins the sounds of all frames and mixes them.
import type { ClipProps } from "./clip.ts";
import type { OxElement } from "./element.ts";

export type AudioProps = ClipProps & {
  /** A file with a sound, such as an MP3, WAV, M4A or MP4: `staticFile("music.mp3")`. */
  src: string;
};

/**
 * Plays a sound while it is there. It starts with its `<Sequence>`: put it into one to start it
 * later.
 */
export function Audio(_props: AudioProps): OxElement {
  throw new Error("<Audio> can only be used as an element");
}

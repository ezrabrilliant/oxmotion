// The expand pass: turns the composition's element tree for one frame into the flat
// node list Rust lays out. Components run here, lazily, so <Sequence> can shift the
// frame number before its children call useCurrentFrame().
import {
  at,
  createElement,
  describe,
  Fragment,
  isElement,
  location,
  NATIVE_ELEMENTS,
  unknownProps,
  warning,
  type Location,
  type Node,
  type OxElement,
  type Source,
  type Warning,
} from "./element.ts";
import { Composition, getComposition, type Registered } from "./registry.ts";
import { installRandom } from "./random.ts";

type FlatNode = {
  kind: string;
  parent: number | null;
  style?: Record<string, string | number>;
  text?: string;
  source?: Location;
};
type ParentKind = "root" | "Fill" | "Box" | "Text" | "Span";

type FrameState = {
  frames: number[];
  composition: Registered;
  nodes: FlatNode[];
  warnings: Warning[];
  path: string[];
};

let current: FrameState | null = null;

/**
 * The innermost component or <Sequence> an error passed through: its path and where
 * its element was written. Kept here rather than on the error, because strings and
 * frozen errors can't carry extra properties.
 */
type FailureSite = { error: unknown; path: string[]; source: Source | null };
let failure: FailureSite | null = null;

function state(hook: string): FrameState {
  if (current === null) {
    throw new Error(`${hook} can only be called inside a component while a frame renders`);
  }
  return current;
}

/** The frame number, relative to the enclosing <Sequence>. */
export function useCurrentFrame(): number {
  const s = state("useCurrentFrame()");
  return s.frames[s.frames.length - 1];
}

export type VideoConfig = { id: string; width: number; height: number; fps: number; durationInFrames: number };

/** The composition's settings. */
export function useVideoConfig(): VideoConfig {
  const { id, width, height, fps, durationInFrames } = state("useVideoConfig()").composition;
  return { id, width, height, fps, durationInFrames };
}

export type SequenceProps = {
  /** The first frame that shows the children [default: 0]. */
  from?: number;
  /** How many frames show the children [default: all that follow]. */
  durationInFrames?: number;
  /** A label for the sequence. oxmotion accepts it and doesn't use it yet. */
  name?: string;
  children?: Node;
};
const SEQUENCE_PROPS = ["from", "durationInFrames", "name", "children"];
const NATIVE_PROPS = ["style", "children"];

/**
 * Shows its children from frame `from` for `durationInFrames` frames, and shifts their
 * frame numbers so they start at 0. It adds no element of its own to the layout.
 */
export function Sequence(_props: SequenceProps): null {
  throw new Error("<Sequence> must be used as a JSX element, not called as a function");
}

/** @internal Called by Rust for every frame. Returns { nodes, warnings } as JSON. */
export function renderFrame(compositionIndex: number, frame: number): string {
  const composition = getComposition(compositionIndex);
  const s: FrameState = { frames: [frame], composition, nodes: [], warnings: [], path: [] };
  current = s;
  failure = null;
  installRandom(frame, () =>
    s.warnings.push({
      message: "Math.random() is seeded from the frame number, so it returns the same values for the same frame on every render",
      hint: true,
    }),
  );
  try {
    // The root element stands where the <Composition> was written.
    const root = createElement(composition.component, composition.props, null, composition.source);
    expand(root, null, "root", null);
    return JSON.stringify({ nodes: s.nodes, warnings: s.warnings });
  } finally {
    current = null;
  }
}

/**
 * Called by Rust after renderFrame threw `error`. Returns, as JSON, the component path
 * and the location of the innermost component the error passed through, or an empty
 * path when it passed through none.
 * @internal
 */
export function failureSite(error: unknown): string {
  const site = failure !== null && Object.is(failure.error, error) ? failure : null;
  return JSON.stringify({
    path: site?.path ?? [],
    source: site?.source ? location(site.source) : null,
  });
}

function expand(node: unknown, parent: number | null, parentKind: ParentKind, owner: Source | null): void {
  if (node === null || node === undefined || typeof node === "boolean") return;
  if (Array.isArray(node)) {
    for (const child of node) expand(child, parent, parentKind, owner);
    return;
  }
  if (typeof node === "string" || typeof node === "number") {
    emitText(String(node), parent, parentKind, owner);
    return;
  }
  if (!isElement(node)) {
    throw new Error(
      `Can't render ${describe(node)}${at(owner)}. Components must return elements, strings, numbers, arrays or null.`,
    );
  }
  const { type, props, source } = node;
  if (type === Fragment) {
    expand(props.children, parent, parentKind, source ?? owner);
  } else if (type === Sequence) {
    expandSequence(node, parent, parentKind);
  } else if (type === Composition) {
    throw new Error(`<Composition> can only be used in the default export of the entry file${at(source)}`);
  } else if (typeof type === "function") {
    expandComponent(node, parent, parentKind);
  } else if (typeof type === "string" && NATIVE_ELEMENTS.includes(type)) {
    emitNative(node, parent, parentKind);
  } else {
    throw new Error(
      `${describe(node)} isn't an oxmotion element${at(source)}. Use <Box> for containers and <Text> for text.`,
    );
  }
}

/** Records where an error was first seen: the innermost component it passed through. */
function annotate(error: unknown, element: OxElement): void {
  if (failure !== null && Object.is(failure.error, error)) return;
  failure = { error, path: (current as FrameState).path.slice(), source: element.source };
}

function expandComponent(element: OxElement, parent: number | null, parentKind: ParentKind): void {
  const s = current as FrameState;
  const type = element.type as (props: Record<string, unknown>) => unknown;
  s.path.push(`<${type.name || "Anonymous"}>`);
  try {
    expand(type(element.props), parent, parentKind, element.source);
  } catch (error) {
    annotate(error, element);
    throw error;
  } finally {
    s.path.pop();
  }
}

function expandSequence(element: OxElement, parent: number | null, parentKind: ParentKind): void {
  const s = current as FrameState;
  const props = element.props as SequenceProps;
  // Before the visibility check, so a typo is reported on every frame.
  s.warnings.push(...unknownProps("<Sequence>", props, SEQUENCE_PROPS, element.source));
  const from = props.from ?? 0;
  const duration = props.durationInFrames ?? Infinity;
  if (typeof from !== "number" || !Number.isFinite(from)) {
    throw new Error(`<Sequence> from must be a finite number, got ${describe(from)}${at(element.source)}`);
  }
  if (typeof duration !== "number" || !(duration > 0)) {
    throw new Error(`<Sequence> durationInFrames must be a positive number, got ${describe(duration)}${at(element.source)}`);
  }
  const local = s.frames[s.frames.length - 1] - from;
  if (local < 0 || local >= duration) return;
  s.frames.push(local);
  s.path.push(`<Sequence from={${from}}>`);
  try {
    expand(props.children, parent, parentKind, element.source);
  } catch (error) {
    annotate(error, element);
    throw error;
  } finally {
    s.frames.pop();
    s.path.pop();
  }
}

/** Warnings of one group and source count as one, even if they quote different values. */
function warn(group: string, message: string, source: Source | null): void {
  (current as FrameState).warnings.push({ ...warning(message, source), group });
}

function emitNative(element: OxElement, parent: number | null, parentKind: ParentKind): void {
  const s = current as FrameState;
  const kind = element.type as "Fill" | "Box" | "Text" | "Span";
  const { props, source } = element;
  const inText = parentKind === "Text" || parentKind === "Span";
  if (inText && kind !== "Span") {
    throw new Error(`<${kind}> can't be inside <Text>${at(source)}. Only text and <Span> can.`);
  }
  if (!inText && kind === "Span") {
    throw new Error(`<Span> must be inside <Text>${at(source)}`);
  }
  const index = s.nodes.length;
  const node: FlatNode = { kind, parent };
  const style = normalizeStyle(props.style, kind, source);
  if (Object.keys(style).length > 0) node.style = style;
  if (source) node.source = location(source);
  s.nodes.push(node);
  s.warnings.push(...unknownProps(`<${kind}>`, props, NATIVE_PROPS, source));
  expand(props.children, index, kind, source);
}

function emitText(text: string, parent: number | null, parentKind: ParentKind, owner: Source | null): void {
  if (text === "") return;
  if (parentKind !== "Text" && parentKind !== "Span") {
    throw new Error(`The text ${describe(text)} must be inside <Text>${at(owner)}`);
  }
  // Half an emoji, as `text.slice(0, n)` leaves it, isn't valid text for Rust. Like in a
  // browser, it becomes the replacement character.
  (current as FrameState).nodes.push({ kind: "Run", parent, text: text.toWellFormed() });
}

function normalizeStyle(style: unknown, kind: string, source: Source | null): Record<string, string | number> {
  const out: Record<string, string | number> = {};
  if (style === undefined || style === null) return out;
  if (typeof style !== "object" || Array.isArray(style)) {
    warn("style", `<${kind}> style must be an object, got ${describe(style)}`, source);
    return out;
  }
  for (const [rawKey, value] of Object.entries(style as Record<string, unknown>)) {
    const key = rawKey.toWellFormed();
    if (value === undefined || value === null) continue;
    if (typeof value === "string") {
      out[key] = value.toWellFormed();
    } else if (typeof value === "number" && Number.isFinite(value)) {
      out[key] = value;
    } else if (typeof value === "number") {
      warn(`style.${key}`, `<${kind}> style.${key}: the value is ${value}, so it was skipped`, source);
    } else {
      warn(`style.${key}`, `<${kind}> style.${key}: must be a string or a number, got ${describe(value)}`, source);
    }
  }
  return out;
}

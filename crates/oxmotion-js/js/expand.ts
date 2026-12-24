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
  type OxElement,
  type Source,
  type Warning,
} from "./element.ts";
import { Audio } from "./audio.ts";
import { CLIP_PROPS, clipOf, type Clip, type Sound } from "./clip.ts";
import { PICTURES } from "./pictures.ts";
import { Composition, getComposition, type Registered } from "./registry.ts";
import { installRandom } from "./random.ts";
import {
  Loop,
  Sequence,
  Series,
  SeriesSequence,
  type LoopProps,
  type SequenceProps,
  type SeriesProps,
  type SeriesSequenceProps,
} from "./timing.ts";

type Values = Record<string, string | number>;
type NativeKind = "Fill" | "Box" | "Text" | "Span" | "Img" | "Svg" | "Path" | "Video";
type ParentKind = "root" | NativeKind;

type FrameState = {
  frames: number[];
  composition: Registered;
  /**
   * The elements as JSON. A frame can have a thousand of them, so each is written right away:
   * making objects for JSON.stringify to read at the end takes much longer.
   */
  nodes: string[];
  sounds: Sound[];
  warnings: Warning[];
  path: string[];
};

let current: FrameState | null = null;
// Probe two consecutive renders out of every 16. Keep checking while we
// find reused objects, and skip the lookups in scenes that rebuild everything.
const PROBE_INTERVAL = 16;
let renderCount = 0;
let checking = false;
let reused = false;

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

/** @internal The warnings of the frame that renders now. Without one, `helper` is an error. */
export function frameWarnings(helper: string): Warning[] {
  return state(helper).warnings;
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

const SEQUENCE_PROPS = ["from", "durationInFrames", "name", "children"];
const LOOP_PROPS = ["durationInFrames", "times", "name", "children"];
const SERIES_PROPS = ["children"];
const SERIES_SEQUENCE_PROPS = ["durationInFrames", "offset", "name", "children"];
const NATIVE_PROPS = ["style", "children"];

/** @internal Called by Rust for every frame. Returns { nodes, sounds, warnings } as JSON. */
export function renderFrame(compositionIndex: number, frame: number): string {
  const composition = getComposition(compositionIndex);
  const s: FrameState = { frames: [frame], composition, nodes: [], sounds: [], warnings: [], path: [] };
  current = s;
  checking = reused || renderCount % PROBE_INTERVAL < 2;
  reused = false;
  renderCount++;
  failure = null;
  installRandom(frame, () =>
    s.warnings.push({
      message: "Math.random() returns other values in each frame, but the same ones in each render. For values that stay, use random(seed)",
      hint: true,
    }),
  );
  try {
    // The root element stands where the <Composition> was written.
    const root = createElement(composition.component, composition.props, null, composition.source);
    expand(root, null, "root", null);
    const nodes = repaired(s.nodes.join(","));
    return `{"nodes":[${nodes}],"sounds":${JSON.stringify(s.sounds)},"warnings":${JSON.stringify(s.warnings)}}`;
  } finally {
    current = null;
  }
}

/**
 * Half an emoji, as `text.slice(0, n)` leaves it, isn't valid text for Rust. JSON.stringify
 * writes it as an escape such as \ud83d, and here it becomes the replacement character, like in
 * a browser. Every other escape is matched too, so that the second backslash of `\\` never
 * counts as the start of one.
 */
function repaired(json: string): string {
  if (!json.includes("\\ud")) return json;
  return json.replace(/\\(?:u[0-9a-f]{4}|.)/g, (escape) => (escape.startsWith("\\ud") ? "\ufffd" : escape));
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
  if (typeof type === "string" && NATIVE_ELEMENTS.includes(type)) {
    emitNative(node, parent, parentKind);
  } else if (type === Fragment) {
    expand(props.children, parent, parentKind, source ?? owner);
  } else if (type === Sequence) {
    expandSequence(node, parent, parentKind);
  } else if (type === Loop) {
    expandLoop(node, parent, parentKind);
  } else if (type === Series) {
    expandSeries(node, parent, parentKind);
  } else if (type === Audio) {
    emitAudio(node);
  } else if (type === SeriesSequence) {
    throw new Error(`<Series.Sequence> must be directly inside <Series>${at(source)}`);
  } else if (type === Composition) {
    throw new Error(`<Composition> can only be used in the default export of the entry file${at(source)}`);
  } else if (typeof type === "function") {
    expandComponent(node, parent, parentKind);
  } else {
    const other = typeof type === "string" ? OTHER_NAMES.get(type) : undefined;
    const hint = other === undefined ? "<Box> for containers and <Text> for text" : other;
    throw new Error(`${describe(node)} isn't an oxmotion element${at(source)}. Use ${hint}.`);
  }
}

/** What HTML's elements are called here. */
const OTHER_NAMES: ReadonlyMap<string, string> = new Map([
  ["audio", "<Audio>"],
  ["img", "<Img>"],
  ["path", "<Path>"],
  ["span", "<Span>"],
  ["svg", "<Path> for a shape and <Svg> for a file"],
  ["video", "<Video>"],
]);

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

/**
 * The whole number next to `value`, if only rounding errors lie between them: 0.28 * 25 is
 * 7.000000000000001 in JS. Without this, a part of that length would show one frame too many,
 * and the next one would start with frame 0.999.
 */
function snap(value: number): number {
  const whole = Math.round(value);
  // The sum turns -0 into 0.
  return Math.abs(value - whole) < ROUNDING ? whole + 0 : value;
}
/** More than all rounding errors together, and less than anyone can see. */
const ROUNDING = 1e-6;

/** The prop `name` of a timing element: a finite number, or `initial` if it isn't set. */
function finite(element: OxElement, name: string, initial: number): number {
  const value = element.props[name] ?? initial;
  if (typeof value === "number" && Number.isFinite(value)) return snap(value);
  throw new Error(`${describe(element)} ${name} must be a finite number, got ${describe(value)}${at(element.source)}`);
}

/** Like `finite`, for a number of frames or rounds. Infinity is one, and stands for no end. */
function positive(element: OxElement, name: string, initial?: number): number {
  const value = element.props[name] ?? initial;
  // Snapping can leave nothing of a tiny number.
  if (typeof value === "number" && value > 0) return snap(value) || value;
  throw new Error(`${describe(element)} ${name} must be a positive number, got ${describe(value)}${at(element.source)}`);
}

/** Expands the children of a timing element, which see the frame number `local`. */
function expandAt(element: OxElement, local: number, label: string, parent: number | null, parentKind: ParentKind): void {
  const s = current as FrameState;
  s.frames.push(local);
  s.path.push(label);
  try {
    expand(element.props.children, parent, parentKind, element.source);
  } catch (error) {
    annotate(error, element);
    throw error;
  } finally {
    s.frames.pop();
    s.path.pop();
  }
}

// The props are checked in every frame, also in those that don't show the children, so that a
// mistake is found right away.

function expandSequence(element: OxElement, parent: number | null, parentKind: ParentKind): void {
  const props = element.props as SequenceProps;
  const s = current as FrameState;
  s.warnings.push(...unknownProps("<Sequence>", props, SEQUENCE_PROPS, element.source));
  const from = finite(element, "from", 0);
  const duration = positive(element, "durationInFrames", Infinity);
  const local = snap(useCurrentFrame() - from);
  if (local < 0 || local >= duration) return;
  expandAt(element, local, `<Sequence from={${from}}>`, parent, parentKind);
}

function expandLoop(element: OxElement, parent: number | null, parentKind: ParentKind): void {
  const props = element.props as LoopProps;
  const s = current as FrameState;
  s.warnings.push(...unknownProps("<Loop>", props, LOOP_PROPS, element.source));
  const duration = positive(element, "durationInFrames");
  const times = positive(element, "times", Infinity);
  const frame = useCurrentFrame();
  // Half a round at the end is possible: a loop with `times={1.5}`.
  if (frame >= snap(times * duration)) return;
  const past = frame % duration;
  const local = duration - past < ROUNDING ? 0 : snap(past);
  expandAt(element, local, `<Loop durationInFrames={${duration}}>`, parent, parentKind);
}

function expandSeries(element: OxElement, parent: number | null, parentKind: ParentKind): void {
  const s = current as FrameState;
  const series = element.props as SeriesProps;
  s.warnings.push(...unknownProps("<Series>", series, SERIES_PROPS, element.source));
  const parts: OxElement[] = [];
  collectParts(series.children, element, parts);
  let start = 0;
  parts.forEach((part, i) => {
    const props = part.props as SeriesSequenceProps;
    s.warnings.push(...unknownProps("<Series.Sequence>", props, SERIES_SEQUENCE_PROPS, part.source));
    start = snap(start + finite(part, "offset", 0));
    const duration = positive(part, "durationInFrames", Infinity);
    if (duration === Infinity && i < parts.length - 1) {
      throw new Error(`<Series.Sequence> needs durationInFrames, because another one follows it${at(part.source)}`);
    }
    const local = snap(useCurrentFrame() - start);
    start = snap(start + duration);
    if (local < 0 || local >= duration) return;
    expandAt(part, local, `<Series.Sequence> ${i + 1}`, parent, parentKind);
  });
}

/** The `<Series.Sequence>` elements in `node`, which can be in arrays and fragments. */
function collectParts(node: unknown, series: OxElement, parts: OxElement[]): void {
  if (node === null || node === undefined || typeof node === "boolean") return;
  if (Array.isArray(node)) {
    for (const child of node) collectParts(child, series, parts);
  } else if (isElement(node) && node.type === Fragment) {
    collectParts(node.props.children, series, parts);
  } else if (isElement(node) && node.type === SeriesSequence) {
    parts.push(node);
  } else {
    const source = isElement(node) ? node.source : series.source;
    throw new Error(`<Series> can only contain <Series.Sequence>, got ${describe(node)}${at(source)}`);
  }
}

/** Warnings of one group and source count as one, even if they quote different values. */
function warn(group: string, message: string, source: Source | null): void {
  (current as FrameState).warnings.push({ ...warning(message, source), group });
}

function emitNative(element: OxElement, parent: number | null, parentKind: ParentKind): void {
  const s = current as FrameState;
  const kind = element.type as NativeKind;
  const { props, source } = element;
  const inText = parentKind === "Text" || parentKind === "Span";
  if (inText && kind !== "Span") {
    throw new Error(`<${kind}> can't be inside <Text>${at(source)}. Only text and <Span> can.`);
  }
  if (!inText && kind === "Span") {
    throw new Error(`<Span> must be inside <Text>${at(source)}`);
  }
  const index = s.nodes.length;
  const pictureProps = PICTURES.get(kind);
  let json = `{"kind":"${kind}","parent":${parent}`;
  if (props.style !== undefined) json += `,"style":${styleJson(props.style, kind, source)}`;
  if (source) json += `,"source":${locationJson(source, kind)}`;
  warnUnknown(kind, props, pictureProps, source);
  if (pictureProps === undefined) {
    s.nodes.push(json + "}");
    expand(props.children, index, kind, source);
  } else if (kind === "Video") {
    const { src, start, end, elapsed, isLoop } = emitSound(element, kind);
    s.nodes.push(`${json},"props":${JSON.stringify({ src, start, end, elapsed, loop: isLoop ? 1 : undefined })}}`);
  } else {
    const fields = pictureJson(props, pictureProps, kind, source);
    s.nodes.push(`${json},"props":${fields}}`);
  }
}

// Mark new objects with null on the first render of each probe. Only build
// a snapshot on a second use. Weak keys let the project discard elements.
type Snapshot = { keys: readonly string[]; values: unknown[]; json: string };
type History = WeakMap<object, Snapshot | null>;
const pictures: History = new WeakMap();
const styles: History = new WeakMap();

function candidate(cache: History, fields: object): Snapshot | null | undefined {
  const previous = cache.get(fields);
  if (previous === undefined && renderCount % PROBE_INTERVAL === 1) cache.set(fields, null);
  if (previous !== undefined) reused = true;
  return previous;
}

function pictureJson(
  props: Record<string, unknown>,
  keys: readonly string[],
  kind: NativeKind,
  source: Source | null,
): string {
  const previous = checking ? candidate(pictures, props) : undefined;
  if (previous !== undefined) return reusedJson(props, keys, previous, kind, source, pictures);
  const own: Record<string, unknown> = {};
  // Read each prop once and validate it while copying. Most pictures have
  // only strings and finite numbers, so they need no second pass.
  let plain = true;
  for (let i = 0; i < keys.length; i++) {
    const name = keys[i];
    if (!(name in props)) continue;
    const raw = props[name];
    const value = Array.isArray(raw) ? joined(raw) : raw;
    if (typeof value !== "string" && value !== undefined && !Number.isFinite(value)) plain = false;
    own[name] = value;
  }
  const values = plain ? own : normalizeValues(own, `<${kind}> `, "prop.", source);
  return JSON.stringify(values);
}

/** Like `unknownProps`, without its lists, because this runs for every element. */
function warnUnknown(kind: NativeKind, props: Record<string, unknown>, own: readonly string[] | undefined, source: Source | null): void {
  for (const key in props) {
    if (key === "style" || (own === undefined ? key === "children" : own.includes(key))) continue;
    const supported = own === undefined ? NATIVE_PROPS : ["style", ...own];
    (current as FrameState).warnings.push(...unknownProps(`<${kind}>`, props, supported, source));
    return;
  }
}

function styleJson(style: unknown, kind: NativeKind, source: Source | null): string {
  if (typeof style === "object" && style !== null && Object.getPrototypeOf(style) === Object.prototype) {
    const fields = style as Record<string, unknown>;
    if (isPlain(fields)) {
      const previous = checking ? candidate(styles, fields) : undefined;
      if (previous === undefined || "toJSON" in fields) return JSON.stringify(fields);
      // Validation can run getters. Enumerate again, just as JSON.stringify would.
      return reusedJson(fields, Object.keys(fields), previous, kind, source, styles);
    }
  }
  return JSON.stringify(normalizeStyle(style, `<${kind}>`, source));
}

function isPlain(values: Record<string, unknown>): boolean {
  const keys = Object.keys(values);
  for (let i = 0; i < keys.length; i++) {
    const value = values[keys[i]];
    if (typeof value !== "string" && value !== undefined && !Number.isFinite(value)) return false;
  }
  return true;
}

/**
 * Compare the current fields, including joined number lists, before reusing JSON.
 * Never save elements, children, locations or warnings. A reused element can
 * appear under a different parent and its props can change even within one frame.
 */
function reusedJson(
  fields: Record<string, unknown>,
  keys: readonly string[],
  previous: Snapshot | null,
  kind: NativeKind,
  source: Source | null,
  cache: History,
): string {
  const picture = cache === pictures;
  let values: unknown[] | undefined;
  if (!previous || previous.keys.length !== keys.length) values = new Array(keys.length);
  let plain = true;
  for (let i = 0; i < keys.length; i++) {
    const key = keys[i];
    let value = picture && !(key in fields) ? undefined : fields[key];
    if (picture && Array.isArray(value)) value = joined(value);
    if (!values) {
      if (previous!.keys[i] === key && previous!.values[i] === value) continue;
      // Copy the matching prefix so that each picture prop is read only once.
      values = previous!.values.slice();
    }
    values[i] = value;
    if (typeof value !== "string" && value !== undefined && !Number.isFinite(value)) plain = false;
  }
  if (!values) return previous!.json;

  const copy: Record<string, unknown> = Object.create(null);
  for (let i = 0; i < keys.length; i++) copy[keys[i]] = values[i];
  if (!plain && picture) {
    cache.delete(fields);
    return JSON.stringify(normalizeValues(copy, `<${kind}> `, "prop.", source));
  }
  const json = JSON.stringify(copy);
  // Go back to normal serialization for changing objects and large values.
  if (!plain || previous || keys.length > 32 || json.length > 1024 || keys.some((key) => key.length > 128)) {
    cache.delete(fields);
  } else {
    cache.set(fields, { keys, values, json });
  }
  return json;
}

const files = new Map<string, string>();

// Elements produced by a loop often come from a single JSX location.
const recent: Partial<Record<NativeKind, Source & { json: string }>> = {};

function locationJson({ fileName, lineNumber, columnNumber }: Source, kind: NativeKind): string {
  const prev = recent[kind];
  if (prev && prev.fileName === fileName && prev.lineNumber === lineNumber && prev.columnNumber === columnNumber) return prev.json;
  let file = files.get(fileName);
  if (file === undefined) {
    file = JSON.stringify(fileName);
    files.set(fileName, file);
  }
  const json = `{"file":${file},"line":${lineNumber},"column":${columnNumber}}`;
  recent[kind] = { fileName, lineNumber, columnNumber, json };
  return json;
}

/** An <Audio>, which can be anywhere, also in a <Text>: it takes no space. */
function emitAudio(element: OxElement): void {
  const s = current as FrameState;
  s.warnings.push(...unknownProps("<Audio>", element.props, CLIP_PROPS, element.source));
  emitSound(element, "Audio");
}

/** Adds what an <Audio> or <Video> plays, and returns which part of its file is on. */
function emitSound(element: OxElement, kind: "Audio" | "Video"): Clip {
  const s = current as FrameState;
  const { source } = element;
  const hint = (message: string) => s.warnings.push({ ...warning(message, source), group: "volume", hint: true });
  const { clip, sound } = clipOf(element, kind, useCurrentFrame(), s.composition.fps, hint);
  if (sound !== null) s.sounds.push(source ? { ...sound, source: location(source) } : sound);
  return clip;
}

/** A list of numbers as CSS and SVG write it. Any other value stays what it is. */
function joined(value: unknown[]): unknown {
  const isList = value.every((item) => typeof item === "number" && Number.isFinite(item));
  return isList ? value.join(" ") : value;
}

function emitText(text: string, parent: number | null, parentKind: ParentKind, owner: Source | null): void {
  if (text === "") return;
  if (parentKind !== "Text" && parentKind !== "Span") {
    throw new Error(`The text ${describe(text)} must be inside <Text>${at(owner)}`);
  }
  (current as FrameState).nodes.push(`{"kind":"Run","parent":${parent},"text":${JSON.stringify(text)}}`);
}

/**
 * What Rust can use of a style, and a warning for everything else. `owner` is what has the
 * style, such as "<Box>".
 * @internal
 */
export function normalizeStyle(style: unknown, owner: string, source: Source | null): Values {
  if (style === undefined || style === null) return {};
  if (typeof style !== "object" || Array.isArray(style)) {
    warn("style", `${owner} style must be an object, got ${describe(style)}`, source);
    return {};
  }
  return normalizeValues(style as Record<string, unknown>, `${owner} style.`, "style.", source);
}

/**
 * The strings and numbers among `values`, ready for Rust, and a warning for each other value.
 * `label` comes before the name in messages, and `group` before the name of the warning's group.
 */
function normalizeValues(
  values: Record<string, unknown>,
  label: string,
  group: string,
  source: Source | null,
): Values {
  const out: Values = {};
  for (const [rawKey, value] of Object.entries(values)) {
    const key = rawKey.toWellFormed();
    if (value === undefined || value === null) continue;
    if (typeof value === "string") {
      out[key] = value.toWellFormed();
    } else if (typeof value === "number" && Number.isFinite(value)) {
      out[key] = value;
    } else if (typeof value === "number") {
      warn(group + key, `${label}${key}: the value is ${value}, so it was skipped`, source);
    } else {
      warn(group + key, `${label}${key}: must be a string or a number, got ${describe(value)}`, source);
    }
  }
  return out;
}

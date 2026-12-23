// Reads the <Composition> elements from the entry file's default export.
import {
  at,
  describe,
  Fragment,
  isElement,
  unknownProps,
  wellFormedJson,
  type Component,
  type Node,
  type OxElement,
  type Source,
  type Warning,
} from "./element.ts";
import { takeFonts } from "./fonts.ts";

export type CompositionProps<Props extends object = {}> = {
  /** The video's name in commands, such as `oxmotion render <id>`: letters, digits, "-" and "_". */
  id: string;
  /** The component that draws the video. */
  component: (props: Props) => Node;
  /** In pixels. */
  width: number;
  /** In pixels. */
  height: number;
  /** Frames per second. */
  fps: number;
  durationInFrames: number;
} & ({} extends Props
  ? {
      /** The props of `component`. `--props` on the command line overrides them. */
      defaultProps?: NoInfer<Props>;
    }
  : {
      /** The props of `component`. `--props` on the command line overrides them. */
      defaultProps: NoInfer<Props>;
    });

/** @internal */
export type Registered = {
  id: string;
  component: Component;
  width: number;
  height: number;
  fps: number;
  durationInFrames: number;
  defaultProps: Record<string, unknown>;
  /** defaultProps with the input props (CLI --props) merged on top. */
  props: Record<string, unknown>;
  /** Where the <Composition> element was written, for errors in its root component. */
  source: Source | null;
  /** The CompositionInfo Rust reads, as JSON. */
  json: string;
};

/** Registers a video in the entry file. It is read by the runtime, never rendered. */
export function Composition<Props extends object = {}>(_props: CompositionProps<Props>): null {
  throw new Error("<Composition> can only be used in the default export of the entry file");
}

const registered: Registered[] = [];
const ID = /^[A-Za-z0-9_-]+$/;
const COMPOSITION_PROPS = ["id", "component", "width", "height", "fps", "durationInFrames", "defaultProps"];
/** Sizes and frame counts are u32 in Rust. */
const MAX_U32 = 4294967295;
/** The entry file's module id, for messages. */
let entryFile = "the entry file";
/** Problems found while registering that don't stop the load. */
let warnings: Warning[] = [];

/** @internal */
export function getComposition(index: number): Registered {
  const composition = registered[index];
  if (!composition) throw new Error(`internal: no composition at index ${index}`);
  return composition;
}

/**
 * Called by Rust once per load. Returns `{ compositions, fonts, warnings }` as JSON.
 * `inputPropsJson` arrives as `undefined` when Rust passes `None`.
 * @internal
 */
export function registerCompositions(root: unknown, inputPropsJson: string | undefined, entry: string): string {
  registered.length = 0;
  warnings = [];
  entryFile = entry;
  const inputProps =
    typeof inputPropsJson === "string" ? (JSON.parse(inputPropsJson) as Record<string, unknown>) : {};
  walk(root, inputProps, true);
  if (registered.length === 0) {
    throw new Error(`The default export of ${entryFile} contains no <Composition>`);
  }
  const compositions = registered.map((c) => c.json).join(",");
  const fonts = wellFormedJson(takeFonts());
  return `{"compositions":[${compositions}],"fonts":${fonts},"warnings":${wellFormedJson(warnings)}}`;
}

/** `top` is true for the default export itself. */
function walk(node: unknown, inputProps: Record<string, unknown>, top = false): void {
  if (node === null || node === undefined || typeof node === "boolean") return;
  if (Array.isArray(node)) {
    for (const child of node) walk(child, inputProps);
    return;
  }
  if (!isElement(node)) {
    const hint = typeof node === "function" ? componentHint(node.name, top) : "";
    throw new Error(
      `The default export of ${entryFile} must contain <Composition> elements, found ${describe(node)}${hint}`,
    );
  }
  if (node.type === Fragment) {
    walk(node.props.children, inputProps);
  } else if (node.type === Composition) {
    add(node, inputProps);
  } else if (typeof node.type === "function") {
    walk(node.type(node.props), inputProps);
  } else {
    throw new Error(`Only <Composition> elements can be registered, found ${describe(node)}${at(node.source)}`);
  }
}

/** How to fix a component written where an element belongs, as in `export default Root`. */
function componentHint(name: string, top: boolean): string {
  // `export default () => ...` names the function "default".
  if (name === "" || name === "default") return "; give the component a name, such as Root, and use <Root />";
  return top
    ? `; write \`export default <${name} />\`, not \`export default ${name}\``
    : `; write <${name} />, not {${name}}`;
}

function add(element: OxElement, inputProps: Record<string, unknown>): void {
  const p = element.props as Partial<CompositionProps<Record<string, unknown>>>;
  const where = at(element.source);
  if (typeof p.id !== "string" || !ID.test(p.id)) {
    throw new Error(`A composition id may only use letters, digits, "-" and "_", got ${JSON.stringify(p.id)}${where}`);
  }
  const fail = (problem: string) => new Error(`<Composition id="${p.id}">: ${problem}${where}`);
  if (registered.some((c) => c.id === p.id)) throw fail("another composition already uses this id");
  if (typeof p.component !== "function") throw fail("component must be a function component");
  for (const key of ["width", "height", "durationInFrames"] as const) {
    const value = p[key];
    if (typeof value !== "number" || !Number.isInteger(value) || value < 1 || value > MAX_U32) {
      throw fail(`${key} must be a whole number from 1 to ${MAX_U32}, got ${describe(value)}`);
    }
  }
  if (typeof p.fps !== "number" || !Number.isFinite(p.fps) || p.fps <= 0) {
    throw fail(`fps must be a positive number, got ${describe(p.fps)}`);
  }
  const defaultProps = p.defaultProps ?? {};
  if (typeof defaultProps !== "object" || defaultProps === null || Array.isArray(defaultProps)) {
    throw fail("defaultProps must be an object");
  }
  const info = {
    id: p.id,
    width: p.width as number,
    height: p.height as number,
    fps: p.fps,
    durationInFrames: p.durationInFrames as number,
    defaultProps,
  };
  let json: string;
  try {
    json = wellFormedJson(info);
  } catch (error) {
    throw fail(`defaultProps can't be stored as JSON: ${error instanceof Error ? error.message : String(error)}`);
  }
  warnings.push(...unknownProps(`<Composition id="${p.id}">`, element.props, COMPOSITION_PROPS, element.source));
  registered.push({
    ...info,
    component: p.component,
    props: { ...defaultProps, ...inputProps },
    source: element.source,
    json,
  });
}

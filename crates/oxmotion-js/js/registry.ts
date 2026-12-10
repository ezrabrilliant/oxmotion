// Reads the <Composition> elements from the entry file's default export.
import { at, describe, Fragment, isElement, type Component, type OxElement } from "./element.ts";

export type CompositionProps = {
  id: string;
  component: Component;
  width: number;
  height: number;
  fps: number;
  durationInFrames: number;
  defaultProps?: Record<string, unknown>;
};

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
};

/** Registers a video in the entry file. It is read by the runtime, never rendered. */
export function Composition(_props: CompositionProps): null {
  throw new Error("<Composition> can only be used in the default export of the entry file");
}

const registered: Registered[] = [];
const ID = /^[A-Za-z0-9_-]+$/;

export function getComposition(index: number): Registered {
  const composition = registered[index];
  if (!composition) throw new Error(`internal: no composition at index ${index}`);
  return composition;
}

/**
 * Called by Rust once per load. Returns the compositions as JSON.
 * `inputPropsJson` arrives as `undefined` when Rust passes `None`.
 */
export function registerCompositions(root: unknown, inputPropsJson?: string): string {
  registered.length = 0;
  const inputProps =
    typeof inputPropsJson === "string" ? (JSON.parse(inputPropsJson) as Record<string, unknown>) : {};
  walk(root, inputProps);
  if (registered.length === 0) {
    throw new Error("The entry file's default export contains no <Composition>");
  }
  return JSON.stringify(
    registered.map(({ id, width, height, fps, durationInFrames, defaultProps }) => ({
      id,
      width,
      height,
      fps,
      durationInFrames,
      defaultProps,
    })),
  );
}

function walk(node: unknown, inputProps: Record<string, unknown>): void {
  if (node === null || node === undefined || typeof node === "boolean") return;
  if (Array.isArray(node)) {
    for (const child of node) walk(child, inputProps);
    return;
  }
  if (!isElement(node)) {
    throw new Error(`The entry file's default export must contain <Composition> elements, found ${describe(node)}`);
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

function add(element: OxElement, inputProps: Record<string, unknown>): void {
  const p = element.props as Partial<CompositionProps>;
  const where = at(element.source);
  if (typeof p.id !== "string" || !ID.test(p.id)) {
    throw new Error(`A composition id may only use letters, digits, "-" and "_", got ${JSON.stringify(p.id)}${where}`);
  }
  const fail = (problem: string) => new Error(`<Composition id="${p.id}">: ${problem}${where}`);
  if (registered.some((c) => c.id === p.id)) throw fail("another composition already uses this id");
  if (typeof p.component !== "function") throw fail("component must be a function component");
  for (const key of ["width", "height", "durationInFrames"] as const) {
    const value = p[key];
    if (typeof value !== "number" || !Number.isInteger(value) || value <= 0) {
      throw fail(`${key} must be a positive whole number, got ${describe(value)}`);
    }
  }
  if (typeof p.fps !== "number" || !Number.isFinite(p.fps) || p.fps <= 0) {
    throw fail(`fps must be a positive number, got ${describe(p.fps)}`);
  }
  const defaultProps = p.defaultProps ?? {};
  if (typeof defaultProps !== "object" || defaultProps === null || Array.isArray(defaultProps)) {
    throw fail("defaultProps must be an object");
  }
  registered.push({
    id: p.id,
    component: p.component,
    width: p.width as number,
    height: p.height as number,
    fps: p.fps,
    durationInFrames: p.durationInFrames as number,
    defaultProps,
    props: { ...defaultProps, ...inputProps },
  });
}

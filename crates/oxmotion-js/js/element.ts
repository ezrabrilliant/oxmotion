// Element objects created by the JSX runtime. Creating an element never calls a
// component: the expand pass does that later, so <Sequence> can shift the frame first.

export const ELEMENT = Symbol.for("oxmotion.element");
export const Fragment = Symbol.for("oxmotion.fragment");

/** Native elements are plain strings; Rust knows how to lay them out and draw them. */
export const NATIVE_ELEMENTS = ["Fill", "Box", "Text", "Span"];

export type Source = { fileName: string; lineNumber: number; columnNumber: number };
export type Component = (props: Record<string, unknown>) => unknown;
export type ElementType = string | symbol | Component;

export type OxElement = {
  $$typeof: symbol;
  type: ElementType;
  props: Record<string, unknown>;
  key: string | null;
  source: Source | null;
};

export function createElement(
  type: ElementType,
  props: Record<string, unknown> | null | undefined,
  key: unknown,
  source: Source | null | undefined,
): OxElement {
  return {
    $$typeof: ELEMENT,
    type,
    props: props ?? {},
    key: key === undefined || key === null ? null : String(key),
    source: source ?? null,
  };
}

export function isElement(value: unknown): value is OxElement {
  return typeof value === "object" && value !== null && (value as OxElement).$$typeof === ELEMENT;
}

/** " (src/Intro.tsx:12:7)" for messages, or "" when the location is unknown. */
export function at(source: Source | null | undefined): string {
  return source ? ` (${source.fileName}:${source.lineNumber}:${source.columnNumber})` : "";
}

/** A short description of any value, for error messages. */
export function describe(value: unknown): string {
  if (isElement(value)) {
    const type = value.type;
    const name = typeof type === "function" ? type.name || "Anonymous" : String(type);
    return `<${name}>`;
  }
  if (typeof value === "string") return JSON.stringify(value.length > 40 ? value.slice(0, 40) + "…" : value);
  if (typeof value === "function") return `a function (${value.name || "anonymous"})`;
  if (Array.isArray(value)) return "an array";
  if (value === null) return "null";
  return typeof value === "object" ? "an object" : String(value);
}

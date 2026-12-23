// Element objects created by the JSX runtime. Creating an element never calls a
// component: the expand pass does that later, so <Sequence> can shift the frame first.

/** @internal */
export const ELEMENT: symbol = Symbol.for("oxmotion.element");
/** Several elements as one, like `<>...</>`. Unlike that, it can have a `key`. */
export const Fragment: (props: { children?: Node }) => OxElement = Symbol.for(
  "oxmotion.fragment",
) as unknown as (props: { children?: Node }) => OxElement;

/** @internal Native elements are plain strings; Rust knows how to lay them out and draw them. */
export const NATIVE_ELEMENTS: readonly string[] = ["Fill", "Box", "Text", "Span", "Img", "Svg", "Path", "Video"];

export type Source = { fileName: string; lineNumber: number; columnNumber: number };
/** Everything a component can return, and everything that can stand between two tags. */
export type Node = OxElement | string | number | boolean | null | undefined | readonly Node[];
/** `any`, because each component decides which props it takes. */
export type Component = (props: any) => Node;
/** What `<Fill>`, `<Box>`, `<Text>` and `<Span>` are to TypeScript. */
export type NativeElement<Style> = (props: { style?: Style; children?: Node }) => OxElement;
export type ElementType = string | symbol | Component;

export type OxElement = {
  $$typeof: symbol;
  type: ElementType;
  props: Record<string, unknown>;
  key: string | null;
  source: Source | null;
};

/** @internal */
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

/** @internal */
export function isElement(value: unknown): value is OxElement {
  return typeof value === "object" && value !== null && (value as OxElement).$$typeof === ELEMENT;
}

/** @internal A position as Rust's SourceLocation reads it. */
export type Location = { file: string; line: number; column: number };
/** @internal Something worth telling the user that doesn't stop the render, as Rust's Warning reads it. */
export type Warning = { message: string; group?: string; hint?: boolean; source?: Location };

/** @internal */
export function location(source: Source): Location {
  return { file: source.fileName, line: source.lineNumber, column: source.columnNumber };
}

/** @internal */
export function warning(message: string, source: Source | null): Warning {
  return source ? { message, source: location(source) } : { message };
}

/**
 * JSON for Rust. A lone surrogate, such as half an emoji, would make Rust's JSON parser
 * fail, so the strings and keys are made well-formed first. Use it where data is read once
 * per load; per-frame output doesn't need it because its strings are made well-formed when
 * they are emitted.
 * @internal
 */
export function wellFormedJson(value: unknown): string {
  return JSON.stringify(value, (_key, item: unknown) => {
    if (typeof item === "string") return item.toWellFormed();
    // Only a copy with repaired keys replaces an object, so JSON.stringify still sees the
    // original object, and a circular one still fails as a circular reference.
    if (typeof item === "object" && item !== null && !Array.isArray(item)) {
      if (Object.keys(item).every((key) => key.isWellFormed())) return item;
      return Object.fromEntries(Object.entries(item).map(([key, child]) => [key.toWellFormed(), child]));
    }
    return item;
  });
}

/** @internal A warning for each prop of `props` that `element` (e.g. "<Box>") doesn't support. */
export function unknownProps(
  element: string,
  props: Record<string, unknown>,
  supported: readonly string[],
  source: Source | null,
): Warning[] {
  return Object.keys(props)
    .filter((key) => !supported.includes(key))
    .map((key) => warning(`${element} doesn't support the prop "${key.toWellFormed()}", so it has no effect`, source));
}

/** @internal " (src/Intro.tsx:12:7)" for messages, or "" when the location is unknown. */
export function at(source: Source | null | undefined): string {
  return source ? ` (${source.fileName}:${source.lineNumber}:${source.columnNumber})` : "";
}

/** @internal A short description of any value, for error messages. */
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

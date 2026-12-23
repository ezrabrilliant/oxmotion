// console.log and its relatives. QuickJS has none of its own. The messages go to Rust,
// which shows them with the frame and the place in the user's source.

import { describe, isElement } from "./element.ts";

/** How deeply nested values are shown. */
const MAX_DEPTH = 4;
/** The most items shown of one array, map, set or object. */
const MAX_ITEMS = 100;
/** The most values shown of one argument, however they are nested. */
const MAX_VALUES = 1000;
/** The most characters of a message. */
const MAX_TEXT = 10_000;

/** @internal Called by Rust before any project module runs. */
export function installConsole(print: (level: string, text: string, stack: string) => void): void {
  const method = (level: string) => {
    return (...values: unknown[]): void => {
      const text = values.map((value) => (typeof value === "string" ? value : inspect(value))).join(" ");
      const more = text.length - MAX_TEXT;
      const shown = more > 0 ? `${text.slice(0, MAX_TEXT)}… ${more} more characters` : text;
      // A project can change what `stack` is, and a function's name can be half an emoji.
      print(level, shown.toWellFormed(), String(new Error().stack ?? "").toWellFormed());
    };
  };
  const log = method("log");
  const error = method("error");
  const assert = (condition: unknown, ...values: unknown[]): void => {
    if (!condition) error("Assertion failed", ...values);
  };
  // Those that only print something are all the same here. `time` and `count` are left out,
  // because their results depend on which frames a worker has rendered before.
  const console = {
    log,
    info: log,
    debug: log,
    dir: log,
    table: log,
    trace: log,
    group: log,
    groupCollapsed: log,
    groupEnd: () => {},
    warn: method("warn"),
    error,
    assert,
  };
  Object.defineProperty(globalThis, "console", { value: console, writable: true, configurable: true });
}

/** A value as it could stand in the source, on one line. It never throws. */
function inspect(value: unknown): string {
  try {
    return show(value, [], { left: MAX_VALUES });
  } catch {
    return "(a value that can't be shown)";
  }
}

function show(value: unknown, parents: readonly object[], budget: { left: number }): string {
  if (budget.left <= 0) return "…";
  budget.left -= 1;
  if (typeof value === "string") return JSON.stringify(value);
  if (typeof value === "bigint") return `${value}n`;
  if (typeof value === "function") return `[function ${value.name || "(anonymous)"}]`;
  if (typeof value !== "object" || value === null) return Object.is(value, -0) ? "-0" : String(value);
  if (isElement(value)) return describe(value);
  if (value instanceof Error || value instanceof RegExp) return String(value);
  if (value instanceof Date) return Number.isNaN(value.getTime()) ? "Invalid Date" : value.toISOString();
  if (parents.includes(value)) return "[circular]";

  const type: unknown = Object.getPrototypeOf(value)?.constructor?.name;
  const name = typeof type === "string" && type !== "Object" && type !== "Array" ? `${type} ` : "";
  const isList = Array.isArray(value) || (ArrayBuffer.isView(value) && !(value instanceof DataView));
  if (parents.length === MAX_DEPTH) return isList ? `${name}[…]` : `${name}{…}`;
  const nested = (item: unknown) => show(item, [...parents, value], budget);

  if (isList) {
    const list = value as unknown as ArrayLike<unknown>;
    const shown = Array.from({ length: Math.min(list.length, MAX_ITEMS) }, (_, i) => nested(list[i]));
    return `${name}[${join(shown, list.length)}]`;
  }
  let shown: string[];
  let count: number;
  if (value instanceof Map) {
    count = value.size;
    shown = [...value].slice(0, MAX_ITEMS).map(([key, item]) => `${nested(key)} => ${nested(item)}`);
  } else if (value instanceof Set) {
    count = value.size;
    shown = [...value].slice(0, MAX_ITEMS).map(nested);
  } else {
    const keys = Object.keys(value);
    count = keys.length;
    shown = keys.slice(0, MAX_ITEMS).map((key) => {
      const label = /^[A-Za-z_$][\w$]*$/.test(key) ? key : JSON.stringify(key);
      // Running a getter could change what the project does.
      const property = Object.getOwnPropertyDescriptor(value, key);
      return `${label}: ${property?.get ? "[getter]" : nested(property?.value)}`;
    });
  }
  return count === 0 ? `${name}{}` : `${name}{ ${join(shown, count)} }`;
}

function join(shown: string[], count: number): string {
  const more = count - shown.length;
  return (more > 0 ? [...shown, `… ${more} more`] : shown).join(", ");
}

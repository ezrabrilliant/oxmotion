// The automatic JSX runtime ("jsxImportSource": "oxmotion"), production form.
import { createElement, Fragment, type ElementType } from "./element.ts";

export { Fragment };

export function jsx(type: ElementType, props: Record<string, unknown>, key?: unknown) {
  return createElement(type, props, key, null);
}

export const jsxs = jsx;

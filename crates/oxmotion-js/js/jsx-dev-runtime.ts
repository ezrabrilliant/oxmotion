// The automatic JSX runtime in development mode. oxmotion always compiles JSX this
// way, so every element carries the file, line and column it was written on.
import { createElement, Fragment, type ElementType, type Source } from "./element.ts";

export { Fragment };

export function jsxDEV(
  type: ElementType,
  props: Record<string, unknown>,
  key: unknown,
  _isStaticChildren: boolean,
  source?: Source,
) {
  return createElement(type, props, key, source);
}

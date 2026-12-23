// The automatic JSX runtime ("jsxImportSource": "oxmotion"), production form.
import { createElement, Fragment, type Component, type ElementType, type OxElement } from "./element.ts";

export { Fragment };

export function jsx(type: ElementType, props: Record<string, unknown>, key?: unknown): OxElement {
  return createElement(type, props, key, null);
}

export const jsxs: typeof jsx = jsx;

/** How TypeScript checks JSX. */
export declare namespace JSX {
  type Element = OxElement;
  type ElementType = Component;
  interface ElementChildrenAttribute {
    children: unknown;
  }
  interface IntrinsicAttributes {
    key?: string | number | null;
  }
  // No lowercase tags such as <div>.
  interface IntrinsicElements {}
}

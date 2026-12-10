// The easing notation of helpers.json, shared by generate.mjs (Node, running Remotion)
// and tests/helpers.rs (QuickJS, running oxmotion), so both sides read a case the
// same way. Examples: "quad", "poly(4)", "inOut(bezier(0.33,1,0.68,1))".
// `Easing` is the Easing object of the library under test; null means no easing.
export function parseEasing(Easing, spec) {
  if (spec === null) return undefined;
  const [, name, inner] = /^(\w+)(?:\((.*)\))?$/.exec(spec);
  if (inner === undefined) return Easing[name];
  if (name === "in" || name === "out" || name === "inOut") return Easing[name](parseEasing(Easing, inner));
  return Easing[name](...inner.split(",").map(Number));
}

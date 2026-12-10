//! interpolate(), spring(), measureSpring() and Easing must return what Remotion returns.
//! tests/fixtures/remotion/helpers.json holds Remotion's outputs (see generate.mjs there);
//! a check module runs the same cases inside QuickJS and the results are compared here.

mod common;

use common::{ENTRY, load, project};
use serde_json::{Value, json};

const REFERENCE: &str = include_str!("fixtures/remotion/helpers.json");
const EASING_SPEC: &str = include_str!("fixtures/remotion/easing-spec.js");

/// Runs every reference case through oxmotion's helpers, reading easings with the same
/// parser generate.mjs uses.
const CHECK: &str = r#"import { Easing, interpolate, measureSpring, spring } from "oxmotion";
import cases from "./cases.json";
import { parseEasing } from "./easing-spec.js";

const easing = (spec: string | null) => parseEasing(Easing, spec);

export default {
  spring: cases.spring.map((c: any) => spring(c.args)),
  measureSpring: cases.measureSpring.map((c: any) => measureSpring(c.args)),
  easing: cases.easing.map((c: any) => easing(c.name)(c.t)),
  interpolate: cases.interpolate.map((c: any) =>
    interpolate(c.input, c.inputRange, c.outputRange, { ...c.options, easing: easing(c.easing) }),
  ),
};
"#;

/// Evaluates `source` as `src/check.ts` in a project that also holds the reference
/// cases and the easing parser.
fn evaluate(source: &str) -> Value {
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        ("src/Main.tsx", "export const Main = () => null;\n"),
        ("src/cases.json", REFERENCE),
        ("src/easing-spec.js", EASING_SPEC),
        ("src/check.ts", source),
    ]);
    load(dir.path())
        .unwrap()
        .evaluate_module("src/check.ts")
        .unwrap()
}

/// Compares one group of cases ("spring", "easing", ...) and lists every case that differs.
fn assert_matches_remotion(group: &str) {
    let reference: Value = serde_json::from_str(REFERENCE).unwrap();
    let cases = reference[group].as_array().unwrap();
    let actual = evaluate(CHECK);
    let values = actual[group].as_array().unwrap();
    assert_eq!(values.len(), cases.len());

    let mut failures = Vec::new();
    for (case, value) in cases.iter().zip(values) {
        let expected = case["value"].as_f64().unwrap();
        // NaN and infinities become null in JSON, so they fail here too.
        let close = value.as_f64().is_some_and(|v| (v - expected).abs() <= 1e-6);
        if !close {
            let mut inputs = case.clone();
            inputs.as_object_mut().unwrap().remove("value");
            failures.push(format!("{inputs}: Remotion {expected}, oxmotion {value}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} {group} cases differ from Remotion {}:\n{}",
        failures.len(),
        cases.len(),
        reference["remotion"],
        failures.join("\n")
    );
}

#[test]
fn measure_spring_matches_the_documented_example() {
    let source = r#"import { measureSpring } from "oxmotion";
export default measureSpring({ fps: 30, config: { damping: 200 } });
"#;
    assert_eq!(evaluate(source), json!(23));
}

#[test]
fn spring_matches_remotion() {
    assert_matches_remotion("spring");
}

#[test]
fn measure_spring_matches_remotion() {
    assert_matches_remotion("measureSpring");
}

#[test]
fn easing_matches_remotion() {
    assert_matches_remotion("easing");
}

#[test]
fn interpolate_matches_remotion() {
    assert_matches_remotion("interpolate");
}

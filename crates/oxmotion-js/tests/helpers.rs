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

/// Thresholds of 0 or less can't go in helpers.json: Remotion returns Infinity (JSON
/// has no Infinity) or throws. These are its outputs, recorded with a Node script;
/// where Remotion never returns (it hangs), oxmotion throws instead.
#[test]
fn spring_thresholds_of_zero_or_less_match_remotion() {
    let source = r#"import { measureSpring, spring } from "oxmotion";
const run = (f: () => number): number | string => {
  try {
    const value = f();
    return value === Infinity ? "Infinity" : value;
  } catch (error) {
    return `throws: ${(error as Error).message}`;
  }
};
const rest0 = (args: object) => run(() => spring({ fps: 30, durationRestThreshold: 0, ...args } as any));
export default {
  zero: run(() => measureSpring({ fps: 30, threshold: 0 })),
  minusZero: run(() => measureSpring({ fps: 30, config: { damping: 200 }, threshold: -0 })),
  negative: run(() => measureSpring({ fps: 30, threshold: -1 })),
  tiny: run(() => measureSpring({ fps: 30, threshold: 1e-12 })),
  tinyDamped: run(() => measureSpring({ fps: 30, config: { damping: 200 }, threshold: 1e-12 })),
  negativeReverse: run(() => spring({ frame: 5, fps: 30, reverse: true, durationRestThreshold: -1 })),
  negativeDuration: run(() => spring({ frame: 5, fps: 30, durationInFrames: 30, durationRestThreshold: -1 })),
  negativeUnused: run(() => spring({ frame: 5, fps: 30, durationRestThreshold: -1 })),
  zeroAtStart: rest0({ frame: 0, durationInFrames: 30 }),
  zeroPastDuration: rest0({ frame: 31, durationInFrames: 30 }),
  zeroReversedEnd: rest0({ frame: 30, reverse: true, durationInFrames: 30 }),
  zeroReversedPastEnd: rest0({ frame: 31, reverse: true, durationInFrames: 30 }),
  zeroReversedBeforeDelay: rest0({ frame: 0, reverse: true, durationInFrames: 30, delay: 5 }),
  zeroStretched: rest0({ frame: 5, durationInFrames: 30 }),
  zeroReversed: rest0({ frame: 0, reverse: true }),
};
"#;
    let mut actual = evaluate(source);
    let unused = actual
        .as_object_mut()
        .unwrap()
        .remove("negativeUnused")
        .unwrap();
    // Remotion: a threshold that measureSpring never sees doesn't matter.
    assert!((unused.as_f64().unwrap() - 0.6958917272121958).abs() <= 1e-6);
    let never = "throws: spring: a durationRestThreshold of 0 never lets the spring settle, so it can't be used with durationInFrames or reverse";
    assert_eq!(
        actual,
        json!({
            "zero": "Infinity",
            "minusZero": "Infinity",
            "negative": "throws: measureSpring: threshold must be 0 or more, got -1",
            "tiny": 167,
            "tinyDamped": 94,
            "negativeReverse": "throws: spring: durationRestThreshold must be 0 or more, got -1",
            "negativeDuration": "throws: spring: durationRestThreshold must be 0 or more, got -1",
            "zeroAtStart": 0,
            "zeroPastDuration": 1,
            "zeroReversedEnd": 0,
            "zeroReversedPastEnd": 0,
            "zeroReversedBeforeDelay": 1,
            // Remotion never returns for these two.
            "zeroStretched": never,
            "zeroReversed": never,
        })
    );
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

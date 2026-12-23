//! `random`, `noise2D`, `interpolateColors` and `toLocaleString`.

mod common;

use common::{ENTRY, load, project};
use oxmotion_js::JsError;
use serde_json::Value;

/// The value of a JS expression in a project's module.
fn evaluate(expression: &str) -> Result<Value, JsError> {
    let code = format!(
        "import {{ Easing, interpolate, interpolateColors, noise2D, random }} from \"oxmotion\";\n\
         export default {expression};\n"
    );
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        ("src/Main.tsx", "export const Main = () => null;\n"),
        ("src/check.ts", &code),
    ]);
    load(dir.path())?.evaluate_module("src/check.ts")
}

/// The number exactly as JS writes it. `evaluate` reads JSON, which can change the last bit.
fn exact(expression: &str) -> String {
    let value = evaluate(&format!("String({expression})")).unwrap();
    value.as_str().unwrap().to_string()
}

fn numbers(expression: &str) -> Vec<f64> {
    let value = evaluate(expression).unwrap();
    let values = value.as_array().unwrap().iter();
    values.map(|v| v.as_f64().unwrap()).collect()
}

#[test]
fn random_numbers_only_depend_on_the_seed() {
    // These values must never change: they would move things in videos that exist.
    for (expression, expected) in [
        (r#"random("star")"#, "0.704125817399472"),
        (r#"random("star")"#, "0.704125817399472"),
        ("random(1)", "0.33251127949915826"),
        (r#"random("1")"#, "0.33251127949915826"),
        (r#"random("")"#, "0.6689221884589642"),
    ] {
        assert_eq!(exact(expression), expected, "{expression}");
    }
}

#[test]
fn random_numbers_are_spread_evenly_also_for_similar_seeds() {
    let values = numbers("Array.from({ length: 10000 }, (_, i) => random(i))");
    assert!(values.iter().all(|v| (0.0..1.0).contains(v)));
    let mut counts = [0; 20];
    for value in &values {
        counts[(value * 20.0) as usize] += 1;
    }
    // 500 on average, and the standard deviation is 22.
    assert!(counts.iter().all(|c| (400..600).contains(c)), "{counts:?}");
    // One value says nothing about the next.
    let mean = 0.5;
    let pairs = values.windows(2).map(|w| (w[0] - mean) * (w[1] - mean));
    let correlation = pairs.sum::<f64>() / values.len() as f64 * 12.0;
    assert!(correlation.abs() < 0.04, "{correlation}");
}

#[test]
fn noise_is_the_same_everywhere_and_differs_by_seed() {
    // As with `random`, these values must never change.
    for (expression, expected) in [
        (r#"noise2D("a", 0.3, 0.4)"#, "-0.512038148836468"),
        (r#"noise2D("b", 0.3, 0.4)"#, "0.18572231263208766"),
        ("noise2D(7, -12.25, 1e6)", "0.3703652702995645"),
        // A movement that starts there starts without a jump.
        (r#"noise2D("a", 0, 0)"#, "0"),
    ] {
        assert_eq!(exact(expression), expected, "{expression}");
    }
}

#[test]
fn noise_is_smooth_and_uses_the_whole_range() {
    let values = numbers(
        r#"Array.from({ length: 40000 }, (_, i) => noise2D("range", (i % 200) * 0.05, Math.floor(i / 200) * 0.05))"#,
    );
    let max = values.iter().copied().fold(f64::MIN, f64::max);
    let min = values.iter().copied().fold(f64::MAX, f64::min);
    assert!((0.8..=1.0).contains(&max), "{max}");
    assert!((-1.0..=-0.8).contains(&min), "{min}");
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    assert!(mean.abs() < 0.1, "{mean}");

    // A line across many triangles: no jumps between neighbours, also not at their edges.
    let line = numbers(
        r#"Array.from({ length: 20000 }, (_, i) => noise2D("line", i * 0.001 - 10, i * 0.0007))"#,
    );
    let steps = line.windows(2).map(|w| (w[1] - w[0]).abs());
    let largest = steps.fold(0.0, f64::max);
    assert!(largest < 0.01, "{largest}");
}

#[test]
fn colors_go_from_one_to_the_next() {
    for (expression, expected) in [
        (
            r#"interpolateColors(0, [0, 10], ["red", "blue"])"#,
            "rgba(255, 0, 0, 1)",
        ),
        (
            r#"interpolateColors(5, [0, 10], ["red", "blue"])"#,
            "rgba(128, 0, 128, 1)",
        ),
        (
            r##"interpolateColors(15, [0, 10, 20], ["#000", "rgb(200, 100, 0)", "hsl(0, 0%, 100%)"])"##,
            "rgba(228, 178, 128, 1)",
        ),
        // Outside of the range, the ends stay.
        (
            r#"interpolateColors(-5, [0, 10], ["red", "blue"])"#,
            "rgba(255, 0, 0, 1)",
        ),
        (
            r#"interpolateColors(99, [0, 10], ["red", "blue"])"#,
            "rgba(0, 0, 255, 1)",
        ),
        // Fading out changes how much is seen, not the colour.
        (
            r#"interpolateColors(5, [0, 10], ["red", "transparent"])"#,
            "rgba(255, 0, 0, 0.5)",
        ),
        (
            r#"interpolateColors(10, [0, 10], ["red", "transparent"])"#,
            "rgba(0, 0, 0, 0)",
        ),
        (
            r#"interpolateColors(5, [0, 10], ["black", "white"], { easing: Easing.quad })"#,
            "rgba(64, 64, 64, 1)",
        ),
        // An easing that goes beyond its end stays within the colours that exist.
        (
            r#"interpolateColors(9, [0, 10], ["black", "white"], { easing: () => 1.3 })"#,
            "rgba(255, 255, 255, 1)",
        ),
    ] {
        assert_eq!(evaluate(expression).unwrap(), expected, "{expression}");
    }
}

#[test]
fn wrong_arguments_are_errors() {
    for (expression, expected) in [
        (
            "random()",
            "random: the seed must be a string or a number, got undefined",
        ),
        (
            "random(null as any)",
            "random: the seed must be a string or a number, got null",
        ),
        (
            "noise2D(1, NaN, 0)",
            "noise2D: x and y must be finite numbers, got NaN and 0",
        ),
        (
            r#"interpolateColors(0, [0, 1], ["red", "blurple"])"#,
            r#"interpolateColors: "blurple" isn't a colour"#,
        ),
        (
            r#"interpolateColors(0, [0, 1], ["red", 3])"#,
            "interpolateColors: 3 isn't a colour",
        ),
        (
            r#"interpolateColors(0, [0, 1], ["red", "blue green"])"#,
            r#"interpolateColors: "blue green" isn't a colour"#,
        ),
        (
            r#"interpolateColors(0, [0, 1], "red")"#,
            r#"interpolateColors: colors must be an array, got "red""#,
        ),
        (
            r#"interpolateColors(0, [0, 1, 2], ["red", "blue"])"#,
            "interpolateColors: inputRange (3 values) and colors (2 values) must have the same length",
        ),
        (
            r#"interpolateColors(NaN, [0, 1], ["red", "blue"])"#,
            "interpolateColors: input must be a number, got NaN",
        ),
        (
            r#"interpolateColors(0.5, [0, 1], ["red", "blue"], { easing: () => NaN })"#,
            "interpolateColors: the easing returned NaN",
        ),
        (
            "interpolate(0, [1, 0], [0, 1])",
            "interpolate: inputRange must be strictly increasing, got [1, 0]",
        ),
    ] {
        let error = evaluate(expression).unwrap_err().to_string();
        assert!(error.contains(expected), "{expression}\n{error}");
    }
}

#[test]
fn numbers_have_separators() {
    // What Chrome and Node.js return.
    let cases = [
        ("(1234567.891).toLocaleString()", "1,234,567.891"),
        (r#"(1234567.891).toLocaleString("en-US")"#, "1,234,567.891"),
        ("(999).toLocaleString()", "999"),
        ("(-1000).toLocaleString()", "-1,000"),
        ("(0.0004).toLocaleString()", "0"),
        ("(-0.0004).toLocaleString()", "-0"),
        ("(1e21).toLocaleString()", "1,000,000,000,000,000,000,000"),
        (
            "(2 ** 80).toLocaleString()",
            "1,208,925,819,614,629,200,000,000",
        ),
        (
            r#"(1.005).toLocaleString("en-US", { maximumFractionDigits: 2 })"#,
            "1.01",
        ),
        ("(-Infinity).toLocaleString()", "-∞"),
        ("NaN.toLocaleString()", "NaN"),
        (
            "(1234.5).toLocaleString(undefined, { minimumFractionDigits: 2 })",
            "1,234.50",
        ),
        (
            r#"(1234.56).toLocaleString("en-US", { maximumFractionDigits: 0 })"#,
            "1,235",
        ),
        (
            r#"(1234.5).toLocaleString("en-US", { useGrouping: false, minimumFractionDigits: 4 })"#,
            "1234.5000",
        ),
        (
            r#"(1234).toLocaleString("en-US", { useGrouping: "min2" })"#,
            "1234",
        ),
        (
            r#"(12345).toLocaleString("en-US", { useGrouping: "min2" })"#,
            "12,345",
        ),
        ("(-1234567n).toLocaleString()", "-1,234,567"),
        (
            r#"(1234n).toLocaleString("en-US", { minimumFractionDigits: 2 })"#,
            "1,234.00",
        ),
        ("(0n).toLocaleString()", "0"),
        ("new Number(1234).toLocaleString()", "1,234"),
    ];
    for (expression, expected) in cases {
        assert_eq!(evaluate(expression).unwrap(), expected, "{expression}");
    }
}

#[test]
fn dates_are_formatted_like_en_us() {
    // What Chrome and Node.js return, but for the space before AM and PM, which is a narrow one
    // there. Not every font has it.
    let cases = [
        (
            "new Date(2026, 0, 5, 13, 2, 3).toLocaleString()",
            "1/5/2026, 1:02:03 PM",
        ),
        (
            r#"new Date(2026, 11, 23).toLocaleString("en-US", {})"#,
            "12/23/2026, 12:00:00 AM",
        ),
        (
            r#"new Date(2026, 0, 5).toLocaleDateString("en-US")"#,
            "1/5/2026",
        ),
        (
            "new Date(2026, 0, 5, 12, 30).toLocaleTimeString()",
            "12:30:00 PM",
        ),
        ("new Date(NaN).toLocaleDateString()", "Invalid Date"),
    ];
    for (expression, expected) in cases {
        assert_eq!(evaluate(expression).unwrap(), expected, "{expression}");
    }
}

#[test]
fn formats_that_do_not_exist_are_errors() {
    let cases = [
        (
            r#"(1).toLocaleString("de-DE")"#,
            r#"only formats numbers like "en-US", such as 1,234.5 (got "de-DE")"#,
        ),
        (
            r#"(1).toLocaleString("en-US", { style: "percent" })"#,
            "doesn't support the option style",
        ),
        (
            r#"(1).toLocaleString("en-US", { maximumFractionDigits: -1 })"#,
            "maximumFractionDigits must be a whole number from 0 to 100, got -1",
        ),
        (
            r#"(1).toLocaleString("en-US", { minimumFractionDigits: 3, maximumFractionDigits: 1 })"#,
            "minimumFractionDigits must not be larger",
        ),
        (
            r#"(1).toLocaleString("en-US", { useGrouping: "foo" as any })"#,
            r#"useGrouping must be true, false, "auto", "always" or "min2", got "foo""#,
        ),
        (
            r#"new Date().toLocaleDateString("de-DE")"#,
            r#"toLocaleDateString(): oxmotion only formats dates like "en-US" without options, such as 12/24/2026; for others"#,
        ),
        (
            r#"new Date().toLocaleString(undefined, { month: "long" })"#,
            "toLocaleString(): oxmotion only formats dates",
        ),
        (
            r#"new Date().toLocaleTimeString([], { hour: "2-digit" })"#,
            "such as 6:30:00 PM; for others",
        ),
    ];
    for (expression, message) in cases {
        let error = evaluate(expression).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
    }
}

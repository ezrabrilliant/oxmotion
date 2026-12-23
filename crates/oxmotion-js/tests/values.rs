//! `random`, `noise2D`, `interpolateColors` and `toLocaleString`.

mod common;

use common::{ENTRY, load, project};
use oxmotion_js::JsError;
use serde_json::Value;

/// The value of a JS expression in a project's module.
fn evaluate(expression: &str) -> Result<Value, JsError> {
    let code = format!(
        "import {{ Easing, interpolateColors, noise2D, random }} from \"oxmotion\";\n\
         export default {expression};\n"
    );
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        ("src/Main.tsx", "export const Main = () => null;\n"),
        ("src/check.ts", &code),
    ]);
    load(dir.path())?.evaluate_module("src/check.ts")
}

fn numbers(expression: &str) -> Vec<f64> {
    let value = evaluate(expression).unwrap();
    let values = value.as_array().unwrap().iter();
    values.map(|v| v.as_f64().unwrap()).collect()
}

#[test]
fn random_numbers_only_depend_on_the_seed() {
    // These values must never change: they would move things in videos that exist.
    let values = numbers(r#"[random("star"), random("star"), random(1), random("1"), random("")]"#);
    let star = 0.704125817399472;
    let one = 0.33251127949915826;
    assert_eq!(values, [star, star, one, one, 0.6689221884589642]);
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
    let values = numbers(
        r#"[noise2D("a", 0.3, 0.4), noise2D("b", 0.3, 0.4), noise2D(7, -12.25, 1e6), noise2D("a", 0, 0)]"#,
    );
    // It is 0 at (0, 0), so a movement that starts there starts without a jump.
    let expected = [
        -0.512038148836468,
        0.1857223126320877,
        0.3703652702995645,
        0.0,
    ];
    assert_eq!(values, expected);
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
            "must have the same length",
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
    ];
    for (expression, expected) in cases {
        assert_eq!(evaluate(expression).unwrap(), expected, "{expression}");
    }
}

#[test]
fn number_formats_that_do_not_exist_are_errors() {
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
    ];
    for (expression, message) in cases {
        let error = evaluate(expression).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
    }
}

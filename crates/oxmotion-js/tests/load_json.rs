//! Time a worker loading a project with a large JSON import.

mod common;

use std::time::Instant;

use common::{ENTRY, load, project};

#[test]
#[ignore = "timing comparison, run in release mode"]
fn load_a_large_json_import() {
    let row = r##"{"points":[0,1,2.5,-3],"fill":"#ffaacc","style":{"width":90,"height":60},"label":"a \"quoted\" label"}"##;
    let count = if cfg!(debug_assertions) { 100 } else { 80_000 };
    let data = format!("[{}]", vec![row; count].join(","));
    let dir = project(&[
        ("src/index.tsx", ENTRY),
        (
            "src/Main.tsx",
            r#"import rows from "./rows.json";
export const Main = () => null;
export default rows.length;"#,
        ),
        ("src/rows.json", &data),
    ]);
    let runs = if cfg!(debug_assertions) { 1 } else { 5 };
    let mut elapsed = std::time::Duration::ZERO;
    for _ in 0..runs {
        let start = Instant::now();
        let mut engine = load(dir.path()).unwrap();
        elapsed += start.elapsed();
        assert_eq!(engine.evaluate_module("src/Main.tsx").unwrap(), count);
    }
    println!(
        "{count} objects, {runs} loads, {:.2} ms/load",
        elapsed.as_secs_f64() * 1000.0 / f64::from(runs)
    );
}

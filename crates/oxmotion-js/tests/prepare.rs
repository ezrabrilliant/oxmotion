//! Compare the cost of reusing a diagram with rebuilding it every frame.

mod common;

use std::time::Instant;

use common::{ENTRY, load, project};
use oxmotion_js::JsEngine;

#[test]
#[ignore = "timing comparison, run in release mode"]
fn prepare_paths() {
    let main = r##"import { Path, useCurrentFrame } from "oxmotion";
const diagram = (frame: number) => Array.from({ length: 800 }, (_, i) => (
  <Path key={i} d="M0 0C10 32 30 -12 40 20" fill="none" stroke="#21a4ff"
    strokeWidth={4} style={{ position: "absolute", left: i + frame, top: i % 40, width: 48, height: 54 }} />
));
const shared = diagram(0);
export const Main = () => REBUILD ? diagram(useCurrentFrame()) : shared;"##;
    let runs = if cfg!(debug_assertions) { 3 } else { 100 };
    for (name, rebuild) in [("reused", "false"), ("rebuilt", "true")] {
        let code = main.replace("REBUILD", rebuild);
        let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", &code)]);
        let mut engine = load(dir.path()).unwrap();
        let start = Instant::now();
        for i in 0..runs {
            let output = engine.render_frame("Main", i % 30).unwrap();
            assert_eq!(output.tree.nodes.len(), 800);
            assert!(output.warnings.is_empty());
        }
        println!(
            "{name}, {runs} frames, {:.3} ms/frame",
            start.elapsed().as_secs_f64() * 1000.0 / f64::from(runs)
        );
    }
}

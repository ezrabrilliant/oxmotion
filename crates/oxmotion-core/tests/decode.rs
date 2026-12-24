//! Measure the JSON handoff separately from drawing or encoding.
//! cargo test --release -p oxmotion-core --test decode -- --ignored --nocapture

use std::{hint::black_box, time::Instant};

use oxmotion_core::FrameOutput;

#[test]
#[ignore = "timing comparison, run in release mode"]
fn decode_a_diagram() {
    let path = r##"{"kind":"Path","parent":0,"style":{"position":"absolute","width":100,"height":100,"top":0,"left":0},"source":{"file":"src/Diagram.tsx","line":44,"column":24},"props":{"d":"M12 0H188A12 12 0 0 1 200 12V88A12 12 0 0 1 188 100H12A12 12 0 0 1 0 88V12A12 12 0 0 1 12 0Z","fill":"#ffffff","stroke":"#2b2560","strokeWidth":3,"viewBox":"0 0 100 100"}}"##;
    let json = format!(
        r#"{{"nodes":[{{"kind":"Box","parent":null}},{}],"sounds":[],"warnings":[]}}"#,
        vec![path; 800].join(",")
    );
    // CI runs ignored tests in debug mode. One frame is enough to check the fixture.
    let frames = if cfg!(debug_assertions) { 1 } else { 400 };
    let start = Instant::now();
    for _ in 0..frames {
        let frame: FrameOutput = serde_json::from_str(black_box(&json)).unwrap();
        assert_eq!(black_box(frame.tree.nodes.len()), 801);
    }
    let elapsed = start.elapsed().as_secs_f64();
    println!(
        "800 paths, {frames} frames, {:.3} ms/frame",
        elapsed * 1000.0 / f64::from(frames)
    );
}

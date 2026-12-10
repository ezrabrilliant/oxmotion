//! Each engine stops JS that runs too long or allocates too much, so one bad frame
//! can't hang or exhaust a render. Both tests stop on their own if a limit is missing.

mod common;

use std::time::Duration;

use oxmotion_js::{JsEngine, JsError, LoadOptions, QuickJsEngine};

use common::{ENTRY, project};

#[test]
fn long_running_js_hits_the_time_budget() {
    // Busy for 3 s, far past the 200 ms budget.
    let main = "export const Main = () => { const end = Date.now() + 3000; while (Date.now() < end) {} return null; };\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let options = LoadOptions {
        time_budget: Duration::from_millis(200),
        ..LoadOptions::default()
    };
    let mut engine = QuickJsEngine::load(dir.path(), "src/index.tsx", options).unwrap();
    let error = engine.render_frame("Main", 3).unwrap_err();
    assert!(
        matches!(error, JsError::Timeout { frame: Some(3), .. }),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "frame 3: JS ran longer than 200 ms");
}

#[test]
fn large_allocations_hit_the_memory_limit() {
    // About 100 MB of arrays, far past the 32 MB limit.
    let main = "export const Main = () => { const all = []; for (let i = 0; i < 64; i++) all.push(new Array(100000).fill(1)); return null; };\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let options = LoadOptions {
        memory_limit_bytes: 32 * 1024 * 1024,
        ..LoadOptions::default()
    };
    let mut engine = QuickJsEngine::load(dir.path(), "src/index.tsx", options).unwrap();
    let error = engine.render_frame("Main", 0).unwrap_err();
    assert!(
        matches!(error, JsError::OutOfMemory { frame: Some(0), .. }),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "frame 0: JS exceeded the 32 MB memory limit"
    );
}

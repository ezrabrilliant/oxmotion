//! Each engine stops JS that runs too long or allocates too much, so one bad frame
//! can't hang or exhaust a render. Both tests stop on their own if a limit is missing.

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use oxmotion_js::{JsEngine, JsError, LoadOptions, QuickJsEngine};

use common::{ENTRY, project};

#[test]
fn long_running_js_hits_the_time_budget() {
    // Busy for 20 s, far past the budget. Loading has to fit into it too, on any machine.
    let main = "export const Main = () => { const end = Date.now() + 20000; while (Date.now() < end) {} return null; };\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let options = LoadOptions {
        time_budget: Duration::from_secs(2),
        ..LoadOptions::default()
    };
    let mut engine = QuickJsEngine::load(dir.path(), "src/index.tsx", options).unwrap();
    let error = engine.render_frame("Main", 3).unwrap_err();
    assert!(
        matches!(error, JsError::Timeout { frame: Some(3), .. }),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "frame 3: JS ran longer than 2000 ms");
}

#[test]
fn js_can_be_stopped_from_another_thread() {
    let main = "export const Main = () => { while (true) {} };\n";
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let options = LoadOptions {
        time_budget: Duration::from_secs(60),
        ..LoadOptions::default()
    };
    let stop = Arc::clone(&options.stop);
    let mut engine = QuickJsEngine::load(dir.path(), "src/index.tsx", options).unwrap();
    let start = Instant::now();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        stop.store(true, Ordering::Relaxed);
    });
    let error = engine.render_frame("Main", 0).unwrap_err();
    assert!(matches!(error, JsError::Stopped), "{error:?}");
    assert!(start.elapsed() < Duration::from_secs(30));
}

/// The stack oxmotion gives each engine thread (see `QuickJsEngine`).
const ENGINE_STACK: usize = 16 << 20;

/// Loads the project in `dir` on a thread with the engine's stack and renders frame 0.
fn render_on_engine_thread(main: &'static str) -> Result<oxmotion_core::FrameOutput, JsError> {
    let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", main)]);
    let root = dir.path().to_path_buf();
    std::thread::Builder::new()
        .stack_size(ENGINE_STACK)
        .spawn(move || {
            QuickJsEngine::load(&root, "src/index.tsx", LoadOptions::default())?
                .render_frame("Main", 0)
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn infinite_recursion_hits_the_stack_limit() {
    let error = render_on_engine_thread(RECURSIVE_MAIN).unwrap_err();
    let JsError::Runtime { message, .. } = &error else {
        panic!("expected a runtime error, got {error:?}");
    };
    assert_eq!(message, "RangeError: Maximum call stack size exceeded");
    // Hundreds of <R> levels print as one segment.
    let first_line = error.to_string().lines().next().unwrap().to_string();
    assert!(
        first_line.starts_with("frame 0 · <Main> › <R> ×"),
        "{first_line}"
    );
    assert!(!first_line.contains("<R> › <R>"), "{first_line}");
}

/// Runaway component recursion, and runaway JS recursion while the project loads.
const RECURSIVE_MAIN: &str = "import { Box } from \"oxmotion\";\nconst R = (): any => <Box><R /></Box>;\nexport const Main = () => <R />;\n";
const RECURSIVE_LOAD: &str =
    "const f = (n: number): number => f(n + 1) + 1;\nf(0);\nexport const Main = () => null;\n";

#[test]
fn recursion_on_a_default_size_thread_is_a_range_error() {
    // std::thread::spawn gives 2 MiB, less than the default max_stack_bytes: the limit
    // must shrink to fit the thread instead of letting the process overflow its stack.
    let main = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", RECURSIVE_MAIN)]);
    let load = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", RECURSIVE_LOAD)]);
    let (main_root, load_root) = (main.path().to_path_buf(), load.path().to_path_buf());
    let (render_error, load_error) = std::thread::spawn(move || {
        let render = QuickJsEngine::load(&main_root, "src/index.tsx", LoadOptions::default())
            .unwrap()
            .render_frame("Main", 0)
            .unwrap_err();
        let load = QuickJsEngine::load(&load_root, "src/index.tsx", LoadOptions::default())
            .err()
            .unwrap();
        (render, load)
    })
    .join()
    .unwrap();
    for error in [render_error, load_error] {
        let JsError::Runtime { message, .. } = &error else {
            panic!("expected a runtime error, got {error:?}");
        };
        assert_eq!(message, "RangeError: Maximum call stack size exceeded");
    }
}

#[test]
fn deep_component_trees_render() {
    // 200 nested components, each in its own <Box>: about 400 levels of JS calls.
    let output = render_on_engine_thread(
        "import { Box } from \"oxmotion\";\nconst R = ({ n }: { n: number }): any => (n > 0 ? <Box><R n={n - 1} /></Box> : null);\nexport const Main = () => <R n={200} />;\n",
    )
    .unwrap();
    assert_eq!(output.tree.nodes.len(), 200);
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

#[test]
fn every_kind_of_allocation_hits_the_memory_limit() {
    // When QuickJS has no memory left to build the error object, it throws `null`.
    let loops = [
        "const all: any[] = []; for (;;) all.push({ a: 1 });",
        "let a: any = []; for (;;) a = [a, [1, 2, 3]];",
        "const all: any[] = []; for (let i = 0; ; i++) all.push(() => i);",
        "const m = new Map(); for (let i = 0; ; i++) m.set(i, { i });",
        "const all: string[] = []; for (let i = 0; ; i++) all.push(\"x\".repeat(100) + i);",
    ];
    for body in loops {
        let main = format!("export const Main = () => {{ {body} }};\n");
        let dir = project(&[("src/index.tsx", ENTRY), ("src/Main.tsx", &main)]);
        let options = LoadOptions {
            memory_limit_bytes: 32 * 1024 * 1024,
            ..LoadOptions::default()
        };
        let mut engine = QuickJsEngine::load(dir.path(), "src/index.tsx", options).unwrap();
        let error = engine.render_frame("Main", 0).unwrap_err();
        assert!(
            matches!(error, JsError::OutOfMemory { frame: Some(0), .. }),
            "{body}: {error:?}"
        );
    }
}

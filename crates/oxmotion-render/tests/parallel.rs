mod common;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::gpu;
use oxmotion_render::{Gpu, Project, RenderError, RenderOptions, RenderedFrame};

/// Writes a project with a composition of 40 frames, whose `src/Main.tsx` is `main`.
fn project(main: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    write(
        "src/index.tsx",
        r#"import { Composition } from "oxmotion";
import { Main } from "./Main";
export default <Composition id="Main" component={Main} width={40} height={2} fps={30} durationInFrames={40} />;
"#,
    );
    write("src/Main.tsx", main);
    dir
}

fn load(root: &Path) -> Project {
    load_with(root, None)
}

fn load_with(root: &Path, gpu: Option<Gpu>) -> Project {
    let options = RenderOptions {
        system_fonts: false,
        gpu,
        ..RenderOptions::default()
    };
    Project::load(root, "src/index.tsx", options).unwrap()
}

/// Frame n is n pixels of red. Some frames take longer, so they finish out of order.
const BARS: &str = r#"import { Box, useCurrentFrame } from "oxmotion";
export const Main = () => {
  const frame = useCurrentFrame();
  let sum = 0;
  for (let i = 0; i < (frame % 5) * 20000; i++) sum += i;
  return <Box style={{ width: frame, height: 2, background: "red", zIndex: frame }} />;
};
"#;

fn red_pixels(frame: &RenderedFrame) -> usize {
    let pixels = &frame.pixels.as_ref().unwrap().pixels;
    pixels.chunks(4).filter(|p| p[0] == 255).count() / 2
}

#[test]
fn frames_arrive_in_order_with_their_warnings() {
    let dir = project(BARS);
    let mut cases = vec![(None, 1), (None, 6), (None, 1000)];
    if let Some(gpu) = gpu() {
        cases.push((Some(gpu), 6));
    }
    for (gpu, concurrency) in cases {
        let project = load_with(dir.path(), gpu);
        let mut seen = Vec::new();
        project
            .render_frames(
                "Main",
                3..=39,
                concurrency,
                &AtomicBool::new(false),
                |frame| {
                    assert_eq!(red_pixels(&frame), frame.frame as usize);
                    assert_eq!(frame.warnings.len(), 1);
                    seen.push(frame.frame);
                    Ok::<_, RenderError>(())
                },
            )
            .unwrap();
        assert_eq!(
            seen,
            (3..=39).collect::<Vec<u32>>(),
            "{concurrency} threads"
        );
    }
}

#[test]
fn the_first_failing_frame_is_reported_whatever_finishes_first() {
    let dir = project(
        r#"import { Box, useCurrentFrame } from "oxmotion";
export const Main = () => {
  const frame = useCurrentFrame();
  let sum = 0;
  for (let i = 0; i < 20000 * (20 - frame); i++) sum += i;
  if (frame >= 7) throw new Error("boom " + frame);
  return <Box />;
};
"#,
    );
    let mut good = 0;
    let error = load(dir.path())
        .render_frames("Main", 0..=39, 8, &AtomicBool::new(false), |frame| {
            frame.pixels?;
            good += 1;
            Ok::<_, RenderError>(())
        })
        .unwrap_err();
    assert_eq!(good, 7);
    assert!(error.to_string().contains("boom 7"), "{error}");
}

#[test]
fn cancelling_ends_the_work_soon() {
    let dir = project(BARS);
    let cancelled = AtomicBool::new(false);
    let start = Instant::now();
    let error = load(dir.path())
        .render_frames("Main", 0..=39, 4, &cancelled, |frame| {
            if frame.frame == 2 {
                cancelled.store(true, Ordering::Relaxed);
            }
            Ok::<_, RenderError>(())
        })
        .unwrap_err();
    assert!(matches!(error, RenderError::Cancelled), "{error}");
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn ranges_must_exist() {
    let dir = project(BARS);
    let project = load(dir.path());
    let render = |id: &str, frames| {
        project
            .render_frames(id, frames, 2, &AtomicBool::new(false), |_| {
                Ok::<_, RenderError>(())
            })
            .map_err(|error| error.to_string())
    };
    assert_eq!(
        render("Main", 10..=40),
        Err("composition \"Main\" has 40 frames, so frame 40 doesn't exist".into())
    );
    assert_eq!(
        render("Intro", 0..=1),
        Err("there is no composition \"Intro\"; available: Main".into())
    );
}

#[test]
#[should_panic(expected = "the callback panics")]
fn a_panic_in_the_callback_does_not_hang() {
    let dir = project(BARS);
    let _ = load(dir.path()).render_frames(
        "Main",
        0..=39,
        4,
        &AtomicBool::new(false),
        |_| -> Result<(), RenderError> { panic!("the callback panics") },
    );
}

#[test]
fn messages_come_in_the_order_of_the_frames() {
    let main = r#"import { Box, useCurrentFrame } from "oxmotion";
console.log("loading");
export const Main = () => {
  const frame = useCurrentFrame();
  let sum = 0;
  for (let i = 0; i < (frame % 5) * 20000; i++) sum += i;
  console.log("hello");
  if (frame === 9) throw new Error("boom");
  return <Box />;
};
"#;
    let dir = project(main);
    let options = RenderOptions {
        system_fonts: false,
        ..RenderOptions::default()
    };
    let console = options.js.console.clone();
    let project = Project::load(dir.path(), "src/index.tsx", options).unwrap();
    let loading: Vec<String> = console.take().iter().map(ToString::to_string).collect();
    assert_eq!(loading, ["[log] src/Main.tsx:2:9: loading"]);

    // Every worker loads the project again, but that isn't repeated here.
    let mut logged = Vec::new();
    let result = project.render_frames("Main", 0..=39, 6, &AtomicBool::new(false), |frame| {
        logged.extend(frame.logs.iter().map(ToString::to_string));
        frame.pixels.map(drop)
    });
    assert!(result.is_err());
    let expected: Vec<String> = (0..=9)
        .map(|frame| format!("[log] src/Main.tsx:7:11: frame {frame}: hello"))
        .collect();
    assert_eq!(logged, expected);
    assert!(console.take().is_empty());
}

#[test]
#[ignore = "needs OXMOTION_GPU"]
fn a_gpu_gets_at_most_6_threads() {
    let Some(gpu) = gpu() else { return };
    let dir = project(BARS);
    let default = |project: Project| {
        let composition = project.composition("Main").unwrap();
        project.default_concurrency(composition)
    };
    let on_gpu = default(load_with(dir.path(), Some(gpu)));
    assert_eq!(on_gpu, default(load(dir.path())).min(6));
}

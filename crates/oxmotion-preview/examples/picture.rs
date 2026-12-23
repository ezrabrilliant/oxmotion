//! Saves a picture of the preview window, for the README:
//! `cargo run --release -p oxmotion-preview --example picture -- <project> <frame> <file.png>`

use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::{Key, vec2};
use egui_kittest::Harness;
use oxmotion_preview::{App, Source};
use oxmotion_render::Driver;

fn main() {
    let mut args = std::env::args_os().skip(1);
    let (Some(root), Some(frame), Some(file)) = (args.next(), args.next(), args.next()) else {
        panic!("needs a project, a frame and a file");
    };
    let frame: u32 = frame.to_str().and_then(|f| f.parse().ok()).unwrap();
    let source = Source {
        root: PathBuf::from(root).canonicalize().unwrap(),
        entry: "src/index.tsx".to_string(),
        props: None,
        driver: Some(Driver::Hardware),
    };
    let mut window = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .with_pixels_per_point(1.5)
        .wgpu()
        .build_eframe(|window| App::new(&window.egui_ctx, source).unwrap());
    let wait = |window: &mut Harness<'_, App>| {
        for _ in 0..50 {
            window.step();
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait(&mut window);
    for _ in 0..frame {
        window.key_press(Key::ArrowRight);
    }
    wait(&mut window);
    window.render().unwrap().save(file).unwrap();
}

//! Draws a composition without encoding it, and measures how long that takes:
//!
//! ```sh
//! cargo run --release --package oxmotion-render --example frames -- <project> <composition>
//! ```
//!
//! `--gpu` draws on the GPU. `--encode <file.mp4>` keeps the frames in memory and measures
//! how long FFmpeg takes for them instead. The benchmark (`cargo xtask bench`) uses both.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use oxmotion_encode::{Encoder, VideoEncoder, VideoSettings};
use oxmotion_ffmpeg::Ffmpeg;
use oxmotion_render::{Driver, Gpu, Project, RenderError, RenderOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut gpu = false;
    let mut encode = None;
    let mut names = Vec::new();
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--gpu" => gpu = true,
            "--encode" => encode = Some(arguments.next().ok_or("--encode needs a file")?),
            _ => names.push(argument),
        }
    }
    let [root, id] = &names[..] else {
        return Err("usage: frames <project> <composition> [--gpu] [--encode <file.mp4>]".into());
    };

    let start = Instant::now();
    let options = RenderOptions {
        gpu: gpu.then(|| Gpu::open(Driver::Hardware)).transpose()?,
        ..RenderOptions::default()
    };
    let project = Project::load(Path::new(root), "src/index.tsx", options)?;
    let info = project.composition(id)?;
    let last = info.duration_in_frames - 1;
    let threads = project.default_concurrency(info);
    let mut kept = Vec::new();
    let running = AtomicBool::new(false);
    project.render_frames(id, 0..=last, threads, &running, |frame| {
        let pixels = frame.pixels?;
        if encode.is_some() {
            kept.push(pixels.pixels);
        }
        Ok::<_, RenderError>(())
    })?;
    let Some(output) = encode else {
        println!("{:.3}", start.elapsed().as_secs_f64());
        return Ok(());
    };

    let settings = VideoSettings {
        width: info.width,
        height: info.height,
        fps: info.fps,
        crf: 18,
        encoder: Encoder::X264,
    };
    let start = Instant::now();
    let mut encoder = VideoEncoder::start(&Ffmpeg::find()?, &settings, Path::new(&output))?;
    for frame in &kept {
        encoder.write(frame)?;
    }
    encoder.finish(&running)?.publish()?;
    println!("{:.3}", start.elapsed().as_secs_f64());
    Ok(())
}

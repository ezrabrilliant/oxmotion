use std::io::{IsTerminal, Write};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use clap::{Args, ValueEnum};
use oxmotion_render::{
    EncodeError, Encoder, Event, Ffmpeg, LoadOptions, Progress, Project, RenderOptions, Video,
    WarningLog,
};

use crate::project::{ENTRY, find_project, read_props};
use crate::{CliError, gpu, print_error, print_logs, signals, types};

#[derive(Args)]
pub struct RenderArgs {
    /// The id of the <Composition> to render
    composition: String,

    /// Where to write the video [default: out/<composition>.mp4]
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// How many frames to render at once [default: the number of processor cores - 1; with
    /// --gpu at most 6, and fewer if they are larger than 1920x1080]
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u16).range(1..))]
    concurrency: Option<u16>,

    /// Props that override defaultProps: a JSON object, or a file that contains one
    #[arg(long, value_name = "JSON|FILE")]
    props: Option<String>,

    /// Render only the frames from A to B, both included; the first frame is 0
    #[arg(long, value_name = "A-B", value_parser = parse_frames)]
    frames: Option<RangeInclusive<u32>>,

    /// H.264 quality, from 0 (lossless) to 51 (worst)
    #[arg(long, value_name = "N", default_value_t = 18, value_parser = clap::value_parser!(u8).range(0..=51))]
    crf: u8,

    /// What encodes the video. The chips that are made for it leave the processor free for
    /// drawing, and their files can be a little larger
    #[arg(long, value_enum, default_value_t = EncoderName::X264)]
    encoder: EncoderName,

    /// Draw on the GPU instead of the processor
    #[arg(long)]
    gpu: bool,

    /// Treat warnings as errors
    #[arg(long)]
    strict: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum EncoderName {
    /// On the processor. It works everywhere
    X264,
    /// NVENC, in NVIDIA graphics cards
    Nvenc,
    /// Quick Sync, in Intel processors and graphics cards
    Qsv,
}

impl From<EncoderName> for Encoder {
    fn from(name: EncoderName) -> Self {
        match name {
            EncoderName::X264 => Encoder::X264,
            EncoderName::Nvenc => Encoder::Nvenc,
            EncoderName::Qsv => Encoder::QuickSync,
        }
    }
}

/// What to do if a chip can't encode the video, if this is the error.
pub fn encoder_advice(error: &EncodeError) -> Option<String> {
    let EncodeError::Hardware { encoder, .. } = error else {
        return None;
    };
    let needs = match encoder {
        // The smallest and largest size are those of an RTX 40, and others have similar ones.
        Encoder::Nvenc => {
            "It needs an NVIDIA graphics card with a current driver, and a video of at least \
             146x50 and at most 4096x4096 pixels. "
        }
        Encoder::QuickSync => "It needs a processor or graphics card from Intel with its driver. ",
        Encoder::X264 => "",
    };
    Some(format!(
        "{needs}Without --encoder, oxmotion encodes on the processor"
    ))
}

fn parse_frames(text: &str) -> Result<RangeInclusive<u32>, String> {
    let frames = text
        .split_once('-')
        .and_then(|(first, last)| Some(first.parse().ok()?..=last.parse().ok()?))
        .ok_or("write the first and the last frame, for example 0-89")?;
    if frames.is_empty() {
        return Err("the first frame must not come after the last one".to_string());
    }
    Ok(frames)
}

pub fn run(args: RenderArgs) -> Result<(), CliError> {
    let mut video = Video::new(
        &args.composition,
        args.output
            .unwrap_or_else(|| Path::new("out").join(format!("{}.mp4", args.composition))),
    );
    let is_mp4 = |extension: &std::ffi::OsStr| extension.eq_ignore_ascii_case("mp4");
    if !video.output.extension().is_some_and(is_mp4) {
        return Err(CliError::Usage(format!(
            "the output needs a name that ends in .mp4, such as out/video.mp4 (got {})",
            video.output.display()
        )));
    }
    video.frames = args.frames;
    video.crf = args.crf;
    video.encoder = args.encoder.into();
    video.strict = args.strict;
    video.concurrency = args.concurrency.map(usize::from);
    let root = find_project(ENTRY)?;
    let input_props = args.props.as_deref().map(read_props).transpose();
    let input_props = input_props.map_err(CliError::Usage)?;
    types::update(&root);
    // First of all, so that nobody waits for a video that can't be written.
    let ffmpeg = Ffmpeg::find().map_err(|e| CliError::Usage(e.to_string()))?;
    let gpu = gpu::open(args.gpu)?;
    let cancelled = Arc::new(AtomicBool::new(false));
    signals::cancel_on_signal(&cancelled)
        .map_err(|e| CliError::Usage(format!("can't listen for Ctrl+C: {e}")))?;
    let options = RenderOptions {
        js: LoadOptions {
            input_props,
            // A frame can take long, or wait for the picture of a video.
            stop: Arc::clone(&cancelled),
            ..LoadOptions::default()
        },
        gpu: gpu.clone(),
        ..RenderOptions::default()
    };

    let console = options.js.console.clone();
    let project = Project::load(&root, ENTRY, options);
    print_logs(&console);
    let project = project?;
    let mut warnings = WarningLog::default();
    let mut line = ProgressLine::new();
    let rendered =
        project.render_video(
            &video,
            &ffmpeg,
            &cancelled,
            &mut warnings,
            |event| match event {
                Event::Log(message) => {
                    line.clear();
                    print_error(format_args!("{message}\n"));
                }
                Event::Progress(progress) => line.show(progress),
                Event::Sound => line.show_sound(),
            },
        );
    match rendered {
        Ok(_) => line.end(),
        Err(_) => line.clear(),
    }
    // The warnings come out even when the render fails, since they explain it.
    gpu::report_fallback(gpu.as_ref());
    print_error(&warnings);
    let frames = rendered?;

    let info = project.composition(&video.composition)?;
    let noun = if frames == 1 { "frame" } else { "frames" };
    // The video is written already, so a stdout that has been closed isn't an error.
    let _ = writeln!(
        std::io::stdout(),
        "{} ({}x{}, {frames} {noun}, {:.2} s)",
        video.output.display(),
        info.width,
        info.height,
        f64::from(frames) / info.fps,
    );
    Ok(())
}

/// Shows how far the render is, in one line that changes. Only on a terminal: in a log
/// file it would be noise.
struct ProgressLine {
    start: Instant,
    shown: Option<Instant>,
}

impl ProgressLine {
    fn new() -> Self {
        ProgressLine {
            start: Instant::now(),
            shown: None,
        }
    }

    fn show(&mut self, progress: Progress) {
        let recent = self.shown.is_some_and(|at| at.elapsed().as_millis() < 100);
        // The last frame is always drawn, so the line doesn't stop short of the end.
        let last = progress.written == progress.total;
        if !std::io::stderr().is_terminal() || (recent && !last) {
            return;
        }
        self.shown = Some(Instant::now());
        let Progress { written, total } = progress;
        let speed = f64::from(written) / self.start.elapsed().as_secs_f64();
        print_error(format_args!(
            "\rframe {written} of {total}  {speed:.0} frames/s   "
        ));
    }

    /// Stands behind the last frame.
    fn show_sound(&self) {
        if self.shown.is_some() {
            print_error("adding the sound");
        }
    }

    /// Keeps the last line on the screen, and moves below it.
    fn end(&self) {
        if self.shown.is_some() {
            print_error("\n");
        }
    }

    /// Removes the line. The next `show` draws it again.
    fn clear(&mut self) {
        if self.shown.take().is_some() {
            print_error(format_args!("\r{:60}\r", ""));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_a_range_with_both_ends() {
        assert_eq!(parse_frames("0-89"), Ok(0..=89));
        assert_eq!(parse_frames("7-7"), Ok(7..=7));
        for wrong in ["", "5", "-5", "5-", "a-b", "0..9"] {
            assert_eq!(
                parse_frames(wrong),
                Err("write the first and the last frame, for example 0-89".into()),
                "{wrong}"
            );
        }
        assert_eq!(
            parse_frames("9-3"),
            Err("the first frame must not come after the last one".into())
        );
    }
}

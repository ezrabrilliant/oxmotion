use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use oxmotion_render::{
    FrameRenderer, LoadOptions, RenderOptions, WarningLog, encode_png, on_render_thread,
};

use crate::project::{ENTRY, find_project, read_props};
use crate::{CliError, gpu, print_error, print_logs, types};

#[derive(Args)]
pub struct StillArgs {
    /// The id of the <Composition> to render
    composition: String,

    /// The frame to render; the first one is 0
    #[arg(long, default_value_t = 0)]
    frame: u32,

    /// Where to write the image [default: out/<composition>.png]
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Props that override defaultProps: a JSON object, or a file that contains one
    #[arg(long, value_name = "JSON|FILE")]
    props: Option<String>,

    /// Draw on the GPU instead of the processor
    #[arg(long)]
    gpu: bool,
}

pub fn run(args: &StillArgs) -> Result<(), CliError> {
    let output = match &args.output {
        Some(path) => path.clone(),
        None => Path::new("out").join(format!("{}.png", args.composition)),
    };
    let is_png = |extension: &std::ffi::OsStr| extension.eq_ignore_ascii_case("png");
    if !output.extension().is_some_and(is_png) {
        return Err(CliError::Usage(format!(
            "a still is a PNG image, so the output needs a name that ends in .png, such as out/still.png (got {})",
            output.display()
        )));
    }
    let root = find_project(ENTRY)?;
    let input_props = args
        .props
        .as_deref()
        .map(read_props)
        .transpose()
        .map_err(CliError::Usage)?;
    let gpu = gpu::open(args.gpu)?;
    let options = RenderOptions {
        js: LoadOptions {
            input_props,
            ..LoadOptions::default()
        },
        gpu: gpu.clone(),
        raster_threads: extra_threads(),
        ..RenderOptions::default()
    };

    types::update(&root);
    let console = options.js.console.clone();
    let mut warnings = WarningLog::default();
    let rendered = on_render_thread(|| {
        let loaded = FrameRenderer::load(&root, ENTRY, options);
        // Before the frame, which has a limit of its own for its messages.
        print_logs(&console);
        let mut renderer = loaded?;
        warnings.add(renderer.load_warnings().iter().cloned());
        let mut found = Vec::new();
        let pixels = renderer.render(&args.composition, args.frame, &mut found);
        warnings.add(found);
        pixels
    });
    // Messages and warnings come out even when the render fails, since they explain it.
    print_logs(&console);
    gpu::report_fallback(gpu.as_ref());
    print_error(&warnings);
    let pixels = rendered?;

    write(&output, &encode_png(&pixels))
        .map_err(|e| CliError::Usage(format!("can't write {}: {e}", output.display())))?;
    // The image is written already, so a stdout that has been closed isn't an error.
    let _ = writeln!(
        std::io::stdout(),
        "{} ({}x{}, frame {})",
        output.display(),
        pixels.width,
        pixels.height,
        args.frame
    );
    Ok(())
}

/// One frame can use every core: this thread and one more for each of the others.
fn extra_threads() -> u16 {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    u16::try_from(cores - 1).unwrap_or(u16::MAX)
}

fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, bytes)
}

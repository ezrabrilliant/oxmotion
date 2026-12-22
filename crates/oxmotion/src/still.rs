use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use oxmotion_render::{
    FrameRenderer, LoadOptions, RenderError, RenderOptions, WarningLog, encode_png,
    on_render_thread,
};

use crate::CliError;

/// The file that registers the compositions.
const ENTRY: &str = "src/index.tsx";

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
    let root = std::env::current_dir()
        .map_err(|e| CliError::Usage(format!("can't find the current folder: {e}")))?;
    if !root.join(ENTRY).is_file() {
        return Err(CliError::Usage(format!(
            "there is no {ENTRY} in {}; run oxmotion in your project's folder",
            root.display()
        )));
    }
    let options = RenderOptions {
        js: LoadOptions {
            input_props: args.props.as_deref().map(read_props).transpose()?,
            ..LoadOptions::default()
        },
        raster_threads: extra_threads(),
        ..RenderOptions::default()
    };

    let mut warnings = WarningLog::default();
    let rendered = on_render_thread(|| {
        let mut renderer = FrameRenderer::load(&root, ENTRY, options)?;
        warnings.add(renderer.load_warnings().iter().cloned());
        let frame = renderer.render(&args.composition, args.frame)?;
        warnings.add(frame.warnings);
        Ok::<_, RenderError>(frame.pixels)
    });
    // The warnings come out even when the render fails, since they explain it.
    eprint!("{warnings}");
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

/// `--props` is JSON when it starts with `{` or `[`, and a file name otherwise. A byte
/// order mark at the start of the text is skipped, as PowerShell 5.1 writes one.
fn read_props(props: &str) -> Result<serde_json::Value, CliError> {
    let (text, origin) = if props.trim_start().starts_with(['{', '[']) {
        (props.to_string(), "--props".to_string())
    } else {
        let bytes = std::fs::read(props)
            .map_err(|e| CliError::Usage(format!("can't read the props file {props}: {e}")))?;
        let text = String::from_utf8(bytes).map_err(|_| {
            CliError::Usage(format!(
                "can't read the props file {props}: it isn't UTF-8; save it as UTF-8"
            ))
        })?;
        (text, props.to_string())
    };
    let json = text.strip_prefix('\u{feff}').unwrap_or(&text);
    serde_json::from_str(json)
        .map_err(|e| CliError::Usage(format!("{origin} isn't valid JSON: {e}")))
}

fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, bytes)
}

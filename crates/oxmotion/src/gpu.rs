use oxmotion_render::{Driver, Gpu, GpuError, RasterError};

use crate::{CliError, print_error};

/// What to do about a GPU that can't be used.
pub const WITHOUT: &str = "Without --gpu, oxmotion draws on the processor";

/// What to do about an error of the GPU, if this is one.
pub fn advice(error: &RasterError) -> Option<String> {
    let first = match error {
        RasterError::Gpu { .. } => "For a video, try --concurrency 1. ",
        RasterError::GpuMemory { .. } => {
            "Fewer frames at once need less: `oxmotion render` has --concurrency for that. "
        }
        RasterError::GpuFrameSize { .. } => "",
        _ => return None,
    };
    Some(format!("{first}{WITHOUT}"))
}

/// Opens the GPU if `--gpu` was given, and says which one it is.
pub fn open(wanted: bool) -> Result<Option<Gpu>, CliError> {
    if !wanted {
        return Ok(None);
    }
    let opened = Driver::from_env().and_then(|driver| Gpu::open(driver.unwrap_or_default()));
    let gpu = opened.map_err(|error| {
        CliError::Usage(match error {
            GpuError::Driver(_) => error.to_string(),
            _ => format!("{error}. {WITHOUT}"),
        })
    })?;
    print_error(format_args!("GPU: {}\n", gpu.name()));
    Ok(Some(gpu))
}

pub fn report_fallback(gpu: Option<&Gpu>) {
    if let Some(count) = gpu.map(Gpu::cpu_frames).filter(|n| *n > 0) {
        print_error(format_args!(
            "GPU filter limit exceeded. Frames drawn on the processor: {count}\n"
        ));
    }
}

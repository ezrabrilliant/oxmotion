use oxmotion_render::{Driver, Gpu, GpuError};

use crate::{CliError, print_error};

/// Opens the GPU if `--gpu` was given, and says which one it is.
pub fn open(wanted: bool) -> Result<Option<Gpu>, CliError> {
    if !wanted {
        return Ok(None);
    }
    let opened = Driver::from_env().and_then(|driver| Gpu::open(driver.unwrap_or_default()));
    let gpu = opened.map_err(|error| {
        CliError::Usage(match error {
            GpuError::Driver(_) => error.to_string(),
            _ => format!("{error}. Without --gpu, oxmotion draws on the processor"),
        })
    })?;
    print_error(format_args!("GPU: {}\n", gpu.name()));
    Ok(Some(gpu))
}

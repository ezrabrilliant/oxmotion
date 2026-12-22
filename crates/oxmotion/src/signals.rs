//! Turns the signals that ask a render to stop into the flag that the render checks.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Sets `cancelled` when the user or the system asks the program to stop: Ctrl+C, and on
/// Unix also SIGTERM, which `kill` and CI runners send.
#[cfg(unix)]
pub fn cancel_on_signal(cancelled: &Arc<AtomicBool>) -> std::io::Result<()> {
    use signal_hook::consts::{SIGINT, SIGTERM};

    // SIGHUP isn't caught: a closed terminal should stop the program, but `nohup` makes the
    // program ignore it, and an ignored signal stays ignored when it isn't caught here.
    for signal in [SIGINT, SIGTERM] {
        signal_hook::flag::register(signal, Arc::clone(cancelled))?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn cancel_on_signal(cancelled: &Arc<AtomicBool>) -> std::io::Result<()> {
    use std::sync::atomic::Ordering;

    let handler = Arc::clone(cancelled);
    ctrlc::set_handler(move || handler.store(true, Ordering::Relaxed))
        .map_err(std::io::Error::other)
}

//! Development tasks, run with `cargo xtask <task>`.

mod bench;

use std::process::{Command, ExitCode};

const USAGE: &str = "\
Usage: cargo xtask <task>

Tasks:
  bless      accept the current output of tests/scenes/ as the new tests/snapshots/
  test-gpu   run every test that can draw on the GPU, with FFmpeg; OXMOTION_GPU=software
             uses a driver that needs no GPU
  bench      compare export times with Remotion's; see bench/README.md";

fn main() -> ExitCode {
    let task = std::env::args().nth(1);
    match task.as_deref() {
        Some("bless") => bless(),
        Some("test-gpu") => test_gpu(),
        Some("bench") => match bench::run(std::env::args().skip(2)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Runs the scene tests in a mode where they write snapshots instead of comparing.
fn bless() -> ExitCode {
    if !cfg!(target_arch = "x86_64") {
        eprintln!(
            "bless only runs on x86-64: the committed pixels come from x86-64, and other \
             processors may round differently"
        );
        return ExitCode::from(2);
    }
    let blessed = run(cargo()
        .args(["test", "--package", "oxmotion-render", "--test", "scenes"])
        .env("OXMOTION_BLESS", "1")
        .env("INSTA_UPDATE", "always")
        .env("INSTA_FORCE_PASS", "1"));
    if blessed == ExitCode::SUCCESS {
        println!("Review the changes with: git diff --stat tests/snapshots");
    }
    blessed
}

/// Runs the tests of the crates that draw. They use the GPU because `OXMOTION_GPU` is set.
fn test_gpu() -> ExitCode {
    let driver = std::env::var_os("OXMOTION_GPU").unwrap_or_else(|| "hardware".into());
    run(cargo()
        .args(["test", "--locked", "--package", "oxmotion-raster"])
        .args(["--package", "oxmotion-render", "--package", "oxmotion"])
        .args(["--", "--include-ignored"])
        .env("OXMOTION_GPU", driver))
}

fn cargo() -> Command {
    Command::new(env!("CARGO"))
}

fn run(command: &mut Command) -> ExitCode {
    match command.status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("can't run cargo: {error}");
            ExitCode::FAILURE
        }
    }
}

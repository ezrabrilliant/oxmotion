//! Development tasks, run with `cargo xtask <task>`.

use std::process::{Command, ExitCode};

const USAGE: &str = "\
Usage: cargo xtask <task>

Tasks:
  bless    accept the current output of tests/scenes/ as the new tests/snapshots/";

fn main() -> ExitCode {
    let task = std::env::args().nth(1);
    match task.as_deref() {
        Some("bless") => bless(),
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
    let status = Command::new(env!("CARGO"))
        .args(["test", "--package", "oxmotion-render", "--test", "scenes"])
        .env("OXMOTION_BLESS", "1")
        .env("INSTA_UPDATE", "always")
        .env("INSTA_FORCE_PASS", "1")
        .status();
    match status {
        Ok(status) if status.success() => {
            println!("Review the changes with: git diff --stat tests/snapshots");
            ExitCode::SUCCESS
        }
        Ok(_) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("can't run cargo: {error}");
            ExitCode::FAILURE
        }
    }
}

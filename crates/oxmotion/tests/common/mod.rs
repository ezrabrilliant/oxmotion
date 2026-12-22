use std::path::Path;
use std::process::Command;

/// Writes a project whose `src/index.tsx` is `index`.
pub fn write_project(index: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/index.tsx"), index).unwrap();
    dir
}

/// The program, ready to run in `folder`.
pub fn command(folder: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_oxmotion"));
    command.current_dir(folder).args(args);
    command
}

pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Runs `oxmotion` in `folder`.
pub fn oxmotion(folder: &Path, args: &[&str]) -> Output {
    run(&mut command(folder, args))
}

pub fn run(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap().replace('\\', "/");
    Output {
        code: output.status.code().unwrap(),
        stdout: text(output.stdout),
        stderr: text(output.stderr),
    }
}

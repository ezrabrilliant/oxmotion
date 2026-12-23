mod common;

use std::path::Path;

use common::{command, oxmotion, run, write_project};

const NEW: &str = "\
Made a project in my-video. To see it and to change it:

  cd my-video
  oxmotion preview

To make the video:

  oxmotion render Intro
";

fn names(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    let name = |entry: std::io::Result<std::fs::DirEntry>| entry.unwrap().file_name();
    let mut names: Vec<_> = entries
        .map(|entry| name(entry).into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_new_project_can_be_rendered() {
    let dir = tempfile::tempdir().unwrap();
    let output = oxmotion(dir.path(), &["new", "my-video"]);
    assert_eq!(
        (output.code, &*output.stdout),
        (0, NEW),
        "{}",
        output.stderr
    );
    let project = dir.path().join("my-video");
    let expected = [".gitignore", ".oxmotion", "public", "src", "tsconfig.json"];
    assert_eq!(names(&project), expected);
    // git leaves the types out, whatever the project's own .gitignore says.
    let ignored = std::fs::read_to_string(project.join(".oxmotion/.gitignore")).unwrap();
    assert_eq!(ignored, "*\n");
    assert!(project.join(".oxmotion/types/index.d.ts").exists());

    let output = oxmotion(&project, &["still", "Intro", "--frame", "60"]);
    let expected = (0, "out/Intro.png (1920x1080, frame 60)\n", "");
    assert_eq!((output.code, &*output.stdout, &*output.stderr), expected);
}

#[test]
fn the_folder_can_exist_if_it_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("mine")).unwrap();
    let output = oxmotion(dir.path(), &["new", "mine"]);
    assert_eq!(output.code, 0, "{}", output.stderr);

    // As after `git init`.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    let output = oxmotion(dir.path(), &["new", "."]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert!(!output.stdout.contains("cd "), "{}", output.stdout);
    assert!(dir.path().join("src/index.tsx").exists());
}

#[test]
fn nothing_is_overwritten() {
    let dir = write_project("mine");
    let output = oxmotion(dir.path(), &["new", "."]);
    assert_eq!(output.code, 2);
    assert_eq!(
        output.stderr,
        "error: . isn't empty, so nothing was written; name a new folder\n"
    );
    assert_eq!(names(dir.path()), ["src"]);

    let output = oxmotion(dir.path(), &["new", "src/index.tsx"]);
    assert_eq!(output.code, 2);
    let expected = "error: can't write to src/index.tsx: ";
    assert!(output.stderr.starts_with(expected), "{}", output.stderr);
    let text = std::fs::read_to_string(dir.path().join("src/index.tsx")).unwrap();
    assert_eq!(text, "mine");
}

/// `oxmotion preview` with a GPU driver that doesn't exist, so that it ends before it opens
/// a window.
fn preview(folder: &Path, args: &[&str]) -> (i32, String) {
    let mut command = command(folder, &["preview"]);
    let output = run(command.args(args).env("OXMOTION_GPU", "none"));
    assert_eq!(output.stdout, "");
    (output.code, output.stderr)
}

const NO_DRIVER: &str = "error: OXMOTION_GPU must be hardware or software (got \"none\")\n";

#[test]
fn a_clone_gets_its_types_with_the_first_render() {
    let dir = write_project("throw new Error('stop');");
    std::fs::write(dir.path().join("tsconfig.json"), "{}").unwrap();
    for command in ["still", "render"] {
        let output = oxmotion(dir.path(), &[command, "Main"]);
        assert_ne!(output.code, 0);
        let types = dir.path().join(".oxmotion");
        assert!(types.join("types/index.d.ts").exists(), "{command}");
        std::fs::remove_dir_all(types).unwrap();
    }
}

#[test]
fn the_preview_brings_the_types_up_to_date() {
    let dir = write_project("");
    assert_eq!(preview(dir.path(), &[]), (2, NO_DRIVER.to_string()));
    // Without a tsconfig.json, nothing would use them.
    assert_eq!(names(dir.path()), ["src"]);

    std::fs::write(dir.path().join("tsconfig.json"), "{}").unwrap();
    let types = dir.path().join(".oxmotion/types");
    std::fs::create_dir_all(&types).unwrap();
    std::fs::write(types.join("index.d.ts"), "old").unwrap();
    assert_eq!(preview(dir.path(), &[]), (2, NO_DRIVER.to_string()));
    let text = std::fs::read_to_string(types.join("index.d.ts")).unwrap();
    assert!(text.contains("useCurrentFrame"), "{text}");
}

#[test]
fn wrong_arguments_of_the_preview_exit_with_2() {
    let dir = write_project("");
    for (args, message) in [
        (
            &["src/other.tsx"][..],
            "error: there is no src/other.tsx in ",
        ),
        (
            &["--props", "[1]"],
            "error: --props must be a JSON object\n",
        ),
        (
            &["--props", "none.json"],
            "error: can't read the props file none.json: ",
        ),
    ] {
        let (code, error) = preview(dir.path(), args);
        assert_eq!(code, 2);
        assert!(error.starts_with(message), "{error}");
    }
    std::fs::write(dir.path().join("src/other.tsx"), "").unwrap();
    let (_, error) = preview(dir.path(), &["./src/other.tsx"]);
    assert_eq!(error, NO_DRIVER);
}

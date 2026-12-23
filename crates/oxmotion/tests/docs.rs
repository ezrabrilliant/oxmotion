//! The examples in README.md and docs/reference.md work, and the reference leaves nothing out.

#[allow(dead_code)]
mod common;
#[path = "../../../xtask/src/docs.rs"]
#[allow(dead_code)]
mod docs;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::oxmotion;
use docs::{CELL, Example};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn reference() -> String {
    fs::read_to_string(repo().join("docs/reference.md")).unwrap()
}

/// A project with the examples, and the pictures and the font that they name.
fn project() -> (tempfile::TempDir, docs::Compositions) {
    let dir = tempfile::tempdir().unwrap();
    let compositions = docs::write(&repo(), dir.path()).unwrap();
    let public = dir.path().join("public");
    fs::create_dir(&public).unwrap();
    for (from, to) in [
        ("tests/images/photo.jpg", "photo.jpg"),
        ("tests/images/badge.svg", "logo.svg"),
        ("tests/fonts/Quicksand.ttf", "Brand.ttf"),
    ] {
        fs::copy(repo().join(from), public.join(to)).unwrap();
    }
    (dir, compositions)
}

/// Draws frame 40 of a composition, and checks that each example can be seen.
fn check_picture(folder: &Path, id: &str, examples: &[Example]) {
    let output = oxmotion(folder, &["still", id, "--frame", "40"]);
    assert_eq!((output.code, &*output.stderr), (0, ""));
    let file = fs::File::open(folder.join(format!("out/{id}.png"))).unwrap();
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    let (width, height) = CELL;
    assert_eq!(info.width as usize, width * examples.len());
    assert_eq!(info.color_type, png::ColorType::Rgba);
    for (index, example) in examples.iter().enumerate() {
        let colours: BTreeSet<&[u8; 4]> = (0..height)
            .flat_map(|y| {
                let start = (y * width * examples.len() + index * width) * 4;
                pixels[start..start + width * 4].as_chunks().0
            })
            .collect();
        assert_eq!(colours.len() > 1, example.visible, "{}", example.name);
    }
}

#[test]
fn the_examples_can_be_drawn() {
    let (dir, compositions) = project();
    check_picture(dir.path(), "Pictures", &compositions.pictures);
}

#[test]
#[ignore = "needs FFmpeg"]
fn the_examples_can_be_rendered() {
    let (dir, compositions) = project();
    for (source, name) in [
        ("sine=d=4", "music.mp3"),
        ("sine=d=1", "whoosh.wav"),
        ("testsrc2=s=320x180:r=30:d=4", "clip.mp4"),
        ("testsrc2=s=320x180:r=25:d=1", "background.webm"),
    ] {
        let status = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", source])
            .arg(dir.path().join("public").join(name))
            .status()
            .unwrap();
        assert!(status.success(), "{name}");
    }
    check_picture(dir.path(), "Media", &compositions.media);
    for id in ["Pictures", "Media", "Intro", "Outro"] {
        let output = oxmotion(dir.path(), &["render", id, "--strict"]);
        assert_eq!((output.code, &*output.stderr), (0, ""), "{id}");
    }
}

/// Each package on crates.io has to contain the licences, and only gets files of its own folder.
#[test]
fn every_crate_has_the_licenses() {
    for name in ["LICENSE-MIT", "LICENSE-APACHE"] {
        let expected = fs::read_to_string(repo().join(name)).unwrap();
        for folder in fs::read_dir(repo().join("crates")).unwrap() {
            let folder = folder.unwrap().path();
            if folder.is_dir() {
                let copy = fs::read_to_string(folder.join(name)).unwrap_or_default();
                assert!(copy == expected, "{}", folder.join(name).display());
            }
        }
    }
}

#[test]
fn the_reference_has_every_export() {
    let reference = reference();
    let mut names = docs::exports(&repo()).unwrap();
    assert!(names.contains(&"Fill".to_string()) && names.contains(&"spring".to_string()));
    names.extend(docs::exported_types(&repo()).unwrap());
    for name in names {
        let is_there = [
            format!("`{name}`"),
            format!("`{name}("),
            format!("`<{name}>`"),
        ]
        .iter()
        .any(|code| reference.contains(code));
        assert!(is_there, "{name}");
    }
}

/// The names in the declarations that `oxmotion new` writes are those in the tables.
#[test]
fn the_reference_has_every_style() {
    let dir = tempfile::tempdir().unwrap();
    let output = oxmotion(dir.path(), &["new", "project"]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    let types = dir.path().join("project/.oxmotion/types/style.d.ts");
    let types = fs::read_to_string(types).unwrap();
    let expected: BTreeSet<&str> = types
        .lines()
        .filter_map(|line| Some(line.strip_prefix('\t')?.split_once("?:")?.0))
        .collect();
    assert!(expected.contains("borderRadius"));

    let reference = reference();
    let (_, styles) = reference.split_once("\n## Styles\n").unwrap();
    let (styles, _) = styles.split_once("\n## ").unwrap();
    let mut listed = BTreeSet::new();
    let is_row = |line: &&str| line.starts_with("| ") && !line.starts_with("| | ");
    for row in styles.lines().filter(is_row) {
        let cell = row.trim_end_matches(" |").rsplit(" | ").next().unwrap();
        // The values of a property are in parentheses.
        let mut depth = 0;
        let names: String = cell
            .chars()
            .filter(|&c| {
                depth += i32::from(c == '(');
                let is_outside = depth == 0;
                depth -= i32::from(c == ')');
                is_outside
            })
            .collect();
        let names = names.split('`').skip(1).step_by(2);
        listed.extend(names.map(str::to_string));
    }
    let listed: BTreeSet<&str> = listed.iter().map(String::as_str).collect();
    assert_eq!(listed, expected);
}

#[test]
fn the_reference_has_every_option() {
    let reference = reference();
    let (_, commands) = reference.split_once("\n## Commands\n").unwrap();
    let help = oxmotion(Path::new("."), &["--help"]).stdout;
    let (_, list) = help.split_once("Commands:\n").unwrap();
    let names = list
        .lines()
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_whitespace().next())
        .filter(|&name| name != "help");
    for name in names {
        assert!(commands.contains(&format!("`oxmotion {name}")), "{name}");
        let help = oxmotion(Path::new("."), &[name, "--help"]).stdout;
        for option in help.split_whitespace().filter(|word| {
            word.strip_prefix("--")
                .is_some_and(|name| name.starts_with(char::is_alphabetic) && name != "help")
        }) {
            let option = option.trim_end_matches(&[';', ',', '.'][..]);
            assert!(commands.contains(&format!("`{option}")), "{name} {option}");
        }
    }
}

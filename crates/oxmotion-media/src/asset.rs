use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Why a file named in the project's code can't be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AssetError {
    #[error("{path} is a web address; download the file into public/ and use staticFile()")]
    Url { path: String },

    #[error("data: addresses can't be used; save the file in public/ and use staticFile()")]
    Data,

    /// `<Svg src="<svg …>">`.
    #[error("this is the text of a drawing, not its path; save it in public/ and use staticFile()")]
    Markup,

    #[error(
        "{path} isn't a path inside the project; write it relative to the project folder, with forward slashes"
    )]
    OutsideProject { path: String },

    #[error("{path} doesn't exist")]
    NotFound { path: String },

    /// The path was written without `staticFile()`.
    #[error("{path} doesn't exist, but public/{path} does; write staticFile({path:?})")]
    InPublic { path: String },

    /// Windows and macOS would open the file anyway, but Linux wouldn't.
    #[error("{path} doesn't exist, but {actual} does; upper and lower case must match")]
    WrongCase { path: String, actual: String },

    #[error("{path} is a folder, not a file")]
    Folder { path: String },

    #[error("can't read {path}: {message}")]
    Unreadable { path: String, message: String },
}

/// Reads a file of the project at `root`. `path` is relative to `root` and uses forward
/// slashes, like the paths `staticFile()` returns. Symbolic links are followed, as they
/// are for the project's TSX files, so a link inside the project may point to a file
/// outside it.
pub fn read_asset(root: &Path, path: &str) -> Result<Vec<u8>, AssetError> {
    let file = locate(root, path)?;
    fs::read(&file).map_err(|error| unreadable(path, &error))
}

pub(crate) fn unreadable(path: &str, error: &io::Error) -> AssetError {
    AssetError::Unreadable {
        path: path.to_string(),
        message: error.to_string(),
    }
}

/// A folder that can't be listed is missing only when the error says so. Any other
/// error, such as no permission, is reported as it is.
fn folder_error(path: &str, error: &io::Error) -> AssetError {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => AssetError::NotFound {
            path: path.to_string(),
        },
        _ => unreadable(path, error),
    }
}

/// The name in `entries` that matches `name`: the exact spelling if the folder has it,
/// otherwise a spelling that differs only in case. `None` when nothing matches. An
/// entry that can't be read is an error.
fn find_child(
    entries: impl IntoIterator<Item = io::Result<OsString>>,
    name: &str,
    path: &str,
) -> Result<Option<String>, AssetError> {
    let mut other_case = None;
    for entry in entries {
        let entry = entry.map_err(|error| unreadable(path, &error))?;
        // A name that isn't valid UTF-8 can't match the UTF-8 name we look for.
        let Some(entry) = entry.to_str() else {
            continue;
        };
        if entry == name {
            return Ok(Some(name.to_string()));
        }
        if entry.to_lowercase() == name.to_lowercase() {
            other_case = Some(entry.to_string());
        }
    }
    Ok(other_case)
}

/// Finds the file that `path` names, as `read_asset` does.
pub(crate) fn locate(root: &Path, path: &str) -> Result<PathBuf, AssetError> {
    match walk(root, path) {
        // Windows would only say that it can't be accessed.
        Ok(file) if file.is_dir() => Err(AssetError::Folder { path: path.into() }),
        Err(AssetError::NotFound { path }) => {
            let public = walk(root, &format!("public/{path}"));
            Err(if public.is_ok_and(|file| file.is_file()) {
                AssetError::InPublic { path }
            } else {
                AssetError::NotFound { path }
            })
        }
        result => result,
    }
}

/// Walks down from `root` one name at a time, comparing each name with what the folder
/// really contains.
fn walk(root: &Path, path: &str) -> Result<PathBuf, AssetError> {
    let owned = || path.to_string();
    if path.starts_with("data:") {
        return Err(AssetError::Data);
    }
    if path.trim_start().starts_with('<') {
        return Err(AssetError::Markup);
    }
    if path.contains("://") {
        return Err(AssetError::Url { path: owned() });
    }
    let names: Vec<&str> = path
        .split('/')
        .filter(|n| !matches!(*n, "" | "."))
        .collect();
    // `\` and `:` could name another folder or drive on Windows.
    let escapes = |name: &&str| *name == ".." || name.contains(['\\', ':', '\0']);
    if path.starts_with('/') || names.iter().any(escapes) {
        return Err(AssetError::OutsideProject { path: owned() });
    }
    if names.is_empty() {
        return Err(AssetError::NotFound { path: owned() });
    }

    let mut file = root.to_path_buf();
    let mut actual = Vec::with_capacity(names.len());
    for name in &names {
        // An empty root means the current folder; `read_dir("")` fails.
        let folder = if file.as_os_str().is_empty() {
            Path::new(".")
        } else {
            file.as_path()
        };
        let entries = fs::read_dir(folder)
            .map_err(|error| folder_error(path, &error))?
            .map(|entry| entry.map(|entry| entry.file_name()));
        let found = find_child(entries, name, path)?
            .ok_or_else(|| AssetError::NotFound { path: owned() })?;
        file.push(&found);
        actual.push(found);
    }
    if actual != names {
        return Err(AssetError::WrongCase {
            path: owned(),
            actual: actual.join("/"),
        });
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("public/fonts")).unwrap();
        fs::write(dir.path().join("public/fonts/Inter.ttf"), "font").unwrap();
        dir
    }

    fn error(path: &str) -> String {
        read_asset(project().path(), path).unwrap_err().to_string()
    }

    #[test]
    fn reads_files_inside_the_project() {
        let dir = project();
        for path in ["public/fonts/Inter.ttf", "./public//fonts/Inter.ttf"] {
            assert_eq!(read_asset(dir.path(), path).unwrap(), b"font");
        }
    }

    #[test]
    fn missing_files_are_named() {
        assert_eq!(
            error("public/fonts/Arial.ttf"),
            "public/fonts/Arial.ttf doesn't exist"
        );
        assert_eq!(error("nope/Inter.ttf"), "nope/Inter.ttf doesn't exist");
        assert_eq!(
            error("public/fonts/Inter.ttf/x"),
            "public/fonts/Inter.ttf/x doesn't exist"
        );
        assert_eq!(error("."), ". doesn't exist");
        assert_eq!(error("fonts"), "fonts doesn't exist");
        assert_eq!(
            error("fonts/Inter.ttf"),
            "fonts/Inter.ttf doesn't exist, but public/fonts/Inter.ttf does; write staticFile(\"fonts/Inter.ttf\")"
        );
        // A Windows device name is a file name, and this folder has no such file.
        assert_eq!(error("public/CON"), "public/CON doesn't exist");
    }

    #[test]
    fn an_empty_root_is_the_current_folder() {
        // Cargo runs unit tests in the crate's folder, which holds this manifest.
        let manifest = read_asset(Path::new(""), "Cargo.toml").unwrap();
        assert!(String::from_utf8_lossy(&manifest).contains("name = \"oxmotion-media\""));
    }

    #[test]
    fn upper_and_lower_case_must_match_on_every_platform() {
        assert_eq!(
            error("Public/fonts/inter.TTF"),
            "Public/fonts/inter.TTF doesn't exist, but public/fonts/Inter.ttf does; upper and lower case must match"
        );
    }

    #[test]
    fn paths_cannot_leave_the_project() {
        for path in [
            "../secret.ttf",
            "public/../../secret.ttf",
            "/etc/passwd",
            "C:/Windows/Fonts/arial.ttf",
            "public\\fonts\\Inter.ttf",
            // An alternate data stream on Windows, and a UNC share.
            "public/fonts/Inter.ttf::$DATA",
            "//server/share/a.ttf",
        ] {
            assert_eq!(
                error(path),
                format!(
                    "{path} isn't a path inside the project; write it relative to the project folder, with forward slashes"
                )
            );
        }
        assert_eq!(
            error("https://example.com/Inter.ttf"),
            "https://example.com/Inter.ttf is a web address; download the file into public/ and use staticFile()"
        );
        assert_eq!(
            error("data:image/png;base64,iVBORw0KGgo="),
            "data: addresses can't be used; save the file in public/ and use staticFile()"
        );
        assert_eq!(
            error("<svg xmlns=\"http://www.w3.org/2000/svg\"/>"),
            "this is the text of a drawing, not its path; save it in public/ and use staticFile()"
        );
    }

    #[test]
    fn only_a_missing_folder_is_reported_as_missing() {
        let denied = io::Error::new(io::ErrorKind::PermissionDenied, "no access");
        assert_eq!(
            folder_error("public", &denied),
            AssetError::Unreadable {
                path: "public".into(),
                message: "no access".into(),
            }
        );
        for kind in [io::ErrorKind::NotFound, io::ErrorKind::NotADirectory] {
            assert_eq!(
                folder_error("public", &io::Error::from(kind)),
                AssetError::NotFound {
                    path: "public".into()
                }
            );
        }
    }

    #[test]
    fn an_entry_that_cannot_be_read_is_an_error_not_a_skipped_name() {
        fn ok(name: &str) -> io::Result<OsString> {
            Ok(OsString::from(name))
        }
        let broken = || Err(io::Error::other("bad entry"));
        let unreadable = AssetError::Unreadable {
            path: "public/Inter.ttf".into(),
            message: "bad entry".into(),
        };
        assert_eq!(
            find_child(
                vec![ok("Other.ttf"), broken()],
                "Inter.ttf",
                "public/Inter.ttf"
            ),
            Err(unreadable.clone())
        );
        // Once the exact name is found, the rest of the folder isn't read.
        assert_eq!(
            find_child(
                vec![ok("Inter.ttf"), broken()],
                "Inter.ttf",
                "public/Inter.ttf"
            ),
            Ok(Some("Inter.ttf".to_string()))
        );
        assert_eq!(
            find_child(vec![ok("inter.TTF")], "Inter.ttf", "public/Inter.ttf"),
            Ok(Some("inter.TTF".to_string()))
        );
        assert_eq!(
            find_child(vec![ok("Other.ttf")], "Inter.ttf", "public/Inter.ttf"),
            Ok(None)
        );
    }

    #[test]
    fn folders_are_not_files() {
        assert_eq!(
            error("public/fonts"),
            "public/fonts is a folder, not a file"
        );
    }
}

use std::fs;
use std::path::{Path, PathBuf};

/// Why a file named in the project's code can't be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AssetError {
    #[error("{path} is a web address; download the file into public/ and use staticFile()")]
    Url { path: String },

    #[error(
        "{path} isn't a path inside the project; write it relative to the project folder, with forward slashes"
    )]
    OutsideProject { path: String },

    #[error("{path} doesn't exist")]
    NotFound { path: String },

    /// Windows and macOS would open the file anyway, but Linux wouldn't.
    #[error("{path} doesn't exist, but {actual} does; upper and lower case must match")]
    WrongCase { path: String, actual: String },

    #[error("can't read {path}: {message}")]
    Unreadable { path: String, message: String },
}

/// Reads a file of the project at `root`. `path` is relative to `root` and uses forward
/// slashes, like the paths `staticFile()` returns.
pub fn read_asset(root: &Path, path: &str) -> Result<Vec<u8>, AssetError> {
    let file = locate(root, path)?;
    fs::read(&file).map_err(|error| unreadable(path, &error))
}

fn unreadable(path: &str, error: &std::io::Error) -> AssetError {
    AssetError::Unreadable {
        path: path.to_string(),
        message: error.to_string(),
    }
}

/// Finds the file by walking down from `root` one name at a time, comparing each name
/// with what the folder really contains.
fn locate(root: &Path, path: &str) -> Result<PathBuf, AssetError> {
    let owned = || path.to_string();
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
        let Ok(entries) = fs::read_dir(&file) else {
            return Err(AssetError::NotFound { path: owned() });
        };
        let mut other_case = None;
        let mut exact = false;
        for entry in entries.flatten() {
            let entry = entry.file_name();
            let Some(entry) = entry.to_str() else {
                continue;
            };
            if entry == *name {
                exact = true;
                break;
            }
            if entry.to_lowercase() == name.to_lowercase() {
                other_case = Some(entry.to_string());
            }
        }
        let found = match other_case {
            _ if exact => (*name).to_string(),
            Some(other) => other,
            None => return Err(AssetError::NotFound { path: owned() }),
        };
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
    }

    #[test]
    fn folders_are_not_files() {
        assert!(error("public/fonts").starts_with("can't read public/fonts: "));
    }
}

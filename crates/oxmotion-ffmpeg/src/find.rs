use std::ffi::OsString;
use std::process::{Command, Stdio};

/// The oldest major version oxmotion supports.
const OLDEST: u32 = 6;

/// An FFmpeg program that is new enough.
#[derive(Debug, Clone)]
pub struct Ffmpeg {
    program: OsString,
    version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FfmpegError {
    #[error(
        "oxmotion needs FFmpeg {OLDEST} or newer for videos and sound, but there is no ffmpeg on the PATH. {}",
        install_hint()
    )]
    Missing,

    #[error(
        "oxmotion needs FFmpeg {OLDEST} or newer for videos and sound, but the ffmpeg on the PATH is version {version}. {}",
        install_hint()
    )]
    TooOld { version: String },

    #[error("can't run ffmpeg: {message}")]
    Broken { message: String },
}

fn install_hint() -> &'static str {
    if cfg!(windows) {
        "Install it with: winget install Gyan.FFmpeg"
    } else if cfg!(target_os = "macos") {
        "Install it with: brew install ffmpeg"
    } else {
        "Install it with your package manager, for example: sudo apt install ffmpeg"
    }
}

impl Ffmpeg {
    /// Finds `ffmpeg` on the PATH and checks its version.
    pub fn find() -> Result<Self, FfmpegError> {
        Self::check("ffmpeg".into())
    }

    /// Checks the version of a program that isn't on the PATH, or has another name.
    pub fn check(program: OsString) -> Result<Self, FfmpegError> {
        let broken = |message: String| FfmpegError::Broken { message };
        let output = Command::new(&program)
            .arg("-version")
            .stdin(Stdio::null())
            .output()
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => FfmpegError::Missing,
                _ => broken(error.to_string()),
            })?;
        let text = String::from_utf8_lossy(&output.stdout);
        let version = version(&text).ok_or_else(|| {
            let line = text.lines().next().unwrap_or_default();
            broken(format!("`ffmpeg -version` printed {line:?}"))
        })?;
        if major(version).is_some_and(|major| major < OLDEST) {
            return Err(FfmpegError::TooOld {
                version: version.to_string(),
            });
        }
        Ok(Ffmpeg {
            version: version.to_string(),
            program,
        })
    }

    /// As FFmpeg prints it, such as `7.1` or `N-118315-g4f3c9f2061`.
    pub fn version(&self) -> &str {
        &self.version
    }

    pub(crate) fn command(&self) -> Command {
        Command::new(&self.program)
    }
}

/// The version in the first line of `ffmpeg -version`.
fn version(text: &str) -> Option<&str> {
    let line = text.lines().next()?;
    line.strip_prefix("ffmpeg version ")?.split(' ').next()
}

/// The major version of a release. Builds from FFmpeg's repository have none
/// (`N-118315-g…`, `git-2024-…`); they are newer than any release at their time.
fn major(version: &str) -> Option<u32> {
    let number = version.strip_prefix('n').unwrap_or(version);
    let end = number
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(number.len());
    number[..end].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_versions_of_common_builds() {
        for (line, expected, number) in [
            (
                "ffmpeg version 9.0.1-full_build-www.gyan.dev Copyright (c) 2000-2026",
                "9.0.1-full_build-www.gyan.dev",
                Some(9),
            ),
            (
                "ffmpeg version 6.1.1-3ubuntu5 Copyright (c) 2000-2023",
                "6.1.1-3ubuntu5",
                Some(6),
            ),
            (
                "ffmpeg version n7.1 Copyright (c) 2000-2024",
                "n7.1",
                Some(7),
            ),
            (
                "ffmpeg version 4.4.2-0ubuntu0.22.04.1 Copyright",
                "4.4.2-0ubuntu0.22.04.1",
                Some(4),
            ),
            (
                "ffmpeg version N-118315-g4f3c9f2061 Copyright",
                "N-118315-g4f3c9f2061",
                None,
            ),
            (
                "ffmpeg version git-2024-01-01-abc Copyright",
                "git-2024-01-01-abc",
                None,
            ),
        ] {
            assert_eq!(version(line), Some(expected));
            assert_eq!(major(expected), number, "{expected}");
        }
        assert_eq!(version("something else"), None);
        assert_eq!(version(""), None);
    }

    #[test]
    fn a_missing_program_comes_with_an_install_hint() {
        let error = Ffmpeg::check("oxmotion-has-no-such-program".into()).unwrap_err();
        assert_eq!(error, FfmpegError::Missing);
        let message = error.to_string();
        assert!(message.starts_with("oxmotion needs FFmpeg 6 or newer for videos and sound, but there is no ffmpeg on the PATH. Install it with"), "{message}");
    }

    #[test]
    fn an_old_version_is_named() {
        let error = FfmpegError::TooOld {
            version: "4.4.2".into(),
        };
        assert!(
            error
                .to_string()
                .contains("the ffmpeg on the PATH is version 4.4.2. Install it with")
        );
    }

    #[test]
    fn a_program_that_is_not_ffmpeg_is_an_error() {
        // cargo is always there while tests run, and it doesn't know `-version`.
        let error = Ffmpeg::check(env!("CARGO").into()).unwrap_err();
        assert!(matches!(error, FfmpegError::Broken { .. }), "{error}");
    }
}

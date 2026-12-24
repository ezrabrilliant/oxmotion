use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use oxmotion_ffmpeg::{Ffmpeg, file_argument};

use crate::{EncodeError, SoundWriter};

/// How long an unfinished video may stay open in another program before it is left there.
const PATIENCE: Duration = Duration::from_secs(2);

/// How often to try to delete it until then.
const RETRY: Duration = Duration::from_millis(5);

/// The file that a video goes to until it is complete. It is deleted when this is dropped.
#[derive(Debug)]
pub(crate) struct Part {
    path: PathBuf,
    /// The name that the video gets in the end.
    output: PathBuf,
    is_kept: bool,
}

impl Part {
    /// Creates an empty file next to `output`, and the folders that it is in. That gives a
    /// clear error when the path can't be written.
    pub(crate) fn create(output: &Path) -> Result<Self, EncodeError> {
        check_output(output)?;
        let folder = output.parent().unwrap_or(Path::new(""));
        let path = fs::create_dir_all(folder)
            .and_then(|()| create_file(output))
            .map_err(|error| EncodeError::Output {
                path: output.to_path_buf(),
                error,
            })?;
        Ok(Part {
            path,
            output: output.to_path_buf(),
            is_kept: false,
        })
    }

    /// Its name, as FFmpeg takes it.
    pub(crate) fn argument(&self) -> OsString {
        file_argument(&self.path)
    }

    /// Whether nothing has been written to it.
    pub(crate) fn is_empty(&self) -> bool {
        fs::metadata(&self.path).is_ok_and(|file| file.len() == 0)
    }

    pub(crate) fn output(&self) -> &Path {
        &self.output
    }

    /// Gives the file its real name.
    fn publish(mut self) -> Result<(), EncodeError> {
        // Whatever becomes of the name, the video is worth keeping now.
        self.is_kept = true;
        fs::rename(&self.path, &self.output).map_err(|error| EncodeError::Replace {
            output: self.output.clone(),
            part: self.path.clone(),
            error,
        })
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if !self.is_kept {
            remove(&self.path);
        }
    }
}

/// A video that is complete, but doesn't have its name yet. Dropping it deletes it.
#[derive(Debug)]
pub struct FinishedVideo {
    pub(crate) part: Part,
}

impl FinishedVideo {
    /// Starts to add a sound to the video.
    pub fn add_sound(self, ffmpeg: &Ffmpeg) -> Result<SoundWriter, EncodeError> {
        SoundWriter::start(self, ffmpeg)
    }

    /// Gives the video its name. Only if that fails, it stays where it is: see
    /// `EncodeError::Replace`.
    pub fn publish(self) -> Result<(), EncodeError> {
        self.part.publish()
    }
}

/// Refuses an output that the finished video couldn't replace, so that the problem shows
/// before the first frame and not after a whole render.
fn check_output(output: &Path) -> Result<(), EncodeError> {
    let refuse = |error: io::Error| EncodeError::Output {
        path: output.to_path_buf(),
        error,
    };
    if output.is_dir() {
        return Err(refuse(io::Error::new(
            io::ErrorKind::IsADirectory,
            "it is a folder",
        )));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        // A colon would make `a:b.mp4` a stream inside a hidden file, not a video.
        if output
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains(':'))
        {
            return Err(refuse(io::Error::new(
                io::ErrorKind::InvalidFilename,
                "a file name can't contain \":\" on Windows",
            )));
        }
        // The rename at the end can't replace a read-only file.
        if fs::metadata(output).is_ok_and(|old| old.permissions().readonly()) {
            return Err(refuse(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the old file is read-only",
            )));
        }
        // DELETE access: the rename at the end needs it, and a player that holds the old
        // video without allowing deletes would make the rename fail after the render.
        match fs::OpenOptions::new().access_mode(0x0001_0000).open(output) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(refuse(error));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Creates the file the video goes to until it is complete, and returns its path. It never
/// takes a file that is there already: two threads of one program share a process id, and
/// so can programs in two containers that share a folder.
fn create_file(output: &Path) -> io::Result<PathBuf> {
    let id = std::process::id();
    let mut suffix = format!(".{id}.part");
    let mut count = 0u64;
    loop {
        let mut part = OsString::from(output);
        part.push(&suffix);
        let part = PathBuf::from(part);
        match fs::File::create_new(&part) {
            Ok(_) => return Ok(part),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                count += 1;
                suffix = format!(".{id}-{count}.part");
            }
            Err(error) => return Err(error),
        }
    }
}

/// Deletes an unfinished video. Windows can't delete a file that is open, and FFmpeg's files
/// close a moment after it has ended. A virus scanner may look at the file too.
fn remove(part: &Path) {
    let start = Instant::now();
    while let Err(error) = fs::remove_file(part) {
        if error.kind() == io::ErrorKind::NotFound || start.elapsed() > PATIENCE {
            return;
        }
        std::thread::sleep(RETRY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_not_an_output() {
        let dir = tempfile::tempdir().unwrap();
        let error = check_output(dir.path()).unwrap_err();
        assert!(
            matches!(&error, EncodeError::Output { error, .. } if error.kind() == io::ErrorKind::IsADirectory),
            "{error}"
        );
    }

    #[test]
    fn an_ordinary_name_is_an_output() {
        let dir = tempfile::tempdir().unwrap();
        check_output(&dir.path().join("video.mp4")).unwrap();
    }

    /// Chocolatey's `ffmpeg.exe` only starts the real one and waits for it, as this batch
    /// file does. Here, the real one doesn't end with the frames, because it also reads 30
    /// seconds of silence as fast as they last. So it must be stopped.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs FFmpeg"]
    fn an_ffmpeg_behind_another_program_is_stopped_too() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let shim = dir.path().join("shim.cmd");
        fs::write(&shim, "@ffmpeg.exe -re -t 30 -f lavfi -i anullsrc %*\r\n").unwrap();
        let ffmpeg = Ffmpeg::check(shim.clone().into()).unwrap();
        let settings = crate::VideoSettings {
            width: 64,
            height: 64,
            fps: 30.0,
            crf: 18,
            encoder: crate::Encoder::X264,
        };
        let mut encoder =
            crate::VideoEncoder::start(&ffmpeg, &settings, &dir.path().join("video.mp4")).unwrap();
        encoder.write(&[255; 64 * 64 * 4]).unwrap();
        // While FFmpeg has the file open, nobody gets DELETE access to it.
        let part = encoder.part.path.clone();
        let start = Instant::now();
        while fs::OpenOptions::new()
            .access_mode(0x0001_0000)
            .open(&part)
            .is_ok()
        {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "it never started"
            );
            std::thread::sleep(RETRY);
        }
        drop(encoder);
        assert!(!part.exists(), "{} is still there", part.display());
    }

    #[cfg(windows)]
    #[test]
    fn a_colon_in_the_name_is_refused_but_not_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        // The temporary folder has a colon in its path, from the drive letter.
        check_output(&dir.path().join("video.mp4")).unwrap();
        // `join` would read `a:` as a drive, so the name is put on as text.
        let colon = PathBuf::from(format!("{}\\a:b.mp4", dir.path().display()));
        let error = check_output(&colon).unwrap_err();
        assert!(
            matches!(&error, EncodeError::Output { error, .. } if error.kind() == io::ErrorKind::InvalidFilename),
            "{error}"
        );
    }

    #[cfg(windows)]
    #[test]
    // On Windows this only clears the read-only attribute.
    #[allow(clippy::permissions_set_readonly_false)]
    fn a_read_only_video_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("video.mp4");
        fs::write(&output, "the old video").unwrap();
        let mut permissions = fs::metadata(&output).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&output, permissions.clone()).unwrap();
        let checked = check_output(&output);
        // Writable again, or the temporary folder can't be deleted.
        permissions.set_readonly(false);
        fs::set_permissions(&output, permissions).unwrap();
        let error = checked.unwrap_err();
        assert!(
            matches!(&error, EncodeError::Output { error, .. } if error.kind() == io::ErrorKind::PermissionDenied),
            "{error}"
        );
        assert!(
            error.to_string().ends_with("the old file is read-only"),
            "{error}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_video_that_another_program_holds_is_refused_until_it_is_let_go() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("video.mp4");
        fs::write(&output, "the old video").unwrap();
        // FILE_SHARE_READ only: others may read the file but not delete or replace it.
        let holder = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&output)
            .unwrap();
        assert!(check_output(&output).is_err());
        drop(holder);
        check_output(&output).unwrap();
        assert_eq!(fs::read_to_string(&output).unwrap(), "the old video");
    }
}

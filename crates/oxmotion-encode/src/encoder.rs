use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use process_wrap::std::{ChildWrapper, CommandWrap};
#[cfg(windows)]
use process_wrap::std::{JobObject, KillOnDrop};

use crate::Ffmpeg;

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
fn create_part(output: &Path) -> io::Result<PathBuf> {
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

/// How many lines of FFmpeg's messages an error shows.
const LAST_LINES: usize = 20;

/// How often `finish` checks whether FFmpeg has stopped, and whether it was cancelled.
const POLL: Duration = Duration::from_millis(5);

/// How long an unfinished video may stay open in another program before it is left there.
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq)]
pub struct VideoSettings {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// x264's quality: 0 is lossless, 51 the worst, and 18 looks lossless to most people.
    pub crf: u8,
}

#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    /// H.264 in its common form (yuv420p) stores colours for blocks of 2×2 pixels.
    #[error("an MP4 video needs an even width and height, but this one is {width}x{height}")]
    OddSize { width: u32, height: u32 },

    #[error("can't write {}: {error}", path.display())]
    Output { path: PathBuf, error: io::Error },

    /// The video is complete, but it can't take its name, for example because another
    /// program opened the old video during the render. Nothing is lost: it is in `part`.
    #[error("the video is complete, but it can't replace {}: {error}. It is in {}: rename that file to use it", output.display(), part.display())]
    Replace {
        output: PathBuf,
        part: PathBuf,
        error: io::Error,
    },

    /// FFmpeg couldn't be started.
    #[error("can't run ffmpeg: {0}")]
    Start(io::Error),

    /// FFmpeg stopped accepting frames, or can't be waited for.
    #[error("can't send frames to ffmpeg: {0}")]
    Pipe(io::Error),

    #[error("cancelled")]
    Cancelled,

    #[error("ffmpeg stopped with {status}. The last lines it printed:\n{messages}")]
    Failed {
        status: ExitStatus,
        messages: String,
    },
}

/// Writes an H.264 MP4 file, one frame after the other.
///
/// The video goes to `<output>.<process id>.part`, with a counter after the id if that file
/// is there already, and gets its real name in `finish`. Dropping an encoder without
/// finishing it stops FFmpeg and deletes that file, so a failed render leaves nothing behind
/// and never damages an older video. Only a complete video that can't get its name stays
/// there: see `EncodeError::Replace`.
pub struct VideoEncoder {
    child: Box<dyn ChildWrapper>,
    /// `None` once all frames are written.
    frames: Option<ChildStdin>,
    /// Collects the last lines FFmpeg prints.
    messages: Option<JoinHandle<VecDeque<String>>>,
    output: PathBuf,
    part: PathBuf,
    /// Whether `part` is a complete video, which must not be deleted.
    finished: bool,
}

impl VideoEncoder {
    /// Starts FFmpeg. Missing folders of `output` are created.
    pub fn start(
        ffmpeg: &Ffmpeg,
        settings: &VideoSettings,
        output: &Path,
    ) -> Result<Self, EncodeError> {
        let VideoSettings { width, height, .. } = *settings;
        if width % 2 != 0 || height % 2 != 0 {
            return Err(EncodeError::OddSize { width, height });
        }
        check_output(output)?;
        let folder = output.parent().unwrap_or(Path::new(""));
        // Creating the file here gives a clear error when the path can't be written.
        let part = fs::create_dir_all(folder)
            .and_then(|()| create_part(output))
            .map_err(|error| EncodeError::Output {
                path: output.to_path_buf(),
                error,
            })?;
        // A `file:` prefix stops FFmpeg from reading a relative name as an option or as a
        // protocol such as `take:`.
        let mut target = OsString::from("file:");
        target.push(part.as_os_str());
        let mut command = ffmpeg.command();
        command
            .args(arguments(settings))
            .arg(&target)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = spawn(command).map_err(|error| {
            let _ = fs::remove_file(&part);
            EncodeError::Start(error)
        })?;
        let messages = child.stderr().take().map(|stderr| {
            std::thread::spawn(move || {
                let mut last = VecDeque::with_capacity(LAST_LINES);
                for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                    if last.len() == LAST_LINES {
                        last.pop_front();
                    }
                    let line = String::from_utf8_lossy(&line);
                    last.push_back(line.trim_end().to_string());
                }
                last
            })
        });
        Ok(VideoEncoder {
            frames: child.stdin().take(),
            child,
            messages,
            output: output.to_path_buf(),
            part,
            finished: false,
        })
    }

    /// Adds a frame: premultiplied RGBA, 8 bits per channel, as large as the settings
    /// say. Transparent areas become black.
    pub fn write(&mut self, pixels: &[u8]) -> Result<(), EncodeError> {
        let Some(frames) = &mut self.frames else {
            return Err(broken_pipe());
        };
        let written = frames.write_all(pixels);
        // FFmpeg only closes its end when it stops, and then it says why.
        written.map_err(|error| match self.wait(None) {
            Ok(()) => EncodeError::Pipe(error),
            Err(error) => error,
        })
    }

    /// Waits until FFmpeg has written the file, and gives it its name. If `cancelled` is set
    /// first, the video is dropped and the old one stays.
    pub fn finish(mut self, cancelled: &AtomicBool) -> Result<(), EncodeError> {
        // A failed write has ended the frames already: the video would be too short.
        if self.frames.is_none() {
            return Err(broken_pipe());
        }
        self.wait(Some(cancelled))?;
        // FFmpeg may have finished just as the cancel came in. The video is complete, but
        // the render was cancelled, so it must not replace the old one.
        if cancelled.load(Ordering::Relaxed) {
            return Err(EncodeError::Cancelled);
        }
        // Whatever becomes of the name, the video is worth keeping now.
        self.finished = true;
        fs::rename(&self.part, &self.output).map_err(|error| EncodeError::Replace {
            output: self.output.clone(),
            part: self.part.clone(),
            error,
        })
    }

    /// Ends the video and waits for FFmpeg. With `cancelled`, it stops waiting as soon as
    /// the flag is set.
    fn wait(&mut self, cancelled: Option<&AtomicBool>) -> Result<(), EncodeError> {
        self.frames = None;
        let status = loop {
            if let Some(status) = self.child.try_wait().map_err(EncodeError::Pipe)? {
                break status;
            }
            if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err(EncodeError::Cancelled);
            }
            std::thread::sleep(POLL);
        };
        if status.success() {
            return Ok(());
        }
        let messages = self.messages.take().and_then(|thread| thread.join().ok());
        let lines: Vec<String> = messages.unwrap_or_default().into();
        Err(EncodeError::Failed {
            status,
            messages: lines.join("\n"),
        })
    }
}

impl Drop for VideoEncoder {
    fn drop(&mut self) {
        if !self.finished {
            // `kill` goes by the process id, which another program may have once FFmpeg has
            // ended.
            if !matches!(self.child.try_wait(), Ok(Some(_))) {
                let _ = self.child.kill();
            }
            // If it couldn't be killed, it ends when there are no more frames.
            self.frames = None;
            let _ = self.child.wait();
            remove(&self.part);
        }
    }
}

/// Starts FFmpeg. On Windows, `ffmpeg.exe` may be a small program that only starts the real
/// one, for example when Chocolatey installed it. Killing just that one would leave the real
/// FFmpeg running, with the unfinished video open. So there, all programs that it starts
/// belong to a job, and `kill` stops the whole job. If oxmotion itself is killed, so is the
/// job.
fn spawn(command: Command) -> io::Result<Box<dyn ChildWrapper>> {
    let mut command = CommandWrap::from(command);
    #[cfg(windows)]
    command.wrap(JobObject).wrap(KillOnDrop);
    command.spawn()
}

/// Deletes an unfinished video. Windows can't delete a file that is open, and FFmpeg's files
/// close a moment after it has ended. A virus scanner may look at the file too.
fn remove(part: &Path) {
    let start = Instant::now();
    while let Err(error) = fs::remove_file(part) {
        if error.kind() == io::ErrorKind::NotFound || start.elapsed() > PATIENCE {
            return;
        }
        std::thread::sleep(POLL);
    }
}

/// The error for frames that can't be written any more.
fn broken_pipe() -> EncodeError {
    EncodeError::Pipe(io::ErrorKind::BrokenPipe.into())
}

/// Everything but the program and the output file.
fn arguments(settings: &VideoSettings) -> Vec<String> {
    // Without a matrix, FFmpeg converts colours the way SD video needs and doesn't say so
    // in the file. Players assume BT.709 for HD, so colours would shift.
    let colors = "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,\
        setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv";
    let size = format!("{}x{}", settings.width, settings.height);
    let rate = frame_rate(settings.fps);
    let crf = settings.crf.to_string();
    [
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &size,
        "-r",
        &rate,
        "-i",
        "-",
        "-vf",
        colors,
        "-c:v",
        "libx264",
        "-preset",
        "medium",
        "-crf",
        &crf,
        // Puts the index first, so that a video starts playing while it downloads.
        "-movflags",
        "+faststart",
        "-f",
        "mp4",
    ]
    .map(str::to_string)
    .to_vec()
}

/// 29.97 stands for 30000/1001 in video, and so do its relatives.
fn frame_rate(fps: f64) -> String {
    let nominal = fps.ceil();
    if fps != nominal && (nominal * 1000.0 / 1001.0 - fps).abs() < 0.005 {
        format!("{}/1001", nominal * 1000.0)
    } else {
        fps.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broadcast_frame_rates_are_exact() {
        for (fps, expected) in [
            (30.0, "30"),
            (29.97, "30000/1001"),
            (23.976, "24000/1001"),
            (59.94, "60000/1001"),
            (12.5, "12.5"),
            (29.5, "29.5"),
        ] {
            assert_eq!(frame_rate(fps), expected);
        }
    }

    #[test]
    fn describes_the_video_to_ffmpeg() {
        let arguments = arguments(&VideoSettings {
            width: 1920,
            height: 1080,
            fps: 30.0,
            crf: 20,
        })
        .join(" ");
        assert!(arguments.contains("-f rawvideo -pix_fmt rgba -s 1920x1080 -r 30 -i -"));
        assert!(arguments.contains("-c:v libx264 -preset medium -crf 20"));
        assert!(arguments.contains(
            "out_color_matrix=bt709:out_range=tv,format=yuv420p,setparams=colorspace=bt709"
        ));
    }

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
        let settings = VideoSettings {
            width: 64,
            height: 64,
            fps: 30.0,
            crf: 18,
        };
        let mut encoder =
            VideoEncoder::start(&ffmpeg, &settings, &dir.path().join("video.mp4")).unwrap();
        encoder.write(&[255; 64 * 64 * 4]).unwrap();
        // While FFmpeg has the file open, nobody gets DELETE access to it.
        let part = encoder.part.clone();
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
            std::thread::sleep(POLL);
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

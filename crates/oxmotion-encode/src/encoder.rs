use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ExitStatus, Stdio};
use std::thread::JoinHandle;

use crate::Ffmpeg;

/// How many lines of FFmpeg's messages an error shows.
const LAST_LINES: usize = 20;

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

    #[error("can't run ffmpeg: {0}")]
    Start(io::Error),

    #[error("ffmpeg stopped with {status}. The last lines it printed:\n{messages}")]
    Failed {
        status: ExitStatus,
        messages: String,
    },
}

/// Writes an H.264 MP4 file, one frame after the other.
///
/// The video goes to `<output>.part`, which gets its real name in `finish`. Dropping an
/// encoder without finishing it stops FFmpeg and deletes that file, so a failed render
/// leaves nothing behind and never damages an older video.
pub struct VideoEncoder {
    child: Child,
    /// `None` once all frames are written.
    frames: Option<ChildStdin>,
    /// Collects the last lines FFmpeg prints.
    messages: Option<JoinHandle<VecDeque<String>>>,
    output: PathBuf,
    part: PathBuf,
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
        let mut part = OsString::from(output);
        part.push(".part");
        let part = PathBuf::from(part);
        let folder = output.parent().unwrap_or(Path::new(""));
        // Creating the file here gives a clear error when the path can't be written.
        fs::create_dir_all(folder)
            .and_then(|()| fs::File::create(&part))
            .map_err(|error| EncodeError::Output {
                path: output.to_path_buf(),
                error,
            })?;
        let mut child = ffmpeg
            .command()
            .args(arguments(settings))
            .arg(&part)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                let _ = fs::remove_file(&part);
                EncodeError::Start(error)
            })?;
        let messages = child.stderr.take().map(|stderr| {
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
            frames: child.stdin.take(),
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
        let written = match &mut self.frames {
            Some(frames) => frames.write_all(pixels),
            None => Ok(()),
        };
        // FFmpeg only closes its end when it stops, and then it says why.
        written.map_err(|error| match self.wait() {
            Ok(()) => EncodeError::Start(error),
            Err(error) => error,
        })
    }

    /// Waits until FFmpeg has written the file, and gives it its name.
    pub fn finish(mut self) -> Result<(), EncodeError> {
        self.wait()?;
        fs::rename(&self.part, &self.output).map_err(|error| EncodeError::Output {
            path: self.output.clone(),
            error,
        })?;
        self.finished = true;
        Ok(())
    }

    /// Ends the video and waits for FFmpeg.
    fn wait(&mut self) -> Result<(), EncodeError> {
        self.frames = None;
        let status = self.child.wait().map_err(EncodeError::Start)?;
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
            let _ = self.child.kill();
            // The file can only be deleted once FFmpeg has let go of it.
            let _ = self.child.wait();
            let _ = fs::remove_file(&self.part);
        }
    }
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
}

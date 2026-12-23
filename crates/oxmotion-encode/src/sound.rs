use std::ffi::OsString;
use std::process::{ChildStdin, Stdio};
use std::sync::atomic::AtomicBool;

use oxmotion_core::SAMPLE_RATE;
use oxmotion_ffmpeg::{Ffmpeg, Process};

use crate::EncodeError;
use crate::encoder::{finish, write_all};
use crate::part::{FinishedVideo, Part};

/// Adds a sound to a finished video. The pictures are copied and not encoded again. Dropping it
/// stops FFmpeg and deletes the video.
pub struct SoundWriter {
    // In the order in which they are dropped: see `VideoEncoder`.
    /// `None` once all samples are written.
    samples: Option<ChildStdin>,
    process: Process,
    /// The video with the sound.
    part: Part,
    /// The video without it.
    _silent: Part,
    /// The samples of one call of `write`, as FFmpeg reads them.
    bytes: Vec<u8>,
}

impl SoundWriter {
    pub(crate) fn start(video: FinishedVideo, ffmpeg: &Ffmpeg) -> Result<Self, EncodeError> {
        let silent = video.part;
        let part = Part::create(silent.output())?;
        let mut arguments = vec![OsString::from("-y"), "-i".into(), silent.argument()];
        let rate = SAMPLE_RATE.to_string();
        let others = [
            "-f",
            "f32le",
            "-ar",
            &rate,
            "-ac",
            "2",
            "-i",
            "-",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ];
        arguments.extend(others.map(OsString::from));
        arguments.push(part.argument());
        let mut process = ffmpeg.start(arguments, Stdio::piped(), Stdio::null())?;
        Ok(SoundWriter {
            samples: process.take_stdin(),
            process,
            part,
            _silent: silent,
            bytes: Vec::new(),
        })
    }

    /// Adds samples: left and right, from -1 to 1, `SAMPLE_RATE` of them for each second.
    pub fn write(&mut self, samples: &[[f32; 2]]) -> Result<(), EncodeError> {
        self.bytes.clear();
        let channels = samples.iter().flatten();
        self.bytes
            .extend(channels.flat_map(|value| value.to_le_bytes()));
        write_all(&mut self.samples, &mut self.process, &self.bytes)
    }

    /// Waits until FFmpeg has written the file. If `cancelled` is set first, the video is
    /// dropped.
    pub fn finish(mut self, cancelled: &AtomicBool) -> Result<FinishedVideo, EncodeError> {
        finish(&mut self.samples, &mut self.process, cancelled)?;
        Ok(FinishedVideo { part: self.part })
    }
}

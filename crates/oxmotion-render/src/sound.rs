//! The sound of a video: its files are checked while the frames render, and it is added at the
//! end.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::Scope;

use oxmotion_core::Sound;
use oxmotion_encode::FinishedVideo;
use oxmotion_ffmpeg::Ffmpeg;
use oxmotion_media::{Mix, SoundError};

use crate::{Project, RenderError};

/// Finds out on a thread of its own whether the files of a video's sounds can be played. So a
/// broken file ends the render early, and not after its last frame.
pub(crate) struct SoundChecker {
    is_over: Arc<AtomicBool>,
    files: Sender<Sound>,
    /// Their names, and whether they are of a `<Video>`, which may have no sound.
    sent: HashSet<(String, bool)>,
    problems: Receiver<SoundError>,
}

impl SoundChecker {
    /// The thread ends when the checker is dropped, without looking at the files that wait.
    pub(crate) fn start<'scope>(
        scope: &'scope Scope<'scope, '_>,
        project: &'scope Project,
        ffmpeg: &'scope Ffmpeg,
    ) -> Result<Self, RenderError> {
        let (files, waiting) = mpsc::channel::<Sound>();
        let (found, problems) = mpsc::channel();
        let is_over = Arc::<AtomicBool>::default();
        let stop = Arc::clone(&is_over);
        let work = move || {
            for sound in waiting {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                if let Err(problem) = project.check_sound(ffmpeg, &sound) {
                    // The render ends with the first problem.
                    let _ = found.send(problem);
                    return;
                }
            }
        };
        std::thread::Builder::new()
            .name("oxmotion-sound".into())
            .spawn_scoped(scope, work)
            .map_err(RenderError::Threads)?;
        Ok(SoundChecker {
            is_over,
            files,
            sent: HashSet::new(),
            problems,
        })
    }

    /// Starts to check the files that are new, and returns the problem of an earlier one.
    pub(crate) fn check(&mut self, sounds: &[Sound]) -> Result<(), SoundError> {
        for sound in sounds {
            if self.sent.insert((sound.src.clone(), sound.is_of_video)) {
                // Fails if there was a problem, which comes now.
                let _ = self.files.send(sound.clone());
            }
        }
        self.problems.try_recv().map_or(Ok(()), Err)
    }
}

impl Drop for SoundChecker {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
    }
}

/// Adds a whole mix to a video.
pub(crate) fn add_sound(
    video: FinishedVideo,
    ffmpeg: &Ffmpeg,
    mix: &mut Mix,
    cancelled: &AtomicBool,
) -> Result<FinishedVideo, RenderError> {
    let mut writer = video.add_sound(ffmpeg)?;
    while let Some(samples) = mix.next_frame()? {
        if cancelled.load(Ordering::Relaxed) {
            return Err(RenderError::Cancelled);
        }
        writer.write(samples)?;
    }
    Ok(writer.finish(cancelled)?)
}

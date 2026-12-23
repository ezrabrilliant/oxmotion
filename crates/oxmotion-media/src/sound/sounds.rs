use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use oxmotion_core::Sound;
use oxmotion_ffmpeg::{Ffmpeg, ProcessError};

use super::decode::{channels, decode};
use super::error::{SoundError, SoundProblem};
use super::mix::{Mix, Part};
use super::range::{Need, needs};
use super::track::Soundtrack;
use crate::version::Version;

/// The most FFmpegs that decode at the same time.
const MAX_PROCESSES: usize = 8;

/// For how many mixes a sound that isn't needed any more is kept.
const KEPT_FOR: u64 = 4;

/// The sounds that were decoded so far. Clones share them, so that each part of a file is
/// decoded only once.
#[derive(Debug, Clone, Default)]
pub struct Sounds(Arc<Mutex<Known>>);

#[derive(Debug, Default)]
struct Known {
    /// How many channels a file has.
    channels: HashMap<String, (Version, u16)>,
    parts: Vec<KnownPart>,
    /// Counts the mixes.
    mixes: u64,
}

#[derive(Debug)]
struct KnownPart {
    version: Version,
    part: Part,
    /// The end of what was asked for, in samples of the file. It is beyond the end of a short
    /// file.
    end: u64,
    /// The last mix that used it.
    last_used: u64,
}

impl Sounds {
    fn lock(&self) -> MutexGuard<'_, Known> {
        // Nothing in here can panic half way through a change.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Finds out whether a sound can be played, without decoding all of it. The answer is
    /// remembered.
    pub fn check(&self, ffmpeg: &Ffmpeg, root: &Path, sound: &Sound) -> Result<(), SoundError> {
        self.find(ffmpeg, root, &sound.src)
            .map(|_| ())
            .map_err(|problem| at(sound, problem))
    }

    /// A file, as it is now, and its number of channels.
    fn find(
        &self,
        ffmpeg: &Ffmpeg,
        root: &Path,
        src: &str,
    ) -> Result<(Version, u16), SoundProblem> {
        let version = Version::find(root, src)?;
        let known = self.lock().channels.get(src).cloned();
        if let Some(known) = known.filter(|(known, _)| *known == version) {
            return Ok(known);
        }
        let channels = channels(ffmpeg, &version.file, src)?;
        let found = (version, channels);
        self.lock().channels.insert(src.to_string(), found.clone());
        Ok(found)
    }

    /// Decodes everything that a soundtrack plays, and starts to mix it.
    pub fn mix(
        &self,
        ffmpeg: &Ffmpeg,
        root: &Path,
        track: Soundtrack,
        cancelled: &AtomicBool,
    ) -> Result<Mix, SoundError> {
        let needs = needs(&track);
        let this_mix = {
            let mut known = self.lock();
            known.mixes += 1;
            known.mixes
        };
        let next = AtomicUsize::new(0);
        // The first clip that can't be played. Of several problems, that one is reported, so
        // those that only later clips need don't matter any more.
        let failed = AtomicUsize::new(usize::MAX);
        let work = || {
            let mut done = Vec::new();
            while let Some(need) = needs.get(next.fetch_add(1, Ordering::Relaxed)) {
                let first = need.clips.iter().copied().min().unwrap_or(0);
                if first < failed.load(Ordering::Relaxed) {
                    let part = self.part(ffmpeg, root, need, this_mix, cancelled);
                    if part.is_err() {
                        failed.fetch_min(first, Ordering::Relaxed);
                    }
                    done.push((need, first, part));
                }
            }
            done
        };
        let results = std::thread::scope(|scope| {
            let count = needs.len().min(MAX_PROCESSES);
            let threads: Vec<_> = (0..count).map(|_| scope.spawn(work)).collect();
            let results = threads.into_iter().map(|thread| {
                let result = thread.join();
                result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            });
            results.flatten().collect::<Vec<_>>()
        });

        let mut parts: Vec<Option<Part>> = vec![None; track.clips().len()];
        let mut error: Option<(usize, SoundProblem)> = None;
        for (need, first, result) in results {
            match result {
                Ok(part) => {
                    for &clip in &need.clips {
                        parts[clip] = Some(part.clone());
                    }
                }
                Err(problem) => {
                    if error.as_ref().is_none_or(|(other, _)| first < *other) {
                        error = Some((first, problem));
                    }
                }
            }
        }
        self.lock()
            .parts
            .retain(|part| part.last_used + KEPT_FOR > this_mix);
        if let Some((clip, problem)) = error {
            return Err(at(&track.clips()[clip].sound, problem));
        }
        let parts = parts.into_iter().flatten().collect();
        Ok(Mix::new(track, parts))
    }

    fn part(
        &self,
        ffmpeg: &Ffmpeg,
        root: &Path,
        need: &Need,
        this_mix: u64,
        cancelled: &AtomicBool,
    ) -> Result<Part, SoundProblem> {
        if cancelled.load(Ordering::Relaxed) {
            return Err(SoundProblem::Ffmpeg(ProcessError::Cancelled));
        }
        let (version, channels) = self.find(ffmpeg, root, &need.src)?;
        let Range { start, end } = need.range;
        for known in &mut self.lock().parts {
            let has_all = known.part.start <= start && end <= known.end;
            if has_all && known.version == version {
                known.last_used = this_mix;
                return Ok(known.part.clone());
            }
        }
        let decoded = decode(
            ffmpeg,
            &version.file,
            &need.src,
            channels,
            &need.range,
            cancelled,
        )?;
        let part = Part {
            start,
            decoded: Arc::new(decoded),
        };
        self.lock().parts.push(KnownPart {
            version,
            part: part.clone(),
            end,
            last_used: this_mix,
        });
        Ok(part)
    }
}

/// Finds the file of a sound in the project at `root`, without looking into it.
pub fn find_sound(root: &Path, sound: &Sound) -> Result<(), SoundError> {
    match Version::find(root, &sound.src) {
        Ok(_) => Ok(()),
        Err(error) => Err(at(sound, error.into())),
    }
}

fn at(sound: &Sound, problem: SoundProblem) -> SoundError {
    SoundError {
        location: sound.source.clone(),
        problem,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs FFmpeg"]
    fn sounds_that_are_not_needed_any_more_are_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        // A WAV file with a sample of 0.5.
        let mut wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        wav.extend(b"\x80\xbb\0\0\0\x77\x01\0\x02\0\x10\0data\x02\0\0\0\0\x40");
        std::fs::write(dir.path().join("broken.wav"), "not a sound").unwrap();
        let sounds = Sounds::default();
        let ffmpeg = Ffmpeg::find().unwrap();
        // Also if something else can't be played.
        for index in 0..10 {
            let name = format!("{index}.wav");
            std::fs::write(dir.path().join(&name), &wav).unwrap();
            let mut track = Soundtrack::new(30.0);
            for src in [name, "broken.wav".into()] {
                track.push(vec![Sound {
                    src,
                    start: 0.0,
                    end: None,
                    elapsed: 0.0,
                    rate: 1.0,
                    is_loop: false,
                    volume: 1.0,
                    source: None,
                }]);
            }
            let mix = sounds.mix(&ffmpeg, dir.path(), track, &AtomicBool::new(false));
            assert!(mix.is_err());
        }
        assert_eq!(sounds.lock().parts.len(), KEPT_FOR as usize);
    }
}

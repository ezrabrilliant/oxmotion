use std::collections::{BTreeMap, HashMap};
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
use crate::video;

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
    files: HashMap<String, KnownFile>,
    parts: Vec<KnownPart>,
    /// Counts the mixes.
    mixes: u64,
}

#[derive(Debug)]
struct KnownFile {
    version: Version,
    /// `None` if it has no sound.
    channels: Option<u16>,
    /// When its pictures end, in seconds, if that was needed.
    end: Option<f64>,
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
    /// remembered. A video doesn't need to have one.
    pub fn check(&self, ffmpeg: &Ffmpeg, root: &Path, sound: &Sound) -> Result<(), SoundError> {
        match self.find(ffmpeg, root, &sound.src) {
            Ok(_) => Ok(()),
            Err(SoundProblem::Silent { .. }) if sound.is_of_video => Ok(()),
            Err(problem) => Err(SoundError::new(sound, problem)),
        }
    }

    /// A file, as it is now, and its number of channels.
    fn find(
        &self,
        ffmpeg: &Ffmpeg,
        root: &Path,
        src: &str,
    ) -> Result<(Version, u16), SoundProblem> {
        let version = Version::find(root, src)?;
        let known = self.lock().files.get(src).and_then(|known| {
            let is_same = known.version == version;
            is_same.then_some(known.channels)
        });
        let channels = match known {
            Some(channels) => channels,
            None => {
                let channels = match channels(ffmpeg, &version.file, src) {
                    Err(SoundProblem::Silent { .. }) => None,
                    channels => Some(channels?),
                };
                let file = KnownFile {
                    version: version.clone(),
                    channels,
                    end: None,
                };
                self.lock().files.insert(src.to_string(), file);
                channels
            }
        };
        match channels {
            Some(channels) => Ok((version, channels)),
            None => Err(SoundProblem::Silent {
                path: src.to_string(),
            }),
        }
    }

    /// When the pictures of a video end, in seconds, or `None` if it has no sound. That takes
    /// a while for a long file, so it is only looked for if it is a loop.
    fn video(
        &self,
        ffmpeg: &Ffmpeg,
        root: &Path,
        src: &str,
        is_loop: bool,
    ) -> Result<Option<f64>, SoundProblem> {
        let version = match self.find(ffmpeg, root, src) {
            Ok((version, _)) => version,
            Err(SoundProblem::Silent { .. }) => return Ok(None),
            Err(problem) => return Err(problem),
        };
        if !is_loop {
            return Ok(Some(f64::INFINITY));
        }
        let is_same = |file: &&mut KnownFile| file.version == version;
        let known = self
            .lock()
            .files
            .get_mut(src)
            .filter(is_same)
            .and_then(|file| file.end);
        if known.is_some() {
            return Ok(known);
        }
        let end = video::length(ffmpeg, &version.file, src)? as f64 / video::SECOND as f64;
        if let Some(file) = self.lock().files.get_mut(src).filter(is_same) {
            file.end = Some(end);
        }
        Ok(Some(end))
    }

    /// Leaves out the videos without a sound. A loop of the others is as long as its pictures.
    fn prepare_videos(
        &self,
        ffmpeg: &Ffmpeg,
        root: &Path,
        track: &mut Soundtrack,
        cancelled: &AtomicBool,
    ) -> Result<(), SoundError> {
        // Each file with its first clip, and whether one of them is a loop.
        let mut files: BTreeMap<&str, (usize, bool)> = BTreeMap::new();
        for (index, clip) in track.clips().iter().enumerate() {
            let sound = &clip.sound;
            if sound.is_of_video {
                let file = files.entry(&sound.src).or_insert((index, false));
                file.1 |= sound.is_loop;
            }
        }
        let files: Vec<_> = files.into_iter().collect();
        let found = in_parallel(&files, |&(src, (_, is_loop))| {
            if cancelled.load(Ordering::Relaxed) {
                return Err(SoundProblem::Ffmpeg(ProcessError::Cancelled));
            }
            self.video(ffmpeg, root, src, is_loop)
        });
        let mut ends = HashMap::new();
        let mut error: Option<(usize, SoundProblem)> = None;
        for ((src, (first, _)), found) in files.into_iter().zip(found) {
            match found {
                Ok(Some(end)) => {
                    ends.insert(src.to_string(), end);
                }
                Ok(None) => {}
                Err(problem) => {
                    if error.as_ref().is_none_or(|(other, _)| first < *other) {
                        error = Some((first, problem));
                    }
                }
            }
        }
        if let Some((clip, problem)) = error {
            return Err(SoundError::new(&track.clips()[clip].sound, problem));
        }
        track.retain(|clip| !clip.sound.is_of_video || ends.contains_key(&clip.sound.src));
        for clip in track.clips_mut() {
            let sound = &mut clip.sound;
            if sound.is_of_video && sound.is_loop {
                let end = ends[&sound.src];
                sound.end = Some(sound.end.map_or(end, |own| own.min(end)));
            }
        }
        Ok(())
    }

    /// Decodes everything that a soundtrack plays, and starts to mix it.
    pub fn mix(
        &self,
        ffmpeg: &Ffmpeg,
        root: &Path,
        mut track: Soundtrack,
        cancelled: &AtomicBool,
    ) -> Result<Mix, SoundError> {
        self.prepare_videos(ffmpeg, root, &mut track, cancelled)?;
        let needs = needs(&track);
        let this_mix = {
            let mut known = self.lock();
            known.mixes += 1;
            known.mixes
        };
        // The first clip that can't be played. Of several problems, that one is reported, so
        // those that only later clips need don't matter any more.
        let failed = AtomicUsize::new(usize::MAX);
        let results = in_parallel(&needs, |need| {
            let first = need.clips.iter().copied().min().unwrap_or(0);
            if first > failed.load(Ordering::Relaxed) {
                return None;
            }
            let part = self.part(ffmpeg, root, need, this_mix, cancelled);
            if part.is_err() {
                failed.fetch_min(first, Ordering::Relaxed);
            }
            Some((first, part))
        });

        let mut parts: Vec<Option<Part>> = vec![None; track.clips().len()];
        let mut error: Option<(usize, SoundProblem)> = None;
        for (need, result) in needs.iter().zip(results) {
            let Some((first, result)) = result else {
                continue;
            };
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
            return Err(SoundError::new(&track.clips()[clip].sound, problem));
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
        Err(error) => Err(SoundError::new(sound, error.into())),
    }
}

/// Calls `work` with each item, on as many threads as FFmpegs may run.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let run = || {
        let mut done = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(index) else {
                return done;
            };
            done.push((index, work(item)));
        }
    };
    let mut results: Vec<(usize, R)> = std::thread::scope(|scope| {
        let count = items.len().min(MAX_PROCESSES);
        let threads: Vec<_> = (0..count).map(|_| scope.spawn(run)).collect();
        let results = threads.into_iter().map(|thread| {
            let result = thread.join();
            result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        });
        results.flatten().collect()
    });
    results.sort_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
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
                    is_of_video: false,
                    source: None,
                }]);
            }
            let mix = sounds.mix(&ffmpeg, dir.path(), track, &AtomicBool::new(false));
            assert!(mix.is_err());
        }
        assert_eq!(sounds.lock().parts.len(), KEPT_FOR as usize);
    }
}

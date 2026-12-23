use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use oxmotion_core::{Moment, VideoPicture};
use oxmotion_ffmpeg::{Ffmpeg, FfmpegError};

use super::decoder::{Decoder, Info, length, probe};
use super::error::VideoError;
use super::picture::Picture;
use super::runs::{Found, Runs};
use super::{SECOND, TOLERANCE};
use crate::version::Version;

/// How much earlier than needed a run begins. Frames aren't always rendered in their order, and
/// the picture of a time can begin before it.
const MARGIN: i64 = SECOND;

/// A run that isn't too far in the part that plays begins at the start of it.
const NEAR_START: i64 = 2 * SECOND;

/// How long an FFmpeg waits until someone needs more pictures. While it runs, its file can't
/// be replaced on Windows.
const IDLE: Duration = Duration::from_secs(5);

/// The videos of a project, and what was decoded of them so far. Clones share it, so that one
/// FFmpeg can decode a file for all threads.
#[derive(Clone, Default)]
pub struct Videos(Arc<Owner>);

/// What the clones of `Videos` share. The threads that decode have the inner part too, and end
/// when nobody else has it.
#[derive(Default)]
struct Owner(Arc<Shared>);

impl Drop for Owner {
    fn drop(&mut self) {
        lock(&self.0.known).runs = Runs::default();
        self.0.changed.notify_all();
    }
}

#[derive(Default)]
struct Shared {
    /// Looked for when the first video is needed.
    ffmpeg: Mutex<Option<Result<Ffmpeg, FfmpegError>>>,
    known: Mutex<Known>,
    /// Something in `known` has changed.
    changed: Condvar,
}

#[derive(Default)]
struct Known {
    sources: HashMap<(PathBuf, String), Entry>,
    /// Counts the calls of `recheck`, and the files.
    generation: u64,
    files: u64,
    runs: Runs,
}

struct Entry {
    source: Arc<Source>,
    generation: u64,
}

/// One version of a file.
struct Source {
    id: u64,
    version: Version,
    /// Its path in the project, for messages.
    path: String,
    info: OnceLock<Result<Info, VideoError>>,
    /// When its pictures end.
    end: OnceLock<Result<i64, VideoError>>,
    /// The time of its last picture, once it is known.
    last: AtomicI64,
}

impl std::fmt::Debug for Videos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let known = lock(&self.0.0.known);
        let mut paths: Vec<&String> = known.sources.keys().map(|(_, path)| path).collect();
        paths.sort();
        f.debug_tuple("Videos").field(&paths).finish()
    }
}

/// Nothing that is locked here can panic half way through a change.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Videos {
    /// What a video of the project at `root` shows. `path` follows the rules of `read_asset`.
    /// If the picture isn't decoded yet, this waits for it.
    pub fn picture(
        &self,
        root: &Path,
        path: &str,
        moment: &Moment,
    ) -> Result<VideoPicture, VideoError> {
        let source = self.source(root, path)?;
        let ffmpeg = self.ffmpeg()?;
        let info = source.info(&ffmpeg)?;
        let start = micros(moment.start);
        let time = source.time(&ffmpeg, moment)?;
        let near = if time - start < NEAR_START {
            start
        } else {
            // After the end, only the last picture is needed.
            info.duration.map_or(time, |duration| time.min(duration))
        };
        let picture = self.decoded(&ffmpeg, &source, info, time, near)?;
        let (width, height) = picture.size();
        let is_over = info.duration.is_some_and(|duration| start >= duration);
        Ok(VideoPicture {
            image: picture.image(path, info.colors),
            width,
            height,
            problem: is_over.then(|| {
                format!("{path} is over before `trimBefore`, so only its last picture shows")
            }),
        })
    }

    /// Looks at each file again before it is used the next time. What was decoded of a file
    /// that is still the same stays.
    pub fn recheck(&self) {
        let mut ffmpeg = lock(&self.0.0.ffmpeg);
        // It may have been installed meanwhile.
        if matches!(*ffmpeg, Some(Err(_))) {
            *ffmpeg = None;
        }
        let mut known = lock(&self.0.0.known);
        known.generation += 1;
        known.runs.forget_errors();
    }

    fn ffmpeg(&self) -> Result<Ffmpeg, FfmpegError> {
        lock(&self.0.0.ffmpeg)
            .get_or_insert_with(Ffmpeg::find)
            .clone()
    }

    fn source(&self, root: &Path, path: &str) -> Result<Arc<Source>, VideoError> {
        let mut known = lock(&self.0.0.known);
        let known = &mut *known;
        let key = (root.to_path_buf(), path.to_string());
        let entry = known.sources.get_mut(&key);
        if let Some(entry) = &entry
            && entry.generation == known.generation
        {
            return Ok(Arc::clone(&entry.source));
        }
        let version = Version::find(root, path)?;
        if let Some(entry) = entry {
            let is_same = entry.source.version == version && !entry.source.has_failed();
            if is_same {
                entry.generation = known.generation;
                return Ok(Arc::clone(&entry.source));
            }
            known.runs.forget(entry.source.id);
            // Its runs end.
            self.0.0.changed.notify_all();
        }
        known.files += 1;
        let source = Arc::new(Source {
            id: known.files,
            version,
            path: path.to_string(),
            info: OnceLock::new(),
            end: OnceLock::new(),
            last: AtomicI64::new(i64::MAX),
        });
        let entry = Entry {
            source: Arc::clone(&source),
            generation: known.generation,
        };
        known.sources.insert(key, entry);
        Ok(source)
    }

    /// The picture that a file shows at a time. A new run would begin a bit before `near`.
    fn decoded(
        &self,
        ffmpeg: &Ffmpeg,
        source: &Arc<Source>,
        info: &Info,
        time: i64,
        near: i64,
    ) -> Result<Arc<Picture>, VideoError> {
        let mut margin = MARGIN;
        let mut known = lock(&self.0.0.known);
        loop {
            // After the last picture, there is nothing to look for.
            let time = time.min(source.last.load(Ordering::Relaxed));
            match known.runs.find(source.id, time) {
                Found::Here(picture) => {
                    // The run may have room for the next one now.
                    self.0.0.changed.notify_all();
                    return Ok(picture);
                }
                Found::Failed(error) => return Err(error),
                Found::Coming(id) => {
                    known.runs.wait(id, time);
                    self.0.0.changed.notify_all();
                    let changed = self.0.0.changed.wait(known);
                    known = changed.unwrap_or_else(PoisonError::into_inner);
                    known.runs.stop_waiting(id, time);
                }
                Found::Nowhere => {
                    let from = near.min(time).saturating_sub(margin);
                    // Some files can't start everywhere, or show a picture for a long time.
                    margin = margin.saturating_mul(10);
                    let from = if from > 0 && info.can_seek {
                        from
                    } else {
                        i64::MIN
                    };
                    let (id, decoding) = known.runs.start(source.id, from, time, info.can_seek);
                    let cores = std::thread::available_parallelism().map_or(1, usize::from);
                    let run = NewRun {
                        shared: Arc::clone(&self.0.0),
                        id,
                        ffmpeg: ffmpeg.clone(),
                        source: Arc::clone(source),
                        info: info.clone(),
                        from: (from > 0).then_some(from),
                        threads: cores.div_ceil(decoding).min(16),
                    };
                    let thread = std::thread::Builder::new().name("oxmotion-video".into());
                    if let Err(error) = thread.spawn(move || run.decode()) {
                        let error = VideoError::Broken {
                            path: source.path.clone(),
                            message: format!("can't start a thread: {error}"),
                        };
                        known.runs.fail(id, error);
                    }
                }
            }
        }
    }
}

impl Source {
    fn info(&self, ffmpeg: &Ffmpeg) -> Result<&Info, VideoError> {
        let probe = || probe(ffmpeg, &self.version.file, &self.path);
        self.info.get_or_init(probe).as_ref().map_err(Clone::clone)
    }

    /// Whether to look at it again, also if it didn't change.
    fn has_failed(&self) -> bool {
        matches!(self.info.get(), Some(Err(_))) || matches!(self.end.get(), Some(Err(_)))
    }

    /// The time in the file that a moment is at.
    fn time(&self, ffmpeg: &Ffmpeg, moment: &Moment) -> Result<i64, VideoError> {
        let start = micros(moment.start);
        let elapsed = micros(moment.elapsed);
        let end = moment.end.map(micros);
        if moment.is_loop {
            let length = || length(ffmpeg, &self.version.file, &self.path);
            let file = self.end.get_or_init(length).clone()?;
            let end = end.map_or(file, |end| end.min(file));
            return Ok(start + repeated(elapsed, end - start));
        }
        // The picture that begins at the end isn't part of it.
        let last = end.map_or(i64::MAX, |end| end - TOLERANCE - 1);
        Ok(start.saturating_add(elapsed).min(last).max(start))
    }
}

/// How far a loop of `length` is in its round.
fn repeated(elapsed: i64, length: i64) -> i64 {
    if length <= TOLERANCE {
        return 0;
    }
    let past = elapsed.rem_euclid(length);
    // Rounding can leave a bit of the round before.
    if length - past <= TOLERANCE { 0 } else { past }
}

/// Seconds as millionths of one. More than any file has becomes a time that one can still
/// calculate with.
fn micros(seconds: f64) -> i64 {
    const MOST: f64 = 1e15;
    (seconds * SECOND as f64).round().min(MOST) as i64
}

/// Decodes a part of a file on a thread of its own.
struct NewRun {
    shared: Arc<Shared>,
    id: u64,
    ffmpeg: Ffmpeg,
    source: Arc<Source>,
    info: Info,
    from: Option<i64>,
    threads: usize,
}

impl NewRun {
    fn decode(self) {
        let result = self.decode_until_done();
        let mut known = lock(&self.shared.known);
        match result {
            Ok(()) => {}
            // The pictures before an error can be shown.
            Err(_) if known.runs.last_time(self.id).is_some() => known.runs.finish(self.id),
            Err(error) => known.runs.fail(self.id, error),
        }
        self.shared.changed.notify_all();
    }

    fn decode_until_done(&self) -> Result<(), VideoError> {
        let path = &self.source.path;
        let file = &self.source.version.file;
        let mut decoder = Decoder::start(
            &self.ffmpeg,
            file,
            path,
            &self.info,
            self.from,
            self.threads,
        )?;
        let mut next_time = self.from.unwrap_or(0);
        let mut last_time = None;
        while self.is_needed() {
            let Some((time, duration, picture)) = decoder.next(path)? else {
                if last_time.is_none() && self.from.is_none() {
                    return Err(VideoError::NoPictures { path: path.clone() });
                }
                if let Some(last) = last_time {
                    self.source.last.store(last, Ordering::Relaxed);
                }
                lock(&self.shared.known).runs.finish(self.id);
                return Ok(());
            };
            let time = time.unwrap_or(next_time);
            next_time = time + duration;
            // Broken files can go back in time.
            if last_time.is_none_or(|last| last < time) {
                last_time = Some(time);
                lock(&self.shared.known).runs.add(self.id, time, picture);
                self.shared.changed.notify_all();
            }
        }
        Ok(())
    }

    /// Waits until someone needs the next picture. Returns false if nobody does.
    fn is_needed(&self) -> bool {
        let since = Instant::now();
        let mut known = lock(&self.shared.known);
        loop {
            match known.runs.needs_more(self.id) {
                Some(true) => return true,
                None => return false,
                Some(false) => {}
            }
            let Some(left) = IDLE.checked_sub(since.elapsed()) else {
                known.runs.stop(self.id);
                return false;
            };
            let changed = self.shared.changed.wait_timeout(known, left);
            known = changed.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_comes_back_to_its_start() {
        let length = SECOND / 2;
        let rounds = [
            0,
            1,
            length - TOLERANCE - 1,
            length - TOLERANCE,
            length,
            length + 7,
        ];
        let places = rounds.map(|elapsed| repeated(elapsed, length));
        assert_eq!(places, [0, 1, length - TOLERANCE - 1, 0, 0, 7]);
        assert_eq!(repeated(1_000_000 * length + 9, length), 9);
        // Nothing to repeat.
        assert_eq!(
            [0, -5, TOLERANCE].map(|length| repeated(77, length)),
            [0; 3]
        );
    }

    #[test]
    fn times_that_no_file_has_can_be_calculated_with() {
        assert_eq!(micros(1.25), 1_250_000);
        assert_eq!(micros(1.0 / 3.0), 333_333);
        let most = micros(f64::MAX);
        assert_eq!(most, micros(f64::INFINITY));
        assert!(most.checked_mul(4).is_some());
    }
}

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use oxmotion_core::{Moment, SAMPLE_RATE, VideoPicture};
use oxmotion_ffmpeg::{Ffmpeg, FfmpegError};

use super::decoder::{Decoder, Info, is_damaged, length, probe};
use super::error::VideoError;
use super::picture::Picture;
use super::runs::{Found, Runs};
use super::{SECOND, TOLERANCE};
use crate::parallel::in_parallel;
use crate::version::Version;

/// How much earlier than needed a run begins. Frames aren't always rendered in their order, and
/// the picture of a time can begin before it.
const MARGIN: i64 = SECOND;

/// A run that isn't too far in the part that plays begins at the start of it.
const NEAR_START: i64 = 2 * SECOND;

/// How long an FFmpeg waits until someone needs more pictures. While it runs, its file can't
/// be replaced on Windows.
const IDLE: Duration = Duration::from_secs(5);

/// How often a thread that waits for a picture checks whether it was cancelled.
const CHECK: Duration = Duration::from_millis(50);

/// If the first picture of a run comes so much too late, FFmpeg had to leave some out. In a
/// video that never has a whole new picture, but a new strip of it each time, those that come
/// next can still have mistakes.
const LATE: i64 = SECOND / 5;

/// How long they can have them.
const UNSURE: i64 = SECOND;

/// A file that ends so much too early isn't complete.
const MISSING: i64 = SECOND / 2;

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
    }
}

#[derive(Default)]
struct Shared {
    /// Looked for when the first video is needed.
    ffmpeg: Mutex<Option<Result<Ffmpeg, FfmpegError>>>,
    known: Mutex<Known>,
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
    info: Once<Info>,
    /// When its pictures end. A loop needs to know that before it begins.
    end: Once<i64>,
    /// Its last picture, once that was decoded.
    last: OnceLock<Last>,
}

struct Last {
    time: i64,
    duration: i64,
    /// Whether the file should go on after it.
    is_damaged: bool,
}

/// Something that is found out once. An error stays too.
struct Once<T>(Mutex<Option<Result<T, VideoError>>>);

impl<T: Clone> Once<T> {
    fn new() -> Self {
        Once(Mutex::new(None))
    }

    /// While one thread looks for it, others wait.
    fn get(&self, find: impl FnOnce() -> Result<T, VideoError>) -> Result<T, VideoError> {
        let mut known = lock(&self.0);
        if let Some(known) = &*known {
            return known.clone();
        }
        let found = find();
        if !matches!(found, Err(VideoError::Cancelled)) {
            *known = Some(found.clone());
        }
        found
    }

    /// What is known, without waiting for it.
    fn known(&self) -> Option<Result<T, VideoError>> {
        match self.0.try_lock() {
            Ok(known) => known.clone(),
            Err(TryLockError::Poisoned(known)) => known.into_inner().clone(),
            Err(TryLockError::WouldBlock) => None,
        }
    }
}

/// A picture that someone needs.
struct Want {
    ffmpeg: Ffmpeg,
    source: Arc<Source>,
    info: Info,
    time: i64,
    /// A new run would begin a bit before this, by `margin`.
    near: i64,
    margin: i64,
    /// The run that it comes from, and the time that this waits for.
    waiting: Option<(u64, i64, Arc<Condvar>)>,
}

/// The pictures of a frame. While something has this, they stay in memory.
#[derive(Default)]
pub struct Prepared {
    _pictures: Vec<Arc<Picture>>,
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
    /// If the picture isn't decoded yet, this waits for it, until `cancelled` is true.
    pub fn picture(
        &self,
        root: &Path,
        path: &str,
        moment: &Moment,
        cancelled: &AtomicBool,
    ) -> Result<VideoPicture, VideoError> {
        let source = self.source(root, path)?;
        let want = self.want(source, moment, cancelled)?;
        let (source, colors) = (Arc::clone(&want.source), want.info.colors);
        let (time, length) = (want.time, want.info.duration);
        let mut found = self.decoded(&mut [want], cancelled);
        let picture = found.pop().unwrap_or(Err(VideoError::Cancelled))?;
        let (width, height) = picture.size();
        Ok(VideoPicture {
            image: picture.image(path, colors),
            width,
            height,
            problem: source.problem(micros(moment.start), time, length),
        })
    }

    /// Makes sure that the pictures of all videos in a frame are decoded. That is faster than
    /// to call `picture` for one after the other, because they come at the same time. What is
    /// wrong with one of them is for `picture` to say.
    pub fn prepare(
        &self,
        root: &Path,
        videos: &[(&str, Moment)],
        cancelled: &AtomicBool,
    ) -> Prepared {
        let sources = videos.iter().filter_map(|(path, moment)| {
            let source = self.source(root, path).ok()?;
            Some((source, moment))
        });
        let sources: Vec<(Arc<Source>, &Moment)> = sources.collect();
        let is_new = |(source, moment): &&(Arc<Source>, &Moment)| !source.is_known(moment.is_loop);
        let new: Vec<&(Arc<Source>, &Moment)> = sources.iter().filter(is_new).collect();
        in_parallel(&new, |(source, moment)| {
            let _ = self.want(Arc::clone(source), moment, cancelled);
        });
        let wants = sources.into_iter();
        let wants = wants.filter_map(|(source, moment)| self.want(source, moment, cancelled).ok());
        let mut wants: Vec<Want> = wants.collect();
        // The same picture can be there more than once.
        wants.sort_by_key(|want| (want.source.id, want.time));
        wants.dedup_by_key(|want| (want.source.id, want.time));
        let found = self.decoded(&mut wants, cancelled);
        Prepared {
            _pictures: found.into_iter().flatten().collect(),
        }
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
        }
        known.files += 1;
        let source = Arc::new(Source {
            id: known.files,
            version,
            path: path.to_string(),
            info: Once::new(),
            end: Once::new(),
            last: OnceLock::new(),
        });
        let entry = Entry {
            source: Arc::clone(&source),
            generation: known.generation,
        };
        known.sources.insert(key, entry);
        Ok(source)
    }

    /// Finds out which picture of a file a moment needs.
    fn want(
        &self,
        source: Arc<Source>,
        moment: &Moment,
        cancelled: &AtomicBool,
    ) -> Result<Want, VideoError> {
        let ffmpeg = self.ffmpeg()?;
        let info = source.info(&ffmpeg, cancelled)?;
        let start = micros(moment.start);
        let time = source.time(&ffmpeg, &info, moment, cancelled)?;
        let near = if time - start < NEAR_START {
            start
        } else {
            // After the end, only the last picture is needed.
            info.duration.map_or(time, |duration| time.min(duration))
        };
        Ok(Want {
            ffmpeg,
            source,
            info,
            time,
            near,
            margin: MARGIN,
            waiting: None,
        })
    }

    /// Waits for the pictures that a frame needs.
    fn decoded(
        &self,
        wants: &mut [Want],
        cancelled: &AtomicBool,
    ) -> Vec<Result<Arc<Picture>, VideoError>> {
        let count = wants.len();
        let mut known = lock(&self.0.0.known);
        known.runs.expect(count);
        // All of them are on their way while this waits for the first one.
        let looked = wants.iter_mut();
        let looked: Vec<_> = looked
            .map(|want| self.look(&mut known, want, count))
            .collect();
        let mut pictures = Vec::with_capacity(count);
        for (want, mut found) in wants.iter_mut().zip(looked) {
            pictures.push(loop {
                if let Some(found) = found {
                    break found;
                }
                if cancelled.load(Ordering::Relaxed) {
                    want.stop_waiting(&mut known.runs);
                    break Err(VideoError::Cancelled);
                }
                if let Some((_, _, changed)) = &want.waiting {
                    let waited = changed.wait_timeout(known, CHECK);
                    known = waited.unwrap_or_else(PoisonError::into_inner).0;
                }
                found = self.look(&mut known, want, count);
            });
        }
        pictures
    }

    /// The picture that is needed, if it is there or can't be had. If not, this makes sure that
    /// it comes. `count` is the number of videos in the frame.
    fn look(
        &self,
        known: &mut Known,
        want: &mut Want,
        count: usize,
    ) -> Option<Result<Arc<Picture>, VideoError>> {
        want.stop_waiting(&mut known.runs);
        loop {
            // After the last picture, there is nothing to look for.
            let last = want.source.last.get().map_or(i64::MAX, |last| last.time);
            let time = want.time.min(last);
            match known.runs.find(want.source.id, time) {
                Found::Here(picture) => return Some(Ok(picture)),
                Found::Failed(error) => return Some(Err(error)),
                Found::Coming(id) => {
                    let changed = known.runs.wait(id, time);
                    want.waiting = changed.map(|changed| (id, time, changed));
                    return None;
                }
                Found::Nowhere => self.start(&mut known.runs, want, time, count),
            }
        }
    }

    /// Starts an FFmpeg that decodes the picture of a time, and what comes after it.
    fn start(&self, runs: &mut Runs, want: &mut Want, time: i64, count: usize) {
        let from = want.near.min(time).saturating_sub(want.margin);
        // Some files can't start everywhere, or show a picture for a long time.
        want.margin = want.margin.saturating_mul(10);
        let can_seek = want.info.can_seek;
        let from = if from > 0 && can_seek { from } else { i64::MIN };
        let (id, changed) = runs.start(want.source.id, from, time, can_seek);
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let run = NewRun {
            shared: Arc::clone(&self.0.0),
            id,
            changed,
            ffmpeg: want.ffmpeg.clone(),
            source: Arc::clone(&want.source),
            info: want.info.clone(),
            from: (from > 0).then_some(from),
            threads: cores.div_ceil(runs.decoding().max(count)).min(16),
        };
        let thread = std::thread::Builder::new().name("oxmotion-video".into());
        if let Err(error) = thread.spawn(move || run.decode()) {
            let error = VideoError::Broken {
                path: want.source.path.clone(),
                message: format!("can't start a thread: {error}"),
            };
            runs.fail(id, error);
        }
    }
}

impl Want {
    fn stop_waiting(&mut self, runs: &mut Runs) {
        if let Some((id, time, _)) = self.waiting.take() {
            runs.stop_waiting(id, time);
        }
    }
}

impl Source {
    fn info(&self, ffmpeg: &Ffmpeg, cancelled: &AtomicBool) -> Result<Info, VideoError> {
        let file = &self.version.file;
        self.info.get(|| probe(ffmpeg, file, &self.path, cancelled))
    }

    /// Whether everything is known that a video needs before it begins.
    fn is_known(&self, is_loop: bool) -> bool {
        self.info.known().is_some() && (!is_loop || self.end.known().is_some())
    }

    /// Whether to look at it again, also if it didn't change.
    fn has_failed(&self) -> bool {
        matches!(self.info.known(), Some(Err(_))) || matches!(self.end.known(), Some(Err(_)))
    }

    /// The time in the file that a moment is at.
    fn time(
        &self,
        ffmpeg: &Ffmpeg,
        info: &Info,
        moment: &Moment,
        cancelled: &AtomicBool,
    ) -> Result<i64, VideoError> {
        let start = micros(moment.start);
        if moment.is_loop {
            let file = &self.version.file;
            let length = || length(ffmpeg, file, &self.path, info, cancelled);
            let file = self.end.get(length)? as f64 / SECOND as f64;
            let end = moment.end.map_or(file, |end| end.min(file));
            return Ok(start + repeated(moment.elapsed, moment.start, end));
        }
        // The picture that begins at the end isn't part of it.
        let last = moment.end.map(micros);
        let last = last.map_or(i64::MAX, |end| end - TOLERANCE - 1);
        Ok(start
            .saturating_add(micros(moment.elapsed))
            .min(last)
            .max(start))
    }

    /// What isn't as it should be with the picture of a time, in a part from `start` on.
    /// `length` is how long the file should be.
    fn problem(&self, start: i64, time: i64, length: Option<i64>) -> Option<String> {
        let path = &self.path;
        let last = self.last.get();
        let damaged = last.filter(|last| last.is_damaged && time >= last.time + last.duration);
        if let Some((last, length)) = damaged.zip(length) {
            let seconds = |time: i64| time as f64 / SECOND as f64;
            return Some(format!(
                "{path} is damaged: its pictures end after {:.1} of {:.1} seconds, so the last one stays",
                seconds(last.time + last.duration),
                seconds(length),
            ));
        }
        let is_over = length.is_some_and(|length| start >= length);
        is_over
            .then(|| format!("{path} is over before `trimBefore`, so only its last picture shows"))
    }
}

/// How far a loop of the part from `start` to `end` is in its round, after so many seconds. A
/// round has a whole number of samples, so that the pictures stay with the sound.
fn repeated(elapsed: f64, start: f64, end: f64) -> i64 {
    let sample = |seconds: f64| (seconds * f64::from(SAMPLE_RATE)).round();
    let length = (sample(end) - sample(start)) / f64::from(SAMPLE_RATE);
    if micros(length) <= TOLERANCE {
        return 0;
    }
    let past = micros(elapsed.rem_euclid(length));
    // Rounding can leave a bit of the round before.
    if micros(length) - past <= TOLERANCE {
        0
    } else {
        past
    }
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
    /// Someone may need more of its pictures.
    changed: Arc<Condvar>,
    ffmpeg: Ffmpeg,
    source: Arc<Source>,
    info: Info,
    from: Option<i64>,
    threads: usize,
}

impl NewRun {
    fn decode(self) {
        if let Err(error) = self.decode_until_done() {
            lock(&self.shared.known).runs.fail(self.id, error);
        }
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
        // Before this, pictures can have mistakes.
        let mut sure_from = None;
        while self.is_needed() {
            let Some((time, duration, picture)) = decoder.next(path)? else {
                if last_time.is_none() && self.from.is_none() {
                    return Err(VideoError::NoPictures { path: path.clone() });
                }
                if let Some(time) = last_time {
                    let is_early = |length| length - next_time >= MISSING;
                    let last = Last {
                        time,
                        duration: next_time - time,
                        is_damaged: self.info.duration.is_some_and(is_early)
                            && is_damaged(&self.ffmpeg, file, &self.info, time),
                    };
                    // Another run may have found it before.
                    let _ = self.source.last.set(last);
                }
                lock(&self.shared.known).runs.finish(self.id);
                return Ok(());
            };
            let time = time.unwrap_or(next_time);
            let sure_from = *sure_from.get_or_insert_with(|| {
                // The first picture of the file is always a whole one.
                let late = self.from.map_or(0, |from| time - from);
                let is_unsure = late > LATE.max(2 * duration);
                if is_unsure { time + UNSURE } else { time }
            });
            if time < sure_from {
                continue;
            }
            // Broken files can go back in time.
            if last_time.is_none_or(|last| last < time) {
                next_time = time + duration;
                last_time = Some(time);
                lock(&self.shared.known).runs.add(self.id, time, picture);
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
                known.runs.rest(self.id);
                return false;
            };
            let changed = self.changed.wait_timeout(known, left);
            known = changed.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_comes_back_to_its_start() {
        let elapsed = [0.0, 0.000001, 0.498999, 0.499, 0.5, 0.500007];
        let places = elapsed.map(|elapsed| repeated(elapsed, 1.0, 1.5));
        assert_eq!(places, [0, 1, 498_999, 0, 0, 7]);
        assert_eq!(repeated(500_000.25, 1.0, 1.5), 250_000);
        // Nothing to repeat.
        let parts = [(1.0, 1.0), (2.0, 1.5), (1.0, 1.001)];
        let places = parts.map(|(start, end)| repeated(77.7, start, end));
        assert_eq!(places, [0; 3]);
    }

    #[test]
    fn a_loop_stays_with_its_sound() {
        // 48048 samples, as the sound of the same part.
        let end = 1.001;
        assert_eq!(repeated(3600.0 * end + 0.5, 0.0, end), SECOND / 2);
        // The sound has 1602 samples, and not 1601.6.
        let end = 1001.0 / 30_000.0;
        let round = 1602.0 / 48_000.0;
        let place = repeated(100_000.0 * round + 0.01, 0.0, end);
        assert_eq!(place, 10_000);
    }

    #[test]
    fn times_that_no_file_has_can_be_calculated_with() {
        assert_eq!(micros(1.25), 1_250_000);
        assert_eq!(micros(1.0 / 3.0), 333_333);
        let most = micros(f64::MAX);
        assert_eq!(most, micros(f64::INFINITY));
        assert!(most.checked_mul(4).is_some());
    }

    /// Makes a file that shows its time as one of 10 shades, which change every second.
    fn make_shades(folder: &Path, name: &str, seconds: u32, fps: u32) {
        let source = format!(
            "nullsrc=s=32x32:r={fps}:d={seconds},\
             geq=lum='16+22*mod(floor(N/{fps}),10)':cb=128:cr=128,format=yuv420p"
        );
        let status = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", &source, "-g", "60"])
            .arg(folder.join(name))
            .status()
            .unwrap();
        assert!(status.success());
    }

    struct Clip {
        path: String,
        /// The second of its file that it begins with.
        start: u32,
        /// The frame that it begins at.
        from: u32,
    }

    /// Renders frames on 8 threads, as an export does it. Returns how many FFmpegs were needed,
    /// and how many seconds of its file each decoded at most.
    fn render(folder: &Path, clips: &[Clip], frames: u32) -> (u64, i64) {
        let videos = Videos::default();
        let next = std::sync::atomic::AtomicU32::new(0);
        let go_on = AtomicBool::new(false);
        let work = || {
            loop {
                let frame = next.fetch_add(1, Ordering::Relaxed);
                if frame >= frames {
                    return;
                }
                let shown = clips.iter().filter(|clip| clip.from <= frame);
                let shown = shown.map(|clip| {
                    let moment = Moment {
                        start: f64::from(clip.start),
                        end: None,
                        elapsed: f64::from(frame - clip.from) / 30.0,
                        is_loop: false,
                    };
                    let shade = (clip.start + (frame - clip.from) / 30) % 10;
                    ((clip.path.as_str(), moment), shade)
                });
                let (wanted, shades): (Vec<_>, Vec<_>) = shown.unzip();
                let _prepared = videos.prepare(folder, &wanted, &go_on);
                for ((path, moment), shade) in wanted.iter().zip(shades) {
                    let picture = videos.picture(folder, path, moment, &go_on).unwrap();
                    let luma = picture.image.levels()[0].prepared(|pixels| pixels[0]);
                    let found = f64::from(*luma) * 219.0 / 255.0 / 22.0;
                    assert_eq!(found.round() as u32, shade, "{path} at {moment:?}");
                }
            }
        };
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(work);
            }
        });
        let known = lock(&videos.0.0.known);
        (known.runs.started(), known.runs.longest() / SECOND)
    }

    #[test]
    #[ignore = "needs FFmpeg"]
    fn each_part_of_a_file_has_its_own_ffmpeg() {
        let dir = tempfile::tempdir().unwrap();
        make_shades(dir.path(), "a.mp4", 200, 30);
        let parts = [180, 20, 100, 60, 140].map(|start| Clip {
            path: "a.mp4".to_string(),
            start,
            from: 0,
        });
        let (started, longest) = render(dir.path(), &parts, 90);
        assert_eq!(started, 5);
        // Three seconds, and a bit before and after them.
        assert!(longest <= 5, "{longest}");
    }

    #[test]
    #[ignore = "needs FFmpeg"]
    fn a_frame_can_show_many_videos() {
        let dir = tempfile::tempdir().unwrap();
        make_shades(dir.path(), "a.mp4", 20, 30);
        // One after the other begins, and none of them ends.
        let clips = (0..30).map(|index| Clip {
            path: format!("{index}.mp4"),
            start: index % 10,
            from: index * 2,
        });
        let clips: Vec<Clip> = clips.collect();
        for clip in &clips {
            std::fs::copy(dir.path().join("a.mp4"), dir.path().join(&clip.path)).unwrap();
        }
        assert_eq!(render(dir.path(), &clips, 90).0, 30);
    }
}

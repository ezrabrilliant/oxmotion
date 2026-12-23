//! Which pictures are in memory, and which are on their way.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::{Arc, Condvar};

use super::error::VideoError;
use super::picture::Picture;
use super::{SECOND, TOLERANCE};

/// How far ahead of what was asked for a run decodes. All of them together use at most half of
/// the memory for that. Two pictures are always there, because the second one says how long the
/// first is on.
const AHEAD: usize = 12;

/// Something that comes this much later is worth waiting for. To start another FFmpeg would
/// take longer.
const PATIENCE: i64 = 3 * SECOND;

/// The memory for pictures: about 80 of 1920x1080, and 650 if a video needs that many again
/// and again.
const BYTES: Range<usize> = 256 << 20..2 << 30;

/// How many FFmpegs run at the same time, unless a frame shows more videos. There can be twice
/// as many if that turns out to be too few, for example because two scenes are rendered at the
/// same time.
const PROCESSES: usize = 12;

/// How many runs that are over and forgotten are remembered, to find out that it was too early.
const PAST: usize = 100;

/// How often the FFmpegs of a file can fail before that is an error. They may have been stopped
/// from outside, for example because there was too little memory.
const FAILURES: usize = 4;

/// Everything that was decoded, and what decodes more of it.
pub(super) struct Runs {
    runs: Vec<Run>,
    /// Those that have no pictures any more.
    past: VecDeque<Run>,
    /// The files whose FFmpegs failed, and how far these got.
    failures: Vec<(u64, i64)>,
    /// How much memory the pictures may take. It grows up to the end of the range.
    limit: Range<usize>,
    /// How many runs may decode, and the most that a frame needs.
    most: usize,
    expected: usize,
    /// Counts the runs, and how often something was used.
    started: u64,
    uses: u64,
}

/// Pictures of a file that follow each other, from one FFmpeg.
struct Run {
    id: u64,
    /// Which file it decodes.
    source: u64,
    /// Every picture from this time on is here, or will be.
    from: i64,
    /// What `from` was at first, before pictures were forgotten.
    began: i64,
    pictures: VecDeque<Kept>,
    /// The time of the last picture that it had.
    last: Option<i64>,
    state: State,
    /// The time that it was started for.
    goal: i64,
    /// The latest time that was asked for.
    wanted: i64,
    /// How far after its goal or its last picture something can be so that it is worth waiting
    /// for.
    patience: i64,
    /// The times that threads wait for.
    waiting: Vec<i64>,
    /// Wakes the threads that wait for its pictures, and the one that decodes them. When a run
    /// is dropped, it does that too.
    changed: Arc<Condvar>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.changed.notify_all();
    }
}

struct Kept {
    time: i64,
    picture: Arc<Picture>,
    last_use: u64,
}

#[derive(Debug, Clone, PartialEq)]
enum State {
    Decoding,
    /// Nobody needed more of it for a while.
    Idle,
    /// There were too many, or its FFmpeg failed. Another one can go on.
    Stopped,
    /// The last picture is that of the file.
    Done,
    /// There are no more pictures because of this.
    Failed(VideoError),
}

/// Where the picture of a time is.
pub(super) enum Found {
    Here(Arc<Picture>),
    /// It will come from the run with this number.
    Coming(u64),
    Failed(VideoError),
    Nowhere,
}

impl Default for Runs {
    fn default() -> Self {
        Runs::new(BYTES, PROCESSES)
    }
}

impl Runs {
    fn new(limit: Range<usize>, most: usize) -> Self {
        Runs {
            runs: Vec::new(),
            past: VecDeque::new(),
            failures: Vec::new(),
            limit,
            most,
            expected: most,
            started: 0,
            uses: 0,
        }
    }

    /// Looks for what a file shows at a time.
    pub(super) fn find(&mut self, source: u64, time: i64) -> Found {
        self.uses += 1;
        let uses = self.uses;
        let mut found = Found::Nowhere;
        for run in self.runs.iter_mut().filter(|run| run.source == source) {
            match run.find(time, uses) {
                here @ Found::Here(_) => return here,
                Found::Nowhere => {}
                other => found = other,
            }
        }
        found
    }

    /// Adds a run whose pictures begin at `from`, because the picture of `time` is needed. In
    /// some files, all runs begin at the start. Returns its number, and what wakes the thread
    /// that decodes it.
    pub(super) fn start(
        &mut self,
        source: u64,
        from: i64,
        time: i64,
        can_seek: bool,
    ) -> (u64, Arc<Condvar>) {
        let runs = self.runs.iter().chain(&self.past);
        let runs = runs.filter(|run| run.source == source);
        if runs.clone().any(|run| run.has_forgotten(time)) {
            let more = self.limit.start.saturating_add(self.limit.start / 2);
            self.limit.start = more.min(self.limit.end);
        }
        if self.most < 2 * self.expected && runs.clone().any(|run| run.was_stopped_before(time)) {
            self.most += 1;
        }
        self.started += 1;
        let changed = Arc::new(Condvar::new());
        self.runs.push(Run {
            id: self.started,
            source,
            from,
            began: from,
            pictures: VecDeque::new(),
            last: None,
            state: State::Decoding,
            goal: time,
            wanted: time,
            patience: if can_seek { PATIENCE } else { i64::MAX },
            waiting: Vec::new(),
            changed: Arc::clone(&changed),
        });
        // Someone who moves through a video quickly starts many.
        while self.decoding() > self.most {
            let unused = self.runs.iter_mut().filter(|run| {
                run.state == State::Decoding && run.waiting.is_empty() && run.id != self.started
            });
            let Some(run) = unused.min_by_key(|run| run.last_use()) else {
                break;
            };
            run.state = State::Stopped;
            run.changed.notify_all();
        }
        (self.started, changed)
    }

    /// Says how many videos a frame shows. All of them can decode at the same time.
    pub(super) fn expect(&mut self, videos: usize) {
        self.expected = self.expected.max(videos);
        self.most = self.most.max(videos);
    }

    /// How long the longest part is that one run decoded.
    #[cfg(test)]
    pub(super) fn longest(&self) -> i64 {
        let runs = self.runs.iter().chain(&self.past);
        let lengths = runs.filter_map(|run| Some(run.last? - run.began.max(0)));
        lengths.max().unwrap_or(0)
    }

    /// How many runs there were so far.
    #[cfg(test)]
    pub(super) fn started(&self) -> u64 {
        self.started
    }

    pub(super) fn decoding(&self) -> usize {
        let decoding = |run: &&Run| run.state == State::Decoding;
        self.runs.iter().filter(decoding).count()
    }

    /// Says that a thread waits for the picture of a time. The run doesn't forget it then.
    /// Returns what wakes the thread.
    pub(super) fn wait(&mut self, id: u64, time: i64) -> Option<Arc<Condvar>> {
        let run = self.run(id)?;
        run.waiting.push(time);
        run.want(time);
        Some(Arc::clone(&run.changed))
    }

    pub(super) fn stop_waiting(&mut self, id: u64, time: i64) {
        if let Some(run) = self.run(id)
            && let Some(index) = run.waiting.iter().position(|waiting| *waiting == time)
        {
            run.waiting.swap_remove(index);
        }
    }

    /// Whether a run should decode the next picture now, or `None` if it should end.
    pub(super) fn needs_more(&mut self, id: u64) -> Option<bool> {
        let most_bytes = self.limit.start / 2 / self.decoding().max(1);
        let run = self.run(id).filter(|run| run.state == State::Decoding)?;
        let ahead = run.pictures.range(run.until(run.wanted)..);
        let bytes: usize = ahead.clone().map(|kept| kept.picture.pixels.len()).sum();
        Some(ahead.len() < 2 || (ahead.len() < AHEAD && bytes < most_bytes))
    }

    /// Adds the next picture of a run.
    pub(super) fn add(&mut self, id: u64, time: i64, picture: Picture) {
        self.uses += 1;
        let last_use = self.uses;
        if let Some(run) = self.run(id) {
            run.last = Some(time);
            run.pictures.push_back(Kept {
                time,
                picture: Arc::new(picture),
                last_use,
            });
            run.changed.notify_all();
        }
        self.make_room();
    }

    /// Nobody needed the next picture of a run for a while.
    pub(super) fn rest(&mut self, id: u64) {
        self.end(id, State::Idle);
    }

    /// The last picture of the file was added.
    pub(super) fn finish(&mut self, id: u64) {
        self.end(id, State::Done);
    }

    /// The FFmpeg of a run failed. If it didn't get as far as it can, another one may.
    pub(super) fn fail(&mut self, id: u64, error: VideoError) {
        let Some(run) = self.run(id) else {
            return;
        };
        let place = (run.source, run.last.unwrap_or(run.goal));
        let failures = self
            .failures
            .iter()
            .filter(|(source, _)| *source == place.0);
        let is_final = !matches!(error, VideoError::Broken { .. })
            || failures.clone().any(|failure| *failure == place)
            || failures.count() + 1 >= FAILURES;
        self.failures.push(place);
        let state = if is_final {
            State::Failed(error)
        } else {
            State::Stopped
        };
        self.end(id, state);
    }

    fn end(&mut self, id: u64, state: State) {
        if let Some(run) = self.run(id) {
            run.state = state;
            run.changed.notify_all();
        }
        self.make_room();
    }

    /// Forgets a file, or only what went wrong with it.
    pub(super) fn forget(&mut self, source: u64) {
        self.runs.retain(|run| run.source != source);
        self.past.retain(|run| run.source != source);
        self.failures.retain(|(other, _)| *other != source);
    }

    pub(super) fn forget_errors(&mut self) {
        self.failures.clear();
        self.runs
            .retain(|run| !matches!(run.state, State::Failed(_)));
    }

    fn run(&mut self, id: u64) -> Option<&mut Run> {
        self.runs.iter_mut().find(|run| run.id == id)
    }

    /// Forgets the pictures that weren't used for the longest time, until the rest takes less
    /// memory than the limit. What is used right now stays, and so does what was decoded ahead.
    fn make_room(&mut self) {
        let pictures = self.runs.iter().flat_map(|run| &run.pictures);
        let mut bytes: usize = pictures.map(|kept| kept.picture.pixels.len()).sum();
        while bytes > self.limit.start {
            let unused = self.runs.iter_mut().filter(|run| run.can_forget());
            let Some(run) = unused.min_by_key(|run| run.pictures[0].last_use) else {
                break;
            };
            if let Some(kept) = run.pictures.pop_front() {
                bytes -= kept.picture.pixels.len();
                run.from = run.pictures.front().map_or(i64::MAX, |next| next.time);
            }
        }
        let is_over = |run: &mut Run| {
            let is_over = matches!(run.state, State::Idle | State::Stopped | State::Done);
            is_over && run.pictures.is_empty()
        };
        self.past.extend(self.runs.extract_if(.., is_over));
        let too_many = self.past.len().saturating_sub(PAST);
        self.past.drain(..too_many);
    }
}

impl Run {
    /// The number of pictures that begin until a time.
    fn until(&self, time: i64) -> usize {
        let limit = time.saturating_add(TOLERANCE);
        self.pictures.partition_point(|kept| kept.time <= limit)
    }

    fn find(&mut self, time: i64, uses: u64) -> Found {
        let count = self.until(time);
        let index = match count {
            // A file can begin a bit after 0. Until then, its first picture shows.
            0 if self.from == i64::MIN && !self.pictures.is_empty() => 0,
            0 if !self.pictures.is_empty() || time < self.from => return Found::Nowhere,
            // Only the next picture shows that this one is still on, or the end of the file.
            _ if count < self.pictures.len() => count - 1,
            _ => match &self.state {
                State::Done if count > 0 => count - 1,
                State::Decoding if self.gets_to(time) => return Found::Coming(self.id),
                State::Failed(error) => return Found::Failed(error.clone()),
                _ => return Found::Nowhere,
            },
        };
        self.want(time);
        let kept = &mut self.pictures[index];
        kept.last_use = uses;
        Found::Here(Arc::clone(&kept.picture))
    }

    /// The run may decode more now, so that it stays ahead.
    fn want(&mut self, time: i64) {
        if time > self.wanted {
            self.wanted = time;
            self.changed.notify_all();
        }
    }

    /// Whether the picture of a later time than those that are here comes soon.
    fn gets_to(&self, time: i64) -> bool {
        let near = self.last.map_or(self.goal, |last| last.max(self.goal));
        time.saturating_sub(near) <= self.patience
    }

    /// Whether the picture of a time was here not long ago.
    fn has_forgotten(&self, time: i64) -> bool {
        let first = self.pictures.front().map(|kept| kept.time);
        let Some(end) = first.or(self.last) else {
            return false;
        };
        self.began <= time && time < end && end - time <= PATIENCE
    }

    /// Whether the picture of a time would be here if the run hadn't been stopped.
    fn was_stopped_before(&self, time: i64) -> bool {
        let is_near = |last| (0..=PATIENCE).contains(&(time - last));
        self.state == State::Stopped && self.last.is_some_and(is_near)
    }

    fn last_use(&self) -> u64 {
        let uses = self.pictures.iter().map(|kept| kept.last_use);
        uses.max().unwrap_or(0)
    }

    /// Whether the first picture isn't needed right now.
    fn can_forget(&self) -> bool {
        let Some(first) = self.pictures.front() else {
            return false;
        };
        // Once the second one is on.
        let is_over = |time: &i64| self.until(*time) > 1;
        let is_ahead = self.state == State::Decoding && !is_over(&self.wanted);
        !is_ahead && self.waiting.iter().all(is_over) && Arc::strong_count(&first.picture) == 1
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use super::super::colors::Format;
    use super::*;

    const FRAME: i64 = SECOND / 10;

    /// A picture of 100 bytes.
    fn picture() -> Picture {
        Picture::new((Format::Rgba, true), (5, 5), 1.0, vec![0; 100])
    }

    /// Adds the pictures of a run, at 10 per second.
    fn add(runs: &mut Runs, id: u64, pictures: Range<i64>) {
        for index in pictures {
            runs.add(id, index * FRAME, picture());
        }
    }

    /// Starts a run and returns its number.
    fn start(runs: &mut Runs, source: u64, from: i64, time: i64) -> u64 {
        runs.start(source, from, time, true).0
    }

    fn broken() -> VideoError {
        VideoError::Broken {
            path: "a".into(),
            message: "b".into(),
        }
    }

    /// What `find` says, in short.
    fn find(runs: &mut Runs, time: i64) -> String {
        match runs.find(1, time) {
            Found::Here(found) => {
                let kept = runs.runs.iter().flat_map(|run| &run.pictures);
                let mut kept = kept.filter(|kept| Arc::ptr_eq(&kept.picture, &found));
                format!("{}", kept.next().unwrap().time / FRAME)
            }
            Found::Coming(id) => format!("run {id}"),
            Found::Failed(error) => error.to_string(),
            Found::Nowhere => "nowhere".to_string(),
        }
    }

    fn times(runs: &Runs) -> Vec<Vec<i64>> {
        let times = |run: &Run| run.pictures.iter().map(|kept| kept.time / FRAME).collect();
        runs.runs.iter().map(times).collect()
    }

    #[test]
    fn a_picture_is_on_until_the_next_one() {
        let mut runs = Runs::default();
        assert_eq!(find(&mut runs, 0), "nowhere");
        assert_eq!(start(&mut runs, 1, 10 * FRAME, 12 * FRAME), 1);
        assert_eq!(find(&mut runs, 9 * FRAME), "nowhere");
        assert_eq!(find(&mut runs, 12 * FRAME), "run 1");
        add(&mut runs, 1, 10..13);
        // It isn't known yet how long the last one is on.
        assert_eq!(find(&mut runs, 12 * FRAME), "run 1");
        assert_eq!(find(&mut runs, 12 * FRAME - TOLERANCE - 1), "11");
        add(&mut runs, 1, 13..14);
        assert_eq!(find(&mut runs, 12 * FRAME), "12");
        assert_eq!(find(&mut runs, 12 * FRAME - TOLERANCE), "12");
        assert_eq!(find(&mut runs, 10 * FRAME), "10");
        assert_eq!(find(&mut runs, 9 * FRAME), "nowhere");
        // The pictures of another file are others.
        assert!(matches!(runs.find(2, 11 * FRAME), Found::Nowhere));
        runs.finish(1);
        assert_eq!(find(&mut runs, 13 * FRAME), "13");
        assert_eq!(find(&mut runs, 1000 * FRAME), "13");
    }

    #[test]
    fn the_first_picture_shows_before_its_time() {
        let mut runs = Runs::default();
        runs.start(1, i64::MIN, 0, true);
        assert_eq!(find(&mut runs, 0), "run 1");
        add(&mut runs, 1, 3..5);
        assert_eq!(find(&mut runs, 0), "3");
        // Another run doesn't know whether it is the first one of the file.
        let mut runs = Runs::default();
        runs.start(1, 0, 0, true);
        add(&mut runs, 1, 3..5);
        assert_eq!(find(&mut runs, 0), "nowhere");
    }

    #[test]
    fn a_run_is_worth_waiting_for_if_it_gets_there_soon() {
        let mut runs = Runs::default();
        // It has to go through 20 seconds first.
        let id = start(&mut runs, 1, 0, 200 * FRAME);
        for pictures in [0..0, 0..2] {
            add(&mut runs, id, pictures);
            assert_eq!(find(&mut runs, 200 * FRAME), "run 1");
            assert_eq!(find(&mut runs, 100 * FRAME), "run 1");
            assert_eq!(find(&mut runs, 200 * FRAME + PATIENCE), "run 1");
            assert_eq!(find(&mut runs, 201 * FRAME + PATIENCE), "nowhere");
        }
        // From then on, its last picture counts.
        add(&mut runs, id, 2..300);
        assert_eq!(find(&mut runs, 299 * FRAME + PATIENCE), "run 1");
        assert_eq!(find(&mut runs, 300 * FRAME + PATIENCE), "nowhere");
        // Another FFmpeg wouldn't be faster if all have to begin at the start.
        let mut runs = Runs::default();
        runs.start(1, i64::MIN, 0, false);
        assert_eq!(find(&mut runs, 10_000 * FRAME), "run 1");
        add(&mut runs, 1, 0..2);
        assert_eq!(find(&mut runs, 10_000 * FRAME), "run 1");
    }

    #[test]
    fn a_run_stays_a_bit_ahead() {
        let mut runs = Runs::default();
        let id = start(&mut runs, 1, 0, 5 * FRAME);
        // Up to the wanted one, and then so many more.
        for index in 0..6 + AHEAD as i64 {
            assert_eq!(runs.needs_more(id), Some(true), "{index}");
            add(&mut runs, id, index..index + 1);
        }
        assert_eq!(runs.needs_more(id), Some(false));
        assert_eq!(find(&mut runs, 6 * FRAME), "6");
        assert_eq!(runs.needs_more(id), Some(true));
        runs.rest(id);
        assert_eq!(runs.needs_more(id), None);
        assert_eq!(runs.needs_more(77), None);
    }

    #[test]
    fn all_runs_together_do_not_decode_too_much_ahead() {
        // Room for 6 pictures, so 3 of them can be ahead.
        let mut runs = Runs::new(600..600, 12);
        let id = start(&mut runs, 1, 0, 0);
        add(&mut runs, id, 0..3);
        assert_eq!(runs.needs_more(id), Some(true));
        let other = start(&mut runs, 2, 0, 0);
        assert_eq!(runs.needs_more(id), Some(false));
        // Two after the wanted one, however little room there is.
        add(&mut runs, other, 0..2);
        assert_eq!(runs.needs_more(other), Some(true));
        add(&mut runs, other, 2..3);
        assert_eq!(runs.needs_more(other), Some(false));
        runs.finish(other);
        assert_eq!(runs.needs_more(id), Some(true));
        add(&mut runs, id, 3..4);
        assert_eq!(runs.needs_more(id), Some(false));
    }

    #[test]
    fn what_was_not_used_for_the_longest_time_is_forgotten() {
        // Room for 6 pictures.
        let mut runs = Runs::new(600..600, 12);
        let id = start(&mut runs, 1, 0, 0);
        add(&mut runs, id, 0..4);
        for time in 0..3 {
            find(&mut runs, time * FRAME);
        }
        add(&mut runs, id, 4..8);
        assert_eq!(times(&runs), [[2, 3, 4, 5, 6, 7]]);
        assert_eq!(find(&mut runs, FRAME), "nowhere");
        // What was decoded ahead stays, also if it takes more.
        add(&mut runs, id, 8..11);
        assert_eq!(times(&runs), [[2, 3, 4, 5, 6, 7, 8, 9, 10]]);
        // So does one that a thread waits for, or that something else still has.
        runs.wait(id, 3 * FRAME);
        find(&mut runs, 9 * FRAME);
        add(&mut runs, id, 11..12);
        assert_eq!(times(&runs)[0][0], 3);
        runs.stop_waiting(id, 3 * FRAME);
        let Found::Here(held) = runs.find(1, 4 * FRAME) else {
            panic!("the picture is there");
        };
        add(&mut runs, id, 12..13);
        assert_eq!(times(&runs)[0][0], 4);
        drop(held);
        add(&mut runs, id, 13..14);
        assert_eq!(times(&runs), [[8, 9, 10, 11, 12, 13]]);
        // A run that is over goes with its last picture.
        runs.rest(id);
        let other = start(&mut runs, 1, 0, 0);
        add(&mut runs, other, 0..7);
        assert_eq!(times(&runs), [[0, 1, 2, 3, 4, 5, 6]]);
    }

    #[test]
    fn there_is_more_memory_if_pictures_were_forgotten_too_early() {
        let mut runs = Runs::new(300..1000, 12);
        let id = start(&mut runs, 1, 0, 50 * FRAME);
        add(&mut runs, id, 0..50);
        assert_eq!(times(&runs)[0][0], 47);
        // Far from there, that is no wonder.
        start(&mut runs, 1, 0, FRAME);
        assert_eq!(runs.limit.start, 300);
        let other = start(&mut runs, 1, 0, 40 * FRAME);
        assert_eq!(runs.limit.start, 450);
        // Also if nothing is left of the run that had them.
        runs.finish(id);
        find(&mut runs, 49 * FRAME);
        add(&mut runs, other, 100..110);
        assert_eq!(runs.past.len(), 1);
        for limit in [675, 1000, 1000] {
            start(&mut runs, 1, 0, 40 * FRAME);
            assert_eq!(runs.limit.start, limit);
        }
    }

    #[test]
    fn only_so_many_runs_decode() {
        let mut runs = Runs::new(BYTES, 2);
        for source in 1..=2 {
            let id = start(&mut runs, source, 0, 0);
            add(&mut runs, id, 0..3);
        }
        find(&mut runs, 0);
        // The one that wasn't used for the longest time ends.
        start(&mut runs, 3, 0, 0);
        let states =
            |runs: &Runs| -> Vec<State> { runs.runs.iter().map(|run| run.state.clone()).collect() };
        use State::{Decoding, Stopped};
        assert_eq!(states(&runs), [Decoding, Stopped, Decoding]);
        // One that a thread waits for goes on.
        runs.wait(1, FRAME);
        runs.wait(3, FRAME);
        start(&mut runs, 4, 0, 0);
        assert_eq!(runs.decoding(), 3);
        // If it is needed again, there are more videos at the same time than usual.
        assert_eq!(runs.most, 2);
        for most in [3, 4, 4] {
            start(&mut runs, 2, 0, 3 * FRAME);
            assert_eq!(runs.most, most);
        }
        // As many as a frame shows can always decode.
        runs.expect(9);
        assert_eq!(runs.most, 9);
        runs.expect(1);
        assert_eq!(runs.most, 9);
    }

    #[test]
    fn a_pause_does_not_mean_that_more_runs_are_needed() {
        let mut runs = Runs::new(BYTES, 2);
        for round in 0..5 {
            let id = start(&mut runs, 1, 0, round * 3 * FRAME);
            add(&mut runs, id, round * 3..round * 3 + 3);
            runs.rest(id);
        }
        assert_eq!(runs.most, 2);
    }

    #[test]
    fn another_run_goes_on_after_one_that_failed() {
        let mut runs = Runs::default();
        let id = start(&mut runs, 1, 0, 0);
        add(&mut runs, id, 0..5);
        runs.fail(id, broken());
        assert_eq!(find(&mut runs, 3 * FRAME), "3");
        assert_eq!(find(&mut runs, 4 * FRAME), "nowhere");
        // It gets further, so it wasn't the file.
        let id = start(&mut runs, 1, 4 * FRAME, 4 * FRAME);
        add(&mut runs, id, 4..8);
        runs.fail(id, broken());
        assert_eq!(find(&mut runs, 7 * FRAME), "nowhere");
        // This one doesn't.
        let id = start(&mut runs, 1, 6 * FRAME, 7 * FRAME);
        add(&mut runs, id, 6..8);
        runs.fail(id, broken());
        assert_eq!(find(&mut runs, 6 * FRAME), "6");
        assert_eq!(find(&mut runs, 7 * FRAME), "can't decode a: b");
        // Not again and again, wherever it is.
        runs.forget(1);
        for index in 0..FAILURES as i64 {
            assert_eq!(find(&mut runs, index * FRAME), "nowhere");
            let id = start(&mut runs, 1, index * FRAME, index * FRAME);
            runs.fail(id, broken());
        }
        let last = FAILURES as i64 - 1;
        assert_eq!(find(&mut runs, last * FRAME), "can't decode a: b");
    }

    #[test]
    fn errors_are_forgotten_on_their_own() {
        let mut runs = Runs::default();
        let id = start(&mut runs, 1, 5 * FRAME, 5 * FRAME);
        let error = VideoError::NoPictures { path: "a".into() };
        let message = error.to_string();
        // To try that again would change nothing.
        runs.fail(id, error);
        assert_eq!(find(&mut runs, 6 * FRAME), message);
        assert_eq!(find(&mut runs, 0), "nowhere");
        let other = start(&mut runs, 1, 0, 0);
        add(&mut runs, other, 0..3);
        runs.forget_errors();
        assert_eq!(find(&mut runs, FRAME), "1");
        assert_eq!(find(&mut runs, 6 * FRAME), "run 2");
        runs.forget(1);
        assert_eq!(find(&mut runs, FRAME), "nowhere");
    }

    #[test]
    fn threads_are_woken_if_a_run_ends() {
        let runs = Mutex::new(Runs::new(BYTES, 1));
        let ends: [fn(&mut Runs); 5] = [
            |runs| runs.forget(1),
            |runs| runs.finish(1),
            |runs| *runs = Runs::default(),
            |runs| add(runs, 1, 5..6),
            // There is only room for one, and nobody waits for the first one.
            |runs| drop(runs.start(2, 0, 0, true)),
        ];
        for end in ends {
            let mut known = runs.lock().unwrap();
            *known = Runs::new(BYTES, 1);
            let (_, changed) = known.start(1, 0, 0, true);
            std::thread::scope(|scope| {
                scope.spawn(|| end(&mut runs.lock().unwrap()));
                let limit = Duration::from_secs(20);
                let waited = changed.wait_timeout(known, limit).unwrap().1;
                assert!(!waited.timed_out());
            });
        }
    }
}

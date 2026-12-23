//! Which pictures are in memory, and which are on their way.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use super::error::VideoError;
use super::picture::Picture;
use super::{SECOND, TOLERANCE};

/// How far ahead of what was asked for a run decodes: so many pictures, unless they take more
/// memory than that. Two are always there, because the second one says how long the first is on.
const AHEAD: usize = 12;
const AHEAD_BYTES: usize = 128 << 20;

/// Something that comes this much later is worth waiting for. To start another FFmpeg would
/// take longer.
const PATIENCE: i64 = 3 * SECOND;

/// The memory for pictures: about 80 of 1920x1080, and 650 if a video needs that many again
/// and again.
const BYTES: Range<usize> = 256 << 20..2 << 30;

/// How much more memory there is when pictures were forgotten too early.
const MORE_BYTES: usize = 64 << 20;

/// How many FFmpegs run at the same time, unless a video needs more.
const PROCESSES: usize = 12;

/// Everything that was decoded, and what decodes more of it.
pub(super) struct Runs {
    runs: Vec<Run>,
    /// How much memory the pictures may take. It grows up to the end of the range.
    limit: Range<usize>,
    /// How many runs may decode.
    most: usize,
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
    pictures: VecDeque<Kept>,
    state: State,
    /// The latest time that was asked for. The run gets there, unless it is stopped.
    wanted: i64,
    /// How far after that something can be so that it is worth waiting for.
    patience: i64,
    /// The times that threads wait for.
    waiting: Vec<i64>,
}

struct Kept {
    time: i64,
    picture: Arc<Picture>,
    last_use: u64,
}

#[derive(Debug, Clone, PartialEq)]
enum State {
    Decoding,
    /// Nobody needed more of it.
    Stopped,
    /// The last picture is that of the file.
    Done,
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
            limit,
            most,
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
    /// some files, all runs begin at the start. Returns its number, and how many are decoding
    /// now.
    pub(super) fn start(
        &mut self,
        source: u64,
        from: i64,
        time: i64,
        can_seek: bool,
    ) -> (u64, usize) {
        let runs = self.runs.iter().filter(|run| run.source == source);
        if runs.clone().any(|run| run.has_forgotten(time)) {
            let more = self.limit.start.saturating_add(MORE_BYTES);
            self.limit.start = more.min(self.limit.end);
        }
        if runs.clone().any(|run| run.was_stopped_before(time)) {
            self.most += 1;
        }
        self.started += 1;
        self.runs.push(Run {
            id: self.started,
            source,
            from,
            pictures: VecDeque::new(),
            state: State::Decoding,
            wanted: time,
            patience: if can_seek { PATIENCE } else { i64::MAX },
            waiting: Vec::new(),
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
        }
        (self.started, self.decoding())
    }

    fn decoding(&self) -> usize {
        let decoding = |run: &&Run| run.state == State::Decoding;
        self.runs.iter().filter(decoding).count()
    }

    /// Says that a thread waits for the picture of a time. A run doesn't forget it then.
    pub(super) fn wait(&mut self, id: u64, time: i64) {
        if let Some(run) = self.run(id) {
            run.wanted = run.wanted.max(time);
            run.waiting.push(time);
        }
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
        let run = self.run(id).filter(|run| run.state == State::Decoding)?;
        let ahead = run.pictures.range(run.until(run.wanted)..);
        let bytes: usize = ahead.clone().map(|kept| kept.picture.pixels.len()).sum();
        Some(ahead.len() < 2 || (ahead.len() < AHEAD && bytes < AHEAD_BYTES))
    }

    /// Adds the next picture of a run.
    pub(super) fn add(&mut self, id: u64, time: i64, picture: Picture) {
        self.uses += 1;
        let last_use = self.uses;
        if let Some(run) = self.run(id) {
            run.pictures.push_back(Kept {
                time,
                picture: Arc::new(picture),
                last_use,
            });
        }
        self.make_room();
    }

    /// The time of the last picture that a run has.
    pub(super) fn last_time(&mut self, id: u64) -> Option<i64> {
        Some(self.run(id)?.pictures.back()?.time)
    }

    /// Nobody needed the next picture of a run for a while.
    pub(super) fn stop(&mut self, id: u64) {
        self.end(id, State::Stopped);
    }

    /// The last picture of the file was added.
    pub(super) fn finish(&mut self, id: u64) {
        self.end(id, State::Done);
    }

    pub(super) fn fail(&mut self, id: u64, error: VideoError) {
        self.end(id, State::Failed(error));
    }

    fn end(&mut self, id: u64, state: State) {
        if let Some(run) = self.run(id) {
            run.state = state;
        }
        self.make_room();
    }

    /// Forgets a file, or only what went wrong with it.
    pub(super) fn forget(&mut self, source: u64) {
        self.runs.retain(|run| run.source != source);
    }

    pub(super) fn forget_errors(&mut self) {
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
        self.runs.retain(|run| {
            let is_over = matches!(run.state, State::Stopped | State::Done);
            !(is_over && run.pictures.is_empty())
        });
    }
}

impl Run {
    /// The number of pictures that begin until a time.
    fn until(&self, time: i64) -> usize {
        let limit = time.saturating_add(TOLERANCE);
        self.pictures.partition_point(|kept| kept.time <= limit)
    }

    fn find(&mut self, time: i64, uses: u64) -> Found {
        if let State::Failed(error) = &self.state {
            return match self.from <= time {
                true => Found::Failed(error.clone()),
                false => Found::Nowhere,
            };
        }
        let is_decoding = self.state == State::Decoding;
        let count = self.until(time);
        let index = match count {
            // A file can begin a bit after 0. Until then, its first picture shows.
            0 if self.from == i64::MIN && !self.pictures.is_empty() => 0,
            0 if self.pictures.is_empty() && is_decoding && self.from <= time => {
                return Found::Coming(self.id);
            }
            0 => return Found::Nowhere,
            // Only the next picture shows that this one is still on, or the end of the file.
            _ if count < self.pictures.len() || self.state == State::Done => count - 1,
            _ if is_decoding && self.gets_to(time) => return Found::Coming(self.id),
            _ => return Found::Nowhere,
        };
        self.wanted = self.wanted.max(time);
        let kept = &mut self.pictures[index];
        kept.last_use = uses;
        Found::Here(Arc::clone(&kept.picture))
    }

    /// Whether the picture of a later time than those that are here comes soon.
    fn gets_to(&self, time: i64) -> bool {
        let last = self.pictures.back().map_or(self.from, |kept| kept.time);
        time.saturating_sub(last.max(self.wanted)) <= self.patience
    }

    /// Whether the picture of a time was here not long ago.
    fn has_forgotten(&self, time: i64) -> bool {
        let is_shortly_before = time < self.from && self.from.saturating_sub(time) <= PATIENCE;
        is_shortly_before && !self.pictures.is_empty()
    }

    /// Whether the picture of a time would be here if the run hadn't been stopped.
    fn was_stopped_before(&self, time: i64) -> bool {
        let last = self.pictures.back().map(|kept| kept.time);
        self.state == State::Stopped
            && last.is_some_and(|last| (0..=PATIENCE).contains(&(time - last)))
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
        assert_eq!(runs.start(1, 10 * FRAME, 12 * FRAME, true), (1, 1));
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
        runs.start(1, 0, 200 * FRAME, true);
        assert_eq!(find(&mut runs, 200 * FRAME), "run 1");
        add(&mut runs, 1, 0..2);
        assert_eq!(find(&mut runs, 200 * FRAME), "run 1");
        assert_eq!(find(&mut runs, 100 * FRAME), "run 1");
        assert_eq!(find(&mut runs, 200 * FRAME + PATIENCE), "run 1");
        assert_eq!(find(&mut runs, 201 * FRAME + PATIENCE), "nowhere");
        // Another FFmpeg wouldn't be faster if all have to begin at the start.
        let mut runs = Runs::default();
        runs.start(1, i64::MIN, 0, false);
        add(&mut runs, 1, 0..2);
        assert_eq!(find(&mut runs, 10_000 * FRAME), "run 1");
    }

    #[test]
    fn a_run_stays_a_bit_ahead() {
        let mut runs = Runs::default();
        let (id, _) = runs.start(1, 0, 5 * FRAME, true);
        // Up to the wanted one, and then so many more.
        for index in 0..6 + AHEAD as i64 {
            assert_eq!(runs.needs_more(id), Some(true), "{index}");
            add(&mut runs, id, index..index + 1);
        }
        assert_eq!(runs.needs_more(id), Some(false));
        assert_eq!(find(&mut runs, 6 * FRAME), "6");
        assert_eq!(runs.needs_more(id), Some(true));
        runs.stop(id);
        assert_eq!(runs.needs_more(id), None);
        assert_eq!(runs.needs_more(77), None);
    }

    #[test]
    fn large_pictures_are_not_decoded_far_ahead() {
        let mut runs = Runs::default();
        let (id, _) = runs.start(1, 0, 0, true);
        let large = |runs: &mut Runs, index: i64| {
            let pixels = vec![0; AHEAD_BYTES];
            let picture = Picture::new((Format::Rgba, true), (1, 1), 1.0, pixels);
            runs.add(id, index * FRAME, picture);
        };
        large(&mut runs, 0);
        large(&mut runs, 1);
        // Two after the wanted one, however large they are.
        assert_eq!(runs.needs_more(id), Some(true));
        large(&mut runs, 2);
        assert_eq!(runs.needs_more(id), Some(false));
    }

    #[test]
    fn what_was_not_used_for_the_longest_time_is_forgotten() {
        // Room for 6 pictures.
        let mut runs = Runs::new(600..600, 12);
        let (id, _) = runs.start(1, 0, 0, true);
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
        runs.stop(id);
        let (other, _) = runs.start(1, 0, 0, true);
        add(&mut runs, other, 0..7);
        assert_eq!(times(&runs), [[0, 1, 2, 3, 4, 5, 6]]);
    }

    #[test]
    fn there_is_more_memory_if_pictures_were_forgotten_too_early() {
        let mut runs = Runs::new(300..(300 + MORE_BYTES + 100), 12);
        let (id, _) = runs.start(1, 0, 50 * FRAME, true);
        add(&mut runs, id, 0..50);
        assert_eq!(times(&runs)[0][0], 47);
        // Far from there, that is no wonder.
        runs.start(1, 0, FRAME, true);
        assert_eq!(runs.limit.start, 300);
        runs.start(1, 0, 40 * FRAME, true);
        assert_eq!(runs.limit.start, 300 + MORE_BYTES);
        runs.start(1, 0, 40 * FRAME, true);
        assert_eq!(runs.limit.start, 300 + MORE_BYTES + 100);
    }

    #[test]
    fn only_so_many_runs_decode() {
        let mut runs = Runs::new(BYTES, 2);
        for source in 1..=2 {
            let (id, _) = runs.start(source, 0, 0, true);
            add(&mut runs, id, 0..3);
        }
        find(&mut runs, 0);
        // The one that wasn't used for the longest time ends.
        assert_eq!(runs.start(3, 0, 0, true), (3, 2));
        let states =
            |runs: &Runs| -> Vec<State> { runs.runs.iter().map(|run| run.state.clone()).collect() };
        use State::{Decoding, Stopped};
        assert_eq!(states(&runs), [Decoding, Stopped, Decoding]);
        // One that a thread waits for goes on.
        runs.wait(1, FRAME);
        runs.wait(3, FRAME);
        assert_eq!(runs.start(4, 0, 0, true), (4, 3));
        // If it is needed again, there are more videos at the same time than usual.
        assert_eq!(runs.most, 2);
        runs.start(2, 0, 3 * FRAME, true);
        assert_eq!(runs.most, 3);
    }

    #[test]
    fn errors_are_forgotten_on_their_own() {
        let mut runs = Runs::default();
        let error = || VideoError::Broken {
            path: "a".into(),
            message: "b".into(),
        };
        let (id, _) = runs.start(1, 5 * FRAME, 5 * FRAME, true);
        runs.fail(id, error());
        assert_eq!(find(&mut runs, 6 * FRAME), "can't decode a: b");
        assert_eq!(find(&mut runs, 0), "nowhere");
        let (other, _) = runs.start(1, 0, 0, true);
        add(&mut runs, other, 0..3);
        runs.forget_errors();
        assert_eq!(find(&mut runs, FRAME), "1");
        assert_eq!(find(&mut runs, 6 * FRAME), "run 2");
        runs.forget(1);
        assert_eq!(find(&mut runs, FRAME), "nowhere");
    }
}

//! Puts the frames that workers finish in any order back in order.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How long a waiting thread sleeps before it looks for a cancellation again.
const CANCEL_CHECK: Duration = Duration::from_millis(50);

/// What a thread can do next.
#[derive(Debug, PartialEq)]
enum Step<T> {
    Go(T),
    Wait,
    End,
}

/// The rules of the window, without any waiting.
#[derive(Debug)]
struct State<T> {
    /// How many frames there are.
    count: u32,
    /// How many frames may be started and not written yet.
    size: u32,
    /// The next frame to start.
    next: u32,
    /// How many frames are written; the writer is busy with, or waits for, this one.
    written: u32,
    /// Whether the writer has got frame `written` already.
    writing: bool,
    /// Finished frames that wait for their turn.
    ready: BTreeMap<u32, T>,
    stopped: bool,
}

impl<T> State<T> {
    /// The next frame for a worker.
    fn claim(&mut self) -> Step<u32> {
        if self.stopped || self.next == self.count {
            return Step::End;
        }
        if self.next >= self.written + self.size {
            return Step::Wait;
        }
        self.next += 1;
        Step::Go(self.next - 1)
    }

    /// The next frame for the writer, which is done with the one before it.
    fn take(&mut self) -> Step<T> {
        if std::mem::take(&mut self.writing) {
            self.written += 1;
        }
        if self.stopped || self.written == self.count {
            return Step::End;
        }
        match self.ready.remove(&self.written) {
            Some(frame) => {
                self.writing = true;
                Step::Go(frame)
            }
            None => Step::Wait,
        }
    }
}

/// Hands out frame numbers to workers, and their results to one writer in order.
///
/// A worker may only start a frame that is less than `size` frames ahead of the last
/// written one. If the writer is the slow part, workers wait instead of filling memory.
pub(crate) struct Window<'a, T> {
    state: Mutex<State<T>>,
    changed: Condvar,
    cancelled: &'a AtomicBool,
}

impl<'a, T> Window<'a, T> {
    pub(crate) fn new(count: u32, size: u32, cancelled: &'a AtomicBool) -> Self {
        Window {
            state: Mutex::new(State {
                count,
                size: size.max(1),
                next: 0,
                written: 0,
                writing: false,
                ready: BTreeMap::new(),
                stopped: false,
            }),
            changed: Condvar::new(),
            cancelled,
        }
    }

    /// The next frame to render, once there is room for it. `None` when there are no more
    /// frames, or after `stop` or a cancellation.
    pub(crate) fn claim(&self) -> Option<u32> {
        self.wait_for(State::claim)
    }

    /// Hands in what became of a claimed frame.
    pub(crate) fn put(&self, frame: u32, result: T) {
        self.lock().ready.insert(frame, result);
        self.changed.notify_all();
    }

    /// The next frame to write. Calling it again says that the last one is written.
    /// `None` after the last frame, or after `stop` or a cancellation.
    pub(crate) fn take(&self) -> Option<T> {
        self.wait_for(State::take)
    }

    /// Sends everyone home.
    pub(crate) fn stop(&self) {
        self.lock().stopped = true;
        self.changed.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        // Nothing panics while it holds the lock, so the state is always whole.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait_for<R>(&self, mut step: impl FnMut(&mut State<T>) -> Step<R>) -> Option<R> {
        let mut state = self.lock();
        loop {
            if self.cancelled.load(Ordering::Relaxed) {
                state.stopped = true;
            }
            let written = state.written;
            let next = step(&mut state);
            if state.written != written || state.stopped {
                self.changed.notify_all();
            }
            match next {
                Step::Go(value) => return Some(value),
                Step::End => return None,
                Step::Wait => {
                    let waited = self.changed.wait_timeout(state, CANCEL_CHECK);
                    state = waited.unwrap_or_else(PoisonError::into_inner).0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small random number generator, so that a failure can be repeated.
    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (self.0 >> 33) as usize % limit
        }
    }

    #[test]
    fn frames_that_finish_in_any_order_come_out_in_order() {
        for seed in 0..500 {
            let mut random = Random(seed);
            let count = random.below(40) as u32;
            let size = 1 + random.below(8) as u32;
            let cancelled = AtomicBool::new(false);
            let window = Window::new(count, size, &cancelled);
            let mut state = window.state.into_inner().unwrap();
            let mut working = Vec::new();
            let mut written = Vec::new();
            loop {
                match random.below(3) {
                    0 => {
                        if let Step::Go(frame) = state.claim() {
                            working.push(frame);
                        }
                    }
                    1 if !working.is_empty() => {
                        let frame = working.swap_remove(random.below(working.len()));
                        state.ready.insert(frame, frame);
                    }
                    _ => match state.take() {
                        Step::Go(frame) => written.push(frame),
                        Step::Wait => {}
                        Step::End => break,
                    },
                }
                let started = working.len() + state.ready.len() + usize::from(state.writing);
                assert!(started <= size as usize, "seed {seed}: {state:?}");
            }
            assert_eq!(written, (0..count).collect::<Vec<u32>>(), "seed {seed}");
        }
    }

    #[test]
    fn threads_share_the_work_and_the_writer_sees_every_frame_once() {
        let cancelled = AtomicBool::new(false);
        let window = Window::new(200, 6, &cancelled);
        let mut frames = Vec::new();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while let Some(frame) = window.claim() {
                        window.put(frame, frame * 10);
                    }
                });
            }
            while let Some(result) = window.take() {
                frames.push(result);
            }
        });
        assert_eq!(frames, (0..200).map(|f| f * 10).collect::<Vec<u32>>());
    }

    #[test]
    fn stopping_and_cancelling_wake_everyone_up() {
        for cancel in [false, true] {
            let cancelled = AtomicBool::new(false);
            let window: Window<'_, u32> = Window::new(10, 1, &cancelled);
            assert_eq!(window.claim(), Some(0));
            std::thread::scope(|scope| {
                // One waits for room, the other for frame 0. Give them time to fall asleep,
                // so that the wake-up is really tested.
                let worker = scope.spawn(|| window.claim());
                let writer = scope.spawn(|| window.take());
                std::thread::sleep(Duration::from_millis(20));
                if cancel {
                    cancelled.store(true, Ordering::Relaxed);
                } else {
                    window.stop();
                }
                assert_eq!(worker.join().unwrap(), None);
                assert_eq!(writer.join().unwrap(), None);
            });
        }
    }
}

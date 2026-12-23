use std::sync::atomic::{AtomicUsize, Ordering};

/// The most FFmpegs that look at files, or decode sounds, at the same time.
const MAX_PROCESSES: usize = 8;

/// Calls `work` with each item, on as many threads as FFmpegs may run.
pub(crate) fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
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

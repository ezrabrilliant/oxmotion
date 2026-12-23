//! Remembers what was read from files.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use crate::PictureError;
use crate::asset::unreadable;
use crate::version::Version;

/// How many of the files that were forgotten a cache knows by name.
const MAX_FORGOTTEN: usize = 4096;

/// How often to try again if another program has locked a file, and how long to wait each time.
/// Virus scanners and backups do that for a moment after it was saved.
const RETRIES: u32 = 10;
const RETRY_AFTER: Duration = Duration::from_millis(100);

/// What is made of a file.
pub(crate) trait Content: Sized {
    /// `path` is for messages.
    fn read(path: &str, file: Vec<u8>) -> Result<Self, PictureError>;

    /// The memory that it takes.
    fn bytes(&self) -> usize;
}

/// The files that were read so far. Clones share them, so that each is read only once for all
/// threads.
pub(crate) struct Cache<T>(Arc<Mutex<Entries<T>>>);

struct Entries<T> {
    entries: HashMap<Key, Entry<T>>,
    /// What was forgotten to make room. If one of them is needed again, the limit is too low.
    forgotten: HashSet<Key>,
    /// Counts the calls of `recheck`.
    generation: u64,
    /// Counts how often something was used.
    uses: u64,
    /// How much memory it may take. It grows up to the end of the range.
    limit: Range<usize>,
}

/// A project's folder, and a path in it.
type Key = (PathBuf, String);

struct Entry<T> {
    slot: Arc<Slot<T>>,
    generation: u64,
    /// Which use of the cache was the last one of this entry.
    last_use: u64,
}

/// One file, which the first thread that needs it reads while others wait.
struct Slot<T> {
    /// What it was in the generation before.
    before: Mutex<Option<Loaded<T>>>,
    loaded: OnceLock<Result<Loaded<T>, PictureError>>,
}

struct Loaded<T> {
    version: Version,
    content: Arc<T>,
}

impl<T> Clone for Cache<T> {
    fn clone(&self) -> Self {
        Cache(Arc::clone(&self.0))
    }
}

impl<T> Clone for Loaded<T> {
    fn clone(&self) -> Self {
        Loaded {
            version: self.version.clone(),
            content: Arc::clone(&self.content),
        }
    }
}

impl<T: Content> Cache<T> {
    /// A cache that forgets what nothing uses, once all of it takes more bytes than the start
    /// of `limit`.
    ///
    /// That is enough for a video in which each frame shows a new picture. If the pictures of
    /// one frame take more, all of them would be read again for each frame. So the limit grows
    /// when something is needed again that was forgotten, but only up to the end of `limit`.
    pub(crate) fn new(limit: Range<usize>) -> Self {
        Cache(Arc::new(Mutex::new(Entries {
            entries: HashMap::new(),
            forgotten: HashSet::new(),
            generation: 0,
            uses: 0,
            limit,
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Entries<T>> {
        // Nothing in here can panic half way through a change.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is in a file of the project at `root`. `path` follows the rules of `read_asset`.
    pub(crate) fn get(&self, root: &Path, path: &str) -> Result<Arc<T>, PictureError> {
        let slot = self.lock().slot(root, path);
        let mut is_new = false;
        let loaded = slot.loaded.get_or_init(|| {
            is_new = true;
            let before = slot.before.lock().unwrap_or_else(PoisonError::into_inner);
            load(root, path, before.clone())
        });
        let content = loaded.as_ref().map(|loaded| Arc::clone(&loaded.content));
        if is_new {
            // The last version isn't needed any more, and may be the only user of its memory.
            *slot.before.lock().unwrap_or_else(PoisonError::into_inner) = None;
            let mut entries = self.lock();
            if let Ok(content) = &content {
                entries.grow(root, path, content.bytes());
            }
            entries.make_room();
        }
        content.map_err(Clone::clone)
    }

    /// Looks at each file again before it is used the next time. A file that is still the same
    /// isn't read again.
    pub(crate) fn recheck(&self) {
        self.lock().generation += 1;
    }

    /// The paths of the files that it knows.
    pub(crate) fn paths(&self) -> Vec<String> {
        let entries = self.lock();
        let mut paths: Vec<String> = entries.entries.keys().map(|key| key.1.clone()).collect();
        paths.sort();
        paths
    }
}

impl<T: Content> Entries<T> {
    /// The place of a file in this generation.
    fn slot(&mut self, root: &Path, path: &str) -> Arc<Slot<T>> {
        let generation = self.generation;
        let key = (root.to_path_buf(), path.to_string());
        self.uses += 1;
        let entry = self.entries.entry(key).or_insert_with(|| Entry {
            slot: Slot::after(None),
            generation,
            last_use: 0,
        });
        entry.last_use = self.uses;
        if entry.generation != generation {
            let before = entry.slot.loaded.get().and_then(|l| l.as_ref().ok());
            entry.slot = Slot::after(before.cloned());
            entry.generation = generation;
        }
        Arc::clone(&entry.slot)
    }

    /// Raises the limit if a file of this size was read again only because it was forgotten.
    fn grow(&mut self, root: &Path, path: &str, bytes: usize) {
        let key = (root.to_path_buf(), path.to_string());
        if self.forgotten.remove(&key) {
            let start = self.limit.start.saturating_add(bytes);
            self.limit.start = start.min(self.limit.end);
        }
    }

    /// Forgets what wasn't used for the longest time, until the rest takes less memory than the
    /// limit. What a frame is using right now takes its memory in any case, so it stays.
    fn make_room(&mut self) {
        let mut bytes: usize = self.entries.values().map(Entry::bytes).sum();
        while bytes > self.limit.start {
            let unused = self.entries.iter().filter(|(_, e)| e.is_unused());
            let Some(key) = unused
                .min_by_key(|(_, e)| e.last_use)
                .map(|(key, _)| key.clone())
            else {
                return;
            };
            bytes -= self.entries.remove(&key).map_or(0, |entry| entry.bytes());
            if self.forgotten.len() >= MAX_FORGOTTEN {
                self.forgotten.clear();
            }
            self.forgotten.insert(key);
        }
    }
}

impl<T> Slot<T> {
    fn after(before: Option<Loaded<T>>) -> Arc<Self> {
        Arc::new(Slot {
            before: Mutex::new(before),
            loaded: OnceLock::new(),
        })
    }
}

impl<T: Content> Entry<T> {
    fn bytes(&self) -> usize {
        self.loaded().map_or(0, |loaded| loaded.content.bytes())
    }

    /// Whether it could be forgotten, and that would free memory.
    fn is_unused(&self) -> bool {
        let count = self.loaded().map(|l| Arc::strong_count(&l.content));
        count == Some(1)
    }

    fn loaded(&self) -> Option<&Loaded<T>> {
        self.slot.loaded.get()?.as_ref().ok()
    }
}

/// Reads a file, unless it is still the one that it was before.
fn load<T: Content>(
    root: &Path,
    path: &str,
    before: Option<Loaded<T>>,
) -> Result<Loaded<T>, PictureError> {
    // This comes before the file is read. If it changes in between, its version is out of date,
    // so it is read again the next time.
    let version = Version::find(root, path)?;
    if let Some(before) = before.filter(|before| before.version == version) {
        return Ok(before);
    }
    let bytes = read(&version.file).map_err(|error| unreadable(path, &error))?;
    Ok(Loaded {
        content: Arc::new(T::read(path, bytes)?),
        version,
    })
}

fn read(file: &Path) -> io::Result<Vec<u8>> {
    let mut retries = 0;
    loop {
        let result = fs::read(file);
        match &result {
            Err(error) if is_locked(error) && retries < RETRIES => {
                retries += 1;
                std::thread::sleep(RETRY_AFTER);
            }
            _ => return result,
        }
    }
}

/// Whether another program keeps the file from being read, as it can on Windows.
fn is_locked(error: &io::Error) -> bool {
    // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION
    cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
}

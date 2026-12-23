//! Remembers decoded images.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use oxmotion_core::Image;

use crate::AssetError;
use crate::asset::{locate, unreadable};
use crate::decode::decode;

/// The memory for images that aren't in use: about 8 photos of 12 megapixels.
const MAX_BYTES: usize = 512 << 20;

/// An image that was used so recently is still in use: the next frames need it, too.
const IN_USE: Duration = Duration::from_secs(2);

/// How often to try again if another program has locked a file, and how long to wait each time.
/// Virus scanners and backups do that for a moment after it was saved.
const RETRIES: u32 = 10;
const RETRY_AFTER: Duration = Duration::from_millis(100);

/// Why an image can't be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImageError {
    #[error(transparent)]
    File(#[from] AssetError),

    #[error("{path} is {name}; only PNG, JPEG and WebP images can be used")]
    Format { path: String, name: &'static str },

    #[error("{path} is an SVG drawing; use <Svg> instead of <Img>")]
    Svg { path: String },

    #[error(
        "{path} has {width}x{height} pixels, which is too large; an image can have 65535 on each side, and 268435456 (16384x16384) in total"
    )]
    TooLarge {
        path: String,
        width: u32,
        height: u32,
    },

    #[error("can't decode {path}: {message}")]
    Broken { path: String, message: String },
}

/// The images that were decoded so far. Clones share them, so that each is decoded only once
/// for all threads.
#[derive(Clone)]
pub struct Images(Arc<Mutex<Cache>>);

struct Cache {
    entries: HashMap<Key, Entry>,
    /// Counts the calls of `recheck`.
    generation: u64,
    max_bytes: usize,
    in_use: Duration,
}

/// A project's folder, and a path in it.
type Key = (PathBuf, String);

struct Entry {
    slot: Arc<Slot>,
    generation: u64,
    last_used: Instant,
}

/// One image, which the first thread that needs it decodes while others wait.
#[derive(Default)]
struct Slot {
    /// What it was in the generation before.
    before: Mutex<Option<Loaded>>,
    loaded: OnceLock<Result<Loaded, ImageError>>,
}

#[derive(Clone)]
struct Loaded {
    version: Version,
    image: Arc<Image>,
}

/// What differs once a file has changed.
#[derive(Clone, PartialEq, Eq)]
struct Version {
    file: PathBuf,
    modified: Option<SystemTime>,
    bytes: u64,
}

impl Default for Images {
    fn default() -> Self {
        Self::new(MAX_BYTES, IN_USE)
    }
}

impl std::fmt::Debug for Images {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Images({})", self.lock().entries.len())
    }
}

impl Images {
    fn new(max_bytes: usize, in_use: Duration) -> Self {
        Images(Arc::new(Mutex::new(Cache {
            entries: HashMap::new(),
            generation: 0,
            max_bytes,
            in_use,
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Cache> {
        // Nothing in here can panic half way through a change.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The image in a file of the project at `root`. `path` follows the rules of `read_asset`.
    pub fn get(&self, root: &Path, path: &str) -> Result<Arc<Image>, ImageError> {
        let slot = self.lock().slot(root, path);
        let mut is_new = false;
        let loaded = slot.loaded.get_or_init(|| {
            is_new = true;
            let before = slot.before.lock().unwrap_or_else(PoisonError::into_inner);
            load(root, path, before.clone())
        });
        if is_new {
            // The last version isn't needed any more, and may be the only user of its memory.
            *slot.before.lock().unwrap_or_else(PoisonError::into_inner) = None;
            self.lock().forget_unused();
        }
        loaded
            .as_ref()
            .map(|loaded| Arc::clone(&loaded.image))
            .map_err(Clone::clone)
    }

    /// Looks at each file again before its image is used the next time. An image whose file is
    /// still the same isn't decoded again.
    pub fn recheck(&self) {
        self.lock().generation += 1;
    }
}

impl Cache {
    /// The place of an image in this generation.
    fn slot(&mut self, root: &Path, path: &str) -> Arc<Slot> {
        let generation = self.generation;
        let key = (root.to_path_buf(), path.to_string());
        let entry = self.entries.entry(key).or_insert_with(|| Entry {
            slot: Arc::default(),
            generation,
            last_used: Instant::now(),
        });
        entry.last_used = Instant::now();
        if entry.generation != generation {
            let before = entry.slot.loaded.get().and_then(|l| l.as_ref().ok());
            entry.slot = Arc::new(Slot {
                before: Mutex::new(before.cloned()),
                loaded: OnceLock::new(),
            });
            entry.generation = generation;
        }
        Arc::clone(&entry.slot)
    }

    /// Forgets the images that weren't used for the longest time, until the rest takes less
    /// memory than the limit.
    fn forget_unused(&mut self) {
        let mut bytes: usize = self.entries.values().map(Entry::bytes).sum();
        while bytes > self.max_bytes {
            let unused = self
                .entries
                .iter()
                .filter(|(_, e)| e.bytes() > 0 && e.last_used.elapsed() >= self.in_use);
            let Some(key) = unused
                .min_by_key(|(_, e)| e.last_used)
                .map(|(key, _)| key.clone())
            else {
                return;
            };
            bytes -= self.entries.remove(&key).map_or(0, |entry| entry.bytes());
        }
    }
}

impl Entry {
    fn bytes(&self) -> usize {
        let loaded = self.slot.loaded.get().and_then(|l| l.as_ref().ok());
        loaded.map_or(0, |loaded| loaded.image.bytes())
    }
}

/// Reads an image, unless its file is still the one that it was before.
fn load(root: &Path, path: &str, before: Option<Loaded>) -> Result<Loaded, ImageError> {
    let file = locate(root, path)?;
    let unreadable = |error: io::Error| unreadable(path, &error);
    // This comes before the file is read. If it changes in between, its version is out of date,
    // so it is read again the next time.
    let metadata = fs::metadata(&file).map_err(unreadable)?;
    let version = Version {
        modified: metadata.modified().ok(),
        bytes: metadata.len(),
        file,
    };
    if let Some(before) = before.filter(|before| before.version == version) {
        return Ok(before);
    }
    let bytes = read(&version.file).map_err(unreadable)?;
    Ok(Loaded {
        image: Arc::new(decode(path, &bytes)?),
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

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};

    use super::*;

    /// Writes an image of one colour.
    fn write(root: &Path, name: &str, size: (u32, u32), color: [u8; 3]) {
        let image = RgbImage::from_pixel(size.0, size.1, Rgb(color));
        image.save(root.join(name)).unwrap();
    }

    fn first_pixel(image: &Image) -> Vec<u8> {
        image.levels()[0].prepared(|pixels| pixels)[..4].to_vec()
    }

    fn sizes(images: &Images) -> Vec<String> {
        let cache = images.lock();
        let mut names: Vec<String> = cache.entries.keys().map(|key| key.1.clone()).collect();
        names.sort();
        names
    }

    #[test]
    fn threads_share_one_image() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.png", (300, 200), [1, 2, 3]);
        let images = Images::default();
        let found: Vec<Arc<Image>> = std::thread::scope(|scope| {
            let get = || images.get(dir.path(), "a.png").unwrap();
            let threads: Vec<_> = (0..8).map(|_| scope.spawn(get)).collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert!(found.iter().all(|image| Arc::ptr_eq(image, &found[0])));
        assert_eq!(first_pixel(&found[0]), [1, 2, 3, 255]);
    }

    #[test]
    fn a_file_is_read_again_only_if_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.png", (3, 2), [1, 2, 3]);
        let images = Images::default();
        let get = || images.get(dir.path(), "a.png");
        let first = get().unwrap();
        images.recheck();
        assert!(Arc::ptr_eq(&get().unwrap(), &first));

        write(dir.path(), "a.png", (30, 20), [9, 9, 9]);
        // One project always sees one version.
        assert!(Arc::ptr_eq(&get().unwrap(), &first));
        images.recheck();
        let second = get().unwrap();
        assert_eq!((second.width(), second.height()), (30, 20));
        assert_eq!(first_pixel(&second), [9, 9, 9, 255]);

        fs::remove_file(dir.path().join("a.png")).unwrap();
        images.recheck();
        assert_eq!(get().unwrap_err().to_string(), "a.png doesn't exist");
        write(dir.path(), "a.png", (3, 2), [1, 2, 3]);
        // An error stays, too, until the project is loaded again.
        assert!(get().is_err());
        images.recheck();
        assert_eq!(first_pixel(&get().unwrap()), [1, 2, 3, 255]);
    }

    #[test]
    fn old_images_make_room_for_new_ones() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.png", "b.png", "c.png"] {
            write(dir.path(), name, (10, 10), [0; 3]);
        }
        // 10x10, 5x5, 3x3, 2x2 and 1x1 pixels.
        let one = (100 + 25 + 9 + 4 + 1) * 4;
        let get = |images: &Images, name| images.get(dir.path(), name).unwrap();
        let images = Images::new(2 * one, Duration::ZERO);
        for name in ["a.png", "b.png", "a.png", "c.png"] {
            get(&images, name);
        }
        assert_eq!(sizes(&images), ["a.png", "c.png"]);
        // What is still in use stays, whatever it takes.
        let images = Images::new(one, Duration::from_secs(1000));
        for name in ["a.png", "b.png", "c.png"] {
            get(&images, name);
        }
        assert_eq!(sizes(&images), ["a.png", "b.png", "c.png"]);
    }

    #[test]
    fn jpeg_and_webp_are_images_whatever_their_names_are() {
        let dir = tempfile::tempdir().unwrap();
        let photo = RgbImage::from_pixel(16, 8, Rgb([200, 100, 50]));
        for (name, format) in [
            ("photo.txt", image::ImageFormat::Jpeg),
            ("photo.jpg", image::ImageFormat::WebP),
        ] {
            photo
                .save_with_format(dir.path().join(name), format)
                .unwrap();
            let image = Images::default().get(dir.path(), name).unwrap();
            assert_eq!((image.width(), image.height()), (16, 8));
            let pixel = first_pixel(&image);
            let is_close = |(a, b): (&u8, u8)| a.abs_diff(b) <= 2;
            assert!(
                pixel.iter().zip([200, 100, 50, 255]).all(is_close),
                "{pixel:?}"
            );
        }
    }
}

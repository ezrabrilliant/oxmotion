//! Notices when the files of a project change.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _};

/// Editors save a file in several steps. This long after the last one, it is complete.
const QUIET: Duration = Duration::from_millis(50);

/// The longest time that a change waits for others, for files that change all the time.
const LONGEST: Duration = Duration::from_millis(500);

/// How often to look whether packages were installed. They can be in any folder above the
/// project, and some systems can only watch a folder together with everything in it.
const LOOK: Duration = Duration::from_secs(1);

/// Folders whose files don't belong to the video, next to those that start with a dot.
const IGNORED: [&str; 3] = [PACKAGES, "out", "target"];

const PACKAGES: &str = "node_modules";

/// What npm, pnpm and Yarn write into `node_modules` after they changed something there. Bun
/// writes nothing like it.
const INSTALLED: [&str; 4] = [
    ".package-lock.json",
    ".modules.yaml",
    ".yarn-integrity",
    ".yarn-state.yml",
];

/// The files outside of `public` that a video can be made of.
const SOURCES: [&str; 7] = ["tsx", "ts", "mts", "jsx", "js", "mjs", "json"];

/// Whether one watch can cover a folder with everything in it. inotify needs one for each
/// folder, which are too many in `node_modules`.
const COVERS_ALL: bool = cfg!(any(windows, target_os = "macos"));

/// Watches a project until it is dropped.
pub struct Watcher {
    messages: Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

enum Message {
    Event(notify::Result<Event>),
    Stop,
}

impl Watcher {
    /// Calls `changed` on another thread, soon after files of the project at `root` changed.
    pub fn start(root: &Path, changed: impl Fn() + Send + 'static) -> notify::Result<Self> {
        let (messages, received) = channel();
        let events = messages.clone();
        let on_event = move |event| {
            // The thread only ends when nobody needs events any more.
            let _ = events.send(Message::Event(event));
        };
        // Without this, reading a file is an event too, and every reload causes the next one.
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let mut files = Files {
            // macOS reports real paths, whatever path is watched.
            root: root.canonicalize()?,
            watcher: RecommendedWatcher::new(on_event, config)?,
            known: HashMap::new(),
            installed: Vec::new(),
        };
        files.installed = files.installs();
        files.watch()?;
        files.remember(root.canonicalize()?);
        let thread = std::thread::Builder::new()
            .name("oxmotion files".to_string())
            .spawn(move || files.report(&received, changed))?;
        Ok(Watcher {
            messages,
            thread: Some(thread),
        })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.messages.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            // If it panicked, it has said so already.
            let _ = thread.join();
        }
    }
}

struct Files {
    root: PathBuf,
    watcher: RecommendedWatcher,
    /// The state of each file and folder that a video can be made of.
    known: HashMap<PathBuf, FileState>,
    /// What `installs` returned last.
    installed: Vec<FileState>,
}

/// When a file was written last, and its size. `None` if it is gone.
type FileState = Option<(SystemTime, u64)>;

fn state(path: &Path) -> FileState {
    let metadata = path.metadata().ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

impl Files {
    fn watch(&mut self) -> notify::Result<()> {
        if COVERS_ALL {
            return self.watcher.watch(&self.root, RecursiveMode::Recursive);
        }
        self.watcher
            .watch(&self.root, RecursiveMode::NonRecursive)?;
        for entry in std::fs::read_dir(&self.root)? {
            self.watch_folder(&entry?.path())?;
        }
        Ok(())
    }

    /// Watches a folder of the project, unless it is ignored.
    fn watch_folder(&mut self, path: &Path) -> notify::Result<()> {
        match path.file_name() {
            Some(name) if path.is_dir() && !is_ignored(name) => {
                self.watcher.watch(path, RecursiveMode::Recursive)
            }
            _ => Ok(()),
        }
    }

    /// What changes when packages are installed in the project's folder or one above it.
    fn installs(&self) -> Vec<FileState> {
        let folders = self.root.ancestors().map(|folder| folder.join(PACKAGES));
        let states = folders.flat_map(|folder| {
            let written: Vec<FileState> = INSTALLED
                .iter()
                .map(|name| state(&folder.join(name)))
                .collect();
            if written.iter().any(Option::is_some) {
                written
            } else {
                vec![state(&folder)]
            }
        });
        states.collect()
    }

    /// Calls `changed` once for changes that happen together.
    fn report(mut self, received: &Receiver<Message>, changed: impl Fn()) {
        let mut look = Instant::now() + LOOK;
        loop {
            let left = look.saturating_duration_since(Instant::now());
            let mut is_change = match received.recv_timeout(left) {
                Ok(Message::Event(event)) => self.is_change(event),
                Err(RecvTimeoutError::Timeout) => false,
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            };
            if Instant::now() >= look {
                let installed = self.installs();
                is_change |= installed != self.installed;
                self.installed = installed;
                look = Instant::now() + LOOK;
            }
            if !is_change {
                continue;
            }
            let first = Instant::now();
            let mut last = first;
            loop {
                let quiet = QUIET.saturating_sub(last.elapsed());
                let left = quiet.min(LONGEST.saturating_sub(first.elapsed()));
                match received.recv_timeout(left) {
                    Ok(Message::Event(event)) => {
                        if self.is_change(event) {
                            last = Instant::now();
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => break,
                    Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                }
                if first.elapsed() >= LONGEST {
                    break;
                }
            }
            changed();
        }
    }

    /// Whether the video can look different after this event.
    fn is_change(&mut self, event: notify::Result<Event>) -> bool {
        let Ok(event) = event else {
            // Something can't be watched any more. Reading the files again says what it is.
            return true;
        };
        if !COVERS_ALL {
            let is_new = event.kind.is_create() || event.kind.is_modify();
            let in_root = |path: &&PathBuf| path.parent() == Some(&*self.root);
            let folders: Vec<_> = event.paths.iter().filter(in_root).cloned().collect();
            for folder in folders.iter().filter(|_| is_new) {
                // If it is gone again, there is another event.
                let _ = self.watch_folder(folder);
            }
        }
        // `need_rescan`: there were more events than the system can remember.
        let mut is_change = event.need_rescan();
        for path in event.paths {
            if is_part_of(&self.root, &path) {
                // Cloud drives and backups mark files, which is an event too.
                let state = state(&path);
                is_change |= self.known.insert(path, state) != Some(state);
            }
        }
        is_change
    }

    /// Stores the state of a folder and of everything in it.
    fn remember(&mut self, folder: PathBuf) {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            // It doesn't follow links to folders, which could lead back here.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                if !path.strip_prefix(&self.root).is_ok_and(in_ignored) {
                    self.remember(path);
                }
            } else if is_part_of(&self.root, &path) {
                let state = state(&path);
                self.known.insert(path, state);
            }
        }
        let state = state(&folder);
        self.known.insert(folder, state);
    }
}

/// Whether a video in `root` can be made of this file or folder.
fn is_part_of(root: &Path, path: &Path) -> bool {
    let Ok(inside) = path.strip_prefix(root) else {
        return true;
    };
    if in_ignored(inside) {
        return false;
    }
    let extension = inside.extension().map(OsStr::to_ascii_lowercase);
    match extension.as_deref().and_then(OsStr::to_str) {
        _ if inside.starts_with("public") => true,
        Some(extension) => SOURCES.contains(&extension),
        // A folder that was renamed, for example.
        None => true,
    }
}

/// Whether a path in the project belongs to an ignored folder, or is one.
fn in_ignored(inside: &Path) -> bool {
    inside.iter().next().is_some_and(is_ignored)
}

fn is_ignored(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    name.starts_with('.') || IGNORED.contains(&&*name)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn only_files_that_a_video_can_be_made_of_count() {
        let root = Path::new("project");
        let part_of = |path: &str| is_part_of(root, &root.join(path));
        for path in [
            "src/Intro.tsx",
            "src/deep/theme.JSON",
            "shared/colors.ts",
            "public/logo.svg",
            "public/fonts/Mine.ttf",
            "src/parts",
            "src/data.mjs",
            "src/data.mts",
            "package.json",
            "",
        ] {
            assert!(part_of(path), "{path}");
        }
        for path in [
            "node_modules",
            "node_modules/x",
            "node_modules/x/index.js",
            "node_modules/.package-lock.json",
            "out/Intro.mp4",
            "out",
            ".git/index",
            ".oxmotion/types/index.d.ts",
            "video.mp4.123.part",
            "notes.md",
        ] {
            assert!(!part_of(path), "{path}");
        }
        assert!(is_part_of(root, Path::new("elsewhere/a.md")));
    }

    #[test]
    fn changes_that_happen_together_are_reported_once() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        for folder in ["src", "out", "node_modules/x"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let old = root.join("src/old.tsx");
        fs::write(&old, "old").unwrap();
        let (sender, reports) = channel();
        let watcher = Watcher::start(root, move || sender.send(()).unwrap()).unwrap();
        // macOS can still report what happened just before.
        while reports.recv_timeout(Duration::from_millis(500)).is_ok() {}

        let is_reported = || reports.recv_timeout(Duration::from_secs(10)).is_ok();
        let is_quiet = || reports.recv_timeout(Duration::from_millis(300)).is_err();
        // Editors save in several steps. On a busy machine, they can be too far apart.
        let is_reported_once = || {
            for text in ["a", "b", "c"] {
                fs::write(root.join("src/index.tsx"), text).unwrap();
                std::thread::sleep(QUIET / 5);
            }
            assert!(is_reported());
            let once = is_quiet();
            while !once && !is_quiet() {}
            once
        };
        assert!((0..10).any(|_| is_reported_once()));

        // Reading isn't a change, and neither are files that don't belong to the video.
        fs::read(root.join("src/index.tsx")).unwrap();
        fs::write(root.join("out/Intro.mp4"), "video").unwrap();
        fs::write(root.join("node_modules/x/index.js"), "code").unwrap();
        fs::write(root.join("notes.md"), "note").unwrap();
        assert!(is_quiet());

        // Neither is a mark on a file, also on one that hasn't changed yet. The content is
        // what counts.
        let set_readonly = |file: &Path, readonly| {
            let mut permissions = fs::metadata(file).unwrap().permissions();
            permissions.set_readonly(readonly);
            fs::set_permissions(file, permissions).unwrap();
        };
        for file in [root.join("src/index.tsx"), old] {
            set_readonly(&file, true);
            set_readonly(&file, false);
            assert!(is_quiet(), "{file:?}");
        }

        // A folder that wasn't there at the start.
        fs::create_dir(root.join("public")).unwrap();
        assert!(is_reported());
        while !is_quiet() {}
        fs::write(root.join("public/logo.svg"), "logo").unwrap();
        assert!(is_reported());
        while !is_quiet() {}

        // Many editors write a new file and give it the name of the old one.
        fs::write(root.join("src/index.tsx.tmp"), "d").unwrap();
        fs::rename(root.join("src/index.tsx.tmp"), root.join("src/index.tsx")).unwrap();
        assert!(is_reported());

        drop(watcher);
        fs::write(root.join("src/index.tsx"), "e").unwrap();
        while reports.recv().is_ok() {}
    }

    #[test]
    fn installs_are_reported_wherever_the_packages_are() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("videos/one");
        fs::create_dir_all(root.join("src")).unwrap();
        let (sender, reports) = channel();
        let _watcher = Watcher::start(&root, move || sender.send(()).unwrap()).unwrap();
        while reports.recv_timeout(Duration::from_millis(500)).is_ok() {}
        let is_reported = || {
            let is_reported = reports.recv_timeout(Duration::from_secs(10)).is_ok();
            while reports.recv_timeout(2 * LOOK).is_ok() {}
            is_reported
        };

        for folder in [root.clone(), workspace.path().to_path_buf()] {
            let packages = folder.join("node_modules");
            // As with Bun, there is only the package at first.
            fs::create_dir_all(packages.join("chart")).unwrap();
            assert!(is_reported(), "{packages:?}");
            // A file in a package can be written without an install.
            fs::write(packages.join("chart/index.js"), "code").unwrap();
            assert!(reports.recv_timeout(2 * LOOK).is_err());
            // npm writes this one last.
            fs::write(packages.join(".package-lock.json"), "{}").unwrap();
            assert!(is_reported(), "{packages:?}");
            fs::write(packages.join(".package-lock.json"), "{ }").unwrap();
            assert!(is_reported(), "{packages:?}");
        }
    }

    #[test]
    fn a_file_that_changes_all_the_time_is_reported_all_the_same() {
        let project = tempfile::tempdir().unwrap();
        let (sender, reports) = channel();
        let _watcher = Watcher::start(project.path(), move || {
            let _ = sender.send(());
        })
        .unwrap();
        let start = Instant::now();
        while reports.try_recv().is_err() {
            assert!(start.elapsed() < Duration::from_secs(10));
            fs::write(project.path().join("a.ts"), "a").unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_folder_that_does_not_exist_is_an_error() {
        assert!(Watcher::start(Path::new("does/not/exist"), || {}).is_err());
    }
}

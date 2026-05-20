//! `codegraph-sync` — filesystem watcher for the CodeGraph workspace.
//!
//! Watches a project root and posts debounced [`FileEvent`]s onto a
//! [`crossbeam_channel::Receiver`]. The watcher runs in a background thread
//! and shuts down cleanly when [`Watcher::stop`] is called (or the
//! [`Watcher`] is dropped).
//!
//! ## Debounce
//!
//! Multiple events for the same path arriving within a `debounce` window are
//! collapsed into a single event. The kind is preserved with the following
//! priority (highest wins): `Removed` > `Created` > `Modified`. A path that
//! is first `Created` and then immediately `Modified` is reported as
//! `Created`; a path that is `Modified` and then `Removed` is reported as
//! `Removed`.
//!
//! ## Ignore filtering
//!
//! Built-in ignored path components: `.git`, `node_modules`, `target`,
//! `.codegraph`. Any user-supplied substring in `ignore` is also matched
//! against the full path (literal substring match, no glob).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use notify::event::{CreateKind, ModifyKind, RemoveKind};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as NotifyWatcher};

// Re-export Language so dependents using `codegraph-sync` don't have to add
// `codegraph-core` just to name the type. (Currently unused by the public
// API but kept available per workspace convention — `codegraph-core` is a
// declared dependency.)
#[allow(unused_imports)]
use codegraph_core as _;

/// Errors returned by the watcher.
#[derive(Debug, thiserror::Error)]
pub enum WatchError {
    #[error("notify error: {0}")]
    Notify(#[from] notify::Error),
}

pub type Result<T> = std::result::Result<T, WatchError>;

/// A debounced filesystem event for a single path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileEvent {
    Created(PathBuf),
    Modified(PathBuf),
    Removed(PathBuf),
}

impl FileEvent {
    /// Borrow the path this event refers to.
    pub fn path(&self) -> &Path {
        match self {
            FileEvent::Created(p) | FileEvent::Modified(p) | FileEvent::Removed(p) => p,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EventClass {
    Created,
    Modified,
    Removed,
}

impl EventClass {
    /// Priority for collapsing. Higher value wins when merging.
    fn priority(self) -> u8 {
        match self {
            EventClass::Modified => 0,
            EventClass::Created => 1,
            EventClass::Removed => 2,
        }
    }

    fn merge(self, other: EventClass) -> EventClass {
        if other.priority() > self.priority() {
            other
        } else {
            self
        }
    }

    fn into_event(self, path: PathBuf) -> FileEvent {
        match self {
            EventClass::Created => FileEvent::Created(path),
            EventClass::Modified => FileEvent::Modified(path),
            EventClass::Removed => FileEvent::Removed(path),
        }
    }
}

fn classify(kind: &EventKind) -> Option<EventClass> {
    match kind {
        EventKind::Create(CreateKind::File)
        | EventKind::Create(CreateKind::Folder)
        | EventKind::Create(CreateKind::Any)
        | EventKind::Create(CreateKind::Other) => Some(EventClass::Created),
        EventKind::Remove(RemoveKind::File)
        | EventKind::Remove(RemoveKind::Folder)
        | EventKind::Remove(RemoveKind::Any)
        | EventKind::Remove(RemoveKind::Other) => Some(EventClass::Removed),
        EventKind::Modify(ModifyKind::Data(_))
        | EventKind::Modify(ModifyKind::Metadata(_))
        | EventKind::Modify(ModifyKind::Any)
        | EventKind::Modify(ModifyKind::Other) => Some(EventClass::Modified),
        // Rename events arrive as Modify(Name(..)). Treat as modified for
        // simplicity — the consumer can re-stat to decide.
        EventKind::Modify(ModifyKind::Name(_)) => Some(EventClass::Modified),
        _ => None,
    }
}

const BUILTIN_IGNORES: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".codegraph-rust",
    ".codegraph",
];

fn is_ignored(path: &Path, user_ignores: &[String]) -> bool {
    for comp in path.components() {
        let s = comp.as_os_str().to_string_lossy();
        for builtin in BUILTIN_IGNORES {
            if s == *builtin {
                return true;
            }
        }
    }
    if user_ignores.is_empty() {
        return false;
    }
    let s = path.to_string_lossy();
    user_ignores
        .iter()
        .any(|pat| !pat.is_empty() && s.contains(pat.as_str()))
}

/// Filesystem watcher handle. Drops cleanly on `stop()` or when dropped.
pub struct Watcher {
    stop_flag: Arc<AtomicBool>,
    coordinator: Option<JoinHandle<()>>,
    // Keep the notify watcher alive for the lifetime of the handle.
    _notify: RecommendedWatcher,
}

impl Watcher {
    /// Start watching `root` recursively. Events are filtered against the
    /// built-in and `ignore` patterns and debounced by `debounce` before
    /// being posted to the returned receiver.
    pub fn start(
        root: &Path,
        ignore: &[String],
        debounce: Duration,
    ) -> Result<(Self, Receiver<FileEvent>)> {
        let (raw_tx, raw_rx) = crossbeam_channel::unbounded::<RawEvent>();
        let (out_tx, out_rx) = crossbeam_channel::unbounded::<FileEvent>();

        let stop_flag = Arc::new(AtomicBool::new(false));

        let mut notify_watcher: RecommendedWatcher = {
            let raw_tx = raw_tx.clone();
            notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                if let Ok(event) = res {
                    let Some(class) = classify(&event.kind) else {
                        return;
                    };
                    for path in event.paths {
                        // Best effort — drop on closed channel.
                        let _ = raw_tx.send(RawEvent { class, path });
                    }
                }
            })?
        };
        notify_watcher.watch(root, RecursiveMode::Recursive)?;

        let coordinator =
            spawn_coordinator(raw_rx, out_tx, stop_flag.clone(), ignore.to_vec(), debounce);

        Ok((
            Watcher {
                stop_flag,
                coordinator: Some(coordinator),
                _notify: notify_watcher,
            },
            out_rx,
        ))
    }

    /// Stop the watcher and join the background thread.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.coordinator.take() {
            // The coordinator wakes on its tick interval; join is bounded.
            let _ = handle.join();
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct RawEvent {
    class: EventClass,
    path: PathBuf,
}

fn spawn_coordinator(
    raw_rx: Receiver<RawEvent>,
    out_tx: Sender<FileEvent>,
    stop_flag: Arc<AtomicBool>,
    user_ignores: Vec<String>,
    debounce: Duration,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        // pending[path] = (merged_class, last_seen_at)
        let mut pending: HashMap<PathBuf, (EventClass, Instant)> = HashMap::new();
        // Tick at debounce/4 (min 25ms, max 250ms) so we can flush ready
        // entries even when no new events arrive.
        let tick = debounce
            .checked_div(4)
            .unwrap_or_else(|| Duration::from_millis(50))
            .clamp(Duration::from_millis(25), Duration::from_millis(250));

        loop {
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }
            match raw_rx.recv_timeout(tick) {
                Ok(raw) => {
                    if is_ignored(&raw.path, &user_ignores) {
                        continue;
                    }
                    let now = Instant::now();
                    pending
                        .entry(raw.path)
                        .and_modify(|(c, t)| {
                            *c = c.merge(raw.class);
                            *t = now;
                        })
                        .or_insert((raw.class, now));
                }
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
            }

            // Flush any pending entries whose last-seen is older than `debounce`.
            let now = Instant::now();
            let ready: Vec<PathBuf> = pending
                .iter()
                .filter(|(_, (_, t))| now.duration_since(*t) >= debounce)
                .map(|(p, _)| p.clone())
                .collect();
            for path in ready {
                if let Some((class, _)) = pending.remove(&path) {
                    let ev = class.into_event(path);
                    if out_tx.send(ev).is_err() {
                        return;
                    }
                }
            }
        }

        // On shutdown, flush remaining pending events so consumers can drain.
        for (path, (class, _)) in pending.drain() {
            let _ = out_tx.send(class.into_event(path));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_builtin_components() {
        assert!(is_ignored(Path::new("/a/.git/HEAD"), &[]));
        assert!(is_ignored(Path::new("/a/node_modules/x/y.js"), &[]));
        assert!(is_ignored(Path::new("/a/target/debug/foo"), &[]));
        assert!(is_ignored(Path::new("/a/.codegraph-rust/db"), &[]));
        assert!(is_ignored(Path::new("/a/.codegraph/db"), &[]));
        assert!(!is_ignored(Path::new("/a/src/main.rs"), &[]));
    }

    #[test]
    fn ignores_user_substring() {
        let pats = vec!["dist".to_string()];
        assert!(is_ignored(Path::new("/a/dist/out.js"), &pats));
        assert!(!is_ignored(Path::new("/a/src/main.rs"), &pats));
    }

    #[test]
    fn event_class_merge_priority() {
        assert_eq!(
            EventClass::Modified.merge(EventClass::Created),
            EventClass::Created
        );
        assert_eq!(
            EventClass::Created.merge(EventClass::Removed),
            EventClass::Removed
        );
        assert_eq!(
            EventClass::Removed.merge(EventClass::Created),
            EventClass::Removed
        );
    }

    #[test]
    fn file_event_path_accessor() {
        let p = PathBuf::from("/tmp/x.rs");
        assert_eq!(FileEvent::Created(p.clone()).path(), p.as_path());
        assert_eq!(FileEvent::Modified(p.clone()).path(), p.as_path());
        assert_eq!(FileEvent::Removed(p.clone()).path(), p.as_path());
    }
}

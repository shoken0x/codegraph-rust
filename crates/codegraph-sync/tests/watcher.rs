//! Integration tests for the file watcher.
//!
//! These tests touch the real filesystem via `tempfile::TempDir`. On
//! Windows, `ReadDirectoryChangesW` is the underlying mechanism and event
//! delivery has well-known timing jitter; assertions are intentionally
//! lenient (e.g. "at least one Modified" rather than exact counts) while
//! still proving the contract.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use codegraph_sync::{FileEvent, Watcher};
use crossbeam_channel::Receiver;
use tempfile::TempDir;

const RECV_TIMEOUT: Duration = Duration::from_secs(2);
const DEBOUNCE: Duration = Duration::from_millis(150);

fn start_watcher(root: &Path, ignore: &[String]) -> (Watcher, Receiver<FileEvent>) {
    Watcher::start(root, ignore, DEBOUNCE).expect("watcher starts")
}

fn drain(rx: &Receiver<FileEvent>, max: Duration) -> Vec<FileEvent> {
    let mut out = Vec::new();
    let deadline = std::time::Instant::now() + max;
    while let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(remaining) {
            Ok(ev) => out.push(ev),
            Err(_) => break,
        }
    }
    out
}

/// Returns true if any event in `events` references a path whose final
/// component equals `name`.
fn has_event_for(events: &[FileEvent], name: &str) -> bool {
    events.iter().any(|e| {
        let p = match e {
            FileEvent::Created(p) | FileEvent::Modified(p) | FileEvent::Removed(p) => p,
        };
        p.file_name().map(|n| n == name).unwrap_or(false)
    })
}

fn count_events_for(events: &[FileEvent], name: &str) -> usize {
    events
        .iter()
        .filter(|e| {
            let p = match e {
                FileEvent::Created(p) | FileEvent::Modified(p) | FileEvent::Removed(p) => p,
            };
            p.file_name().map(|n| n == name).unwrap_or(false)
        })
        .count()
}

#[test]
fn created_file_emits_created_event() {
    let dir = TempDir::new().unwrap();
    let (watcher, rx) = start_watcher(dir.path(), &[]);

    // Give the OS watcher a moment to install before we touch files.
    sleep(Duration::from_millis(100));

    let path = dir.path().join("new.ts");
    fs::write(&path, b"export const x = 1;\n").unwrap();

    // macOS FSEvents can fire one event for the parent directory before
    // the file-specific event arrives — drain a window and look for any
    // Created/Modified for new.ts. (Windows / Linux usually deliver the
    // file event first, so the loop typically exits on the first read.)
    let events = drain(&rx, RECV_TIMEOUT);
    assert!(
        events.iter().any(|e| matches!(
            e,
            FileEvent::Created(p) | FileEvent::Modified(p)
                if p.file_name().map(|n| n == "new.ts").unwrap_or(false)
        )),
        "expected Created or Modified for new.ts, got {events:?}"
    );

    watcher.stop();
}

#[test]
fn modified_file_emits_modified_event() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("mod.ts");
    fs::write(&path, b"v1\n").unwrap();

    let (watcher, rx) = start_watcher(dir.path(), &[]);
    sleep(Duration::from_millis(100));

    // Re-write twice with a gap so events aren't all debounced into the
    // initial Created (file already existed before watcher started).
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        f.write_all(b"v2\n").unwrap();
        f.flush().unwrap();
    }
    sleep(DEBOUNCE + Duration::from_millis(200));
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        f.write_all(b"v3\n").unwrap();
        f.flush().unwrap();
    }

    let events = drain(&rx, Duration::from_secs(2));
    assert!(
        has_event_for(&events, "mod.ts"),
        "expected at least one event for mod.ts, got {events:?}"
    );
    // macOS FSEvents may classify the re-write of an existing file as
    // Created (the path is the same; FSEvents reports a coarse change
    // class). Linux inotify / Windows RDCW report Modified. Accept either
    // — what we're really testing is "watcher saw the change at all".
    assert!(
        events.iter().any(|e| matches!(
            e,
            FileEvent::Modified(p) | FileEvent::Created(p)
                if p.file_name().map(|n| n == "mod.ts").unwrap_or(false)
        )),
        "expected at least one Modified or Created event for mod.ts, got {events:?}"
    );

    watcher.stop();
}

#[test]
fn rapid_writes_are_debounced() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("rapid.ts");
    fs::write(&path, b"v0\n").unwrap();

    let (watcher, rx) = start_watcher(dir.path(), &[]);
    sleep(Duration::from_millis(100));

    // 5 writes within ~50ms — well inside the 150ms debounce window.
    for i in 1..=5 {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        writeln!(f, "v{i}").unwrap();
        f.flush().unwrap();
        sleep(Duration::from_millis(10));
    }

    let events = drain(&rx, Duration::from_secs(2));
    let n = count_events_for(&events, "rapid.ts");
    // Without debounce we'd expect 5; with debounce we expect 1. Allow up
    // to 2 to absorb Windows RDCW jitter where a second batch can slip in
    // right at the window boundary.
    assert!(
        (1..=2).contains(&n),
        "expected 1..=2 debounced events for rapid.ts, got {n}: {events:?}"
    );

    watcher.stop();
}

#[test]
fn ignored_paths_filtered() {
    let dir = TempDir::new().unwrap();
    let git_dir = dir.path().join(".git");
    fs::create_dir_all(&git_dir).unwrap();

    let (watcher, rx) = start_watcher(dir.path(), &[]);
    sleep(Duration::from_millis(100));

    let path = git_dir.join("HEAD");
    fs::write(&path, b"ref: refs/heads/main\n").unwrap();

    // Wait longer than debounce + RDCW delivery.
    match rx.recv_timeout(Duration::from_secs(1)) {
        Ok(ev) => {
            // Any event we *do* see must not be inside .git.
            let p = match &ev {
                FileEvent::Created(p) | FileEvent::Modified(p) | FileEvent::Removed(p) => p,
            };
            assert!(
                !p.components().any(|c| c.as_os_str() == ".git"),
                "event under .git leaked through ignore filter: {ev:?}"
            );
        }
        Err(_) => { /* expected — ignored */ }
    }

    watcher.stop();
}

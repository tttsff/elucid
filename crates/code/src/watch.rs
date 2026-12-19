//! Debounced, filtered notify-based project watching.

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use thiserror::Error;

const MAX_DEBOUNCE_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Error)]
pub enum WatchError {
    #[error("could not resolve the project root: {0}")]
    Root(#[source] std::io::Error),
    #[error("could not create a file watcher: {source}")]
    Create {
        #[source]
        source: notify::Error,
    },
    #[error("could not watch {path}: {source}")]
    Watch {
        path: PathBuf,
        #[source]
        source: notify::Error,
    },
    #[error("could not start the watcher thread: {0}")]
    Thread(#[from] std::io::Error),
}

pub struct ProjectWatcher {
    watcher: Option<RecommendedWatcher>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl ProjectWatcher {
    /// Watch `root` recursively. Relevant changes are coalesced over `debounce`
    /// before `on_change` is invoked once.
    pub fn new(
        root: &Path,
        excluded_roots: &[PathBuf],
        debounce: Duration,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, WatchError> {
        let root = root.canonicalize().map_err(WatchError::Root)?;
        let excluded_roots = excluded_roots
            .iter()
            .filter_map(|path| path.canonicalize().ok())
            .collect::<Vec<_>>();
        let filter_root = root.clone();
        let (event_tx, event_rx) = mpsc::channel();
        let mut watcher =
            notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
                if let Ok(event) = result
                    && event_should_notify(&event, &filter_root, &excluded_roots)
                {
                    let _ = event_tx.send(());
                }
            })
            .map_err(|source| WatchError::Create { source })?;
        watcher
            .watch(&root, RecursiveMode::Recursive)
            .map_err(|source| WatchError::Watch {
                path: root.clone(),
                source,
            })?;

        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("engine-code-watcher".to_owned())
            .spawn(move || {
                while !thread_stop.load(Ordering::SeqCst) {
                    if event_rx.recv().is_err() {
                        break;
                    }
                    let burst_start = Instant::now();
                    loop {
                        if thread_stop.load(Ordering::SeqCst) {
                            break;
                        }
                        match event_rx.recv_timeout(debounce) {
                            Ok(()) => {
                                if burst_start.elapsed() >= MAX_DEBOUNCE_WAIT {
                                    if !thread_stop.load(Ordering::SeqCst) {
                                        on_change();
                                    }
                                    break;
                                }
                                continue;
                            }
                            Err(RecvTimeoutError::Timeout) => {
                                if !thread_stop.load(Ordering::SeqCst) {
                                    on_change();
                                }
                                break;
                            }
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    }
                }
            })?;

        Ok(Self {
            watcher: Some(watcher),
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for ProjectWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.watcher.take();
        // Do not join the watcher thread: on_change may be blocked on engine/async
        // locks while the runtime is shutting down. The stop flag and closed event
        // channel make the thread exit once its current callback returns.
        drop(self.thread.take());
    }
}

fn event_should_notify(event: &notify::Event, root: &Path, excluded_roots: &[PathBuf]) -> bool {
    if event.kind.is_access() {
        return false;
    }
    event
        .paths
        .iter()
        .any(|path| path_is_relevant(path, root, excluded_roots))
}

fn path_is_relevant(path: &Path, root: &Path, excluded_roots: &[PathBuf]) -> bool {
    if !path.starts_with(root) {
        return false;
    }
    if excluded_roots
        .iter()
        .any(|excluded| path.starts_with(excluded))
    {
        return false;
    }
    path.strip_prefix(root).ok().is_some_and(|relative| {
        relative
            .components()
            .all(|component| component.as_os_str() != ".git")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind};
    use notify::{Event, EventKind};
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::thread;
    use std::time::{Duration, Instant};
    use tempfile::tempdir;

    fn event(kind: EventKind, paths: &[&Path]) -> Event {
        Event {
            kind,
            paths: paths.iter().map(|path| path.to_path_buf()).collect(),
            attrs: Default::default(),
        }
    }

    #[test]
    fn access_events_git_and_excluded_roots_are_ignored() {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let source = root.join("src/main.ts");
        let git_head = root.join(".git/HEAD");
        let data_file = root.join(".engine-data/engine.db");
        let excluded = vec![root.join(".engine-data")];

        assert!(!event_should_notify(
            &event(EventKind::Access(AccessKind::Read), &[source.as_path()]),
            &root,
            &excluded
        ));
        assert!(event_should_notify(
            &event(EventKind::Create(CreateKind::File), &[source.as_path()]),
            &root,
            &excluded
        ));
        assert!(!event_should_notify(
            &event(EventKind::Create(CreateKind::File), &[git_head.as_path()]),
            &root,
            &excluded
        ));
        assert!(!event_should_notify(
            &event(EventKind::Create(CreateKind::File), &[data_file.as_path()]),
            &root,
            &excluded
        ));
    }

    #[test]
    fn burst_of_writes_invokes_one_callback() {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let file = root.join("file.txt");
        fs::write(&file, "initial").unwrap();
        let (tx, rx) = mpsc::channel();

        let watcher = ProjectWatcher::new(&root, &[], Duration::from_millis(120), move || {
            let _ = tx.send(());
        })
        .unwrap();
        for index in 0..5 {
            fs::write(&file, format!("change {index}")).unwrap();
            thread::sleep(Duration::from_millis(10));
        }

        rx.recv_timeout(Duration::from_secs(5))
            .expect("watch callback");
        assert!(
            rx.recv_timeout(Duration::from_millis(250)).is_err(),
            "writes should be coalesced into one callback"
        );
        drop(watcher);
    }

    #[test]
    fn dropping_the_watcher_stops_callbacks() {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let file = root.join("file.txt");
        fs::write(&file, "initial").unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let callback_count = Arc::clone(&count);

        let watcher = ProjectWatcher::new(&root, &[], Duration::from_millis(50), move || {
            callback_count.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();

        fs::write(&file, "first change").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while count.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(count.load(Ordering::SeqCst) > 0, "watcher never fired");
        drop(watcher);
        let before = count.load(Ordering::SeqCst);
        fs::write(&file, "after drop").unwrap();
        thread::sleep(Duration::from_millis(250));
        assert_eq!(count.load(Ordering::SeqCst), before);
    }
    #[test]
    fn missing_project_root_is_reported_as_a_watch_error() {
        let dir = tempdir().unwrap();
        let missing = dir.path().join("missing");
        match ProjectWatcher::new(&missing, &[], Duration::from_millis(10), || {}) {
            Err(WatchError::Root(_)) => {}
            Err(other) => panic!("unexpected watcher error: {other}"),
            Ok(_) => panic!("a missing root should not create a watcher"),
        }
    }
}

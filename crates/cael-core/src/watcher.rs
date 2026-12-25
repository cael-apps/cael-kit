use crate::storage::ContentFingerprint;
use crate::util;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone)]
struct WatchedTarget {
    file_name_lower: String,
    full_path: PathBuf,
}

pub struct FileWatcher {
    watcher: RecommendedWatcher,
    target: Arc<Mutex<Option<WatchedTarget>>>,
    watched_dir: Option<PathBuf>,
}

impl FileWatcher {
    pub fn new<F: Fn(PathBuf) + Send + 'static>(on_change: F) -> notify::Result<Self> {
        Self::new_with_debounce(
            "cael-watch-debounce",
            Duration::from_millis(100),
            Duration::from_millis(500),
            on_change,
        )
    }

    pub fn new_with_debounce<F: Fn(PathBuf) + Send + 'static>(
        thread_name: &str,
        debounce: Duration,
        max_wait: Duration,
        on_change: F,
    ) -> notify::Result<Self> {
        let target: Arc<Mutex<Option<WatchedTarget>>> = Arc::new(Mutex::new(None));
        let target_for_cb = Arc::clone(&target);
        let target_for_worker = Arc::clone(&target);

        let (ping_tx, ping_rx) = mpsc::channel::<()>();

        std::thread::Builder::new()
            .name(thread_name.to_string())
            .spawn(move || {
                while ping_rx.recv().is_ok() {
                    let max_deadline = std::time::Instant::now() + max_wait;
                    loop {
                        let rem = max_deadline.saturating_duration_since(std::time::Instant::now());
                        if rem.is_zero() {
                            break;
                        }
                        let wait = debounce.min(rem);
                        match ping_rx.recv_timeout(wait) {
                            Ok(()) => continue,
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    let path_opt = target_for_worker
                        .lock()
                        .ok()
                        .and_then(|g| g.as_ref().map(|t| t.full_path.clone()));
                    if let Some(p) = path_opt {
                        if !util::is_unc_or_device_path_str(&p.to_string_lossy())
                            && !util::has_ntfs_ads_colon(&p)
                            && !util::symlink_targets_unc(&p)
                            && std::fs::symlink_metadata(&p).is_ok_and(|m| {
                                !util::is_symlink_or_reparse_path(&p, &m) && m.file_type().is_file()
                            })
                        {
                            on_change(p);
                        }
                    }
                }
            })
            .map_err(notify::Error::io)?;

        let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                return;
            };
            if matches!(event.kind, EventKind::Access(_)) {
                return;
            }
            let matches_target = {
                let Ok(guard) = target_for_cb.lock() else {
                    return;
                };
                let Some(ref t) = *guard else {
                    return;
                };
                event.paths.iter().any(|p| {
                    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                        if cfg!(target_os = "windows") {
                            n.eq_ignore_ascii_case(&t.file_name_lower)
                        } else {
                            n == t.file_name_lower
                        }
                    })
                })
            };
            if matches_target {
                let _ = ping_tx.send(());
            }
        })?;

        Ok(Self {
            watcher,
            target,
            watched_dir: None,
        })
    }

    pub fn watch(&mut self, file: &Path) -> notify::Result<()> {
        let abs = util::canonical_local_path(file).map_err(|_| {
            notify::Error::generic("UNC, device, or NTFS ADS paths are not supported")
        })?;
        let parent = abs
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let raw_name = abs.file_name().and_then(|s| s.to_str()).unwrap_or_default();
        let file_name_lower = if cfg!(target_os = "windows") {
            raw_name.to_ascii_lowercase()
        } else {
            raw_name.to_string()
        };

        if let Some(prev_dir) = self.watched_dir.take() {
            if prev_dir != parent {
                let _ = self.watcher.unwatch(&prev_dir);
            } else {
                if let Ok(mut guard) = self.target.lock() {
                    *guard = Some(WatchedTarget {
                        file_name_lower,
                        full_path: abs,
                    });
                }
                self.watched_dir = Some(parent);
                return Ok(());
            }
        }

        if let Ok(mut guard) = self.target.lock() {
            *guard = Some(WatchedTarget {
                file_name_lower,
                full_path: abs,
            });
        }
        self.watcher.watch(&parent, RecursiveMode::NonRecursive)?;
        self.watched_dir = Some(parent);
        Ok(())
    }

    pub fn clear(&mut self) {
        if let Ok(mut guard) = self.target.lock() {
            *guard = None;
        }
        if let Some(prev_dir) = self.watched_dir.take() {
            let _ = self.watcher.unwatch(&prev_dir);
        }
    }
}

pub fn is_self_save(
    last_saved_fp: Option<ContentFingerprint>,
    disk_fp: ContentFingerprint,
) -> bool {
    last_saved_fp == Some(disk_fp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::compute_fingerprint;
    use std::sync::mpsc;
    use tempfile::TempDir;

    #[test]
    fn test_is_self_save() {
        let a = compute_fingerprint(b"hello");
        let b = compute_fingerprint(b"world");
        assert!(is_self_save(Some(a), a));
        assert!(!is_self_save(Some(a), b));
        assert!(!is_self_save(None, a));
    }

    #[test]
    fn test_watcher_direct_modify_and_atomic_rename_and_ignores_siblings() {
        let dir = TempDir::new().unwrap();
        let target = dir.path().join("README.txt");
        let sibling = dir.path().join("other.txt");
        std::fs::write(&target, "Initial").unwrap();
        std::fs::write(&sibling, "Sibling").unwrap();

        let (tx, rx) = mpsc::channel::<PathBuf>();
        let mut watcher = FileWatcher::new(move |p| {
            let _ = tx.send(p);
        })
        .unwrap();
        watcher.watch(&target).unwrap();
        std::thread::sleep(Duration::from_millis(150));

        std::fs::write(&sibling, "Sibling edited").unwrap();
        assert!(
            rx.recv_timeout(Duration::from_millis(300)).is_err(),
            "sibling file edit should be ignored"
        );

        std::fs::write(&target, "Modified directly").unwrap();
        let ev1 = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("direct modify should trigger watcher");
        assert_eq!(
            ev1.file_name().unwrap().to_string_lossy().to_lowercase(),
            "readme.txt"
        );
        assert!(!ev1.to_string_lossy().starts_with(r"\\?\"));

        while rx.recv_timeout(Duration::from_millis(150)).is_ok() {}

        let tmp = dir.path().join(".README.txt.tmp");
        std::fs::write(&tmp, "Atomic save").unwrap();
        std::fs::rename(&tmp, &target).unwrap();
        let ev2 = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("atomic rename should trigger watcher");
        assert_eq!(
            ev2.file_name().unwrap().to_string_lossy().to_lowercase(),
            "readme.txt"
        );
    }
}

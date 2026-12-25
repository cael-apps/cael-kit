use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

const MAX_CONFIG_READ_BYTES: u64 = 4 * 1024 * 1024;
const DEBOUNCE_DURATION: Duration = Duration::from_millis(300);
const MAX_WAIT_DURATION: Duration = Duration::from_millis(1500);
const FLUSH_TIMEOUT: Duration = Duration::from_secs(3);

pub trait ClampableConfig: Serialize + DeserializeOwned + Default + Clone + Send + 'static {
    fn clamp(&mut self);
}

pub fn load_from<C: ClampableConfig>(path: &Path) -> C {
    let Ok(file) = File::open(path) else {
        return C::default();
    };
    let mut raw = String::new();
    if file
        .take(MAX_CONFIG_READ_BYTES)
        .read_to_string(&mut raw)
        .is_err()
    {
        return C::default();
    }
    let mut cfg: C = toml::from_str(&raw).unwrap_or_default();
    cfg.clamp();
    cfg
}

struct LockGuard(PathBuf);

impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn acquire_lock(lock_path: &Path) -> io::Result<LockGuard> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(lock_path) {
            Ok(_) => return Ok(LockGuard(lock_path.to_path_buf())),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::AlreadyExists | io::ErrorKind::PermissionDenied
                ) =>
            {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    if let Ok(meta) = std::fs::metadata(lock_path) {
                        if let Ok(modified) = meta.modified() {
                            if SystemTime::now()
                                .duration_since(modified)
                                .unwrap_or_default()
                                > Duration::from_secs(10)
                            {
                                let _ = std::fs::remove_file(lock_path);
                                continue;
                            }
                        }
                    }
                }
                if Instant::now() >= deadline {
                    return Err(e);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(e),
        }
    }
}

struct TempConfigGuard(Option<PathBuf>);

impl TempConfigGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempConfigGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

pub fn update_at_sync<C: ClampableConfig, F: FnOnce(&mut C)>(path: &Path, f: F) -> io::Result<C> {
    static SEQ: AtomicU64 = AtomicU64::new(0);

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
    }

    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("config.toml");
    let lock_path = path.with_file_name(format!("{file_name}.lock"));
    let _guard = acquire_lock(&lock_path)?;

    let mut cfg: C = load_from(path);
    f(&mut cfg);
    cfg.clamp();

    let toml_str =
        toml::to_string_pretty(&cfg).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    let pid = std::process::id();
    let (tmp_path, mut tmp_file) = {
        let mut created = None;
        for _ in 0..16 {
            let mut rnd = [0u8; 4];
            getrandom::fill(&mut rnd).map_err(|e| io::Error::other(e.to_string()))?;
            let rand_hex = u32::from_le_bytes(rnd);
            let seq = SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate =
                path.with_file_name(format!(".{file_name}.{pid}.{rand_hex:08x}.{seq}.tmp"));
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            match opts.open(&candidate) {
                Ok(f) => {
                    created = Some((candidate, f));
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        created.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Unable to allocate unique temporary config file",
            )
        })?
    };

    let mut tmp_guard = TempConfigGuard(Some(tmp_path.clone()));
    tmp_file.write_all(toml_str.as_bytes())?;
    tmp_file.flush()?;
    tmp_file.sync_all()?;
    drop(tmp_file);

    let mut last_err = None;
    for _ in 0..20 {
        match std::fs::rename(&tmp_path, path) {
            Ok(()) => {
                tmp_guard.disarm();
                #[cfg(unix)]
                {
                    if let Some(parent) = path.parent() {
                        let dir_path = if parent.as_os_str().is_empty() {
                            Path::new(".")
                        } else {
                            parent
                        };
                        if let Ok(dir) = File::open(dir_path) {
                            let _ = dir.sync_all();
                        }
                    }
                }
                return Ok(cfg);
            }
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    Err(last_err.unwrap_or_else(|| io::Error::other("Failed to replace config file")))
}

type ConfigPatchFn<C> = Box<dyn FnOnce(&mut C) + Send>;

struct PendingBatch<C> {
    patches: Vec<ConfigPatchFn<C>>,
    flush_requested: bool,
    flushing: bool,
    shutdown: bool,
    first_push: Option<Instant>,
    last_push: Instant,
}

pub struct DebouncedConfigWriter<C: ClampableConfig> {
    path: PathBuf,
    state: Arc<(Mutex<PendingBatch<C>>, Condvar)>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl<C: ClampableConfig> DebouncedConfigWriter<C> {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            state: Arc::new((
                Mutex::new(PendingBatch {
                    patches: Vec::new(),
                    flush_requested: false,
                    flushing: false,
                    shutdown: false,
                    first_push: None,
                    last_push: Instant::now(),
                }),
                Condvar::new(),
            )),
            worker: Mutex::new(None),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn ensure_started(&self) -> bool {
        let Ok(mut worker_guard) = self.worker.lock() else {
            return false;
        };
        if worker_guard.is_some() {
            return true;
        }
        let (lock, _) = &*self.state;
        if lock.lock().unwrap_or_else(|e| e.into_inner()).shutdown {
            return false;
        }
        let shared = Arc::clone(&self.state);
        let target_path = self.path.clone();
        match std::thread::Builder::new()
            .name("cael-config-writer".to_string())
            .spawn(move || {
                let (lock, cv) = &*shared;
                loop {
                    let batch = {
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while guard.patches.is_empty() && !guard.shutdown {
                            guard.flush_requested = false;
                            guard.first_push = None;
                            guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                        }
                        if guard.shutdown && guard.patches.is_empty() {
                            return;
                        }
                        while !guard.flush_requested && !guard.shutdown {
                            let debounce_elapsed = guard.last_push.elapsed();
                            let max_elapsed = guard
                                .first_push
                                .map(|t| t.elapsed())
                                .unwrap_or(debounce_elapsed);
                            if debounce_elapsed >= DEBOUNCE_DURATION
                                || max_elapsed >= MAX_WAIT_DURATION
                            {
                                break;
                            }
                            let rem_debounce = DEBOUNCE_DURATION.saturating_sub(debounce_elapsed);
                            let rem_max = MAX_WAIT_DURATION.saturating_sub(max_elapsed);
                            let (g, _) = cv
                                .wait_timeout(guard, rem_debounce.min(rem_max))
                                .unwrap_or_else(|e| e.into_inner());
                            guard = g;
                        }
                        let batch = std::mem::take(&mut guard.patches);
                        guard.flush_requested = false;
                        guard.first_push = None;
                        guard.flushing = !batch.is_empty();
                        batch
                    };
                    if !batch.is_empty() {
                        let _ = update_at_sync::<C, _>(&target_path, |cfg| {
                            for patch in batch {
                                patch(cfg);
                            }
                        });
                    }
                    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    guard.flushing = false;
                    cv.notify_all();
                    if guard.shutdown && guard.patches.is_empty() {
                        return;
                    }
                }
            }) {
            Ok(handle) => {
                *worker_guard = Some(handle);
                true
            }
            Err(_) => false,
        }
    }

    pub fn schedule<F: FnOnce(&mut C) + Send + 'static>(&self, f: F) {
        if !self.ensure_started() {
            let _ = update_at_sync::<C, _>(&self.path, f);
            return;
        }
        let now = Instant::now();
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if guard.shutdown {
            drop(guard);
            let _ = update_at_sync::<C, _>(&self.path, f);
            return;
        }
        if guard.first_push.is_none() {
            guard.first_push = Some(now);
        }
        guard.patches.push(Box::new(f));
        guard.last_push = now;
        cv.notify_all();
    }

    pub fn flush(&self) {
        let has_worker = self.worker.lock().ok().is_some_and(|w| w.is_some());
        if !has_worker {
            return;
        }
        let (lock, cv) = &*self.state;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.flushing && guard.patches.is_empty() {
            return;
        }
        guard.flush_requested = true;
        cv.notify_all();
        let deadline = Instant::now() + FLUSH_TIMEOUT;
        while (!guard.patches.is_empty() || guard.flushing) && Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            let (g, _) = cv
                .wait_timeout(guard, rem)
                .unwrap_or_else(|e| e.into_inner());
            guard = g;
        }
    }

    pub fn update_now<F: FnOnce(&mut C)>(&self, f: F) -> io::Result<C> {
        self.flush();
        update_at_sync(&self.path, f)
    }
}

impl<C: ClampableConfig> Drop for DebouncedConfigWriter<C> {
    fn drop(&mut self) {
        self.flush();
        {
            let (lock, cv) = &*self.state;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.shutdown = true;
            cv.notify_all();
        }
        if let Ok(mut worker_guard) = self.worker.lock() {
            if let Some(handle) = worker_guard.take() {
                let _ = handle.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use tempfile::TempDir;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    struct SampleConfig {
        zoom: u32,
        theme: String,
        history: Vec<String>,
    }

    impl Default for SampleConfig {
        fn default() -> Self {
            Self {
                zoom: 100,
                theme: "default".to_string(),
                history: Vec::new(),
            }
        }
    }

    impl ClampableConfig for SampleConfig {
        fn clamp(&mut self) {
            self.zoom = self.zoom.clamp(50, 300);
            if self.theme.trim().is_empty() {
                self.theme = "default".to_string();
            }
            if self.history.len() > 5 {
                self.history.truncate(5);
            }
        }
    }

    #[test]
    fn test_load_from_clamps_and_handles_corrupt_toml() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        // Missing file -> defaults
        assert_eq!(load_from::<SampleConfig>(&path), SampleConfig::default());

        // Corrupt TOML -> defaults
        std::fs::write(&path, "zoom = [broken").unwrap();
        assert_eq!(load_from::<SampleConfig>(&path), SampleConfig::default());

        // Partial/out-of-range TOML -> clamped
        std::fs::write(&path, "zoom = 9999\ntheme = \"\"\n").unwrap();
        let loaded: SampleConfig = load_from(&path);
        assert_eq!(loaded.zoom, 300);
        assert_eq!(loaded.theme, "default");
    }

    #[test]
    fn test_debounced_writer_coalesces_flushes_orders_update_now_and_joins_on_drop() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("nested").join("config.toml");

        {
            let writer = DebouncedConfigWriter::<SampleConfig>::new(path.clone());
            writer.schedule(|c| {
                c.zoom = 150;
                c.history.push("first".to_string());
            });
            writer.schedule(|c| {
                c.theme = "nord".to_string();
                c.zoom = 999; // clamped to 300
            });

            // `update_now` must flush queued patches first so `history.clear()` cannot be
            // overwritten later by the earlier debounced patch.
            let synced = writer
                .update_now(|c| {
                    c.history.clear();
                })
                .unwrap();
            assert_eq!(synced.zoom, 300);
            assert_eq!(synced.theme, "nord");
            assert!(synced.history.is_empty());

            // Schedule one more write and let Drop flush + join cleanly.
            writer.schedule(|c| {
                c.zoom = 10; // clamped to 50
            });
        }

        let after_drop: SampleConfig = load_from(&path);
        assert_eq!(after_drop.zoom, 50);
        assert_eq!(after_drop.theme, "nord");
        assert!(after_drop.history.is_empty());
    }

    #[test]
    fn test_concurrent_update_at_sync_preserves_valid_toml() {
        let dir = TempDir::new().unwrap();
        let path = Arc::new(dir.path().join("concurrent.toml"));
        let mut handles = Vec::new();
        for i in 0..6 {
            let p = Arc::clone(&path);
            handles.push(std::thread::spawn(move || {
                for j in 0..5 {
                    update_at_sync::<SampleConfig, _>(&p, |c| {
                        c.zoom = 60 + i * 20;
                        c.history.insert(0, format!("item-{i}-{j}"));
                    })
                    .unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let final_cfg: SampleConfig = load_from(&path);
        assert_eq!(final_cfg.history.len(), 5);
        assert!((50..=300).contains(&final_cfg.zoom));
    }
}

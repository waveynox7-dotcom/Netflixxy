use crate::preview_gen;
use crate::store;
use once_cell::sync::Lazy;
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

const MB: u64 = 1024 * 1024;
const GB: u64 = 1024 * MB;

const RECENT_GRACE: Duration = Duration::from_secs(30 * 60);

const HLS_MAX_AGE: Duration = Duration::from_secs(3 * 24 * 3600);
const HLS_HIGH_WATER: u64 = 1200 * MB; // 1.2 GiB
const HLS_LOW_WATER: u64 = 900 * MB;   // 900 MiB

const PREVIEWS_MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
const PREVIEWS_HIGH_WATER: u64 = 1 * GB;    // 1.0 GiB
const PREVIEWS_LOW_WATER: u64 = 800 * MB;   // 800 MiB

const SUBS_MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
const SUBS_HIGH_WATER: u64 = 200 * MB;
const SUBS_LOW_WATER: u64 = 150 * MB;

static CLEANUP_RUNNING: AtomicBool = AtomicBool::new(false);
static WORKER_STARTED: AtomicBool = AtomicBool::new(false);
static LAST_STOP_TRIGGER: Lazy<Mutex<Option<SystemTime>>> = Lazy::new(|| Mutex::new(None));

/// Updates a file's modified timestamp only if it is already older than `min_stale`,
/// avoiding unnecessary metadata writes on repeated frame/segment reads.
pub fn touch_if_stale(path: &Path, min_stale: Duration) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    let Ok(modified) = meta.modified() else {
        return;
    };
    let elapsed = SystemTime::now().duration_since(modified).unwrap_or(Duration::ZERO);
    if elapsed < min_stale {
        return;
    }
    if let Ok(file) = OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// Returns total byte size of `previews_cache_dir`.
pub fn previews_dir_bytes() -> u64 {
    dir_size(&store::get_paths().previews_cache_dir)
}

/// Returns true if background preview pre-generation should stay paused to respect disk budget.
pub fn is_previews_over_budget() -> bool {
    previews_dir_bytes() >= PREVIEWS_LOW_WATER
}

/// Removes leftover incomplete temp files from crashed previous runs.
pub fn cleanup_orphans_on_startup() {
    let paths = store::get_paths();
    cleanup_orphan_temps_in(&paths.hls_cache_dir, ".tmp.ts", RECENT_GRACE);
    cleanup_orphan_temps_in(&paths.subtitles_cache_dir, ".part.vtt", RECENT_GRACE);
}

/// Starts the background auto-cleanup thread (startup sweep + 15-minute idle ticker).
pub fn start_background_cleaner() {
    if WORKER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }

    cleanup_orphans_on_startup();

    std::thread::spawn(|| {
        // Wait briefly after boot before first pass so startup/resume stays snappy
        std::thread::sleep(Duration::from_secs(8));
        run_safe_cleanup();

        loop {
            std::thread::sleep(Duration::from_secs(15 * 60));
            run_safe_cleanup();
        }
    });
}

/// Triggers a debounced cleanup pass shortly after playback stops.
pub fn schedule_post_playback_cleanup() {
    let now = SystemTime::now();
    {
        let mut last = LAST_STOP_TRIGGER.lock().unwrap();
        if let Some(prev) = *last {
            if now.duration_since(prev).unwrap_or(Duration::ZERO) < Duration::from_secs(60) {
                return;
            }
        }
        *last = Some(now);
    }

    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(10));
        run_safe_cleanup();
    });
}

/// Runs a non-overlapping, safe cache pruning pass across all ephemeral caches.
pub fn run_safe_cleanup() {
    if CLEANUP_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let paths = store::get_paths();
    let now = SystemTime::now();

    prune_hls_cache(&paths.hls_cache_dir, now, RECENT_GRACE, HLS_MAX_AGE, HLS_HIGH_WATER, HLS_LOW_WATER);
    let active_preview_id = preview_gen::current_video_id();
    prune_previews_cache(
        &paths.previews_cache_dir,
        active_preview_id.as_deref(),
        now,
        RECENT_GRACE,
        PREVIEWS_MAX_AGE,
        PREVIEWS_HIGH_WATER,
        PREVIEWS_LOW_WATER,
    );
    prune_flat_cache(
        &paths.subtitles_cache_dir,
        ".vtt",
        now,
        RECENT_GRACE,
        SUBS_MAX_AGE,
        SUBS_HIGH_WATER,
        SUBS_LOW_WATER,
    );

    CLEANUP_RUNNING.store(false, Ordering::SeqCst);
}

fn cleanup_orphan_temps_in(dir: &Path, suffix: &str, max_temp_age: Duration) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(suffix) {
            continue;
        }
        // Only remove leftover temps on startup or if truly stale
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .unwrap_or(max_temp_age);
        if age >= Duration::from_secs(5) {
            let _ = fs::remove_file(p);
        }
    }
}

struct CacheEntry {
    path: PathBuf,
    aux_path: Option<PathBuf>,
    size: u64,
    mtime: SystemTime,
}

fn entry_age(mtime: SystemTime, now: SystemTime) -> Duration {
    now.duration_since(mtime).unwrap_or(Duration::ZERO)
}

fn prune_hls_cache(
    dir: &Path,
    now: SystemTime,
    grace: Duration,
    max_age: Duration,
    high_water: u64,
    low_water: u64,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    let mut ts_files: Vec<PathBuf> = Vec::new();
    let mut done_files: Vec<PathBuf> = Vec::new();
    let mut existing_ts: HashSet<String> = HashSet::new();

    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.ends_with(".tmp.ts") {
            if let Ok(meta) = entry.metadata() {
                if let Ok(mt) = meta.modified() {
                    if entry_age(mt, now) >= grace {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
            continue;
        }
        if name.ends_with(".ts.done") {
            done_files.push(p);
        } else if name.ends_with(".ts") {
            existing_ts.insert(name);
            ts_files.push(p);
        }
    }

    // Remove orphaned .done markers whose .ts no longer exists
    for done in done_files {
        if let Some(fname) = done.file_name().and_then(|s| s.to_str()) {
            if let Some(ts_name) = fname.strip_suffix(".done") {
                if !existing_ts.contains(ts_name) {
                    let _ = fs::remove_file(done);
                }
            }
        }
    }

    let mut total_bytes: u64 = 0;
    let mut candidates: Vec<CacheEntry> = Vec::new();

    for ts in ts_files {
        let Ok(ts_meta) = fs::metadata(&ts) else {
            continue;
        };
        let ts_len = ts_meta.len();
        let done_path = PathBuf::from(format!("{}.done", ts.to_string_lossy()));
        let done_exists = done_path.exists();

        // Use the newer mtime between .ts and .done so cache hits via .done touch keep it fresh
        let mut mtime = ts_meta.modified().unwrap_or(now);
        let mut entry_size = ts_len;
        if done_exists {
            if let Ok(dm) = fs::metadata(&done_path) {
                entry_size += dm.len();
                if let Ok(d_mt) = dm.modified() {
                    if d_mt > mtime {
                        mtime = d_mt;
                    }
                }
            }
        }

        let age = entry_age(mtime, now);
        if age < grace {
            total_bytes += entry_size;
            continue;
        }

        // Remove expired segments or stale incomplete .ts files immediately
        if !done_exists || age >= max_age {
            let _ = fs::remove_file(&ts);
            if done_exists {
                let _ = fs::remove_file(&done_path);
            }
            continue;
        }

        total_bytes += entry_size;
        candidates.push(CacheEntry {
            path: ts,
            aux_path: Some(done_path),
            size: entry_size,
            mtime,
        });
    }

    evict_oldest_entries(candidates, total_bytes, high_water, low_water);
}

fn prune_previews_cache(
    dir: &Path,
    active_video_id: Option<&str>,
    now: SystemTime,
    grace: Duration,
    max_age: Duration,
    high_water: u64,
    low_water: u64,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    let mut total_bytes: u64 = 0;
    let mut candidates: Vec<CacheEntry> = Vec::new();

    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().to_string();
        let sz = dir_size(&p);

        if active_video_id == Some(dir_name.as_str()) {
            total_bytes += sz;
            continue;
        }

        let manifest = p.join("manifest.json");
        let mtime = fs::metadata(&manifest)
            .and_then(|m| m.modified())
            .or_else(|_| entry.metadata().and_then(|m| m.modified()))
            .unwrap_or(now);

        let age = entry_age(mtime, now);
        if age < grace {
            total_bytes += sz;
            continue;
        }

        if age >= max_age {
            let _ = fs::remove_dir_all(&p);
            continue;
        }

        total_bytes += sz;
        candidates.push(CacheEntry {
            path: p,
            aux_path: None,
            size: sz,
            mtime,
        });
    }

    if total_bytes <= high_water {
        return;
    }

    candidates.sort_by_key(|c| c.mtime);
    for c in candidates {
        if total_bytes <= low_water {
            break;
        }
        if fs::remove_dir_all(&c.path).is_ok() {
            total_bytes = total_bytes.saturating_sub(c.size);
        }
    }
}

fn prune_flat_cache(
    dir: &Path,
    ext_suffix: &str,
    now: SystemTime,
    grace: Duration,
    max_age: Duration,
    high_water: u64,
    low_water: u64,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    let mut total_bytes: u64 = 0;
    let mut candidates: Vec<CacheEntry> = Vec::new();

    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(ext_suffix) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let sz = meta.len();
        let mtime = meta.modified().unwrap_or(now);
        let age = entry_age(mtime, now);

        if age < grace {
            total_bytes += sz;
            continue;
        }
        if age >= max_age {
            let _ = fs::remove_file(&p);
            continue;
        }

        total_bytes += sz;
        candidates.push(CacheEntry {
            path: p,
            aux_path: None,
            size: sz,
            mtime,
        });
    }

    evict_oldest_entries(candidates, total_bytes, high_water, low_water);
}

fn evict_oldest_entries(
    mut candidates: Vec<CacheEntry>,
    mut total_bytes: u64,
    high_water: u64,
    low_water: u64,
) {
    if total_bytes <= high_water {
        return;
    }
    candidates.sort_by_key(|c| c.mtime);
    for c in candidates {
        if total_bytes <= low_water {
            break;
        }
        if fs::remove_file(&c.path).is_ok() {
            if let Some(aux) = c.aux_path {
                let _ = fs::remove_file(aux);
            }
            total_bytes = total_bytes.saturating_sub(c.size);
        }
    }
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut sum = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            sum += dir_size(&p);
        } else if let Ok(meta) = entry.metadata() {
            sum += meta.len();
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "netflixxy_cache_test_{}_{}",
            label,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_sized_file(path: &Path, size: usize, mtime: SystemTime) {
        let f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)
            .unwrap();
        use std::io::Write;
        let mut f = f;
        f.write_all(&vec![b'x'; size]).unwrap();
        f.set_modified(mtime).unwrap();
    }

    #[test]
    fn hls_prune_respects_grace_and_evicts_oldest() {
        let dir = temp_test_dir("hls");
        let now = SystemTime::now();
        let grace = Duration::from_secs(1800);
        let max_age = Duration::from_secs(3 * 24 * 3600);

        let old1 = dir.join("seg1.ts");
        let old1_done = dir.join("seg1.ts.done");
        write_sized_file(&old1, 1000, now - Duration::from_secs(7200));
        write_sized_file(&old1_done, 1, now - Duration::from_secs(7200));

        let old2 = dir.join("seg2.ts");
        let old2_done = dir.join("seg2.ts.done");
        write_sized_file(&old2, 1000, now - Duration::from_secs(3600));
        write_sized_file(&old2_done, 1, now - Duration::from_secs(3600));

        // Recent file (< grace) must survive even if total > high_water
        let fresh = dir.join("seg3.ts");
        let fresh_done = dir.join("seg3.ts.done");
        write_sized_file(&fresh, 1000, now - Duration::from_secs(60));
        write_sized_file(&fresh_done, 1, now - Duration::from_secs(60));

        // Orphaned done file
        let orphan_done = dir.join("missing.ts.done");
        write_sized_file(&orphan_done, 1, now - Duration::from_secs(10));

        prune_hls_cache(&dir, now, grace, max_age, 1500, 1100);

        assert!(!old1.exists(), "oldest segment should be evicted");
        assert!(!old1_done.exists(), "oldest done marker should be evicted");
        assert!(!old2.exists(), "second oldest segment should be evicted to reach low_water");
        assert!(fresh.exists(), "recent segment within grace window must not be deleted");
        assert!(fresh_done.exists(), "recent done marker must remain");
        assert!(!orphan_done.exists(), "orphaned .done should be removed");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn previews_prune_skips_active_and_recent_dirs() {
        let dir = temp_test_dir("previews");
        let now = SystemTime::now();
        let grace = Duration::from_secs(1800);
        let max_age = Duration::from_secs(30 * 24 * 3600);

        let active = dir.join("vid_active");
        let old_dir = dir.join("vid_old");
        let recent_dir = dir.join("vid_recent");
        fs::create_dir_all(&active).unwrap();
        fs::create_dir_all(&old_dir).unwrap();
        fs::create_dir_all(&recent_dir).unwrap();

        write_sized_file(&active.join("00001.jpg"), 1000, now - Duration::from_secs(7200));
        write_sized_file(&active.join("manifest.json"), 10, now - Duration::from_secs(7200));

        write_sized_file(&old_dir.join("00001.jpg"), 1000, now - Duration::from_secs(7200));
        write_sized_file(&old_dir.join("manifest.json"), 10, now - Duration::from_secs(7200));

        write_sized_file(&recent_dir.join("00001.jpg"), 1000, now - Duration::from_secs(120));
        write_sized_file(&recent_dir.join("manifest.json"), 10, now - Duration::from_secs(120));

        prune_previews_cache(&dir, Some("vid_active"), now, grace, max_age, 1500, 1200);

        assert!(active.exists(), "actively generating preview dir must be protected");
        assert!(recent_dir.exists(), "recently accessed preview dir must be protected");
        assert!(!old_dir.exists(), "old idle preview dir should be evicted");

        let _ = fs::remove_dir_all(&dir);
    }
}


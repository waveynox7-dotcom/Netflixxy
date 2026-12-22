use crate::ffmpeg::{get_ffmpeg_path, get_ffprobe_path, low_priority_hidden_command};
use crate::store;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;
use tokio::sync::Semaphore;

static IS_PAUSED: AtomicBool = AtomicBool::new(false);
static THUMB_SEMAPHORE: OnceLock<Semaphore> = OnceLock::new();

fn thumb_semaphore() -> &'static Semaphore {
    // Limit concurrent thumbnail ffmpeg/ffprobe workers to 2 so older 4-core CPUs stay responsive.
    THUMB_SEMAPHORE.get_or_init(|| Semaphore::new(2))
}

pub fn pause_thumbnails() {
    IS_PAUSED.store(true, Ordering::SeqCst);
}

pub fn resume_thumbnails() {
    IS_PAUSED.store(false, Ordering::SeqCst);
}

pub fn get_video_folder_hash(file_path: &str, size_bytes: u64, mtime: f64) -> String {
    let mut size = size_bytes;
    let mut mod_time = mtime;

    if (size == 0 || mod_time == 0.0) && Path::new(file_path).exists() {
        if let Ok(meta) = fs::metadata(file_path) {
            if size == 0 {
                size = meta.len();
            }
            if mod_time == 0.0 {
                if let Ok(t) = meta.modified() {
                    if let Ok(dur) = t.duration_since(UNIX_EPOCH) {
                        mod_time = dur.as_secs_f64() * 1000.0;
                    }
                }
            }
        }
    }

    let abs = fs::canonicalize(file_path)
        .unwrap_or_else(|_| PathBuf::from(file_path))
        .to_string_lossy()
        .replace("\\\\?\\", "")
        .to_lowercase();
    let input = format!("{}_{}_{}", abs, size, mod_time as u64);
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let hex_str = hex::encode(hasher.finalize());
    hex_str.chars().take(32).collect()
}

pub fn get_video_duration_sync(file_path: &str) -> f64 {
    let out = low_priority_hidden_command(&get_ffprobe_path())
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            file_path,
        ])
        .output();
    if let Ok(o) = out {
        if o.status.success() {
            let s = String::from_utf8_lossy(&o.stdout);
            if let Ok(d) = s.trim().parse::<f64>() {
                if d > 0.0 {
                    return d;
                }
            }
        }
    }
    300.0
}

fn resolve_thumb_out_path(file_path: &str, size_bytes: u64, mtime: f64) -> PathBuf {
    let settings = store::get_settings();
    let output_dir = if settings.thumbnail_cache_dir.is_empty() {
        store::get_paths().thumbnails_dir.clone()
    } else {
        PathBuf::from(&settings.thumbnail_cache_dir)
    };
    let _ = fs::create_dir_all(&output_dir);

    let folder_hash = get_video_folder_hash(file_path, size_bytes, mtime);
    let video_folder = output_dir.join(folder_hash);
    let _ = fs::create_dir_all(&video_folder);
    video_folder.join("thumb.jpg")
}

pub fn get_cached_thumbnail_sync(file_path: &str, size_bytes: u64, mtime: f64) -> Option<String> {
    let out_path = resolve_thumb_out_path(file_path, size_bytes, mtime);
    if let Ok(meta) = fs::metadata(&out_path) {
        if meta.len() > 1000 {
            return Some(out_path.to_string_lossy().to_string());
        }
    }
    None
}

pub async fn generate_thumbnail(
    file_path: &str,
    size_bytes: u64,
    mtime: f64,
) -> Option<String> {
    // Fast path: return cached thumbnail immediately without waiting on ffmpeg permits.
    let fp_cached = file_path.to_string();
    if let Ok(Some(hit)) =
        tokio::task::spawn_blocking(move || get_cached_thumbnail_sync(&fp_cached, size_bytes, mtime))
            .await
    {
        return Some(hit);
    }

    if IS_PAUSED.load(Ordering::SeqCst) {
        return None;
    }

    let _permit = thumb_semaphore().acquire().await.ok()?;
    let fp = file_path.to_string();
    tokio::task::spawn_blocking(move || generate_thumbnail_sync(&fp, size_bytes, mtime))
        .await
        .ok()
        .flatten()
}

fn generate_thumbnail_sync(file_path: &str, size_bytes: u64, mtime: f64) -> Option<String> {
    let out_path = resolve_thumb_out_path(file_path, size_bytes, mtime);

    if let Ok(meta) = fs::metadata(&out_path) {
        if meta.len() > 1000 {
            return Some(out_path.to_string_lossy().to_string());
        }
    }

    if IS_PAUSED.load(Ordering::SeqCst) {
        return None;
    }

    let duration = get_video_duration_sync(file_path);
    let target_sec = ((duration * 0.10).floor() as u64).max(5);
    let out_str = out_path.to_string_lossy().to_string();

    for ss in [target_sec.to_string(), "5".to_string()] {
        let status = low_priority_hidden_command(&get_ffmpeg_path())
            .args([
                "-ss",
                &ss,
                "-threads",
                "2",
                "-i",
                file_path,
                "-vframes",
                "1",
                "-q:v",
                "3",
                "-vf",
                "scale=640:-1",
                &out_str,
                "-y",
            ])
            .status();

        if let Ok(st) = status {
            if st.success() && out_path.exists() {
                return Some(out_str);
            }
        }
    }

    None
}

pub fn clean_old_thumbnail_cache() {
    let settings = store::get_settings();
    let dir = if settings.thumbnail_cache_dir.is_empty() {
        store::get_paths().thumbnails_dir.clone()
    } else {
        PathBuf::from(&settings.thumbnail_cache_dir)
    };
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if name.ends_with(".jpg") || name.ends_with(".png") {
                    let _ = fs::remove_file(p);
                }
            }
        }
    }
}

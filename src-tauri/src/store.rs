use crate::models::{
    LibraryData, ProgressEntry, ProgressSaveInput, ScanReport, Settings, SubtitleState, WatchedShow,
};
use once_cell::sync::Lazy;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct StorePaths {
    pub app_data_dir: PathBuf,
    pub thumbnails_dir: PathBuf,
    pub settings_file: PathBuf,
    pub library_file: PathBuf,
    pub progress_file: PathBuf,
    pub watched_file: PathBuf,
    pub subtitle_prefs_file: PathBuf,
    pub subtitles_cache_dir: PathBuf,
    pub hls_cache_dir: PathBuf,
    pub previews_cache_dir: PathBuf,
    pub posters_dir: PathBuf,
    pub backdrops_dir: PathBuf,
    pub episodes_dir: PathBuf,
}

static PATHS: Lazy<StorePaths> = Lazy::new(|| {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("C:\\Users\\Default\\AppData\\Roaming"));
    let app_data_dir = base.join("NetFlixxy");
    let thumbnails_dir = app_data_dir.join("thumbnails");
    let subtitles_cache_dir = app_data_dir.join("subtitles");
    let hls_cache_dir = app_data_dir.join("hls_cache");
    let previews_cache_dir = app_data_dir.join("previews");
    let posters_dir = app_data_dir.join("posters");
    let backdrops_dir = app_data_dir.join("backdrops");
    let episodes_dir = app_data_dir.join("episodes");

    for dir in [
        &app_data_dir,
        &thumbnails_dir,
        &subtitles_cache_dir,
        &hls_cache_dir,
        &previews_cache_dir,
        &posters_dir,
        &backdrops_dir,
        &episodes_dir,
    ] {
        let _ = fs::create_dir_all(dir);
    }

    StorePaths {
        settings_file: app_data_dir.join("settings.json"),
        library_file: app_data_dir.join("library.json"),
        progress_file: app_data_dir.join("progress.json"),
        watched_file: app_data_dir.join("watched.json"),
        subtitle_prefs_file: app_data_dir.join("subtitle-prefs.json"),
        app_data_dir,
        thumbnails_dir,
        subtitles_cache_dir,
        hls_cache_dir,
        previews_cache_dir,
        posters_dir,
        backdrops_dir,
        episodes_dir,
    }
});

static PROGRESS_CACHE: Lazy<Arc<Mutex<Option<HashMap<String, ProgressEntry>>>>> =
    Lazy::new(|| Arc::new(Mutex::new(None)));
static FLUSH_SCHEDULED: Lazy<Arc<Mutex<bool>>> = Lazy::new(|| Arc::new(Mutex::new(false)));
static IO_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

pub fn get_paths() -> &'static StorePaths {
    &PATHS
}

pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn read_json_safe<T: DeserializeOwned>(path: &Path, fallback: T) -> T {
    if !path.exists() {
        return fallback;
    }
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str::<T>(&raw).unwrap_or(fallback),
        Err(_) => fallback,
    }
}

fn atomic_write_json<T: Serialize>(path: &Path, data: &T) {
    let _guard = IO_LOCK.lock().ok();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("json.tmp.{}", now_millis()));
    if let Ok(serialized) = serde_json::to_string_pretty(data) {
        if fs::write(&tmp, &serialized).is_ok() {
            if fs::rename(&tmp, path).is_err() {
                let _ = fs::copy(&tmp, path);
                let _ = fs::remove_file(&tmp);
            }
        }
    }
}

pub fn get_settings() -> Settings {
    let mut settings: Settings = if PATHS.settings_file.exists() {
        let defaults_val = serde_json::to_value(Settings::default()).unwrap_or(Value::Null);
        let file_val: Value = read_json_safe(&PATHS.settings_file, Value::Object(Default::default()));
        let merged = merge_json_objects(defaults_val, file_val);
        serde_json::from_value(merged).unwrap_or_default()
    } else {
        Settings::default()
    };

    if settings.discord_client_id.trim().is_empty()
        || settings.discord_client_id == "1392902149163319398"
    {
        settings.discord_client_id = "868487355114323968".to_string();
    }
    settings
}

fn merge_json_objects(base: Value, patch: Value) -> Value {
    match (base, patch) {
        (Value::Object(mut b), Value::Object(p)) => {
            for (k, v) in p {
                b.insert(k, v);
            }
            Value::Object(b)
        }
        (_, p) => p,
    }
}

pub fn save_settings_patch(patch: Value) -> Settings {
    let current = serde_json::to_value(get_settings()).unwrap_or(Value::Object(Default::default()));
    let merged_val = merge_json_objects(current, patch);
    let mut merged: Settings = serde_json::from_value(merged_val).unwrap_or_default();
    if merged.discord_client_id.trim().is_empty()
        || merged.discord_client_id == "1392902149163319398"
    {
        merged.discord_client_id = "868487355114323968".to_string();
    }
    atomic_write_json(&PATHS.settings_file, &merged);
    merged
}

pub fn get_library() -> LibraryData {
    read_json_safe(&PATHS.library_file, LibraryData::default())
}

pub fn save_library(lib: &LibraryData) {
    atomic_write_json(&PATHS.library_file, lib);
}

pub fn get_scan_report() -> ScanReport {
    get_library().scan_report
}

pub fn get_all_progress() -> HashMap<String, ProgressEntry> {
    let mut guard = PROGRESS_CACHE.lock().unwrap();
    if guard.is_none() {
        let loaded: HashMap<String, ProgressEntry> =
            read_json_safe(&PATHS.progress_file, HashMap::new());
        *guard = Some(loaded);
    }
    guard.as_ref().cloned().unwrap_or_default()
}

fn find_matching_progress_key<'a>(
    map: &'a HashMap<String, ProgressEntry>,
    file_path: &str,
) -> Option<&'a str> {
    if map.contains_key(file_path) {
        return map.get_key_value(file_path).map(|(k, _)| k.as_str());
    }
    let norm = file_path.trim().replace('/', "\\").to_lowercase();
    map.keys()
        .find(|k| k.trim().replace('/', "\\").to_lowercase() == norm)
        .map(|k| k.as_str())
}

pub fn get_progress(file_path: &str) -> Option<ProgressEntry> {
    let all = get_all_progress();
    find_matching_progress_key(&all, file_path)
        .and_then(|k| all.get(k).cloned())
}

pub fn flush_progress_now() {
    let snapshot = {
        let guard = PROGRESS_CACHE.lock().unwrap();
        guard.clone()
    };
    if let Some(map) = snapshot {
        atomic_write_json(&PATHS.progress_file, &map);
    }
    if let Ok(mut f) = FLUSH_SCHEDULED.lock() {
        *f = false;
    }
}

pub fn save_progress(file_path: &str, data: ProgressSaveInput) -> ProgressEntry {
    let updated_entry = {
        let mut guard = PROGRESS_CACHE.lock().unwrap();
        if guard.is_none() {
            let loaded: HashMap<String, ProgressEntry> =
                read_json_safe(&PATHS.progress_file, HashMap::new());
            *guard = Some(loaded);
        }
        let map = guard.as_mut().unwrap();
        let target_key = find_matching_progress_key(map, file_path)
            .map(|k| k.to_string())
            .unwrap_or_else(|| file_path.to_string());
        let existing = map.get(&target_key).cloned().unwrap_or_default();

        let duration = data.duration.unwrap_or(existing.duration);
        let current_time = data.current_time.unwrap_or(existing.current_time);
        let percentage = if duration > 0.0 {
            ((current_time / duration) * 100.0).round() as i64
        } else {
            0
        };
        let is_near_end = (duration > 0.0 && current_time / duration >= 0.88)
            || (duration > 300.0 && (duration - current_time) <= 180.0);
        let completed = percentage >= 88 || is_near_end || data.completed.unwrap_or(false);
        let sub_delay = data.sub_delay.unwrap_or(existing.sub_delay);

        let entry = ProgressEntry {
            file_path: target_key.clone(),
            current_time,
            duration,
            percentage,
            completed,
            sub_delay,
            updated_at: now_millis(),
        };
        map.insert(target_key, entry.clone());
        entry
    };

    if updated_entry.completed || data.immediate_flush.unwrap_or(false) {
        flush_progress_now();
    } else {
        let mut sched = FLUSH_SCHEDULED.lock().unwrap();
        if !*sched {
            *sched = true;
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_secs(2));
                flush_progress_now();
            });
        }
    }

    updated_entry
}

pub fn get_watched_shows() -> Vec<WatchedShow> {
    let mut list: Vec<WatchedShow> = read_json_safe(&PATHS.watched_file, Vec::new());
    list.sort_by_key(|item| {
        item.position
            .unwrap_or_else(|| item.completed_at.unwrap_or(0))
    });
    list
}

pub fn save_watched_show(show_data: Value) -> Option<WatchedShow> {
    let obj = show_data.as_object()?;
    let id = obj.get("id")?.as_str()?.to_string();
    if id.is_empty() {
        return None;
    }

    let mut list = get_watched_shows();
    let incoming_title_lower = obj
        .get("title")
        .and_then(|v| v.as_str())
        .map(|s| s.to_lowercase());

    let existing_idx = list.iter().position(|item| {
        item.id == id
            || incoming_title_lower
                .as_ref()
                .map(|t| item.title.to_lowercase() == *t)
                .unwrap_or(false)
    });

    if let Some(idx) = existing_idx {
        let existing = list[idx].clone();
        let existing_val = serde_json::to_value(&existing).unwrap_or(Value::Null);
        let merged_val = merge_json_objects(existing_val, show_data.clone());
        let mut updated: WatchedShow = serde_json::from_value(merged_val).unwrap_or(existing.clone());
        // Preserve locked identity, completedAt, position
        updated.id = existing.id;
        updated.completed_at = existing.completed_at;
        updated.position = Some(existing.position.unwrap_or(idx as i64));
        if obj.get("rating").is_none() {
            updated.rating = existing.rating;
        }
        list[idx] = updated.clone();
        atomic_write_json(&PATHS.watched_file, &list);
        Some(updated)
    } else {
        let max_pos = list
            .iter()
            .filter_map(|i| i.position)
            .max()
            .unwrap_or(-1);
        let mut entry: WatchedShow = serde_json::from_value(show_data).ok()?;
        if entry.show_type.is_none() {
            entry.show_type = Some(if entry.total_seasons.is_some() {
                "series".to_string()
            } else {
                "movie".to_string()
            });
        }
        if entry.title.is_empty() {
            entry.title = "Untitled".to_string();
        }
        if entry.backdrop.is_none() {
            entry.backdrop = entry.banner.clone();
        }
        if entry.banner.is_none() {
            entry.banner = entry.backdrop.clone();
        }
        if entry.total_episodes.is_none() {
            entry.total_episodes = Some(1);
        }
        entry.completed_at = Some(now_millis());
        entry.position = Some(max_pos + 1);
        list.push(entry.clone());
        atomic_write_json(&PATHS.watched_file, &list);
        Some(entry)
    }
}

pub fn set_watched_rating(id: &str, rating: Value) -> Option<WatchedShow> {
    let mut list = get_watched_shows();
    let mut updated = None;
    for item in &mut list {
        if item.id == id {
            item.rating = Some(rating.clone());
            updated = Some(item.clone());
            break;
        }
    }
    if updated.is_some() {
        atomic_write_json(&PATHS.watched_file, &list);
    }
    updated
}

pub fn remove_watched_show(id: &str) -> Vec<WatchedShow> {
    let mut list = get_watched_shows();
    list.retain(|item| item.id != id);
    atomic_write_json(&PATHS.watched_file, &list);
    list
}

fn get_subtitle_state() -> SubtitleState {
    read_json_safe(&PATHS.subtitle_prefs_file, SubtitleState::default())
}

pub fn get_subtitle_pref(media_key: &str) -> Option<Value> {
    if media_key.is_empty() {
        return None;
    }
    get_subtitle_state().media_prefs.get(media_key).cloned()
}

pub fn save_subtitle_pref(media_key: &str, pref: Value) -> Option<Value> {
    if media_key.is_empty() || !pref.is_object() {
        return None;
    }
    let mut state = get_subtitle_state();
    let mut obj = pref.as_object().cloned().unwrap_or_default();
    obj.insert("updatedAt".to_string(), Value::from(now_millis()));
    let val = Value::Object(obj);
    state.media_prefs.insert(media_key.to_string(), val.clone());
    atomic_write_json(&PATHS.subtitle_prefs_file, &state);
    Some(val)
}

pub fn get_custom_subtitles(file_path: &str) -> Vec<String> {
    if file_path.is_empty() {
        return Vec::new();
    }
    get_subtitle_state()
        .custom_files
        .get(file_path)
        .cloned()
        .unwrap_or_default()
}

pub fn save_custom_subtitles(file_path: &str, paths: Vec<String>) -> Vec<String> {
    if file_path.is_empty() {
        return Vec::new();
    }
    let mut state = get_subtitle_state();
    let clean: Vec<String> = paths
        .into_iter()
        .filter(|p| !p.trim().is_empty())
        .collect();
    if clean.is_empty() {
        state.custom_files.remove(file_path);
    } else {
        state.custom_files.insert(file_path.to_string(), clean.clone());
    }
    atomic_write_json(&PATHS.subtitle_prefs_file, &state);
    clean
}

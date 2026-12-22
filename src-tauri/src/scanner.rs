use crate::metadata::{
    clean_wrong_metadata_cache, fetch_online_metadata, fetch_series_episodes,
};
use crate::models::{
    EpisodeItem, ExternalSubtitle, LibraryData, MovieItem, ParsedScanFile, ScanProgressEvent,
    ScanReport, SeriesItem, Settings, SkippedScanFile,
};
use crate::parser::parse_filename;
use crate::store::now_millis;
use crate::thumbnails::clean_old_thumbnail_cache;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use md5::{Digest as Md5Digest, Md5};
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "avi", "webm", "mov", "m4v"];
const SUB_EXTS: &[&str] = &["srt", "vtt", "ass", "ssa"];
const POSTER_NAMES: &[&str] = &[
    "poster.jpg",
    "poster.png",
    "folder.jpg",
    "folder.png",
    "cover.jpg",
    "cover.png",
];
const BACKDROP_NAMES: &[&str] = &["backdrop.jpg", "backdrop.png", "fanart.jpg", "fanart.png"];

static RE_EP_CODE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(?:s\d+)?e(\d+)|(\d+)x(\d+)").unwrap());
static RE_BRACKETS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\[.*?\]|\(.*?\)").unwrap());
static RE_YEAR: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b(19\d{2}|20\d{2})\b").unwrap());
static RE_LEAD_BRACKET: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\[[^\]]+\]\s*").unwrap());

pub fn is_subtitle_match(video_path: &str, file_name: &str) -> bool {
    let vp = Path::new(video_path);
    let sp = Path::new(file_name);
    let ext = sp
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    if !SUB_EXTS.contains(&ext.as_str()) {
        return false;
    }

    let video_base = vp.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let sub_base = sp.file_stem().and_then(|s| s.to_str()).unwrap_or("");

    if video_base.eq_ignore_ascii_case(sub_base) {
        return true;
    }

    let escaped = regex::escape(video_base);
    let pat = format!(
        r"(?i)^{}[._-]([a-zA-Z]{{2,4}}(?:[._-][a-zA-Z0-9]+)?)$",
        escaped
    );
    let Ok(re) = Regex::new(&pat) else {
        return false;
    };
    if !re.is_match(sub_base) {
        return false;
    }

    let v_ep = first_ep_num(video_base);
    let s_ep = first_ep_num(sub_base);
    if let (Some(v), Some(s)) = (v_ep, s_ep) {
        if v != s {
            return false;
        }
    }

    true
}

fn first_ep_num(s: &str) -> Option<i32> {
    RE_EP_CODE.captures(s).and_then(|c| {
        c.get(1)
            .or_else(|| c.get(3))
            .and_then(|m| m.as_str().parse::<i32>().ok())
    })
}

fn find_subtitles(video_path: &str) -> Vec<ExternalSubtitle> {
    let vp = Path::new(video_path);
    let Some(dir) = vp.parent() else {
        return Vec::new();
    };
    let video_base = vp.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let mut subs = Vec::new();

    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if is_subtitle_match(video_path, &fname) {
                let p = entry.path();
                let ext = p
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_lowercase())
                    .unwrap_or_default();
                let sub_base = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                let trimmed = if sub_base.len() >= video_base.len() {
                    sub_base[video_base.len()..]
                        .trim_start_matches(['.', '_', '-'])
                        .trim()
                } else {
                    ""
                };
                let label = if trimmed.is_empty() {
                    "Default".to_string()
                } else {
                    trimmed.to_string()
                };
                subs.push(ExternalSubtitle {
                    path: p.to_string_lossy().to_string(),
                    label,
                    ext,
                });
            }
        }
    }
    subs
}

fn norm_abs(p: &Path) -> String {
    fs::canonicalize(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .replace("\\\\?\\", "")
        .to_lowercase()
}

fn find_safe_local_movie_image(
    video_path: &str,
    movie_root_dir: &str,
    names: &[&str],
) -> Option<String> {
    let vp = Path::new(video_path);
    if !vp.exists() {
        return None;
    }
    let folder = vp.parent()?;
    let root_norm = norm_abs(Path::new(movie_root_dir));
    let folder_norm = norm_abs(folder);
    let base = vp.file_stem().and_then(|s| s.to_str()).unwrap_or("");

    if folder_norm == root_norm {
        for ext in [".jpg", ".png", ".jpeg", ".webp"] {
            for suffix in ["", "-poster", "-cover"] {
                let cand = folder.join(format!("{}{}{}", base, suffix, ext));
                if cand.exists() {
                    return Some(cand.to_string_lossy().to_string());
                }
            }
        }
        return None;
    }

    for ext in [".jpg", ".png", ".jpeg", ".webp"] {
        let cand = folder.join(format!("{}{}", base, ext));
        if cand.exists() {
            return Some(cand.to_string_lossy().to_string());
        }
    }
    for name in names {
        let cand = folder.join(name);
        if cand.exists() {
            return Some(cand.to_string_lossy().to_string());
        }
    }
    None
}

fn find_safe_local_series_image(
    video_path: &str,
    show_root_folder: &str,
    series_root_dir: &str,
    names: &[&str],
) -> Option<String> {
    let root_norm = norm_abs(Path::new(series_root_dir));
    let show_norm = norm_abs(Path::new(show_root_folder));
    if show_norm == root_norm {
        return None;
    }
    let show_path = Path::new(show_root_folder);
    if show_path.exists() {
        for name in names {
            let cand = show_path.join(name);
            if cand.exists() {
                return Some(cand.to_string_lossy().to_string());
            }
        }
    }
    if let Some(vf) = Path::new(video_path).parent() {
        let vf_norm = norm_abs(vf);
        if vf_norm != show_norm && vf_norm != root_norm && vf.exists() {
            for name in names {
                let cand = vf.join(name);
                if cand.exists() {
                    return Some(cand.to_string_lossy().to_string());
                }
            }
        }
    }
    None
}

fn walk_videos<F>(dir: &str, mut on_found: F) -> Vec<String>
where
    F: FnMut(usize, &str),
{
    let mut results = Vec::new();
    let root = Path::new(dir);
    if !root.exists() {
        return results;
    }
    for entry in WalkDir::new(root).follow_links(false).into_iter().flatten() {
        if entry.file_type().is_file() {
            let p = entry.path();
            let ext = p
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            if VIDEO_EXTS.contains(&ext.as_str()) {
                let s = p.to_string_lossy().to_string();
                results.push(s.clone());
                on_found(results.len(), &s);
            }
        }
    }
    results
}

fn md5_16(input: &str) -> String {
    let mut h = Md5::new();
    h.update(input.as_bytes());
    hex::encode(h.finalize()).chars().take(16).collect()
}

fn clean_show_dir_title(seg: &str) -> String {
    let s1 = RE_LEAD_BRACKET.replace(seg, "");
    let s2 = RE_BRACKETS.replace_all(&s1, " ");
    let s3 = RE_YEAR.replace_all(&s2, " ");
    s3.replace(['.', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn stat_size_mtime(video_path: &str) -> Result<(u64, f64), String> {
    let meta = fs::metadata(video_path).map_err(|e| e.to_string())?;
    let size = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0);
    Ok((size, mtime))
}

fn path_key(p: &str) -> String {
    p.trim().replace('/', "\\").to_lowercase()
}

fn calc_percent(done: usize, total: usize) -> u8 {
    if total == 0 {
        return 100;
    }
    (8 + ((done * 67) / total)).min(75) as u8
}

pub async fn scan_library<F>(
    settings: &Settings,
    shows_only: bool,
    existing_library: Option<&LibraryData>,
    mut on_progress: F,
) -> LibraryData
where
    F: FnMut(ScanProgressEvent),
{
    clean_wrong_metadata_cache();
    clean_old_thumbnail_cache();

    let mut movies: Vec<MovieItem> = Vec::new();
    let mut series_map: BTreeMap<String, SeriesItem> = BTreeMap::new();
    let mut anime_map: BTreeMap<String, SeriesItem> = BTreeMap::new();
    let mut scan_report = ScanReport {
        parsed_files: Vec::new(),
        skipped_files: Vec::new(),
        total_videos: 0,
        total_skipped: 0,
        generated_at: Some(chrono::Utc::now().to_rfc3339()),
    };
    let mut total_processed = 0usize;

    // Pre-index existing shows & episodes when doing incremental "Scan for new shows"
    let mut existing_ep_lookup: HashMap<String, (SeriesItem, EpisodeItem)> = HashMap::new();
    let mut existing_show_by_title: HashMap<String, SeriesItem> = HashMap::new();
    if shows_only {
        if let Some(ex) = existing_library {
            for show in ex.series.iter().chain(ex.anime.iter()) {
                let show_key = format!(
                    "{}::{}",
                    show.category.as_deref().unwrap_or("series"),
                    show.title.to_lowercase()
                );
                existing_show_by_title.insert(show_key, show.clone());
                for eps in show.seasons.values() {
                    for ep in eps {
                        existing_ep_lookup.insert(path_key(&ep.file_path), (show.clone(), ep.clone()));
                    }
                }
            }
        }
    }

    // Phase 0: Fast filesystem discovery so we know exact totals for smooth % progress
    let mut movie_tasks: Vec<(String, String)> = Vec::new();
    if shows_only {
        if let Some(ex) = existing_library {
            movies.extend(ex.movies.clone());
            for f in &ex.scan_report.parsed_files {
                if f.category == "movie" {
                    scan_report.parsed_files.push(f.clone());
                }
            }
        }
    } else {
        for movie_dir in &settings.movie_dirs {
            let files = walk_videos(movie_dir, |count, cur| {
                on_progress(ScanProgressEvent {
                    phase: "discovering".to_string(),
                    current_file: cur.to_string(),
                    count: Some(count),
                    total: None,
                    percent: Some(3),
                });
            });
            for vp in files {
                movie_tasks.push((movie_dir.clone(), vp));
            }
        }
    }

    let mut show_tasks: Vec<(String, String, bool)> = Vec::new();
    for (dirs, is_anime) in [
        (&settings.series_dirs, false),
        (&settings.anime_dirs, true),
    ] {
        for root_dir in dirs {
            let files = walk_videos(root_dir, |count, cur| {
                on_progress(ScanProgressEvent {
                    phase: "discovering".to_string(),
                    current_file: cur.to_string(),
                    count: Some(count),
                    total: None,
                    percent: Some(5),
                });
            });
            for vp in files {
                show_tasks.push((root_dir.clone(), vp, is_anime));
            }
        }
    }

    // Separate unchanged existing episodes from genuinely new/modified ones during "Scan for new shows"
    let mut pending_show_tasks: Vec<(String, String, bool)> = Vec::new();
    let mut dirty_series_titles: HashSet<String> = HashSet::new();
    let mut dirty_anime_titles: HashSet<String> = HashSet::new();

    if shows_only {
        for (root_dir, video_path, is_anime) in show_tasks {
            let pk = path_key(&video_path);
            if let Some((ex_show, ex_ep)) = existing_ep_lookup.get(&pk) {
                if let Ok((size_bytes, _mtime)) = stat_size_mtime(&video_path) {
                    if size_bytes > 0 && size_bytes == ex_ep.size_bytes {
                        total_processed += 1;
                        let target_map = if is_anime {
                            &mut anime_map
                        } else {
                            &mut series_map
                        };
                        let cat = if is_anime { "anime" } else { "series" };
                        let entry = target_map
                            .entry(ex_show.title.clone())
                            .or_insert_with(|| {
                                let mut cloned = ex_show.clone();
                                cloned.seasons = HashMap::new();
                                cloned
                            });
                        let s_key = ex_ep.season.to_string();
                        entry.seasons.entry(s_key).or_default().push(ex_ep.clone());
                        scan_report.parsed_files.push(ParsedScanFile {
                            file_path: ex_ep.file_path.clone(),
                            title: ex_show.title.clone(),
                            season: Some(ex_ep.season),
                            episode: Some(ex_ep.episode),
                            category: cat.to_string(),
                            resolution: ex_ep.resolution.clone(),
                            poster: ex_show.poster.clone(),
                            poster_source: ex_show
                                .poster_source
                                .clone()
                                .unwrap_or_else(|| "None".to_string()),
                            metadata_source: ex_show
                                .metadata_source
                                .clone()
                                .unwrap_or_else(|| "Local file".to_string()),
                        });
                        continue;
                    }
                }
            }
            pending_show_tasks.push((root_dir, video_path, is_anime));
        }
    } else {
        pending_show_tasks = show_tasks;
    }

    let work_total = movie_tasks.len() + pending_show_tasks.len();
    if shows_only && work_total == 0 {
        for eps in series_map.values_mut().flat_map(|s| s.seasons.values_mut()) {
            eps.sort_by_key(|e| e.episode);
        }
        for eps in anime_map.values_mut().flat_map(|s| s.seasons.values_mut()) {
            eps.sort_by_key(|e| e.episode);
        }
        on_progress(ScanProgressEvent {
            phase: "complete".to_string(),
            current_file: "No new shows found — library is already up to date!".to_string(),
            count: Some(0),
            total: Some(0),
            percent: Some(100),
        });
        scan_report.total_videos = scan_report.parsed_files.len();
        scan_report.total_skipped = scan_report.skipped_files.len();
        return LibraryData {
            movies,
            series: series_map.into_values().collect(),
            anime: anime_map.into_values().collect(),
            scan_report,
            total_files: total_processed,
            scanned_at: Some(chrono::Utc::now().to_rfc3339()),
        };
    }

    let mut work_done = 0usize;
    let est_total = work_total.max(1);

    // 1. Movies
    for (movie_dir, video_path) in movie_tasks {
        total_processed += 1;
        work_done += 1;
        let (size_bytes, mtime) = match stat_size_mtime(&video_path) {
            Ok(v) => v,
            Err(err) => {
                scan_report.skipped_files.push(SkippedScanFile {
                    file_path: video_path,
                    reason: format!("File unreadable: {}", err),
                });
                continue;
            }
        };
        if size_bytes == 0 {
            scan_report.skipped_files.push(SkippedScanFile {
                file_path: video_path,
                reason: "Zero-byte file (empty or corrupt)".to_string(),
            });
            continue;
        }

        let parsed = parse_filename(&video_path);
        if parsed.title.trim().is_empty() {
            scan_report.skipped_files.push(SkippedScanFile {
                file_path: video_path,
                reason: "Could not extract valid title from filename".to_string(),
            });
            continue;
        }

        let folder_path = Path::new(&video_path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut poster = find_safe_local_movie_image(&video_path, &movie_dir, POSTER_NAMES);
        let mut backdrop =
            find_safe_local_movie_image(&video_path, &movie_dir, BACKDROP_NAMES);
        let mut poster_source = poster
            .as_ref()
            .and_then(|p| Path::new(p).file_name().map(|n| format!("Local ({})", n.to_string_lossy())))
            .unwrap_or_else(|| "None".to_string());
        let mut metadata_source = "Local file".to_string();
        let mut overview = String::new();
        let subtitles = find_subtitles(&video_path);

        on_progress(ScanProgressEvent {
            phase: "fetching_details".to_string(),
            current_file: parsed.title.clone(),
            count: Some(work_done),
            total: Some(est_total),
            percent: Some(calc_percent(work_done, est_total)),
        });
        if let Some(online) =
            fetch_online_metadata(&parsed.title, "movie", parsed.year).await
        {
            metadata_source = online.source.clone();
            if poster.is_none() {
                if let Some(op) = online.poster {
                    poster = Some(op);
                    poster_source = online.source;
                }
            }
            if backdrop.is_none() {
                backdrop = online.backdrop;
            }
            if !online.overview.is_empty() {
                overview = online.overview;
            }
        }

        scan_report.parsed_files.push(ParsedScanFile {
            file_path: video_path.clone(),
            title: parsed.title.clone(),
            season: None,
            episode: None,
            category: "movie".to_string(),
            resolution: parsed.resolution.clone(),
            poster: poster.clone(),
            poster_source: poster_source.clone(),
            metadata_source: metadata_source.clone(),
        });

        movies.push(MovieItem {
            id: format!("movie_{}", md5_16(&video_path)),
            item_type: "movie".to_string(),
            title: parsed.title,
            year: parsed.year,
            resolution: parsed.resolution,
            file_path: video_path,
            folder_path,
            poster,
            poster_source: Some(poster_source),
            metadata_source: Some(metadata_source),
            backdrop,
            overview,
            subtitles,
            size_bytes,
            mtime,
            added_at: now_millis(),
        });
    }

    // 2. New or Rescanned Series & Anime
    for (root_dir, video_path, is_anime) in pending_show_tasks {
        total_processed += 1;
        work_done += 1;
        let phase_name = if is_anime {
            "scanning_anime"
        } else {
            "scanning_series"
        };
        let target_map = if is_anime {
            &mut anime_map
        } else {
            &mut series_map
        };
        let cat = if is_anime { "anime" } else { "series" };

        let (size_bytes, mtime) = match stat_size_mtime(&video_path) {
            Ok(v) => v,
            Err(err) => {
                scan_report.skipped_files.push(SkippedScanFile {
                    file_path: video_path,
                    reason: format!("File unreadable: {}", err),
                });
                continue;
            }
        };
        if size_bytes == 0 {
            scan_report.skipped_files.push(SkippedScanFile {
                file_path: video_path,
                reason: "Zero-byte file (empty or corrupt)".to_string(),
            });
            continue;
        }

        let parsed = parse_filename(&video_path);
        if parsed.title.trim().is_empty() {
            scan_report.skipped_files.push(SkippedScanFile {
                file_path: video_path,
                reason: if is_anime {
                    "Filename has no title or episode number (e.g. .mp4)".to_string()
                } else {
                    "Could not extract valid title from filename".to_string()
                },
            });
            continue;
        }

        let rel = Path::new(&video_path)
            .strip_prefix(Path::new(&root_dir))
            .unwrap_or_else(|_| Path::new(&video_path));
        let segments: Vec<String> = rel
            .iter()
            .map(|s| s.to_string_lossy().to_string())
            .collect();
        let canonical = if segments.len() > 1 {
            clean_show_dir_title(&segments[0])
        } else {
            parsed.title.clone()
        };
        let show_title = if canonical.is_empty() {
            parsed.title.clone()
        } else {
            canonical
        };

        if is_anime {
            dirty_anime_titles.insert(show_title.clone());
        } else {
            dirty_series_titles.insert(show_title.clone());
        }

        let season_num = parsed.season.unwrap_or(1);
        let episode_num = parsed.episode.unwrap_or(1);
        let subtitles = find_subtitles(&video_path);

        if !target_map.contains_key(&show_title) {
            let show_key = format!("{}::{}", cat, show_title.to_lowercase());
            if shows_only {
                if let Some(ex_show) = existing_show_by_title.get(&show_key) {
                    let mut cloned = ex_show.clone();
                    cloned.seasons = HashMap::new();
                    target_map.insert(show_title.clone(), cloned);
                }
            }
        }

        if !target_map.contains_key(&show_title) {
            let show_root_folder = if segments.len() > 1 {
                PathBuf::from(&root_dir)
                    .join(&segments[0])
                    .to_string_lossy()
                    .to_string()
            } else {
                Path::new(&video_path)
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default()
            };

            let mut poster = find_safe_local_series_image(
                &video_path,
                &show_root_folder,
                &root_dir,
                POSTER_NAMES,
            );
            let mut backdrop = find_safe_local_series_image(
                &video_path,
                &show_root_folder,
                &root_dir,
                BACKDROP_NAMES,
            );
            let mut poster_source = poster
                .as_ref()
                .and_then(|p| {
                    Path::new(p)
                        .file_name()
                        .map(|n| format!("Local ({})", n.to_string_lossy()))
                })
                .unwrap_or_else(|| "None".to_string());
            let mut metadata_source = "Local file".to_string();
            let mut overview = String::new();

            on_progress(ScanProgressEvent {
                phase: "fetching_details".to_string(),
                current_file: show_title.clone(),
                count: Some(work_done),
                total: Some(est_total),
                percent: Some(calc_percent(work_done, est_total)),
            });
            if let Some(online) =
                fetch_online_metadata(&show_title, "series", parsed.year).await
            {
                metadata_source = online.source.clone();
                if poster.is_none() {
                    if let Some(op) = online.poster {
                        poster = Some(op);
                        poster_source = online.source;
                    }
                }
                if backdrop.is_none() {
                    backdrop = online.backdrop;
                }
                if !online.overview.is_empty() {
                    overview = online.overview;
                }
            }

            let prefix = if is_anime { "anime" } else { "series" };
            let b64: String = URL_SAFE_NO_PAD
                .encode(show_title.as_bytes())
                .chars()
                .take(24)
                .collect();

            target_map.insert(
                show_title.clone(),
                SeriesItem {
                    id: format!("{}_{}", prefix, b64),
                    item_type: "series".to_string(),
                    category: if is_anime {
                        Some("anime".to_string())
                    } else {
                        None
                    },
                    title: show_title.clone(),
                    year: parsed.year,
                    folder_path: show_root_folder,
                    poster,
                    poster_source: Some(poster_source),
                    metadata_source: Some(metadata_source),
                    backdrop,
                    overview,
                    seasons: HashMap::new(),
                    added_at: now_millis(),
                },
            );
        } else {
            on_progress(ScanProgressEvent {
                phase: phase_name.to_string(),
                current_file: show_title.clone(),
                count: Some(work_done),
                total: Some(est_total),
                percent: Some(calc_percent(work_done, est_total)),
            });
        }

        let show = target_map.get_mut(&show_title).unwrap();
        scan_report.parsed_files.push(ParsedScanFile {
            file_path: video_path.clone(),
            title: show_title.clone(),
            season: Some(season_num),
            episode: Some(episode_num),
            category: cat.to_string(),
            resolution: parsed.resolution.clone(),
            poster: show.poster.clone(),
            poster_source: show
                .poster_source
                .clone()
                .unwrap_or_else(|| "None".to_string()),
            metadata_source: show
                .metadata_source
                .clone()
                .unwrap_or_else(|| "Local file".to_string()),
        });

        let s_key = season_num.to_string();
        let eps = show.seasons.entry(s_key).or_default();
        eps.push(EpisodeItem {
            id: format!("ep_{}", md5_16(&video_path)),
            season: season_num,
            episode: episode_num,
            title: format!("Episode {}", episode_num),
            episode_title: None,
            raw_name: parsed.raw_name,
            file_path: video_path,
            resolution: parsed.resolution,
            subtitles,
            size_bytes,
            mtime,
            overview: None,
            thumbnail: None,
            duration: None,
        });
    }

    let series_dirty = if shows_only { Some(&dirty_series_titles) } else { None };
    let anime_dirty = if shows_only { Some(&dirty_anime_titles) } else { None };
    let series_list = enrich_shows_episodes(series_map, series_dirty, &mut on_progress).await;
    let anime_list = enrich_shows_episodes(anime_map, anime_dirty, &mut on_progress).await;

    on_progress(ScanProgressEvent {
        phase: "complete".to_string(),
        current_file: "Scan complete!".to_string(),
        count: Some(est_total),
        total: Some(est_total),
        percent: Some(100),
    });

    scan_report.total_videos = scan_report.parsed_files.len();
    scan_report.total_skipped = scan_report.skipped_files.len();

    LibraryData {
        movies,
        series: series_list,
        anime: anime_list,
        scan_report,
        total_files: total_processed,
        scanned_at: Some(chrono::Utc::now().to_rfc3339()),
    }
}

async fn enrich_shows_episodes<F>(
    map: BTreeMap<String, SeriesItem>,
    only_titles: Option<&HashSet<String>>,
    on_progress: &mut F,
) -> Vec<SeriesItem>
where
    F: FnMut(ScanProgressEvent),
{
    let total_shows = match only_titles {
        Some(set) => set.len().max(1),
        None => map.len().max(1),
    };
    let mut done_shows = 0usize;
    let mut out = Vec::with_capacity(map.len());
    for (_, mut show) in map {
        let should_enrich = match only_titles {
            Some(set) => set.contains(&show.title),
            None => true,
        };
        if !should_enrich {
            for eps in show.seasons.values_mut() {
                eps.sort_by_key(|e| e.episode);
            }
            out.push(show);
            continue;
        }
        done_shows += 1;
        on_progress(ScanProgressEvent {
            phase: "fetching_episodes".to_string(),
            current_file: show.title.clone(),
            count: Some(done_shows),
            total: Some(total_shows),
            percent: Some((75 + ((done_shows * 24) / total_shows)).min(99) as u8),
        });
        let ep_meta = fetch_series_episodes(&show.title).await;
        for eps in show.seasons.values_mut() {
            eps.sort_by_key(|e| e.episode);
            for ep in eps.iter_mut() {
                if ep.episode_title.is_some() && ep.overview.is_some() {
                    continue;
                }
                let key = format!("{}_{}", ep.season, ep.episode);
                if let Some(meta) = ep_meta.get(&key) {
                    ep.episode_title = Some(meta.title.clone());
                    ep.title = meta.title.clone();
                    if !meta.overview.is_empty() {
                        ep.overview = Some(meta.overview.clone());
                    }
                    if let Some(rt) = meta.runtime {
                        if ep.duration.is_none() {
                            ep.duration = Some(rt);
                        }
                    }
                }
            }
        }
        out.push(show);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn shows_only_scan_skips_unchanged_existing_episodes() {
        let base = std::env::temp_dir().join(format!("nfx_scan_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let series_dir = base.join("Series");
        let show_dir = series_dir.join("Existing Show");
        fs::create_dir_all(&show_dir).unwrap();
        let ep_file = show_dir.join("Existing.Show.S01E01.1080p.mp4");
        fs::write(&ep_file, b"1234567890").unwrap();
        let (size_bytes, mtime) = stat_size_mtime(&ep_file.to_string_lossy()).unwrap();

        let existing = LibraryData {
            movies: vec![],
            series: vec![SeriesItem {
                id: "series_existing".into(),
                item_type: "series".into(),
                category: None,
                title: "Existing Show".into(),
                year: Some(2024),
                folder_path: show_dir.to_string_lossy().to_string(),
                poster: Some("cached_poster.jpg".into()),
                poster_source: Some("Test".into()),
                metadata_source: Some("Test".into()),
                backdrop: None,
                overview: "Cached overview".into(),
                seasons: HashMap::from([(
                    "1".into(),
                    vec![EpisodeItem {
                        id: "ep_1".into(),
                        season: 1,
                        episode: 1,
                        title: "Cached Episode Title".into(),
                        episode_title: Some("Cached Episode Title".into()),
                        raw_name: ep_file.file_name().unwrap().to_string_lossy().to_string(),
                        file_path: ep_file.to_string_lossy().to_string(),
                        resolution: Some("1080p".into()),
                        subtitles: vec![],
                        size_bytes,
                        mtime,
                        overview: Some("Cached ep overview".into()),
                        thumbnail: None,
                        duration: None,
                    }],
                )]),
                added_at: 1000,
            }],
            anime: vec![],
            scan_report: ScanReport::default(),
            total_files: 1,
            scanned_at: None,
        };

        let mut settings = Settings::default();
        settings.movie_dirs = vec![];
        settings.series_dirs = vec![series_dir.to_string_lossy().to_string()];
        settings.anime_dirs = vec![];

        let mut events = Vec::new();
        let res = scan_library(&settings, true, Some(&existing), |ev| {
            events.push(ev);
        })
        .await;

        assert!(
            !events.iter().any(|e| e.phase == "fetching_details" || e.phase == "fetching_episodes"),
            "unchanged existing show should not trigger online metadata or episode fetches"
        );
        assert!(events.last().map(|e| e.percent == Some(100)).unwrap_or(false));
        assert_eq!(res.series.len(), 1);
        assert_eq!(res.series[0].seasons["1"][0].title, "Cached Episode Title");

        let _ = fs::remove_dir_all(&base);
    }
}

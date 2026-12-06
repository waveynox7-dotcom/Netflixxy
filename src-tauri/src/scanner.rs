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
use std::collections::{BTreeMap, HashMap};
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

    // 1. Movies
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
                    phase: "scanning_movies".to_string(),
                    current_file: cur.to_string(),
                    count: Some(count),
                });
            });

            for video_path in files {
                total_processed += 1;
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
                let mut poster = find_safe_local_movie_image(&video_path, movie_dir, POSTER_NAMES);
                let mut backdrop =
                    find_safe_local_movie_image(&video_path, movie_dir, BACKDROP_NAMES);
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
                    count: None,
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
        }
    }

    // 2. Series & 3. Anime
    for (dirs, is_anime) in [
        (&settings.series_dirs, false),
        (&settings.anime_dirs, true),
    ] {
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

        for root_dir in dirs {
            let files = walk_videos(root_dir, |count, cur| {
                on_progress(ScanProgressEvent {
                    phase: phase_name.to_string(),
                    current_file: cur.to_string(),
                    count: Some(count),
                });
            });

            for video_path in files {
                total_processed += 1;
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
                    .strip_prefix(Path::new(root_dir))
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

                let season_num = parsed.season.unwrap_or(1);
                let episode_num = parsed.episode.unwrap_or(1);
                let subtitles = find_subtitles(&video_path);

                if !target_map.contains_key(&show_title) {
                    let show_root_folder = if segments.len() > 1 {
                        PathBuf::from(root_dir)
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
                        root_dir,
                        POSTER_NAMES,
                    );
                    let mut backdrop = find_safe_local_series_image(
                        &video_path,
                        &show_root_folder,
                        root_dir,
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
                        count: None,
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
        }
    }

    let series_list = enrich_shows_episodes(series_map, &mut on_progress).await;
    let anime_list = enrich_shows_episodes(anime_map, &mut on_progress).await;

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
    on_progress: &mut F,
) -> Vec<SeriesItem>
where
    F: FnMut(ScanProgressEvent),
{
    let mut out = Vec::with_capacity(map.len());
    for (_, mut show) in map {
        on_progress(ScanProgressEvent {
            phase: "fetching_episodes".to_string(),
            current_file: show.title.clone(),
            count: None,
        });
        let ep_meta = fetch_series_episodes(&show.title).await;
        for eps in show.seasons.values_mut() {
            eps.sort_by_key(|e| e.episode);
            for ep in eps.iter_mut() {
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

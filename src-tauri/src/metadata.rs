use crate::store;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use once_cell::sync::Lazy;
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

static HTTP_CLIENT: Lazy<Client> = Lazy::new(|| {
    Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap_or_else(|_| Client::new())
});

static RE_LEADING_ARTICLE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^(?:the|a|an)\s+").unwrap());
static RE_NOISE_TAGS: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:2160p|4k|1080p|720p|480p|360p|bluray|bd|web-?dl|webrip|web|hdtv|hdrip|hevc|x265|x264|h264|h265|10bit|8bit|remux)\b").unwrap()
});
static RE_YEAR_IN_TITLE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b(19\d{2}|20\d{2})\b").unwrap());
static RE_HTML_TAGS: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]+>").unwrap());
static RE_BRACKETS: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\[.*?\]|\(.*?\)").unwrap());

#[derive(Debug, Clone)]
pub struct OnlineMetadata {
    pub source: String,
    pub title: String,
    pub year: Option<i32>,
    pub overview: String,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EpisodeMeta {
    pub title: String,
    pub overview: String,
    pub runtime: Option<f64>,
}

pub fn clean_wrong_metadata_cache() {
    let paths = store::get_paths();
    for dir in [&paths.posters_dir, &paths.backdrops_dir, &paths.episodes_dir] {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() {
                    let _ = fs::remove_file(p);
                }
            }
        }
    }
}

pub fn clean_title_for_compare(s: &str) -> String {
    let lower = s.to_lowercase();
    let no_art = RE_LEADING_ARTICLE.replace(&lower, "");
    let no_tags = RE_NOISE_TAGS.replace_all(&no_art, "");
    no_tags
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn titles_match(local_title: &str, remote_title: &str) -> bool {
    let c1 = clean_title_for_compare(local_title);
    let c2 = clean_title_for_compare(remote_title);
    !c1.is_empty() && !c2.is_empty() && c1 == c2
}

pub fn years_match(local_year: Option<i32>, remote_year: Option<i32>) -> bool {
    match (local_year, remote_year) {
        (Some(ly), Some(ry)) => (ly - ry).abs() <= 1,
        _ => true,
    }
}

fn parse_year_prefix(val: Option<&Value>) -> Option<i32> {
    let v = val?;
    if let Some(n) = v.as_i64() {
        return Some(n as i32);
    }
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if trimmed.len() >= 4 {
            return trimmed[..4].parse::<i32>().ok();
        }
    }
    None
}

async fn download_image(url: &str, dest_path: &Path) -> Option<String> {
    if url.is_empty() {
        return None;
    }
    if let Ok(meta) = fs::metadata(dest_path) {
        if meta.len() > 1000 {
            return Some(dest_path.to_string_lossy().to_string());
        }
    }
    let resp = HTTP_CLIENT
        .get(url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() {
        return None;
    }
    if fs::write(dest_path, &bytes).is_ok() {
        Some(dest_path.to_string_lossy().to_string())
    } else {
        None
    }
}

pub async fn fetch_online_metadata(
    title: &str,
    media_type: &str,
    year: Option<i32>,
) -> Option<OnlineMetadata> {
    let settings = store::get_settings();
    let paths = store::get_paths();
    let raw_key = format!("{}_{}", title, media_type);
    let b64 = URL_SAFE_NO_PAD.encode(raw_key.as_bytes());
    let safe_id: String = b64.chars().take(20).collect();

    let mut meta_source = String::new();
    let mut meta_title = String::new();
    let mut meta_year: Option<i32> = year;
    let mut meta_overview = String::new();
    let mut poster_url: Option<String> = None;
    let mut backdrop_url: Option<String> = None;
    let mut found = false;

    if !settings.tmdb_api_key.trim().is_empty() {
        let tmdb_type = if media_type == "series" { "tv" } else { "movie" };
        let mut url = format!(
            "https://api.themoviedb.org/3/search/{}?api_key={}&query={}",
            tmdb_type,
            urlencoding::encode(title),
            urlencoding::encode(title)
        );
        if let Some(y) = year {
            url.push_str(&if media_type == "series" {
                format!("&first_air_date_year={}", y)
            } else {
                format!("&year={}", y)
            });
        }
        if let Ok(res) = HTTP_CLIENT.get(&url).timeout(Duration::from_secs(5)).send().await {
            if res.status().is_success() {
                if let Ok(data) = res.json::<Value>().await {
                    if let Some(results) = data.get("results").and_then(|v| v.as_array()) {
                        if let Some(m) = results.iter().find(|item| {
                            let item_title = item
                                .get("title")
                                .or_else(|| item.get("name"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let item_year = parse_year_prefix(
                                item.get("release_date").or_else(|| item.get("first_air_date")),
                            );
                            titles_match(title, item_title) && years_match(year, item_year)
                        }) {
                            found = true;
                            meta_source = "tmdb".to_string();
                            meta_title = m
                                .get("title")
                                .or_else(|| m.get("name"))
                                .and_then(|v| v.as_str())
                                .unwrap_or(title)
                                .to_string();
                            meta_year = parse_year_prefix(
                                m.get("release_date").or_else(|| m.get("first_air_date")),
                            )
                            .or(year);
                            meta_overview = m
                                .get("overview")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            poster_url = m
                                .get("poster_path")
                                .and_then(|v| v.as_str())
                                .map(|p| format!("https://image.tmdb.org/t/p/w500{}", p));
                            backdrop_url = m
                                .get("backdrop_path")
                                .and_then(|v| v.as_str())
                                .map(|p| format!("https://image.tmdb.org/t/p/w1280{}", p));
                        }
                    }
                }
            }
        }
    }

    if !found {
        let cinemeta_type = if media_type == "series" { "series" } else { "movie" };
        let clean = RE_NOISE_TAGS
            .replace_all(title, " ")
            .replace(['-', '–', '—', '_', '.', '(', ')', '[', ']', '{', '}'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let url = format!(
            "https://v3-cinemeta.strem.io/catalog/{}/top/search={}.json",
            cinemeta_type,
            urlencoding::encode(&clean)
        );
        if let Ok(res) = HTTP_CLIENT.get(&url).timeout(Duration::from_secs(6)).send().await {
            if res.status().is_success() {
                if let Ok(data) = res.json::<Value>().await {
                    if let Some(metas) = data.get("metas").and_then(|v| v.as_array()) {
                        if !metas.is_empty() {
                            let mut chosen = metas.iter().find(|item| {
                                let item_title = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
                                let item_year = parse_year_prefix(
                                    item.get("year").or_else(|| item.get("releaseInfo")),
                                );
                                titles_match(title, item_title) && years_match(year, item_year)
                            });

                            if chosen.is_none() {
                                let c1 = clean_title_for_compare(title);
                                chosen = metas.iter().find(|item| {
                                    let item_title =
                                        item.get("name").and_then(|v| v.as_str()).unwrap_or("");
                                    let c2 = clean_title_for_compare(item_title);
                                    let item_year = parse_year_prefix(
                                        item.get("year").or_else(|| item.get("releaseInfo")),
                                    );
                                    !c1.is_empty()
                                        && !c2.is_empty()
                                        && (c1.contains(&c2) || c2.contains(&c1))
                                        && years_match(year, item_year)
                                });
                            }
                            if chosen.is_none() && year.is_some() {
                                chosen = metas.iter().find(|item| {
                                    let item_year = parse_year_prefix(
                                        item.get("year").or_else(|| item.get("releaseInfo")),
                                    );
                                    years_match(year, item_year)
                                });
                            }
                            if chosen.is_none() {
                                chosen = metas.first();
                            }

                            if let Some(m) = chosen {
                                found = true;
                                meta_source = "cinemeta".to_string();
                                meta_title = m
                                    .get("name")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or(title)
                                    .to_string();
                                meta_year = parse_year_prefix(
                                    m.get("year").or_else(|| m.get("releaseInfo")),
                                )
                                .or(year);
                                meta_overview = m
                                    .get("description")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                poster_url = m
                                    .get("poster")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string());
                                backdrop_url = m
                                    .get("background")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    if !found {
        return None;
    }

    let poster_local = match poster_url.as_deref() {
        Some(u) => download_image(u, &paths.posters_dir.join(format!("{}_poster.jpg", safe_id))).await,
        None => None,
    };
    let backdrop_local = match backdrop_url.as_deref() {
        Some(u) => {
            download_image(
                u,
                &paths.backdrops_dir.join(format!("{}_backdrop.jpg", safe_id)),
            )
            .await
        }
        None => None,
    };

    Some(OnlineMetadata {
        source: meta_source,
        title: meta_title,
        year: meta_year,
        overview: meta_overview,
        poster: poster_local,
        backdrop: backdrop_local,
    })
}

pub async fn fetch_series_episodes(title: &str) -> HashMap<String, EpisodeMeta> {
    let mut map = HashMap::new();
    let no_br = RE_BRACKETS.replace_all(title, " ");
    let no_year = RE_YEAR_IN_TITLE.replace_all(&no_br, " ");
    let clean = no_year
        .replace(['.', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    let url = format!(
        "https://api.tvmaze.com/singlesearch/shows?q={}&embed=episodes",
        urlencoding::encode(&clean)
    );
    let Ok(res) = HTTP_CLIENT.get(&url).timeout(Duration::from_secs(7)).send().await else {
        return map;
    };
    if !res.status().is_success() {
        return map;
    }
    let Ok(data) = res.json::<Value>().await else {
        return map;
    };

    let show_name = data
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&clean);
    if !titles_match(title, show_name) {
        return map;
    }

    if let Some(eps) = data.pointer("/_embedded/episodes").and_then(|v| v.as_array()) {
        for ep in eps {
            let Some(season) = ep.get("season").and_then(|v| v.as_i64()) else {
                continue;
            };
            let Some(number) = ep.get("number").and_then(|v| v.as_i64()) else {
                continue;
            };
            if season == 0 || number == 0 {
                continue;
            }
            let key = format!("{}_{}", season, number);
            let name = ep
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("Episode {}", number));
            let summary = RE_HTML_TAGS
                .replace_all(
                    ep.get("summary").and_then(|v| v.as_str()).unwrap_or(""),
                    "",
                )
                .trim()
                .to_string();
            let runtime = ep.get("runtime").and_then(|v| v.as_f64()).map(|r| r * 60.0);

            map.insert(
                key,
                EpisodeMeta {
                    title: name,
                    overview: summary,
                    runtime,
                },
            );
        }
    }
    map
}

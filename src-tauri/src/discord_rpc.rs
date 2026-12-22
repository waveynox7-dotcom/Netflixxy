use once_cell::sync::Lazy;
use regex::Regex;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::io::AsRawHandle;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;
use windows_sys::Win32::System::Pipes::PeekNamedPipe;

const DEFAULT_CLIENT_ID: &str = "868487355114323968";
const APP_ICON_CANDIDATES: &[&str] = &[
    "https://raw.githubusercontent.com/waveynox7-dotcom/NetFlixxy/main/assets/icon.png",
    "https://raw.githubusercontent.com/not-amey/NetFlixxy/main/assets/icon.png",
];
const FALLBACK_APP_ICON_URL: &str = APP_ICON_CANDIDATES[1];

static HTTP_CLIENT: Lazy<Client> = Lazy::new(|| {
    Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap_or_else(|_| Client::new())
});
static RE_NOISE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\b(?:2160p|4k|1080p|720p|480p|360p|bluray|bd|web-?dl|webrip|web|hdtv|hdrip|hevc|x265|x264|h264|h265|10bit|8bit|remux)\b").unwrap()
});
static RE_BRACKETS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\[.*?\]|\(.*?\)").unwrap());

fn now_sec() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

struct RpcInner {
    client_id: String,
    enabled: bool,
    connected: bool,
    pipe: Option<File>,
    last_activity: Option<Value>,
    queued_activity: Option<Value>,
    last_activity_ms: i64,
    app_start_sec: i64,
    poster_cache: HashMap<String, String>,
    resolved_app_icon_url: Option<String>,
}

static RPC: Lazy<Arc<Mutex<RpcInner>>> = Lazy::new(|| {
    Arc::new(Mutex::new(RpcInner {
        client_id: DEFAULT_CLIENT_ID.to_string(),
        enabled: true,
        connected: false,
        pipe: None,
        last_activity: None,
        queued_activity: None,
        last_activity_ms: 0,
        app_start_sec: now_sec(),
        poster_cache: HashMap::new(),
        resolved_app_icon_url: None,
    }))
});

fn write_frame(pipe: &mut File, opcode: i32, payload: &Value) -> std::io::Result<()> {
    let raw = serde_json::to_vec(payload)?;
    let len = raw.len() as i32;
    let mut header = [0u8; 8];
    header[0..4].copy_from_slice(&opcode.to_le_bytes());
    header[4..8].copy_from_slice(&len.to_le_bytes());
    pipe.write_all(&header)?;
    pipe.write_all(&raw)?;
    pipe.flush()
}

pub fn connect() {
    let (enabled, already) = {
        let g = RPC.lock().unwrap();
        (g.enabled, g.connected || g.pipe.is_some())
    };
    if !enabled || already {
        return;
    }

    std::thread::spawn(|| {
        let client_id = {
            let g = RPC.lock().unwrap();
            if !g.enabled || g.pipe.is_some() {
                return;
            }
            g.client_id.clone()
        };

        for idx in 0..=9 {
            let pipe_path = format!(r"\\.\pipe\discord-ipc-{}", idx);
            if let Ok(mut file) = OpenOptions::new().read(true).write(true).open(&pipe_path) {
                let hs = json!({ "v": 1, "client_id": client_id });
                if write_frame(&mut file, 0, &hs).is_ok() {
                    let reader = match file.try_clone() {
                        Ok(r) => r,
                        Err(_) => continue,
                    };
                    {
                        let mut g = RPC.lock().unwrap();
                        g.pipe = Some(file);
                    }
                    spawn_pipe_reader(reader);
                    return;
                }
            }
        }

        // Retry in 15s
        std::thread::sleep(Duration::from_secs(15));
        connect();
    });
}

fn spawn_pipe_reader(mut reader: File) {
    std::thread::spawn(move || {
        let mut hdr = [0u8; 8];
        let raw_handle = reader.as_raw_handle();
        loop {
            let mut avail: u32 = 0;
            let peek_ok = unsafe {
                PeekNamedPipe(
                    raw_handle as _,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut avail,
                    std::ptr::null_mut(),
                )
            };
            if peek_ok == 0 {
                break;
            }
            if avail < 8 {
                let still_enabled = { RPC.lock().map(|g| g.enabled && g.pipe.is_some()).unwrap_or(false) };
                if !still_enabled {
                    break;
                }
                std::thread::sleep(Duration::from_millis(75));
                continue;
            }
            if reader.read_exact(&mut hdr).is_err() {
                break;
            }
            let len = i32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
            if len > 1024 * 1024 {
                break;
            }
            let mut buf = vec![0u8; len];
            if reader.read_exact(&mut buf).is_err() {
                break;
            }
            if let Ok(json_val) = serde_json::from_slice::<Value>(&buf) {
                let evt = json_val.get("evt").and_then(|v| v.as_str());
                if evt == Some("READY") {
                    let queued = {
                        let mut g = RPC.lock().unwrap();
                        g.connected = true;
                        g.queued_activity.take()
                    };
                    if let Some(act) = queued {
                        send_activity_now(Some(act));
                    }
                } else if evt == Some("ERROR") {
                    // Fallback: if Discord rejected ActivityType `type: 3`, strip `type` and retry once.
                    let retry_act = {
                        let mut g = RPC.lock().unwrap();
                        g.last_activity.take().and_then(|mut a| {
                            if a.get("type").is_some() {
                                if let Some(obj) = a.as_object_mut() {
                                    obj.remove("type");
                                }
                                Some(a)
                            } else {
                                None
                            }
                        })
                    };
                    if let Some(clean_act) = retry_act {
                        send_activity_now(Some(clean_act));
                    }
                }
            }
        }

        let should_reconnect = {
            let mut g = RPC.lock().unwrap();
            g.connected = false;
            g.pipe = None;
            g.enabled
        };
        if should_reconnect {
            std::thread::sleep(Duration::from_secs(15));
            connect();
        }
    });
}

pub fn set_client_id(client_id: &str) {
    let clean = if client_id.trim().is_empty() {
        DEFAULT_CLIENT_ID.to_string()
    } else {
        client_id.trim().to_string()
    };
    let changed = {
        let mut g = RPC.lock().unwrap();
        if g.client_id != clean {
            g.client_id = clean;
            g.pipe = None;
            g.connected = false;
            true
        } else {
            false
        }
    };
    if changed {
        connect();
    }
}

pub fn set_enabled(enabled: bool) {
    let last_act = {
        let mut g = RPC.lock().unwrap();
        g.enabled = enabled;
        if !enabled {
            None
        } else {
            g.last_activity.clone()
        }
    };
    if !enabled {
        clear_activity();
    } else if let Some(act) = last_act {
        set_activity(act);
    }
}

pub fn disconnect() {
    if let Ok(mut g) = RPC.try_lock() {
        g.enabled = false;
        g.connected = false;
        g.pipe = None;
        g.poster_cache.clear();
    }
}

fn send_activity_now(activity: Option<Value>) {
    let mut g = RPC.lock().unwrap();
    if !g.connected || g.pipe.is_none() {
        return;
    }
    g.last_activity_ms = now_ms();
    let payload = json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": std::process::id(),
            "activity": activity
        },
        "nonce": Uuid::new_v4().to_string()
    });
    if let Some(ref mut pipe) = g.pipe {
        let _ = write_frame(pipe, 1, &payload);
    }
}

pub fn set_activity(activity: Value) {
    let (enabled, connected, wait_ms) = {
        let mut g = RPC.lock().unwrap();
        if !g.enabled {
            return;
        }
        g.last_activity = Some(activity.clone());
        if !g.connected {
            g.queued_activity = Some(activity.clone());
            (true, false, 0)
        } else {
            let elapsed = now_ms() - g.last_activity_ms;
            if elapsed < 1500 {
                (true, true, (1500 - elapsed) as u64)
            } else {
                (true, true, 0)
            }
        }
    };
    if !enabled {
        return;
    }
    if !connected {
        connect();
        return;
    }
    if wait_ms > 0 {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(wait_ms));
            let latest = { RPC.lock().unwrap().last_activity.clone() };
            if let Some(act) = latest {
                send_activity_now(Some(act));
            }
        });
    } else {
        send_activity_now(Some(activity));
    }
}

pub fn clear_activity() {
    {
        let mut g = RPC.lock().unwrap();
        g.last_activity = None;
    }
    send_activity_now(None);
}

async fn get_app_icon_url() -> String {
    if let Some(cached) = { RPC.lock().unwrap().resolved_app_icon_url.clone() } {
        return cached;
    }
    for url in APP_ICON_CANDIDATES {
        if let Ok(res) = HTTP_CLIENT
            .head(*url)
            .timeout(Duration::from_secs(4))
            .send()
            .await
        {
            if res.status().is_success() {
                let s = (*url).to_string();
                RPC.lock().unwrap().resolved_app_icon_url = Some(s.clone());
                return s;
            }
        }
    }
    let fb = FALLBACK_APP_ICON_URL.to_string();
    RPC.lock().unwrap().resolved_app_icon_url = Some(fb.clone());
    fb
}

async fn search_cinemeta(category: &str, query: &str, target_lower: &str) -> Option<String> {
    let url = format!(
        "https://v3-cinemeta.strem.io/catalog/{}/top/search={}.json",
        category,
        urlencoding::encode(query)
    );
    let res = HTTP_CLIENT.get(&url).timeout(Duration::from_secs(10)).send().await.ok()?;
    if !res.status().is_success() {
        return None;
    }
    let data: Value = res.json().await.ok()?;
    let metas = data.get("metas")?.as_array()?;
    let exact = metas.iter().find(|m| {
        m.get("name")
            .and_then(|v| v.as_str())
            .map(|n| n.to_lowercase() == target_lower)
            .unwrap_or(false)
    });
    let poster = exact
        .and_then(|m| m.get("poster").and_then(|v| v.as_str()))
        .or_else(|| {
            metas
                .first()
                .and_then(|m| m.get("poster").and_then(|v| v.as_str()))
        })?;
    if poster.starts_with("http") {
        Some(poster.to_string())
    } else {
        None
    }
}

async fn search_tvmaze(query: &str, target_lower: &str) -> Option<String> {
    let url = format!(
        "https://api.tvmaze.com/singlesearch/shows?q={}",
        urlencoding::encode(query)
    );
    let res = HTTP_CLIENT.get(&url).timeout(Duration::from_secs(10)).send().await.ok()?;
    if !res.status().is_success() {
        return None;
    }
    let data: Value = res.json().await.ok()?;
    let show_name = data
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    if show_name == target_lower
        || (show_name.contains(target_lower)
            && !show_name.contains("korea")
            && !show_name.contains("spin-off"))
    {
        let poster = data
            .pointer("/image/original")
            .or_else(|| data.pointer("/image/medium"))
            .and_then(|v| v.as_str())?;
        if poster.starts_with("http") {
            return Some(poster.to_string());
        }
    }
    None
}

async fn fetch_online_poster(title: &str, media_type: &str) -> String {
    if title.is_empty() {
        return get_app_icon_url().await;
    }
    let cache_key = format!("{}_{}", title, media_type).to_lowercase();
    if let Some(p) = { RPC.lock().unwrap().poster_cache.get(&cache_key).cloned() } {
        return p;
    }

    let r1 = RE_NOISE.replace_all(title, " ");
    let r2 = RE_BRACKETS.replace_all(&r1, " ");
    let clean = r2
        .replace(['-', '–', '—', '_', '.'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let query = if clean.is_empty() {
        title.to_string()
    } else {
        clean
    };
    let target_lower = query.to_lowercase();
    let is_series = media_type == "series" || media_type == "anime";

    let poster = if is_series {
        match search_cinemeta("series", &query, &target_lower).await {
            Some(p) => Some(p),
            None => search_tvmaze(&query, &target_lower).await,
        }
    } else {
        match search_cinemeta("movie", &query, &target_lower).await {
            Some(p) => Some(p),
            None => search_cinemeta("series", &query, &target_lower).await,
        }
    };

    if let Some(p) = poster {
        RPC.lock().unwrap().poster_cache.insert(cache_key, p.clone());
        return p;
    }
    get_app_icon_url().await
}

pub async fn set_browsing(stats: Option<Value>) {
    let (enabled, app_start) = {
        let g = RPC.lock().unwrap();
        (g.enabled, g.app_start_sec)
    };
    if !enabled {
        return;
    }
    let stats_str = match stats {
        Some(ref s) => {
            let m = s.get("movies").and_then(|v| v.as_u64()).unwrap_or(0);
            let sr = s.get("series").and_then(|v| v.as_u64()).unwrap_or(0);
            format!("{} Movies • {} Series", m, sr)
        }
        None => "Browsing Media".to_string(),
    };
    let app_icon = get_app_icon_url().await;
    set_activity(json!({
        "type": 0,
        "details": "Browsing Library",
        "state": stats_str,
        "timestamps": { "start": app_start },
        "assets": {
            "large_image": app_icon,
            "large_text": "NetFlixxy",
            "small_image": app_icon,
            "small_text": "NetFlixxy"
        },
        "instance": false
    }));
}

pub async fn update_playback(data: Value) {
    let enabled = { RPC.lock().unwrap().enabled };
    if !enabled {
        return;
    }
    let Some(item) = data.get("item").filter(|v| !v.is_null()) else {
        clear_activity();
        return;
    };

    let item_type = item.get("type").and_then(|v| v.as_str()).unwrap_or("movie");
    let is_series = item_type == "series" || item_type == "anime";
    let title = item
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("Untitled");
    let is_playing = data
        .get("isPlaying")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let current_time = data
        .get("currentTime")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let duration = data.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);

    let mut details = title.to_string();
    let mut state: String;

    if is_series {
        if let Some(ep) = data.get("episode").filter(|v| v.is_object()) {
            let s_num = ep.get("season").and_then(|v| v.as_i64());
            let e_num = ep.get("episode").and_then(|v| v.as_i64());
            if let (Some(sn), Some(en)) = (s_num, e_num) {
                let ep_title = ep.get("title").and_then(|v| v.as_str()).unwrap_or("");
                let raw_name = ep.get("rawName").and_then(|v| v.as_str()).unwrap_or("");
                let default_name = format!("Episode {}", en);
                let suffix = if !ep_title.is_empty()
                    && ep_title != raw_name
                    && ep_title != default_name
                {
                    format!(" - {}", ep_title)
                } else {
                    String::new()
                };
                state = format!("S{:02}E{:02}{}", sn, en, suffix);
            } else {
                state = "Watching Series".to_string();
            }
        } else {
            state = "Watching Series".to_string();
        }
        if !is_playing {
            state.push_str(" (Paused)");
        }
    } else {
        if let Some(y) = item.get("year").and_then(|v| v.as_i64()) {
            details = format!("{} ({})", title, y);
        }
        state = if is_playing {
            "Watching Movie".to_string()
        } else {
            "Watching Movie (Paused)".to_string()
        };
    }

    let timestamps = if is_playing && duration > 0.0 {
        let now_s = now_sec();
        let start_s = now_s - current_time.floor() as i64;
        let end_s = start_s + duration.floor() as i64;
        Some(json!({ "start": start_s, "end": end_s }))
    } else {
        None
    };

    let (poster_url, app_icon_url) =
        tokio::join!(fetch_online_poster(title, item_type), get_app_icon_url());

    let mut act = json!({
        "type": 0,
        "details": details,
        "state": state,
        "assets": {
            "large_image": poster_url,
            "large_text": title,
            "small_image": app_icon_url,
            "small_text": "NetFlixxy"
        },
        "instance": true
    });
    if let Some(ts) = timestamps {
        act["timestamps"] = ts;
    }
    set_activity(act);
}

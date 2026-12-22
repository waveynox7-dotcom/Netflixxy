use crate::ffmpeg::{
    get_ffmpeg_path, get_media_details, hidden_command, low_priority_hidden_command,
};
use crate::models::{PhoneModeStatus, ProgressEntry, ProgressSaveInput};
use crate::phone_pages::{render_library_html, render_pin_html, render_player_html};
use crate::preview_gen;
use crate::scanner;
use crate::store;
use crate::thumbnails;
use axum::body::Body;
use axum::extract::{ConnectInfo, OriginalUri, Path as AxumPath, Query};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::Router;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::SocketAddr;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::{oneshot, Semaphore};
use tokio_util::io::ReaderStream;

const HLS_MIN_JS: &[u8] = include_bytes!("../assets/hls.min.js");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static RE_SRT_TS: Lazy<Regex> = Lazy::new(|| Regex::new(r"(\d{1,2}:\d{2}:\d{2}),(\d{3})").unwrap());
static RE_ASS_TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r"\{.*?\}").unwrap());
static RE_LEGACY_DATA_PATH: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)NetFlixxy[\\/](posters|backdrops|thumbnails|episodes)[\\/]([^\\/]+)$").unwrap()
});

#[derive(Clone)]
struct ActiveJob {
    target_file: String,
    start: f64,
    audio_index: usize,
    pid: u32,
}

static ACTIVE_LIVE_JOBS: Lazy<Mutex<HashMap<String, ActiveJob>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
static ACTIVE_PREFETCH_JOBS: Lazy<Mutex<HashMap<String, ActiveJob>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
static HLS_TRANSCODE_SEM: Lazy<Semaphore> = Lazy::new(|| Semaphore::new(1));
static ACTIVE_PREWARM_SUB_PID: Lazy<Mutex<Option<(String, u32)>>> = Lazy::new(|| Mutex::new(None));

static PHONE_MODE_ENABLED: AtomicBool = AtomicBool::new(false);
static PHONE_PORT: Lazy<Mutex<u16>> = Lazy::new(|| Mutex::new(8080));
static PHONE_SHUTDOWN: Lazy<Mutex<Option<oneshot::Sender<()>>>> = Lazy::new(|| Mutex::new(None));
static IS_LIBRARY_SCANNING: AtomicBool = AtomicBool::new(false);

type ProgressCb = Arc<dyn Fn(String, ProgressEntry) + Send + Sync>;
type PlaybackCb = Arc<dyn Fn(String) + Send + Sync>;

static ON_PROGRESS_CB: Lazy<Mutex<Option<ProgressCb>>> = Lazy::new(|| Mutex::new(None));
static ON_PLAYBACK_STATUS_CB: Lazy<Mutex<Option<PlaybackCb>>> = Lazy::new(|| Mutex::new(None));

pub fn set_on_progress_update<F>(cb: F)
where
    F: Fn(String, ProgressEntry) + Send + Sync + 'static,
{
    if let Ok(mut g) = ON_PROGRESS_CB.lock() {
        *g = Some(Arc::new(cb));
    }
}

pub fn set_on_playback_status<F>(cb: F)
where
    F: Fn(String) + Send + Sync + 'static,
{
    if let Ok(mut g) = ON_PLAYBACK_STATUS_CB.lock() {
        *g = Some(Arc::new(cb));
    }
}

fn kill_pid(pid: u32) {
    let mut cmd = std::process::Command::new("taskkill");
    cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
    cmd.creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.output();
}

fn sha256_32(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize()).chars().take(32).collect()
}

fn get_dist_dir() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        for cand in [cwd.join("dist"), cwd.join("..").join("dist")] {
            if cand.exists() {
                return cand;
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(p) = exe.parent() {
            let cand = p.join("dist");
            if cand.exists() {
                return cand;
            }
        }
    }
    PathBuf::from("dist")
}

pub fn normalize_ip(raw: &str) -> String {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix("::ffff:") {
        rest.to_string()
    } else {
        t.to_string()
    }
}

pub fn is_private_lan_ip(raw: &str) -> bool {
    let ip = normalize_ip(raw);
    if ip.is_empty() {
        return false;
    }
    if ip == "127.0.0.1" || ip == "::1" || ip == "localhost" {
        return true;
    }
    let parts: Vec<u8> = ip
        .split('.')
        .filter_map(|p| p.parse::<u8>().ok())
        .collect();
    if parts.len() != 4 {
        return false;
    }
    if parts[0] == 10 {
        return true;
    }
    if parts[0] == 172 && (16..=31).contains(&parts[1]) {
        return true;
    }
    if parts[0] == 192 && parts[1] == 168 {
        return true;
    }
    false
}

#[derive(Debug, Clone)]
pub struct LanInfo {
    pub ip: String,
    pub adapter_name: String,
    pub gateway: Option<String>,
    pub is_custom: bool,
}

pub fn get_best_lan_info() -> LanInfo {
    let settings = store::get_settings();
    let custom = settings.phone_mode_custom_ip.trim();
    if !custom.is_empty() && is_private_lan_ip(custom) {
        return LanInfo {
            ip: custom.to_string(),
            adapter_name: "Custom Override".to_string(),
            gateway: None,
            is_custom: true,
        };
    }

    // Query default route gateway + active interface via `route print 0.0.0.0`
    let mut default_gw: Option<String> = None;
    let mut default_ip: Option<String> = None;
    if let Ok(out) = std::process::Command::new("route")
        .args(["print", "0.0.0.0"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        let mut in_table = false;
        for line in text.lines() {
            if line.contains("Active Routes:") {
                in_table = true;
                continue;
            }
            if in_table && line.contains("Persistent Routes:") {
                break;
            }
            if in_table {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 5 && parts[0] == "0.0.0.0" && parts[1] == "0.0.0.0" {
                    let gw = parts[2];
                    let iface = parts[3];
                    if gw != "On-link"
                        && gw != "0.0.0.0"
                        && iface != "127.0.0.1"
                        && is_private_lan_ip(iface)
                    {
                        default_gw = Some(gw.to_string());
                        default_ip = Some(iface.to_string());
                        break;
                    }
                }
            }
        }
    }

    if let Some(ip) = default_ip {
        return LanInfo {
            ip,
            adapter_name: "Active Network".to_string(),
            gateway: default_gw,
            is_custom: false,
        };
    }

    // Fallback via UDP socket trick to determine preferred outbound interface IP
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("1.1.1.1:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                let ip = addr.ip().to_string();
                if is_private_lan_ip(&ip) && ip != "127.0.0.1" {
                    return LanInfo {
                        ip,
                        adapter_name: "Primary Adapter".to_string(),
                        gateway: None,
                        is_custom: false,
                    };
                }
            }
        }
    }

    LanInfo {
        ip: "127.0.0.1".to_string(),
        adapter_name: "Loopback".to_string(),
        gateway: None,
        is_custom: false,
    }
}

pub fn get_phone_mode_status() -> PhoneModeStatus {
    let lan = get_best_lan_info();
    let settings = store::get_settings();
    let enabled = PHONE_MODE_ENABLED.load(Ordering::SeqCst);
    let port = *PHONE_PORT.lock().unwrap();
    PhoneModeStatus {
        enabled,
        url: format!("http://{}:{}", lan.ip, port),
        ip: lan.ip,
        adapter_name: lan.adapter_name,
        gateway: lan.gateway,
        is_custom: lan.is_custom,
        port,
        custom_ip: settings.phone_mode_custom_ip,
        pin: if settings.phone_mode_pin.is_empty() {
            "1234".to_string()
        } else {
            settings.phone_mode_pin
        },
    }
}

pub fn set_phone_mode(enabled: bool, port: u16) -> PhoneModeStatus {
    PHONE_MODE_ENABLED.store(enabled, Ordering::SeqCst);
    *PHONE_PORT.lock().unwrap() = port;

    // Close existing phone server if running
    if let Some(tx) = PHONE_SHUTDOWN.lock().unwrap().take() {
        let _ = tx.send(());
    }

    if enabled {
        let (tx, rx) = oneshot::channel::<()>();
        *PHONE_SHUTDOWN.lock().unwrap() = Some(tx);
        let router = build_router();
        tauri::async_runtime::spawn(async move {
            let addr: SocketAddr = ([0, 0, 0, 0], port).into();
            if let Ok(listener) = tokio::net::TcpListener::bind(addr).await {
                let _ = axum::serve(
                    listener,
                    router.into_make_service_with_connect_info::<SocketAddr>(),
                )
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await;
            }
        });
    }

    get_phone_mode_status()
}

pub fn shutdown_phone_mode() {
    PHONE_MODE_ENABLED.store(false, Ordering::SeqCst);
    if let Ok(mut guard) = PHONE_SHUTDOWN.lock() {
        if let Some(tx) = guard.take() {
            let _ = tx.send(());
        }
    }
}

pub fn start_stream_server(port: u16) {
    let router = build_router();
    tauri::async_runtime::spawn(async move {
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        if let Ok(listener) = tokio::net::TcpListener::bind(addr).await {
            let _ = axum::serve(
                listener,
                router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        }
    });
}

fn build_router() -> Router {
    Router::new()
        .route("/hls.min.js", get(handle_hls_js))
        .route("/js/hls.min.js", get(handle_hls_js))
        .route("/pin", get(handle_pin_page))
        .route("/api/verify-pin", post(handle_verify_pin))
        .route("/api/rescan", any(handle_rescan))
        .route("/rescan", any(handle_rescan))
        .route("/api/library", get(handle_api_library))
        .route("/api/progress", any(handle_api_progress_root))
        .route("/api/progress/:id", get(handle_api_progress_id))
        .route("/api/media-info/:id", get(handle_api_media_info))
        .route("/watch", get(handle_watch_root))
        .route("/watch/:id", get(handle_watch_id))
        .route("/video/:id", get(handle_video_route))
        .route("/thumb", get(handle_thumb))
        .route("/preview", get(handle_preview))
        .route("/sub", get(handle_sub))
        .route("/info", get(handle_info))
        .route("/playback-status", get(handle_playback_status))
        .route("/hls/playlist.m3u8", get(handle_hls_playlist))
        .route("/hls/segment.ts", get(handle_hls_segment))
        .route("/stream", get(handle_stream))
        .fallback(any(handle_fallback))
        .layer(axum::middleware::from_fn(cors_and_lan_middleware))
}

async fn cors_and_lan_middleware(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    req: axum::http::Request<Body>,
    next: axum::middleware::Next,
) -> Response {
    let remote = addr.ip().to_string();
    if !is_private_lan_ip(&remote) {
        return (
            StatusCode::FORBIDDEN,
            "Forbidden: Requests allowed only from private LAN addresses.",
        )
            .into_response();
    }

    for hdr_name in ["x-forwarded-for", "x-real-ip", "client-ip"] {
        if let Some(val) = headers.get(hdr_name).and_then(|v| v.to_str().ok()) {
            let first = val.split(',').next().unwrap_or("").trim();
            if !first.is_empty() && !is_private_lan_ip(first) {
                return (
                    StatusCode::FORBIDDEN,
                    "Forbidden: Requests allowed only from private LAN addresses.",
                )
                    .into_response();
            }
        }
    }

    if req.method() == Method::OPTIONS {
        let mut resp = Response::new(Body::empty());
        *resp.status_mut() = StatusCode::NO_CONTENT;
        attach_cors(resp.headers_mut());
        return resp;
    }

    let mut resp = next.run(req).await;
    attach_cors(resp.headers_mut());
    resp
}

fn attach_cors(h: &mut HeaderMap) {
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*".parse().unwrap());
    h.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        "GET, POST, HEAD, OPTIONS".parse().unwrap(),
    );
    h.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        "Range, Content-Type, Authorization, X-Requested-With"
            .parse()
            .unwrap(),
    );
}

fn target_from_query(q: &HashMap<String, String>) -> Option<String> {
    q.get("file")
        .or_else(|| q.get("path"))
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
}

fn expected_pin_token(pin: &str) -> String {
    let mut h = Sha256::new();
    h.update(format!("{}_netflixxy_phone_pin_salt", pin).as_bytes());
    hex::encode(h.finalize())
}

fn is_pin_authorized(headers: &HeaderMap) -> bool {
    let settings = store::get_settings();
    let pin = if settings.phone_mode_pin.is_empty() {
        "1234"
    } else {
        settings.phone_mode_pin.as_str()
    };
    let expected = expected_pin_token(pin);
    let cookie_hdr = headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    for part in cookie_hdr.split(';') {
        let mut kv = part.splitn(2, '=');
        let k = kv.next().unwrap_or("").trim();
        let v = kv.next().unwrap_or("").trim();
        if k == "netflixxy_pin" && urlencoding::decode(v).ok().as_deref() == Some(expected.as_str())
        {
            return true;
        }
    }
    false
}

fn find_library_item(id_or_path: &str) -> Option<Value> {
    if id_or_path.is_empty() {
        return None;
    }
    let lib = store::get_library();
    for m in &lib.movies {
        if m.id == id_or_path || m.file_path == id_or_path {
            return serde_json::to_value(m).ok();
        }
    }
    for s in lib.series.iter().chain(lib.anime.iter()) {
        if s.id == id_or_path {
            return serde_json::to_value(s).ok();
        }
        for eps in s.seasons.values() {
            for ep in eps {
                if ep.id == id_or_path || ep.file_path == id_or_path {
                    if let Ok(mut val) = serde_json::to_value(ep) {
                        if let Some(obj) = val.as_object_mut() {
                            obj.insert("seriesTitle".to_string(), Value::from(s.title.clone()));
                            obj.insert(
                                "title".to_string(),
                                Value::from(format!(
                                    "{} - S{}:E{} • {}",
                                    s.title, ep.season, ep.episode, ep.title
                                )),
                            );
                        }
                        return Some(val);
                    }
                }
            }
        }
    }
    if Path::new(id_or_path).exists() {
        let title = Path::new(id_or_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Video")
            .to_string();
        return Some(json!({
            "id": id_or_path,
            "title": title,
            "filePath": id_or_path
        }));
    }
    None
}

async fn handle_hls_js() -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=604800"),
        ],
        HLS_MIN_JS,
    )
        .into_response()
}

async fn handle_pin_page() -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        render_pin_html(),
    )
        .into_response()
}

async fn handle_verify_pin(headers: HeaderMap, body: bytes::Bytes) -> Response {
    let raw = String::from_utf8_lossy(&body);
    let ctype = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let pin = if ctype.contains("application/json") {
        serde_json::from_str::<Value>(&raw)
            .ok()
            .and_then(|v| v.get("pin").and_then(|p| p.as_str()).map(|s| s.to_string()))
            .unwrap_or_default()
    } else {
        raw.split('&')
            .filter_map(|p| p.split_once('='))
            .find(|(k, _)| *k == "pin")
            .and_then(|(_, v)| urlencoding::decode(v).ok().map(|s| s.into_owned()))
            .unwrap_or_default()
    };

    let settings = store::get_settings();
    let configured = if settings.phone_mode_pin.trim().is_empty() {
        "1234".to_string()
    } else {
        settings.phone_mode_pin.trim().to_string()
    };

    if pin.trim() == configured {
        let token = expected_pin_token(&configured);
        (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "application/json; charset=utf-8".to_string()),
                (
                    header::SET_COOKIE,
                    format!(
                        "netflixxy_pin={}; Path=/; HttpOnly; SameSite=Lax; Max-Age=2592000",
                        token
                    ),
                ),
            ],
            json!({ "success": true }).to_string(),
        )
            .into_response()
    } else {
        (
            StatusCode::UNAUTHORIZED,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            json!({ "error": "Incorrect PIN" }).to_string(),
        )
            .into_response()
    }
}

async fn handle_rescan(method: Method, headers: HeaderMap) -> Response {
    if method == Method::GET && !is_pin_authorized(&headers) {
        return (StatusCode::FOUND, [(header::LOCATION, "/pin")], "").into_response();
    }
    if method != Method::POST {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    if !is_pin_authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            json!({ "error": "PIN authorization required" }).to_string(),
        )
            .into_response();
    }
    if IS_LIBRARY_SCANNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return (
            StatusCode::CONFLICT,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            json!({ "error": "Library rescan already in progress" }).to_string(),
        )
            .into_response();
    }

    let settings = store::get_settings();
    let res = scanner::scan_library(&settings, false, None, |_| {}).await;
    store::save_library(&res);
    preview_gen::enqueue_library(&res);
    IS_LIBRARY_SCANNING.store(false, Ordering::SeqCst);

    let safe = json!({
        "success": true,
        "moviesCount": res.movies.len(),
        "seriesCount": res.series.len(),
        "animeCount": res.anime.len(),
        "totalVideos": res.movies.len() + res.series.len() + res.anime.len(),
        "scannedAt": chrono::Utc::now().to_rfc3339()
    });
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        safe.to_string(),
    )
        .into_response()
}

async fn handle_api_library() -> Response {
    let lib = store::get_library();
    let all_prog = store::get_all_progress();

    let movies: Vec<Value> = lib
        .movies
        .iter()
        .filter_map(|m| {
            let mut v = serde_json::to_value(m).ok()?;
            let p = all_prog
                .get(&m.file_path)
                .and_then(|e| serde_json::to_value(e).ok())
                .unwrap_or(Value::Null);
            v.as_object_mut()?.insert("progress".to_string(), p);
            Some(v)
        })
        .collect();

    let attach_shows = |shows: &[crate::models::SeriesItem]| -> Vec<Value> {
        shows
            .iter()
            .filter_map(|s| {
                let mut sv = serde_json::to_value(s).ok()?;
                let mut seasons_obj = serde_json::Map::new();
                for (sn, eps) in &s.seasons {
                    let eps_arr: Vec<Value> = eps
                        .iter()
                        .filter_map(|ep| {
                            let mut ev = serde_json::to_value(ep).ok()?;
                            let p = all_prog
                                .get(&ep.file_path)
                                .and_then(|e| serde_json::to_value(e).ok())
                                .unwrap_or(Value::Null);
                            ev.as_object_mut()?.insert("progress".to_string(), p);
                            Some(ev)
                        })
                        .collect();
                    seasons_obj.insert(sn.clone(), Value::Array(eps_arr));
                }
                let obj = sv.as_object_mut()?;
                obj.insert("seasons".to_string(), Value::Object(seasons_obj));
                obj.insert("progress".to_string(), Value::Null);
                Some(sv)
            })
            .collect()
    };

    let payload = json!({
        "movies": movies,
        "series": attach_shows(&lib.series),
        "anime": attach_shows(&lib.anime),
    });
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        payload.to_string(),
    )
        .into_response()
}

async fn handle_api_progress_root(
    method: Method,
    Query(q): Query<HashMap<String, String>>,
    body: bytes::Bytes,
) -> Response {
    if method == Method::POST {
        let Ok(data) = serde_json::from_slice::<Value>(&body) else {
            return (
                StatusCode::BAD_REQUEST,
                json!({ "error": "Invalid JSON" }).to_string(),
            )
                .into_response();
        };
        let mut target_path = data
            .get("filePath")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        if target_path.is_none() {
            if let Some(id) = data.get("id").and_then(|v| v.as_str()) {
                if let Some(it) = find_library_item(id) {
                    target_path = it
                        .get("filePath")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                }
            }
        }
        let Some(tp) = target_path else {
            return (
                StatusCode::BAD_REQUEST,
                [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
                json!({ "error": "Missing target file path or valid id" }).to_string(),
            )
                .into_response();
        };
        let saved = store::save_progress(
            &tp,
            ProgressSaveInput {
                current_time: data.get("currentTime").and_then(|v| v.as_f64()),
                duration: data.get("duration").and_then(|v| v.as_f64()),
                completed: data.get("completed").and_then(|v| v.as_bool()),
                sub_delay: None,
                immediate_flush: None,
            },
        );
        if let Ok(g) = ON_PROGRESS_CB.lock() {
            if let Some(ref cb) = *g {
                cb(tp, saved.clone());
            }
        }
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            json!({ "ok": true, "progress": saved }).to_string(),
        )
            .into_response();
    }

    let req_id = q.get("id").or_else(|| q.get("file")).cloned();
    if let Some(id) = req_id {
        return get_progress_response(&id);
    }
    (
        StatusCode::BAD_REQUEST,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        json!({ "error": "Missing id parameter" }).to_string(),
    )
        .into_response()
}

async fn handle_api_progress_id(AxumPath(id): AxumPath<String>) -> Response {
    let decoded = urlencoding::decode(&id)
        .map(|s| s.into_owned())
        .unwrap_or(id);
    get_progress_response(&decoded)
}

fn get_progress_response(req_id: &str) -> Response {
    let mut target_path = req_id.to_string();
    if let Some(it) = find_library_item(req_id) {
        if let Some(fp) = it.get("filePath").and_then(|v| v.as_str()) {
            target_path = fp.to_string();
        }
    }
    let body = match store::get_progress(&target_path) {
        Some(p) => serde_json::to_string(&p).unwrap_or_else(|_| "{}".to_string()),
        None => json!({ "currentTime": 0, "duration": 0, "percentage": 0, "completed": false })
            .to_string(),
    };
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        body,
    )
        .into_response()
}

async fn handle_api_media_info(AxumPath(id): AxumPath<String>) -> Response {
    let decoded = urlencoding::decode(&id)
        .map(|s| s.into_owned())
        .unwrap_or(id);
    let mut target_path = decoded.clone();
    if let Some(it) = find_library_item(&decoded) {
        if let Some(fp) = it.get("filePath").and_then(|v| v.as_str()) {
            target_path = fp.to_string();
        }
    }
    if target_path.is_empty() || !Path::new(&target_path).exists() {
        return (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            json!({ "error": "File not found" }).to_string(),
        )
            .into_response();
    }
    let details = get_media_details(&target_path).await;
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        serde_json::to_string(&details).unwrap_or_else(|_| "{}".to_string()),
    )
        .into_response()
}

async fn handle_watch_root(Query(q): Query<HashMap<String, String>>) -> Response {
    let media_id = q.get("id").map(|s| s.as_str()).unwrap_or("");
    render_watch_for_id(media_id).await
}

async fn handle_watch_id(AxumPath(id): AxumPath<String>) -> Response {
    let decoded = urlencoding::decode(&id)
        .map(|s| s.into_owned())
        .unwrap_or(id);
    render_watch_for_id(&decoded).await
}

async fn render_watch_for_id(media_id: &str) -> Response {
    let Some(mut item) = find_library_item(media_id) else {
        return (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            r#"<h1 style="color:#fff;background:#141414;padding:40px;font-family:sans-serif;">Video not found. <a href="/" style="color:#e50914;">Return to library</a></h1>"#,
        )
            .into_response();
    };

    // Resolve series resume episode if needed
    if item.get("seasons").is_some() && item.get("filePath").is_none() {
        let all_prog = store::get_all_progress();
        if let Ok(series) = serde_json::from_value::<crate::models::SeriesItem>(item.clone()) {
            let mut s_nums: Vec<i32> = series
                .seasons
                .keys()
                .filter_map(|k| k.parse::<i32>().ok())
                .collect();
            s_nums.sort();
            let mut all_eps = Vec::new();
            for sn in s_nums {
                if let Some(eps) = series.seasons.get(&sn.to_string()) {
                    let mut sorted = eps.clone();
                    sorted.sort_by_key(|e| e.episode);
                    all_eps.extend(sorted);
                }
            }
            if !all_eps.is_empty() {
                let mut watched: Vec<(usize, ProgressEntry)> = all_eps
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, ep)| {
                        all_prog.get(&ep.file_path).and_then(|p| {
                            if p.updated_at > 0 || p.current_time > 5.0 || p.completed {
                                Some((idx, p.clone()))
                            } else {
                                None
                            }
                        })
                    })
                    .collect();

                let chosen = if watched.is_empty() {
                    all_eps.first()
                } else {
                    watched.sort_by_key(|(_, p)| std::cmp::Reverse(p.updated_at));
                    let (idx, ref p) = watched[0];
                    let watched_95 = p.completed
                        || p.percentage >= 95
                        || (p.duration > 0.0 && p.current_time / p.duration >= 0.95);
                    if watched_95 && idx + 1 < all_eps.len() {
                        Some(&all_eps[idx + 1])
                    } else {
                        Some(&all_eps[idx])
                    }
                };

                if let Some(ep) = chosen {
                    if let Ok(mut ev) = serde_json::to_value(ep) {
                        if let Some(obj) = ev.as_object_mut() {
                            obj.insert("seriesId".to_string(), Value::from(series.id.clone()));
                            obj.insert(
                                "seriesTitle".to_string(),
                                Value::from(series.title.clone()),
                            );
                            obj.insert(
                                "title".to_string(),
                                Value::from(format!(
                                    "{} - S{}:E{} • {}",
                                    series.title, ep.season, ep.episode, ep.title
                                )),
                            );
                        }
                        item = ev;
                    }
                }
            }
        }
    }

    let fp = item
        .get("filePath")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if fp.is_empty() || !Path::new(&fp).exists() {
        return (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            r#"<h1 style="color:#fff;background:#141414;padding:40px;font-family:sans-serif;">Video not found. <a href="/" style="color:#e50914;">Return to library</a></h1>"#,
        )
            .into_response();
    }

    let item_id = item.get("id").and_then(|v| v.as_str()).unwrap_or("");
    let lib = store::get_library();
    let mut next_ep: Option<Value> = None;
    'outer: for s in lib.series.iter().chain(lib.anime.iter()) {
        let mut s_nums: Vec<i32> = s
            .seasons
            .keys()
            .filter_map(|k| k.parse::<i32>().ok())
            .collect();
        s_nums.sort();
        let mut all_eps = Vec::new();
        for sn in s_nums {
            if let Some(eps) = s.seasons.get(&sn.to_string()) {
                let mut sorted = eps.clone();
                sorted.sort_by_key(|e| e.episode);
                all_eps.extend(sorted);
            }
        }
        if let Some(idx) = all_eps
            .iter()
            .position(|e| e.file_path == fp || e.id == item_id)
        {
            if idx + 1 < all_eps.len() {
                next_ep = serde_json::to_value(&all_eps[idx + 1]).ok();
                break 'outer;
            }
        }
    }

    let init_prog = store::get_progress(&fp).map(|p| p.current_time).unwrap_or(0.0);
    let details = get_media_details(&fp).await;
    let html = render_player_html(&item, init_prog, &details, next_ep.as_ref());
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        html,
    )
        .into_response()
}

async fn handle_video_route(AxumPath(id): AxumPath<String>, headers: HeaderMap) -> Response {
    let decoded = urlencoding::decode(&id)
        .map(|s| s.into_owned())
        .unwrap_or(id);
    let mut resolved = decoded.clone();
    if let Some(it) = find_library_item(&decoded) {
        if let Some(fp) = it.get("filePath").and_then(|v| v.as_str()) {
            resolved = fp.to_string();
        }
    }
    if resolved.is_empty() || !Path::new(&resolved).exists() {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    }
    let details = get_media_details(&resolved).await;
    if !details.is_direct_playable {
        let loc = format!(
            "/hls/playlist.m3u8?file={}&player=phone",
            urlencoding::encode(&resolved)
        );
        return (StatusCode::FOUND, [(header::LOCATION, loc)], "").into_response();
    }
    serve_range_file(&resolved, &headers).await
}

async fn handle_thumb(Query(q): Query<HashMap<String, String>>) -> Response {
    let mut resolved = target_from_query(&q).unwrap_or_default();
    if resolved.is_empty() {
        if let Some(id) = q.get("id") {
            if let Some(it) = find_library_item(id) {
                resolved = it
                    .get("poster")
                    .and_then(|v| v.as_str())
                    .or_else(|| it.get("filePath").and_then(|v| v.as_str()))
                    .unwrap_or("")
                    .to_string();
            }
        }
    }

    if !resolved.is_empty() && !Path::new(&resolved).exists() {
        if let Some(caps) = RE_LEGACY_DATA_PATH.captures(&resolved) {
            let folder = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let fname = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            let cand = store::get_paths()
                .app_data_dir
                .join(folder)
                .join(fname);
            if cand.exists() {
                resolved = cand.to_string_lossy().to_string();
            }
        }
    }

    if resolved.is_empty() || !Path::new(&resolved).exists() {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    }

    let ext = Path::new(&resolved)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{}", s.to_lowercase()))
        .unwrap_or_default();
    let mut thumb_path = resolved.clone();

    if [".mp4", ".mkv", ".avi", ".webm", ".mov"].contains(&ext.as_str()) {
        let (sz, mt) = fs::metadata(&resolved)
            .map(|m| {
                let mt = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs_f64() * 1000.0)
                    .unwrap_or(0.0);
                (m.len(), mt)
            })
            .unwrap_or((0, 0.0));

        // Fast cached thumb lookup before cloning the library or invoking ffmpeg.
        let cached_fp = resolved.clone();
        if let Ok(Some(cached_path)) = tokio::task::spawn_blocking(move || {
            thumbnails::get_cached_thumbnail_sync(&cached_fp, sz, mt)
        })
        .await
        {
            thumb_path = cached_path;
        } else {
            let lib = store::get_library();
            if let Some(m) = lib
                .movies
                .iter()
                .find(|m| m.file_path == resolved)
                .and_then(|m| m.poster.as_ref())
                .filter(|p| Path::new(p).exists())
            {
                thumb_path = m.clone();
            } else if let Some(gen_p) = thumbnails::generate_thumbnail(&resolved, sz, mt).await {
                thumb_path = gen_p;
            } else if let Some(s) = lib.series.iter().chain(lib.anime.iter()).find(|s| {
                s.seasons
                    .values()
                    .any(|eps| eps.iter().any(|ep| ep.file_path == resolved))
            }) {
                if let Some(bd) = s.backdrop.as_ref().filter(|p| Path::new(p).exists()) {
                    thumb_path = bd.clone();
                } else if let Some(ps) = s.poster.as_ref().filter(|p| Path::new(p).exists()) {
                    thumb_path = ps.clone();
                }
            }
        }
    }

    if !Path::new(&thumb_path).exists() {
        return (StatusCode::NOT_FOUND, "Thumbnail unavailable").into_response();
    }
    let t_ext = Path::new(&thumb_path)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    let ctype = match t_ext.as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        _ => "image/jpeg",
    };
    serve_whole_file(&thumb_path, ctype, Some("public, max-age=86400")).await
}

async fn handle_preview(Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(video_id) = q.get("id") else {
        return (StatusCode::BAD_REQUEST, "Missing video id").into_response();
    };
    let time = q
        .get("time")
        .and_then(|t| t.parse::<f64>().ok())
        .unwrap_or(0.0);
    let frame_idx = q
        .get("frame")
        .and_then(|f| f.parse::<usize>().ok())
        .unwrap_or_else(|| ((time / 10.0).floor() as usize + 1).max(1));
    let fname = format!("{:05}.jpg", frame_idx);
    let fpath = store::get_paths()
        .previews_cache_dir
        .join(video_id)
        .join(fname);
    if fpath.exists() {
        serve_whole_file(
            &fpath.to_string_lossy(),
            "image/jpeg",
            Some("public, max-age=86400"),
        )
        .await
    } else {
        (StatusCode::NOT_FOUND, "Frame not available").into_response()
    }
}

fn sub_cache_path(target_file: &str, stream_index: i32) -> PathBuf {
    let hash = sha256_32(&format!("{}::stream_{}", target_file, stream_index));
    store::get_paths()
        .subtitles_cache_dir
        .join(format!("{}.vtt", hash))
}

fn has_valid_sub_cache(p: &Path) -> bool {
    fs::metadata(p).map(|m| m.len() > 10).unwrap_or(false)
}

async fn run_ffmpeg_sub_cmd(target_file: &str, args: Vec<String>, low_priority: bool) -> bool {
    let tf = target_file.to_string();
    tokio::task::spawn_blocking(move || {
        let mut cmd = if low_priority {
            low_priority_hidden_command(&get_ffmpeg_path())
        } else {
            hidden_command(&get_ffmpeg_path())
        };
        cmd.args(&args);
        let Ok(mut child) = cmd.spawn() else {
            return false;
        };
        let pid = child.id();
        if low_priority {
            if let Ok(mut g) = ACTIVE_PREWARM_SUB_PID.lock() {
                *g = Some((tf.clone(), pid));
            }
        }
        let ok = child.wait().map(|s| s.success()).unwrap_or(false);
        if let Ok(mut g) = ACTIVE_PREWARM_SUB_PID.lock() {
            if g.as_ref().map(|(_, p)| *p == pid).unwrap_or(false) {
                *g = None;
            }
        }
        ok
    })
    .await
    .unwrap_or(false)
}

#[derive(Clone)]
struct SharedFuture<T: Clone + Send + Sync + 'static> {
    rx: tokio::sync::watch::Receiver<Option<T>>,
}

impl<T: Clone + Send + Sync + 'static> SharedFuture<T> {
    fn new(rx: oneshot::Receiver<T>) -> Self {
        let (tx, w_rx) = tokio::sync::watch::channel(None);
        tauri::async_runtime::spawn(async move {
            if let Ok(val) = rx.await {
                let _ = tx.send(Some(val));
            }
        });
        Self { rx: w_rx }
    }

    async fn await_val(mut self) -> Option<T> {
        loop {
            if let Some(v) = self.rx.borrow().clone() {
                return Some(v);
            }
            if self.rx.changed().await.is_err() {
                return None;
            }
        }
    }
}

async fn wait_shared(rx: SharedFuture<()>) {
    let _ = rx.await_val().await;
}

// Re-export cleaner pending maps using SharedFuture directly without Future trait poll traps
static PENDING_SUB_WAITERS: Lazy<tokio::sync::Mutex<HashMap<String, SharedFuture<()>>>> =
    Lazy::new(|| tokio::sync::Mutex::new(HashMap::new()));
static PENDING_SEG_WAITERS: Lazy<
    tokio::sync::Mutex<HashMap<String, SharedFuture<Result<String, String>>>>,
> = Lazy::new(|| tokio::sync::Mutex::new(HashMap::new()));

async fn extract_embedded_subtitles_single_pass_clean(
    target_file: &str,
    requested_stream_idx: Option<i32>,
    low_priority: bool,
) {
    let existing = { PENDING_SUB_WAITERS.lock().await.get(target_file).cloned() };
    if let Some(sh) = existing {
        wait_shared(sh).await;
        return;
    }

    if let Ok(mut g) = ACTIVE_PREWARM_SUB_PID.lock() {
        if let Some((ref old_file, pid)) = *g {
            if old_file != target_file {
                kill_pid(pid);
                *g = None;
            }
        }
    }

    let (tx, rx) = oneshot::channel::<()>();
    let sh = SharedFuture::new(rx);
    {
        PENDING_SUB_WAITERS
            .lock()
            .await
            .insert(target_file.to_string(), sh.clone());
    }

    let tf = target_file.to_string();
    tauri::async_runtime::spawn(async move {
        let details = get_media_details(&tf).await;
        let text_codecs: HashSet<&str> = [
            "subrip", "srt", "ass", "ssa", "webvtt", "mov_text", "text", "vtt",
        ]
        .into_iter()
        .collect();

        let mut candidates: Vec<(i32, PathBuf, PathBuf)> = Vec::new();
        let mut seen = HashSet::new();
        let pid = std::process::id();

        for t in &details.subtitle_tracks {
            if t.track_type != "embedded" {
                continue;
            }
            let Some(si) = t.stream_index else {
                continue;
            };
            let codec = t.codec.as_deref().unwrap_or("").to_lowercase();
            if !text_codecs.contains(codec.as_str()) && Some(si) != requested_stream_idx {
                continue;
            }
            let cp = sub_cache_path(&tf, si);
            if !has_valid_sub_cache(&cp) {
                let tmp = PathBuf::from(format!("{}.part.{}.vtt", cp.to_string_lossy(), pid));
                candidates.push((si, cp, tmp));
                seen.insert(si);
            }
        }

        if let Some(req_si) = requested_stream_idx {
            if !seen.contains(&req_si) {
                let cp = sub_cache_path(&tf, req_si);
                if !has_valid_sub_cache(&cp) {
                    let tmp = PathBuf::from(format!("{}.part.{}.vtt", cp.to_string_lossy(), pid));
                    candidates.push((req_si, cp, tmp));
                }
            }
        }

        if !candidates.is_empty() {
            let mut args = vec![
                "-v".to_string(),
                "error".to_string(),
                "-y".to_string(),
                "-vn".to_string(),
                "-an".to_string(),
                "-dn".to_string(),
                "-i".to_string(),
                tf.clone(),
            ];
            for (si, _, tmp) in &candidates {
                args.push("-map".to_string());
                args.push(format!("0:{}", si));
                args.push("-c:s".to_string());
                args.push("webvtt".to_string());
                args.push(tmp.to_string_lossy().to_string());
            }

            let ok = run_ffmpeg_sub_cmd(&tf, args, low_priority).await;
            for (_, cp, tmp) in &candidates {
                if ok && fs::metadata(tmp).map(|m| m.len() > 0).unwrap_or(false) {
                    let _ = fs::rename(tmp, cp);
                } else {
                    let _ = fs::remove_file(tmp);
                }
            }

            if let Some(req_si) = requested_stream_idx {
                let cp = sub_cache_path(&tf, req_si);
                if !has_valid_sub_cache(&cp) {
                    let tmp =
                        PathBuf::from(format!("{}.single.{}.vtt", cp.to_string_lossy(), pid));
                    let s_args = vec![
                        "-v".to_string(),
                        "error".to_string(),
                        "-y".to_string(),
                        "-vn".to_string(),
                        "-an".to_string(),
                        "-dn".to_string(),
                        "-i".to_string(),
                        tf.clone(),
                        "-map".to_string(),
                        format!("0:{}", req_si),
                        "-c:s".to_string(),
                        "webvtt".to_string(),
                        tmp.to_string_lossy().to_string(),
                    ];
                    let ok2 = run_ffmpeg_sub_cmd(&tf, s_args, low_priority).await;
                    if ok2 && fs::metadata(&tmp).map(|m| m.len() > 0).unwrap_or(false) {
                        let _ = fs::rename(&tmp, &cp);
                    } else {
                        let _ = fs::remove_file(&tmp);
                    }
                }
            }
        }

        PENDING_SUB_WAITERS.lock().await.remove(&tf);
        let _ = tx.send(());
    });

    wait_shared(sh).await;
}

fn srt_to_vtt(srt: &str) -> String {
    let cleaned = srt
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    format!("WEBVTT\n\n{}", RE_SRT_TS.replace_all(&cleaned, "$1.$2"))
}

fn ass_to_vtt(ass: &str) -> String {
    let mut out = vec!["WEBVTT".to_string(), String::new()];
    let mut in_events = false;
    let mut format_fields: Vec<String> = Vec::new();

    for line in ass.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_events = t.eq_ignore_ascii_case("[events]");
            continue;
        }
        if !in_events {
            continue;
        }
        if t.to_lowercase().starts_with("format:") {
            format_fields = t[7..]
                .split(',')
                .map(|s| s.trim().to_lowercase())
                .collect();
            continue;
        }
        if t.to_lowercase().starts_with("dialogue:") && !format_fields.is_empty() {
            let parts: Vec<&str> = t[9..].split(',').collect();
            if parts.len() >= format_fields.len() {
                let s_idx = format_fields.iter().position(|x| x == "start");
                let e_idx = format_fields.iter().position(|x| x == "end");
                let tx_idx = format_fields.iter().position(|x| x == "text");
                if let (Some(si), Some(ei), Some(ti)) = (s_idx, e_idx, tx_idx) {
                    let text_raw = parts[ti..].join(",");
                    let text = RE_ASS_TAG
                        .replace_all(&text_raw.replace("\\N", "\n").replace("\\n", "\n"), "")
                        .trim()
                        .to_string();
                    if !text.is_empty() {
                        out.push(format!(
                            "{} --> {}",
                            fmt_ass_ts(parts[si].trim()),
                            fmt_ass_ts(parts[ei].trim())
                        ));
                        out.push(text);
                        out.push(String::new());
                    }
                }
            }
        }
    }
    out.join("\n")
}

fn fmt_ass_ts(ts: &str) -> String {
    let segs: Vec<&str> = ts.split(':').collect();
    let h = segs.first().copied().unwrap_or("0");
    let m = segs.get(1).copied().unwrap_or("00");
    let sec_parts: Vec<&str> = segs.get(2).copied().unwrap_or("00").split('.').collect();
    let s = sec_parts.first().copied().unwrap_or("00");
    let cs_raw = sec_parts.get(1).copied().unwrap_or("0");
    let cs: String = format!("{:0<3}", cs_raw).chars().take(3).collect();
    format!("{:0>2}:{:0>2}:{:0>2}.{}", h, m, s, cs)
}

async fn handle_sub(Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(target_file) = target_from_query(&q) else {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    };
    if !Path::new(&target_file).exists() {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    }

    let stream_param = q.get("streamIndex").or_else(|| q.get("stream"));
    if let Some(sp) = stream_param.filter(|s| !s.is_empty()) {
        let Ok(stream_idx) = sp.parse::<i32>() else {
            return (StatusCode::BAD_REQUEST, "Invalid streamIndex").into_response();
        };
        let cached = sub_cache_path(&target_file, stream_idx);
        if has_valid_sub_cache(&cached) {
            return serve_whole_file(
                &cached.to_string_lossy(),
                "text/vtt; charset=utf-8",
                Some("public, max-age=86400"),
            )
            .await;
        }

        extract_embedded_subtitles_single_pass_clean(&target_file, Some(stream_idx), false).await;
        if has_valid_sub_cache(&cached) {
            return serve_whole_file(
                &cached.to_string_lossy(),
                "text/vtt; charset=utf-8",
                Some("public, max-age=86400"),
            )
            .await;
        }
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/vtt; charset=utf-8")],
            "WEBVTT\n\n",
        )
            .into_response();
    }

    // External subtitle file
    let video_param = q
        .get("video")
        .map(|s| s.as_str())
        .unwrap_or(&target_file);
    let ext = Path::new(&target_file)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{}", s.to_lowercase()))
        .unwrap_or_default();

    if ext == ".vtt" {
        return serve_whole_file(&target_file, "text/vtt; charset=utf-8", None).await;
    }

    let hash = sha256_32(&format!("{}::{}", video_param, target_file));
    let cached = store::get_paths()
        .subtitles_cache_dir
        .join(format!("{}.vtt", hash));
    if has_valid_sub_cache(&cached) {
        return serve_whole_file(
            &cached.to_string_lossy(),
            "text/vtt; charset=utf-8",
            Some("public, max-age=86400"),
        )
        .await;
    }

    if matches!(ext.as_str(), ".srt" | ".ass" | ".ssa") {
        let Ok(content) = fs::read_to_string(&target_file) else {
            return (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "text/vtt; charset=utf-8")],
                "WEBVTT\n\n",
            )
                .into_response();
        };
        let vtt = if ext == ".srt" {
            srt_to_vtt(&content)
        } else {
            ass_to_vtt(&content)
        };
        let _ = fs::write(&cached, &vtt);
        return (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "text/vtt; charset=utf-8"),
                (header::CACHE_CONTROL, "public, max-age=86400"),
            ],
            vtt,
        )
            .into_response();
    }

    let tmp = PathBuf::from(format!("{}.part.vtt", cached.to_string_lossy()));
    let tf_clone = target_file.clone();
    let tmp_clone = tmp.clone();
    let ok = tokio::task::spawn_blocking(move || {
        hidden_command(&get_ffmpeg_path())
            .args([
                "-v",
                "error",
                "-y",
                "-i",
                &tf_clone,
                "-c:s",
                "webvtt",
                &tmp_clone.to_string_lossy(),
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
    .await
    .unwrap_or(false);

    if ok && tmp.exists() {
        let _ = fs::rename(&tmp, &cached);
        return serve_whole_file(
            &cached.to_string_lossy(),
            "text/vtt; charset=utf-8",
            Some("public, max-age=86400"),
        )
        .await;
    }
    if let Ok(raw) = fs::read_to_string(&target_file) {
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/vtt; charset=utf-8")],
            srt_to_vtt(&raw),
        )
            .into_response();
    }
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/vtt; charset=utf-8")],
        "WEBVTT\n\n",
    )
        .into_response()
}

async fn handle_info(Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(target_file) = target_from_query(&q) else {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    };
    if !Path::new(&target_file).exists() {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    }

    let details = get_media_details(&target_file).await;
    let body = serde_json::to_string(&details).unwrap_or_else(|_| "{}".to_string());

    let text_codecs: HashSet<&str> = [
        "subrip", "srt", "ass", "ssa", "webvtt", "mov_text", "text", "vtt",
    ]
    .into_iter()
    .collect();
    let has_uncached = details.subtitle_tracks.iter().any(|t| {
        t.track_type == "embedded"
            && t.stream_index.is_some()
            && text_codecs.contains(t.codec.as_deref().unwrap_or("").to_lowercase().as_str())
            && !has_valid_sub_cache(&sub_cache_path(&target_file, t.stream_index.unwrap()))
    });

    if has_uncached {
        let tf = target_file.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            let already = PENDING_SUB_WAITERS.lock().await.contains_key(&tf);
            if !already {
                extract_embedded_subtitles_single_pass_clean(&tf, None, true).await;
            }
        });
    }

    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        body,
    )
        .into_response()
}

async fn handle_playback_status(Query(q): Query<HashMap<String, String>>) -> Response {
    let state = q.get("state").cloned().unwrap_or_default();
    if matches!(state.as_str(), "playing" | "loading" | "buffering") {
        preview_gen::pause_for_playback();
        thumbnails::pause_thumbnails();
    } else if matches!(state.as_str(), "paused" | "stopped") {
        preview_gen::resume_after_playback();
        thumbnails::resume_thumbnails();
    }
    if let Ok(g) = ON_PLAYBACK_STATUS_CB.lock() {
        if let Some(ref cb) = *g {
            cb(state.clone());
        }
    }
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        json!({ "ok": true, "state": state }).to_string(),
    )
        .into_response()
}

fn segment_hash(target_file: &str, audio_index: usize, start: f64, dur: f64, player: &str) -> String {
    let rs = (start * 1000.0).round() / 1000.0;
    let rd = (dur * 1000.0).round() / 1000.0;
    let p_tag = if player == "phone" { "phone_" } else { "" };
    sha256_32(&format!("{}_{}a{}_s{}_d{}", target_file, p_tag, audio_index, rs, rd))
}

async fn transcode_segment(
    player_key: &str,
    target_file: &str,
    audio_index: usize,
    start: f64,
    dur: f64,
    is_prefetch: bool,
) -> Result<String, String> {
    let hash = segment_hash(target_file, audio_index, start, dur, player_key);
    let hls_dir = &store::get_paths().hls_cache_dir;
    let seg_path = hls_dir.join(format!("{}.ts", hash));
    let done_marker = PathBuf::from(format!("{}.done", seg_path.to_string_lossy()));

    if seg_path.exists() && done_marker.exists() {
        return Ok(seg_path.to_string_lossy().to_string());
    }

    let seg_key = format!("{}_{}", player_key, hash);
    if let Some(sh) = { PENDING_SEG_WAITERS.lock().await.get(&seg_key).cloned() } {
        return sh.await_val().await.unwrap_or_else(|| Err("cancelled".into()));
    }

    if !is_prefetch {
        // Keep sequential/nearby prefetch work alive instead of killing an almost-finished segment.
        let kill_pf = {
            let mut g = ACTIVE_PREFETCH_JOBS.lock().unwrap();
            if let Some(cur) = g.get(player_key) {
                let nearby = cur.target_file == target_file
                    && cur.audio_index == audio_index
                    && (cur.start - start).abs() <= 40.0;
                if !nearby {
                    let pid = cur.pid;
                    g.remove(player_key);
                    Some(pid)
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(pid) = kill_pf {
            kill_pid(pid);
        }

        let kill_live = {
            let mut g = ACTIVE_LIVE_JOBS.lock().unwrap();
            if let Some(cur) = g.get(player_key) {
                let is_seq = cur.target_file == target_file
                    && cur.audio_index == audio_index
                    && start > cur.start
                    && (start - cur.start) <= 32.0;
                if !is_seq {
                    let pid = cur.pid;
                    g.remove(player_key);
                    Some(pid)
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(pid) = kill_live {
            kill_pid(pid);
        }
    } else {
        let kill_pf = {
            let mut g = ACTIVE_PREFETCH_JOBS.lock().unwrap();
            if let Some(cur) = g.get(player_key) {
                let far = cur.target_file != target_file
                    || cur.audio_index != audio_index
                    || (start - cur.start).abs() > 14.0;
                if far {
                    let pid = cur.pid;
                    g.remove(player_key);
                    Some(pid)
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(pid) = kill_pf {
            kill_pid(pid);
        }
    }

    let (tx, rx) = oneshot::channel::<Result<String, String>>();
    let sh = SharedFuture::new(rx);
    {
        PENDING_SEG_WAITERS
            .lock()
            .await
            .insert(seg_key.clone(), sh.clone());
    }

    let pk = player_key.to_string();
    let tf = target_file.to_string();
    tauri::async_runtime::spawn(async move {
        let _permit = HLS_TRANSCODE_SEM.acquire().await;
        if seg_path.exists() && done_marker.exists() {
            PENDING_SEG_WAITERS.lock().await.remove(&seg_key);
            let _ = tx.send(Ok(seg_path.to_string_lossy().to_string()));
            return;
        }
        let details = get_media_details(&tf).await;
        let v_codec = details.v_codec.to_lowercase();
        let is_h264 = matches!(v_codec.as_str(), "h264" | "avc" | "avc1");
        let selected_track = details
            .audio_tracks
            .iter()
            .find(|t| t.audio_index == audio_index)
            .or_else(|| details.audio_tracks.first());
        let track_codec = selected_track
            .map(|t| t.codec.to_lowercase())
            .unwrap_or_else(|| details.a_codec.to_lowercase());
        let track_is_aac = track_codec == "aac" || track_codec == "mp4a";
        let track_channels = selected_track.map(|t| t.channels).unwrap_or(2);
        let need_downmix = track_channels > 2 || pk == "phone";

        let audio_args: Vec<String> = if track_is_aac && !need_downmix {
            vec!["-c:a".into(), "copy".into()]
        } else {
            vec![
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                "160k".into(),
                "-ac".into(),
                "2".into(),
            ]
        };

        let tmp_path = store::get_paths()
            .hls_cache_dir
            .join(format!("{}.tmp.ts", hash));

        let mut args = vec![
            "-y".to_string(),
            "-ss".to_string(),
            start.to_string(),
            "-i".to_string(),
            tf.clone(),
            "-t".to_string(),
            dur.to_string(),
            "-output_ts_offset".to_string(),
            start.to_string(),
            "-muxdelay".to_string(),
            "0".to_string(),
            "-map".to_string(),
            "0:v:0".to_string(),
            "-map".to_string(),
            format!("0:a:{}?", audio_index),
        ];

        if is_h264 {
            args.extend(["-c:v".into(), "copy".into()]);
        } else {
            // Avoid -tune zerolatency so x264 uses multi-frame parallel threading (~35% faster on 10-bit HEVC).
            args.extend([
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "ultrafast".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-crf".into(),
                "23".into(),
                "-g".into(),
                "48".into(),
                "-sc_threshold".into(),
                "0".into(),
                "-threads".into(),
                "0".into(),
            ]);
        }
        args.extend(audio_args);
        if !is_h264 {
            args.extend(["-threads".into(), "0".into()]);
        }
        args.extend([
            "-sn".into(),
            "-f".into(),
            "mpegts".into(),
            tmp_path.to_string_lossy().to_string(),
        ]);

        let pk_c = pk.clone();
        let tf_c = tf.clone();
        let tmp_c = tmp_path.clone();
        let seg_c = seg_path.clone();
        let done_c = done_marker.clone();

        let res = tokio::task::spawn_blocking(move || {
            let mut cmd = hidden_command(&get_ffmpeg_path());
            cmd.args(&args);
            let mut child = cmd.spawn().map_err(|e| e.to_string())?;
            let pid = child.id();
            let job = ActiveJob {
                target_file: tf_c,
                start,
                audio_index,
                pid,
            };
            if is_prefetch {
                ACTIVE_PREFETCH_JOBS.lock().unwrap().insert(pk_c.clone(), job);
            } else {
                ACTIVE_LIVE_JOBS.lock().unwrap().insert(pk_c.clone(), job);
            }

            let status = child.wait();
            if is_prefetch {
                let mut g = ACTIVE_PREFETCH_JOBS.lock().unwrap();
                if g.get(&pk_c).map(|j| j.pid == pid).unwrap_or(false) {
                    g.remove(&pk_c);
                }
            } else {
                let mut g = ACTIVE_LIVE_JOBS.lock().unwrap();
                if g.get(&pk_c).map(|j| j.pid == pid).unwrap_or(false) {
                    g.remove(&pk_c);
                }
            }

            match status {
                Ok(st) if st.success() && tmp_c.exists() => {
                    fs::rename(&tmp_c, &seg_c).map_err(|e| e.to_string())?;
                    let _ = fs::write(&done_c, "1");
                    Ok(seg_c.to_string_lossy().to_string())
                }
                Ok(st) => {
                    let _ = fs::remove_file(&tmp_c);
                    Err(format!("FFmpeg exited with {:?}", st.code()))
                }
                Err(e) => {
                    let _ = fs::remove_file(&tmp_c);
                    Err(e.to_string())
                }
            }
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));

        PENDING_SEG_WAITERS.lock().await.remove(&seg_key);
        let ok = res.is_ok();
        let _ = tx.send(res);

        if ok && !is_prefetch {
            let next_start = start + dur;
            tauri::async_runtime::spawn(async move {
                prefetch_segments(pk, tf, audio_index, next_start, 5).await;
            });
        }
    });

    sh.await_val().await.unwrap_or_else(|| Err("cancelled".into()))
}

fn prefetch_segments(
    player_key: String,
    target_file: String,
    audio_index: usize,
    mut start_sec: f64,
    count: usize,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
    Box::pin(async move {
        let details = get_media_details(&target_file).await;
        for _ in 0..count {
            if start_sec >= details.duration {
                break;
            }
            let next_start = (start_sec * 1000.0).round() / 1000.0;
            let seg_dur = if next_start == 0.0 {
                details.duration.min(3.0)
            } else {
                10.0
            };
            let next_dur = (seg_dur.min(details.duration - next_start) * 1000.0).round() / 1000.0;
            if next_dur <= 0.1 {
                break;
            }
            if ACTIVE_LIVE_JOBS.lock().unwrap().contains_key(&player_key) {
                break;
            }
            if transcode_segment(&player_key, &target_file, audio_index, next_start, next_dur, true)
                .await
                .is_err()
            {
                break;
            }
            start_sec = next_start + next_dur;
        }
    })
}

async fn handle_hls_playlist(Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(target_file) = target_from_query(&q) else {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    };
    if !Path::new(&target_file).exists() {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    }
    let details = get_media_details(&target_file).await;
    let audio_index = q
        .get("audio")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let player = q.get("player").map(|s| s.as_str()).unwrap_or("main");
    let duration = if details.duration > 0.0 {
        details.duration
    } else {
        3600.0
    };

    let mut segments = Vec::new();
    let mut cur = 0.0;
    let first_dur = duration.min(3.0);
    segments.push((0.0, first_dur));
    cur += first_dur;
    while cur < duration {
        let dur = (duration - cur).min(10.0);
        segments.push((cur, dur));
        cur += dur;
    }

    let mut m3u8 = String::from("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:11\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n");
    for (s, d) in segments {
        m3u8.push_str(&format!("#EXTINF:{:.3},\n", d));
        m3u8.push_str(&format!(
            "/hls/segment.ts?file={}&start={:.3}&t={:.3}&audio={}&player={}\n",
            urlencoding::encode(&target_file),
            s,
            d,
            audio_index,
            urlencoding::encode(player)
        ));
    }
    m3u8.push_str("#EXT-X-ENDLIST\n");

    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/vnd.apple.mpegurl"),
            (header::CACHE_CONTROL, "no-cache, no-store, must-revalidate"),
        ],
        m3u8,
    )
        .into_response()
}

async fn handle_hls_segment(Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(target_file) = target_from_query(&q) else {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    };
    if !Path::new(&target_file).exists() {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    }
    let start = q
        .get("start")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);
    let audio_index = q
        .get("audio")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let player = q.get("player").map(|s| s.as_str()).unwrap_or("main");
    let seg_dur = q.get("t").and_then(|s| s.parse::<f64>().ok()).unwrap_or(6.0);

    match transcode_segment(player, &target_file, audio_index, start, seg_dur, false).await {
        Ok(seg_path) => {
            serve_whole_file(&seg_path, "video/mp2t", Some("public, max-age=86400")).await
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "Segment transcode failed").into_response(),
    }
}

async fn handle_stream(
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let Some(target_file) = target_from_query(&q) else {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    };
    if !Path::new(&target_file).exists() {
        return (StatusCode::NOT_FOUND, "File not found").into_response();
    }
    serve_range_file(&target_file, &headers).await
}

async fn serve_range_file(target_file: &str, headers: &HeaderMap) -> Response {
    let Ok(mut file) = tokio::fs::File::open(target_file).await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "Unable to open media").into_response();
    };
    let Ok(meta) = file.metadata().await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "Unable to stat media").into_response();
    };
    let file_size = meta.len();
    let ext = Path::new(target_file)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{}", s.to_lowercase()))
        .unwrap_or_default();

    let content_type = match ext.as_str() {
        ".webm" => "video/webm",
        ".mkv" => "video/x-matroska",
        ".mov" => "video/quicktime",
        _ => "video/mp4",
    };

    if let Some(range_hdr) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        let stripped = range_hdr.trim().strip_prefix("bytes=").unwrap_or("");
        if let Some((start_str, end_str)) = stripped.split_once('-') {
            let start = start_str.parse::<u64>().unwrap_or(0);
            let end = if end_str.is_empty() {
                file_size.saturating_sub(1)
            } else {
                end_str.parse::<u64>().unwrap_or(file_size.saturating_sub(1))
            };
            if start >= file_size || end >= file_size || start > end {
                return (
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    [(header::CONTENT_RANGE, format!("bytes */{}", file_size))],
                    "",
                )
                    .into_response();
            }
            let len = end - start + 1;
            if file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
                return (StatusCode::INTERNAL_SERVER_ERROR, "Seek error").into_response();
            }
            let limited = file.take(len);
            let stream = ReaderStream::with_capacity(limited, 512 * 1024);
            let body = Body::from_stream(stream);
            return Response::builder()
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_RANGE, format!("bytes {}-{}/{}", start, end, file_size))
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::CONTENT_LENGTH, len.to_string())
                .header(header::CONTENT_TYPE, content_type)
                .body(body)
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
        }
    }

    let stream = ReaderStream::with_capacity(file, 512 * 1024);
    let body = Body::from_stream(stream);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_LENGTH, file_size.to_string())
        .header(header::CONTENT_TYPE, content_type)
        .header(header::ACCEPT_RANGES, "bytes")
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn serve_whole_file(path: &str, content_type: &str, cache_ctrl: Option<&str>) -> Response {
    let Ok(file) = tokio::fs::File::open(path).await else {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    };
    let len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let stream = ReaderStream::new(file);
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, len.to_string());
    if let Some(cc) = cache_ctrl {
        builder = builder.header(header::CACHE_CONTROL, cc);
    }
    builder
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn handle_fallback(OriginalUri(uri): OriginalUri, headers: HeaderMap) -> Response {
    let pathname = uri.path();
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    if pathname == "/" || pathname == "/index.html" {
        let is_8080 = host.contains(":8080")
            || (!host.starts_with("127.0.0.1:39281") && !host.starts_with("localhost:39281"));
        let is_desktop_webview = ua.contains("Edg/") || ua.contains("Electron") || ua.contains("NetFlixxy");
        if is_8080 || !is_desktop_webview {
            return (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                    (header::CACHE_CONTROL, "no-cache"),
                ],
                render_library_html(),
            )
                .into_response();
        }
    }

    let dist_dir = get_dist_dir();
    let rel = pathname.trim_start_matches('/').replace("..", "");
    let mut target = dist_dir.join(if rel.is_empty() { "index.html" } else { &rel });
    if !target.exists() || target.is_dir() {
        target = dist_dir.join("index.html");
    }
    if target.exists() {
        let ext = target
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        let ctype = match ext.as_str() {
            "html" => "text/html; charset=utf-8",
            "js" => "application/javascript; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "json" => "application/json",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "ico" => "image/x-icon",
            "woff" => "font/woff",
            "woff2" => "font/woff2",
            "ttf" => "font/ttf",
            _ => "application/octet-stream",
        };
        return serve_whole_file(&target.to_string_lossy(), ctype, None).await;
    }

    (StatusCode::NOT_FOUND, "Not found").into_response()
}

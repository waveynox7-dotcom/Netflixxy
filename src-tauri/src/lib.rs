pub mod discord_rpc;
pub mod ffmpeg;
pub mod metadata;
pub mod models;
pub mod parser;
pub mod phone_pages;
pub mod preview_gen;
pub mod scanner;
pub mod store;
pub mod stream_server;
pub mod thumbnails;

use models::{LibraryData, MiniPlayerBounds, PhoneModeStatus, ProgressEntry, ProgressSaveInput, ScanReport, Settings, WatchedShow};
use once_cell::sync::Lazy;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalSize, Size, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RMENU;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, SetWindowsHookExW, TranslateMessage,
    KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static MINI_INIT_DATA: Lazy<Mutex<Option<Value>>> = Lazy::new(|| Mutex::new(None));
static MINI_OPENED_BY: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));
static IS_RIGHT_ALT_HELD: AtomicBool = AtomicBool::new(false);
static IS_QUITTING: AtomicBool = AtomicBool::new(false);
static POWER_BLOCKER_ACTIVE: AtomicBool = AtomicBool::new(false);
static LATEST_UPDATE_URL: Lazy<Mutex<Option<(String, String)>>> = Lazy::new(|| Mutex::new(None));
static DOWNLOADED_INSTALLER_PATH: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));
static GLOBAL_APP_HANDLE: Lazy<Mutex<Option<AppHandle>>> = Lazy::new(|| Mutex::new(None));

const BRIDGE_INIT_JS: &str = r#"
(function () {
  if (window.electronAPI) return;
  const invoke = (cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd, args || {});
  const onEvent = (eventName, cb) => {
    let unlistenFn = null;
    let cancelled = false;
    if (window.__TAURI__ && window.__TAURI__.event && window.__TAURI__.event.listen) {
      window.__TAURI__.event.listen(eventName, (ev) => cb(ev.payload)).then((fn) => {
        if (cancelled) fn(); else unlistenFn = fn;
      });
    } else if (window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.transformCallback) {
      const handlerId = window.__TAURI_INTERNALS__.transformCallback((ev) => cb(ev && ev.payload !== undefined ? ev.payload : ev));
      invoke('plugin:event|listen', { event: eventName, target: { kind: 'Any' }, handler: handlerId })
        .then((rid) => {
          if (cancelled) {
            invoke('plugin:event|unlisten', { event: eventName, eventId: rid }).catch(() => {});
          } else {
            unlistenFn = () => invoke('plugin:event|unlisten', { event: eventName, eventId: rid }).catch(() => {});
          }
        })
        .catch(() => {});
    }
    return () => {
      cancelled = true;
      if (unlistenFn) unlistenFn();
    };
  };

  window.electronAPI = {
    getLibrary: () => invoke('library_get'),
    getScanReport: () => invoke('library_scan_report'),
    scanLibrary: (options) => invoke('library_scan', { options: options || {} }),
    onScanProgress: (cb) => onEvent('scan:progress', cb),

    getSettings: () => invoke('settings_get'),
    saveSettings: (settings) => invoke('settings_save', { settings: settings || {} }),

    getProgress: (filePath) => invoke('progress_get', { filePath }),
    getAllProgress: () => invoke('progress_get_all'),
    saveProgress: (filePath, data) => invoke('progress_save', { filePath, data: data || {} }),
    onProgressUpdate: (cb) => onEvent('progress:update', cb),

    getWatchedShows: () => invoke('watched_get_all'),
    saveWatchedShow: (showData) => invoke('watched_save', { showData }),
    setWatchedRating: (id, rating) => invoke('watched_set_rating', { id, rating }),
    removeWatchedShow: (id) => invoke('watched_remove', { id }),

    openInExternalPlayer: (filePath) => invoke('player_external', { filePath }),
    generateThumbnail: (filePath) => invoke('thumbnail_generate', { filePath }),

    getStreamUrl: (filePath, start = 0, audio = 0) =>
      `http://127.0.0.1:39281/stream?file=${encodeURIComponent(filePath)}${start > 0 ? `&start=${Math.floor(start)}` : ''}${audio > 0 ? `&audio=${audio}` : ''}`,
    getHlsUrl: (filePath, audio = 0, player = 'main') =>
      `http://127.0.0.1:39281/hls/playlist.m3u8?file=${encodeURIComponent(filePath)}${audio > 0 ? `&audio=${audio}` : ''}&player=${player}`,
    notifyPlaybackStatus: (status) => {
      try {
        fetch(`http://127.0.0.1:39281/playback-status?state=${status}`).catch(() => {});
        invoke('player_playback_status', { status }).catch(() => {});
      } catch {}
    },
    getThumbUrl: (filePath) => `http://127.0.0.1:39281/thumb?file=${encodeURIComponent(filePath)}`,
    getSubUrl: (filePath, stream = null, videoPath = null) =>
      `http://127.0.0.1:39281/sub?file=${encodeURIComponent(filePath)}${stream !== null && stream !== undefined ? `&stream=${stream}` : ''}${videoPath ? `&video=${encodeURIComponent(videoPath)}` : ''}`,

    openSubtitleFile: () => invoke('dialog_open_subtitle_file'),
    getSubtitlePref: (mediaKey) => invoke('subtitles_get_pref', { mediaKey }),
    saveSubtitlePref: (mediaKey, pref) => invoke('subtitles_save_pref', { mediaKey, pref }),
    getCustomSubtitles: (filePath) => invoke('subtitles_get_custom_files', { filePath }),
    saveCustomSubtitles: (filePath, paths) => invoke('subtitles_save_custom_files', { filePath, paths: paths || [] }),
    getMediaInfo: (filePath) =>
      fetch(`http://127.0.0.1:39281/info?file=${encodeURIComponent(filePath)}`).then((r) => r.json()),

    hasPreviewFrames: (videoId) => invoke('preview_has_frames', { videoId }),
    getPreviewFrameUrl: (videoId, time) =>
      `http://127.0.0.1:39281/preview?id=${encodeURIComponent(videoId)}&time=${encodeURIComponent(time)}`,

    openMiniPlayer: (data) => invoke('mini_open', { data }),
    closeMiniPlayer: (data) => invoke('mini_close', { data }),
    getMiniInitData: () => invoke('mini_get_init_data'),
    syncVolume: (volData) => invoke('volume_sync', { volData }),
    onVolumeUpdate: (cb) => onEvent('volume:update', cb),
    onMiniCloseResume: (cb) => onEvent('mini:resumeMain', cb),
    onGlobalToggleMini: (cb) => onEvent('mini:toggleGlobal', cb),
    onRequestCloseMini: (cb) => onEvent('mini:requestClose', cb),

    checkForUpdates: () => invoke('updater_check'),
    downloadUpdate: () => invoke('updater_download'),
    quitAndInstallUpdate: () => invoke('updater_install'),
    getAppVersion: () => invoke('updater_version'),
    onUpdaterStatus: (cb) => onEvent('updater:status', cb),

    getPhoneModeStatus: () => invoke('phone_mode_get_status'),
    refreshPhoneMode: () => invoke('phone_mode_refresh'),
    togglePhoneMode: (enabled) => invoke('phone_mode_toggle', { enabled }),
    updatePhoneConfig: (data) => invoke('phone_mode_update_config', { data: data || {} }),

    updateDiscordPresence: (data) => invoke('discord_update_presence', { data }),
    setDiscordBrowsing: (data) => invoke('discord_set_browsing', { data: data || null }),
    clearDiscordPresence: () => invoke('discord_clear_presence')
  };
})();
"#;

fn enable_power_blocker() {
    if !POWER_BLOCKER_ACTIVE.swap(true, Ordering::SeqCst) {
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
        }
    }
}

fn disable_power_blocker() {
    if POWER_BLOCKER_ACTIVE.swap(false, Ordering::SeqCst) {
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

fn create_main_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    let builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("NetFlixxy")
        .inner_size(1366.0, 850.0)
        .min_inner_size(1024.0, 650.0)
        .visible(false)
        .maximized(true)
        .background_color(tauri::window::Color(20, 20, 20, 255))
        .additional_browser_args("--enable-experimental-web-platform-features")
        .initialization_script(BRIDGE_INIT_JS);

    let win = builder.build().map_err(|e| e.to_string())?;
    let _ = win.maximize();
    let _ = win.show();
    let _ = win.set_focus();

    let app_handle = app.clone();
    win.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed = event {
            if !IS_QUITTING.swap(true, Ordering::SeqCst) {
                if let Some(mini) = app_handle.get_webview_window("mini") {
                    let _ = mini.destroy();
                }
                store::flush_progress_now();
                discord_rpc::disconnect();
                disable_power_blocker();
                stream_server::set_phone_mode(false, 8080);
                app_handle.exit(0);
            }
        }
    });

    Ok(win)
}

fn open_mini_player_window(app: &AppHandle, data: Value) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("mini") {
        let _ = existing.destroy();
    }

    *MINI_INIT_DATA.lock().unwrap() = Some(data);
    if let Some(main_w) = app.get_webview_window("main") {
        let _ = main_w.hide();
    }

    let settings = store::get_settings();
    let (w, h, x, y) = if let Some(b) = settings.mini_player_bounds {
        let w = b.width.max(240) as f64;
        let h = ((w * 9.0 / 16.0).round()).max(135.0);
        (w, h, Some(b.x), Some(b.y))
    } else {
        let w: f64 = 480.0;
        let h = (w * 9.0 / 16.0).round();
        (w, h, None, None)
    };

    let url = WebviewUrl::App("index.html#/mini".into());
    let mut builder = WebviewWindowBuilder::new(app, "mini", url)
        .title("NetFlixxy")
        .inner_size(w, h)
        .min_inner_size(240.0, 135.0)
        .decorations(false)
        .resizable(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .background_color(tauri::window::Color(0, 0, 0, 255))
        .additional_browser_args("--enable-experimental-web-platform-features")
        .initialization_script(BRIDGE_INIT_JS);

    if let (Some(px), Some(py)) = (x, y) {
        builder = builder.position(px as f64, py as f64);
    }

    let mini = builder.build().map_err(|e| e.to_string())?;

    let app_handle = app.clone();
    let mini_clone = mini.clone();
    mini.on_window_event(move |event| match event {
        WindowEvent::Resized(new_size) => {
            let target_h = ((new_size.width as f64) * 9.0 / 16.0).round() as u32;
            if new_size.height != target_h && new_size.width >= 240 {
                let _ = mini_clone.set_size(Size::Physical(PhysicalSize {
                    width: new_size.width,
                    height: target_h.max(135),
                }));
            }
            save_mini_bounds(&mini_clone);
        }
        WindowEvent::Moved(_) => {
            save_mini_bounds(&mini_clone);
        }
        WindowEvent::CloseRequested { .. } => {
            save_mini_bounds(&mini_clone);
            if IS_QUITTING.load(Ordering::SeqCst) {
                return;
            }
            let cur_time = MINI_INIT_DATA
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|d| d.get("currentTime").and_then(|v| v.as_f64()))
                .unwrap_or(0.0);
            if let Some(main_w) = app_handle.get_webview_window("main") {
                let _ = main_w.show();
                let _ = main_w.set_focus();
                let _ = main_w.emit(
                    "mini:resumeMain",
                    json!({ "currentTime": cur_time, "isPlaying": false }),
                );
            }
        }
        _ => {}
    });

    Ok(())
}

fn save_mini_bounds(win: &WebviewWindow) {
    if let (Ok(pos), Ok(size)) = (win.outer_position(), win.inner_size()) {
        store::save_settings_patch(json!({
            "miniPlayerBounds": MiniPlayerBounds {
                x: pos.x,
                y: pos.y,
                width: size.width,
                height: size.height
            }
        }));
    }
}

fn register_mini_shortcut(app: &AppHandle) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let settings = store::get_settings();
    let shortcut = if settings.mini_player_shortcut.trim().is_empty() {
        "CommandOrControl+M".to_string()
    } else {
        settings.mini_player_shortcut
    };
    let app_handle = app.clone();
    let _ = gs.on_shortcut(shortcut.as_str(), move |_app, _sc, event| {
        if event.state == ShortcutState::Pressed {
            if let Some(mini) = app_handle.get_webview_window("mini") {
                *MINI_OPENED_BY.lock().unwrap() = None;
                let _ = mini.emit("mini:requestClose", ());
            } else if let Some(main_w) = app_handle.get_webview_window("main") {
                *MINI_OPENED_BY.lock().unwrap() = Some("ctrl_m".to_string());
                let _ = main_w.emit("mini:toggleGlobal", ());
            }
        }
    });
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        if kb.vkCode == VK_RMENU as u32 {
            let msg = wparam as u32;
            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                if !IS_RIGHT_ALT_HELD.swap(true, Ordering::SeqCst) {
                    if let Some(app) = GLOBAL_APP_HANDLE.lock().unwrap().as_ref() {
                        if app.get_webview_window("mini").is_none() {
                            *MINI_OPENED_BY.lock().unwrap() = Some("alt".to_string());
                            if let Some(main_w) = app.get_webview_window("main") {
                                let _ = main_w.emit("mini:toggleGlobal", ());
                            }
                        }
                    }
                }
            } else if msg == WM_KEYUP || msg == WM_SYSKEYUP {
                IS_RIGHT_ALT_HELD.store(false, Ordering::SeqCst);
                let opened_by_alt = {
                    let mut g = MINI_OPENED_BY.lock().unwrap();
                    if g.as_deref() == Some("alt") {
                        *g = None;
                        true
                    } else {
                        false
                    }
                };
                if opened_by_alt {
                    if let Some(app) = GLOBAL_APP_HANDLE.lock().unwrap().as_ref() {
                        if let Some(mini) = app.get_webview_window("mini") {
                            let _ = mini.emit("mini:requestClose", ());
                        }
                    }
                }
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

fn start_right_alt_hook() {
    std::thread::spawn(|| unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), std::ptr::null_mut(), 0);
        if !hook.is_null() {
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    });
}

// ==================== Tauri Commands ====================

#[tauri::command]
fn library_get() -> LibraryData {
    store::get_library()
}

#[tauri::command]
fn library_scan_report() -> ScanReport {
    store::get_scan_report()
}

#[tauri::command]
async fn library_scan(app: AppHandle, options: Option<Value>) -> LibraryData {
    let settings = store::get_settings();
    let shows_only = options
        .as_ref()
        .map(|o| {
            o.get("showsOnly").and_then(|v| v.as_bool()).unwrap_or(false)
                || o.get("type").and_then(|v| v.as_str()) == Some("shows")
        })
        .unwrap_or(false);
    let existing = store::get_library();
    let app_clone = app.clone();
    let result = scanner::scan_library(&settings, shows_only, Some(&existing), move |prog| {
        if let Some(main_w) = app_clone.get_webview_window("main") {
            let _ = main_w.emit("scan:progress", prog);
        }
    })
    .await;
    store::save_library(&result);
    preview_gen::enqueue_library(&result);
    result
}

#[tauri::command]
fn settings_get() -> Settings {
    store::get_settings()
}

#[tauri::command]
fn settings_save(app: AppHandle, settings: Value) -> Settings {
    let saved = store::save_settings_patch(settings.clone());
    register_mini_shortcut(&app);
    if settings.get("phoneModeEnabled").is_some() {
        stream_server::set_phone_mode(saved.phone_mode_enabled, saved.phone_mode_port);
    }
    if settings.get("discordRpcEnabled").is_some() {
        discord_rpc::set_enabled(saved.discord_rpc_enabled);
    }
    if settings.get("discordClientId").is_some() {
        discord_rpc::set_client_id(&saved.discord_client_id);
    }
    saved
}

#[tauri::command]
fn progress_get(file_path: String) -> Option<ProgressEntry> {
    store::get_progress(&file_path)
}

#[tauri::command]
fn progress_get_all() -> HashMap<String, ProgressEntry> {
    store::get_all_progress()
}

#[tauri::command]
fn progress_save(file_path: String, data: ProgressSaveInput) -> ProgressEntry {
    store::save_progress(&file_path, data)
}

#[tauri::command]
fn watched_get_all() -> Vec<WatchedShow> {
    store::get_watched_shows()
}

#[tauri::command]
fn watched_save(show_data: Value) -> Option<WatchedShow> {
    store::save_watched_show(show_data)
}

#[tauri::command]
fn watched_set_rating(id: String, rating: Value) -> Option<WatchedShow> {
    store::set_watched_rating(&id, rating)
}

#[tauri::command]
fn watched_remove(id: String) -> Vec<WatchedShow> {
    store::remove_watched_show(&id)
}

#[tauri::command]
fn player_external(file_path: String) -> bool {
    let settings = store::get_settings();
    let mut player = if settings.external_player_path.trim().is_empty() {
        "vlc".to_string()
    } else {
        settings.external_player_path
    };
    if player.eq_ignore_ascii_case("vlc") {
        for cand in [
            r"C:\Program Files\VideoLAN\VLC\vlc.exe",
            r"C:\Program Files (x86)\VideoLAN\VLC\vlc.exe",
        ] {
            if Path::new(cand).exists() {
                player = cand.to_string();
                break;
            }
        }
    }
    let start_arg = store::get_progress(&file_path)
        .filter(|p| p.current_time > 5.0 && !p.completed)
        .map(|p| format!("--start-time={}", p.current_time.floor() as i64));

    std::thread::spawn(move || {
        let mut cmd = std::process::Command::new(&player);
        cmd.arg(&file_path);
        if let Some(ref sa) = start_arg {
            cmd.arg(sa);
        }
        cmd.creation_flags(CREATE_NO_WINDOW);
        if cmd.spawn().is_err() {
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", &file_path])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    });
    true
}

#[tauri::command]
async fn thumbnail_generate(file_path: String) -> Option<String> {
    thumbnails::generate_thumbnail(&file_path, 0, 0.0).await
}

#[tauri::command]
async fn dialog_open_subtitle_file(app: AppHandle) -> Value {
    let picked = app
        .dialog()
        .file()
        .set_title("Select Subtitle File")
        .add_filter("Subtitle Files", &["srt", "vtt", "ass", "ssa", "sub"])
        .add_filter("All Files", &["*"])
        .blocking_pick_file();

    match picked {
        Some(fp) => json!({ "canceled": false, "filePath": fp.to_string() }),
        None => json!({ "canceled": true, "filePath": Value::Null }),
    }
}

#[tauri::command]
fn subtitles_get_pref(media_key: String) -> Option<Value> {
    store::get_subtitle_pref(&media_key)
}

#[tauri::command]
fn subtitles_save_pref(media_key: String, pref: Value) -> Option<Value> {
    store::save_subtitle_pref(&media_key, pref)
}

#[tauri::command]
fn subtitles_get_custom_files(file_path: String) -> Vec<String> {
    store::get_custom_subtitles(&file_path)
}

#[tauri::command]
fn subtitles_save_custom_files(file_path: String, paths: Vec<String>) -> Vec<String> {
    store::save_custom_subtitles(&file_path, paths)
}

#[tauri::command]
fn preview_has_frames(video_id: String) -> bool {
    preview_gen::has_preview_frames(&video_id)
}

#[tauri::command]
fn player_playback_status(status: String) -> bool {
    if status == "playing" {
        enable_power_blocker();
        thumbnails::pause_thumbnails();
        preview_gen::pause_for_playback();
    } else {
        thumbnails::resume_thumbnails();
        preview_gen::resume_after_playback();
    }
    true
}

#[tauri::command]
fn mini_open(app: AppHandle, data: Value) -> Result<bool, String> {
    {
        let mut g = MINI_OPENED_BY.lock().unwrap();
        if g.as_deref() != Some("alt") {
            *g = Some("ctrl_m".to_string());
        }
    }
    open_mini_player_window(&app, data)?;
    Ok(true)
}

#[tauri::command]
fn mini_close(app: AppHandle, data: Value) -> bool {
    *MINI_OPENED_BY.lock().unwrap() = None;
    IS_RIGHT_ALT_HELD.store(false, Ordering::SeqCst);
    if let Some(mini) = app.get_webview_window("mini") {
        save_mini_bounds(&mini);
        let _ = mini.destroy();
    }
    if let Some(main_w) = app.get_webview_window("main") {
        let _ = main_w.show();
        let _ = main_w.set_focus();
        let _ = main_w.emit("mini:resumeMain", data);
    }
    true
}

#[tauri::command]
fn mini_get_init_data() -> Option<Value> {
    MINI_INIT_DATA.lock().unwrap().clone()
}

#[tauri::command]
fn volume_sync(window: WebviewWindow, app: AppHandle, vol_data: Value) -> bool {
    let sender_label = window.label().to_string();
    if sender_label != "main" {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.emit("volume:update", vol_data.clone());
        }
    }
    if sender_label != "mini" {
        if let Some(w) = app.get_webview_window("mini") {
            let _ = w.emit("volume:update", vol_data.clone());
        }
    }
    if let Some(vol) = vol_data.get("volume").and_then(|v| v.as_f64()) {
        let curr = store::get_settings();
        let muted = vol_data
            .get("isMuted")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let last_nz = if vol > 0.0 {
            vol
        } else {
            curr.last_non_zero_volume
        };
        store::save_settings_patch(json!({
            "volume": vol,
            "isMuted": muted,
            "lastNonZeroVolume": last_nz
        }));
    }
    true
}

#[tauri::command]
fn updater_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
async fn updater_check(app: AppHandle) -> Value {
    let current = app.package_info().version.to_string();
    if let Some(main_w) = app.get_webview_window("main") {
        let _ = main_w.emit("updater:status", json!({ "status": "checking" }));
    }
    let client = reqwest::Client::builder()
        .user_agent("NetFlixxy-Updater")
        .timeout(std::time::Duration::from_secs(8))
        .build();
    let Ok(client) = client else {
        return json!({ "status": "error", "message": "HTTP client error" });
    };
    let resp = client
        .get("https://api.github.com/repos/waveynox7-dotcom/NetFlixxy/releases/latest")
        .send()
        .await;
    match resp {
        Ok(r) if r.status().is_success() => {
            if let Ok(rel) = r.json::<Value>().await {
                let tag = rel
                    .get("tag_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim_start_matches('v')
                    .to_string();
                let asset_url = rel
                    .get("assets")
                    .and_then(|a| a.as_array())
                    .and_then(|arr| {
                        arr.iter().find_map(|item| {
                            let name = item.get("name")?.as_str()?;
                            if name.to_lowercase().ends_with(".exe") {
                                item.get("browser_download_url")?.as_str().map(|s| s.to_string())
                            } else {
                                None
                            }
                        })
                    });
                if !tag.is_empty() && tag != current && asset_url.is_some() {
                    let url = asset_url.unwrap();
                    *LATEST_UPDATE_URL.lock().unwrap() = Some((tag.clone(), url));
                    let info = json!({
                        "status": "available",
                        "version": tag,
                        "releaseDate": rel.get("published_at").cloned().unwrap_or(Value::Null)
                    });
                    if let Some(main_w) = app.get_webview_window("main") {
                        let _ = main_w.emit("updater:status", info.clone());
                    }
                    return json!({ "status": "ok", "updateInfo": { "version": tag } });
                }
                if let Some(main_w) = app.get_webview_window("main") {
                    let _ = main_w.emit(
                        "updater:status",
                        json!({ "status": "not-available", "version": current }),
                    );
                }
                json!({ "status": "ok", "updateInfo": { "version": current } })
            } else {
                json!({ "status": "error", "message": "Invalid release JSON" })
            }
        }
        _ => {
            if let Some(main_w) = app.get_webview_window("main") {
                let _ = main_w.emit(
                    "updater:status",
                    json!({ "status": "error", "message": "Update check failed" }),
                );
            }
            json!({ "status": "error", "message": "Update check failed" })
        }
    }
}

#[tauri::command]
async fn updater_download(app: AppHandle) -> bool {
    let Some((ver, url)) = LATEST_UPDATE_URL.lock().unwrap().clone() else {
        return false;
    };
    let Ok(client) = reqwest::Client::builder()
        .user_agent("NetFlixxy-Updater")
        .build()
    else {
        return false;
    };
    let Ok(resp) = client.get(&url).send().await else {
        return false;
    };
    if !resp.status().is_success() {
        return false;
    }
    let Ok(bytes) = resp.bytes().await else {
        return false;
    };
    let dest = std::env::temp_dir().join(format!("NetFlixxy-Setup-{}.exe", ver));
    if fs::write(&dest, &bytes).is_err() {
        return false;
    }
    *DOWNLOADED_INSTALLER_PATH.lock().unwrap() = Some(dest.to_string_lossy().to_string());
    if let Some(main_w) = app.get_webview_window("main") {
        let _ = main_w.emit(
            "updater:status",
            json!({ "status": "downloaded", "version": ver }),
        );
    }
    true
}

#[tauri::command]
fn updater_install(app: AppHandle) {
    if let Some(path) = DOWNLOADED_INSTALLER_PATH.lock().unwrap().clone() {
        let _ = std::process::Command::new(&path).spawn();
        app.exit(0);
    }
}

#[tauri::command]
fn phone_mode_get_status() -> PhoneModeStatus {
    stream_server::get_phone_mode_status()
}

#[tauri::command]
fn phone_mode_refresh() -> PhoneModeStatus {
    stream_server::get_phone_mode_status()
}

#[tauri::command]
fn phone_mode_toggle(enabled: bool) -> PhoneModeStatus {
    let settings = store::save_settings_patch(json!({ "phoneModeEnabled": enabled }));
    let status = stream_server::set_phone_mode(enabled, settings.phone_mode_port);
    if enabled {
        enable_power_blocker();
    }
    status
}

#[tauri::command]
fn phone_mode_update_config(data: Value) -> PhoneModeStatus {
    let mut patch = serde_json::Map::new();
    if let Some(ip) = data.get("customIp").and_then(|v| v.as_str()) {
        patch.insert(
            "phoneModeCustomIp".to_string(),
            Value::from(ip.trim().to_string()),
        );
    }
    if let Some(pin) = data.get("pin").and_then(|v| v.as_str()) {
        patch.insert("phoneModePin".to_string(), Value::from(pin.trim().to_string()));
    }
    if !patch.is_empty() {
        store::save_settings_patch(Value::Object(patch));
    }
    let cur = stream_server::get_phone_mode_status();
    if cur.enabled {
        stream_server::set_phone_mode(false, cur.port);
        stream_server::set_phone_mode(true, cur.port)
    } else {
        cur
    }
}

#[tauri::command]
async fn discord_update_presence(data: Value) {
    discord_rpc::update_playback(data).await;
}

#[tauri::command]
async fn discord_set_browsing(data: Option<Value>) {
    discord_rpc::set_browsing(data).await;
}

#[tauri::command]
fn discord_clear_presence() {
    discord_rpc::clear_activity();
}

pub fn run() {
    preview_gen::clean_old_preview_cache();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(main_w) = app.get_webview_window("main") {
                let _ = main_w.unminimize();
                let _ = main_w.show();
                let _ = main_w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            library_get,
            library_scan_report,
            library_scan,
            settings_get,
            settings_save,
            progress_get,
            progress_get_all,
            progress_save,
            watched_get_all,
            watched_save,
            watched_set_rating,
            watched_remove,
            player_external,
            thumbnail_generate,
            dialog_open_subtitle_file,
            subtitles_get_pref,
            subtitles_save_pref,
            subtitles_get_custom_files,
            subtitles_save_custom_files,
            preview_has_frames,
            player_playback_status,
            mini_open,
            mini_close,
            mini_get_init_data,
            volume_sync,
            updater_version,
            updater_check,
            updater_download,
            updater_install,
            phone_mode_get_status,
            phone_mode_refresh,
            phone_mode_toggle,
            phone_mode_update_config,
            discord_update_presence,
            discord_set_browsing,
            discord_clear_presence,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            *GLOBAL_APP_HANDLE.lock().unwrap() = Some(handle.clone());

            if let Ok(res_dir) = app.path().resource_dir() {
                ffmpeg::set_resource_dir(res_dir);
            }

            // Start stream server on 127.0.0.1:39281
            stream_server::start_stream_server(39281);

            let prog_app = handle.clone();
            stream_server::set_on_progress_update(move |file_path, progress| {
                let payload = json!({ "filePath": file_path, "progress": progress });
                if let Some(w) = prog_app.get_webview_window("main") {
                    let _ = w.emit("progress:update", payload.clone());
                }
                if let Some(w) = prog_app.get_webview_window("mini") {
                    let _ = w.emit("progress:update", payload);
                }
            });

            stream_server::set_on_playback_status(|state| {
                if matches!(state.as_str(), "playing" | "loading" | "buffering") {
                    enable_power_blocker();
                }
            });

            let settings = store::get_settings();
            if settings.phone_mode_enabled {
                enable_power_blocker();
                stream_server::set_phone_mode(true, settings.phone_mode_port);
            }

            if settings.discord_rpc_enabled {
                discord_rpc::set_client_id(&settings.discord_client_id);
                discord_rpc::set_enabled(true);
                discord_rpc::connect();
            } else {
                discord_rpc::set_enabled(false);
            }

            create_main_window(&handle).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
            register_mini_shortcut(&handle);
            start_right_alt_hook();

            // Background preview frame generation queue
            let lib = store::get_library();
            preview_gen::enqueue_library(&lib);

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running NetFlixxy");
}

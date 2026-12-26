pub mod cache_cleaner;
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
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Mutex;
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize,
    Position, Size, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_MENU, VK_RMENU};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CallNextHookEx, DispatchMessageW, GetMessageW, IsIconic,
    SetForegroundWindow, SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage,
    HWND_NOTOPMOST, HWND_TOPMOST, KBDLLHOOKSTRUCT, MSG, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SW_RESTORE, SW_SHOW, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static MINI_INIT_DATA: Lazy<Mutex<Option<Value>>> = Lazy::new(|| Mutex::new(None));
static MINI_OPENED_BY: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));
static SAVED_MAIN_BOUNDS: Lazy<Mutex<Option<(i32, i32, u32, u32)>>> = Lazy::new(|| Mutex::new(None));
static IS_RIGHT_ALT_HELD: AtomicBool = AtomicBool::new(false);
static IS_MINI_MODE: AtomicBool = AtomicBool::new(false);
static IS_TRANSITIONING_MINI: AtomicBool = AtomicBool::new(false);
static MAIN_WAS_MAXIMIZED: AtomicBool = AtomicBool::new(true);
static MAIN_WAS_FULLSCREEN: AtomicBool = AtomicBool::new(false);
static LAST_MINI_BOUNDS_SAVE_MS: AtomicI64 = AtomicI64::new(0);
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
    startWindowDrag: () => invoke('window_start_drag'),
    windowMinimize: () => invoke('window_minimize'),
    windowToggleMaximize: () => invoke('window_toggle_maximize'),
    windowClose: () => invoke('window_close'),
    windowIsMaximized: () => invoke('window_is_maximized'),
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
    clearDiscordPresence: () => invoke('discord_clear_presence'),

    openOnlineWindow: (url) => invoke('online_open_window', { url }),
    closeOnlineWindow: () => invoke('online_close_window'),
    openOnlineEmbed: (url, x, y, width, height) => invoke('online_embed_open', { url, x, y, width, height }),
    setOnlineEmbedBounds: (x, y, width, height) => invoke('online_embed_bounds', { x, y, width, height }),
    setOnlineEmbedVisible: (visible) => invoke('online_embed_visibility', { visible }),
    navOnlineEmbed: (action) => invoke('online_embed_nav', { action }),
    closeOnlineEmbed: () => invoke('online_embed_close'),
    onOnlineUrlChanged: (cb) => onEvent('online:url-changed', cb)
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

fn bring_window_to_front(win: &WebviewWindow) {
    let _ = win.unminimize();
    let _ = win.show();
    if let Ok(hwnd) = win.hwnd() {
        let h = hwnd.0 as HWND;
        if !h.is_null() {
            unsafe {
                if IsIconic(h) != 0 {
                    ShowWindow(h, SW_RESTORE);
                } else {
                    ShowWindow(h, SW_SHOW);
                }
                // Brief topmost bounce defeats Windows' background focus lock on relaunch.
                SetWindowPos(
                    h,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                SetWindowPos(
                    h,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                BringWindowToTop(h);
                SetForegroundWindow(h);
            }
        }
    }
    let _ = win.set_focus();
}

fn create_main_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    let builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("NetFlixxy")
        .inner_size(1366.0, 850.0)
        .min_inner_size(1024.0, 650.0)
        .decorations(false)
        .visible(true)
        .maximized(true)
        .background_color(tauri::window::Color(20, 20, 20, 255))
        .additional_browser_args("--enable-experimental-web-platform-features --disable-features=CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-background-timer-throttling")
        .initialization_script(BRIDGE_INIT_JS);

    let win = builder.build().map_err(|e| e.to_string())?;
    let _ = win.maximize();
    bring_window_to_front(&win);

    let app_handle = app.clone();
    let main_clone = win.clone();
    win.on_window_event(move |event| match event {
        WindowEvent::Resized(new_size) => {
            if IS_MINI_MODE.load(Ordering::SeqCst)
                && !IS_TRANSITIONING_MINI.load(Ordering::SeqCst)
                && new_size.width >= 240
            {
                let target_h = ((new_size.width as f64) * 9.0 / 16.0).round() as u32;
                if (new_size.height as i32 - target_h as i32).abs() > 2 {
                    IS_TRANSITIONING_MINI.store(true, Ordering::SeqCst);
                    let _ = main_clone.set_size(Size::Physical(PhysicalSize {
                        width: new_size.width,
                        height: target_h.max(135),
                    }));
                    IS_TRANSITIONING_MINI.store(false, Ordering::SeqCst);
                }
                save_mini_bounds(&main_clone, false);
            }
        }
        WindowEvent::Moved(_) => {
            if IS_MINI_MODE.load(Ordering::SeqCst) && !IS_TRANSITIONING_MINI.load(Ordering::SeqCst)
            {
                save_mini_bounds(&main_clone, false);
            }
        }
        WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed => {
            if !IS_QUITTING.swap(true, Ordering::SeqCst) {
                if IS_MINI_MODE.load(Ordering::SeqCst) {
                    save_mini_bounds(&main_clone, true);
                }
                if let Some(mini) = app_handle.get_webview_window("mini") {
                    let _ = mini.destroy();
                }
                disable_power_blocker();
                // Guaranteed hard-exit watchdog so a stalled flush/COM teardown can never leave a zombie process.
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(450));
                    std::process::exit(0);
                });
                let exit_app = app_handle.clone();
                // Run shutdown cleanup off the GUI event loop.
                std::thread::spawn(move || {
                    store::flush_progress_now();
                    discord_rpc::disconnect();
                    stream_server::shutdown_phone_mode();
                    exit_app.exit(0);
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    std::process::exit(0);
                });
            }
        }
        _ => {}
    });

    Ok(win)
}

fn enter_mini_mode_on_main(app: &AppHandle, data: Value) {
    *MINI_INIT_DATA.lock().unwrap() = Some(data);
    if IS_MINI_MODE.swap(true, Ordering::SeqCst) {
        return;
    }
    let Some(main_w) = app.get_webview_window("main") else {
        IS_MINI_MODE.store(false, Ordering::SeqCst);
        return;
    };

    let app_c = app.clone();
    let _ = main_w.run_on_main_thread(move || {
        let Some(win) = app_c.get_webview_window("main") else {
            return;
        };
        IS_TRANSITIONING_MINI.store(true, Ordering::SeqCst);

        let is_fs = win.is_fullscreen().unwrap_or(false);
        let is_max = win.is_maximized().unwrap_or(false);
        MAIN_WAS_FULLSCREEN.store(is_fs, Ordering::SeqCst);
        MAIN_WAS_MAXIMIZED.store(is_max, Ordering::SeqCst);

        if !is_fs && !is_max {
            if let (Ok(pos), Ok(size)) = (win.outer_position(), win.inner_size()) {
                *SAVED_MAIN_BOUNDS.lock().unwrap() = Some((pos.x, pos.y, size.width, size.height));
            }
        }

        if is_fs {
            let _ = win.set_fullscreen(false);
        }
        if is_max {
            let _ = win.unmaximize();
        }

        let settings = store::get_settings();
        let (w, h, x, y) = if let Some(b) = settings.mini_player_bounds {
            let bw = b.width.max(280);
            let bh = ((bw as f64) * 9.0 / 16.0).round() as u32;
            (bw, bh.max(158), Some(b.x), Some(b.y))
        } else {
            (448u32, 252u32, None, None)
        };

        // Wait one frame after exiting fullscreen/maximize before changing decorations and size
        // so WebView2's D3D11 swap chain does not thrash or drop video frames.
        let app_step2 = app_c.clone();
        std::thread::spawn(move || {
            if is_fs || is_max {
                std::thread::sleep(std::time::Duration::from_millis(35));
            }
            if let Some(w2) = app_step2.get_webview_window("main") {
                let app_inner = app_step2.clone();
                let _ = w2.run_on_main_thread(move || {
                    let Some(win2) = app_inner.get_webview_window("main") else {
                        IS_TRANSITIONING_MINI.store(false, Ordering::SeqCst);
                        return;
                    };
                    let _ = win2.set_decorations(false);
                    let _ = win2.set_min_size(Some(Size::Logical(LogicalSize {
                        width: 280.0,
                        height: 158.0,
                    })));
                    let _ = win2.set_always_on_top(true);
                    let _ = win2.set_visible_on_all_workspaces(true);
                    let _ = win2.set_size(Size::Physical(PhysicalSize {
                        width: w,
                        height: h,
                    }));
                    if let (Some(px), Some(py)) = (x, y) {
                        let _ = win2.set_position(Position::Physical(PhysicalPosition { x: px, y: py }));
                    } else if let Ok(Some(mon)) = win2.current_monitor() {
                        let mw = mon.size().width as i32;
                        let mh = mon.size().height as i32;
                        let mp = mon.position();
                        let px = mp.x + mw - w as i32 - 28;
                        let py = mp.y + mh - h as i32 - 68;
                        let _ = win2.set_position(Position::Physical(PhysicalPosition { x: px, y: py }));
                    }
                    let _ = win2.show();
                    let _ = win2.set_focus();

                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        IS_TRANSITIONING_MINI.store(false, Ordering::SeqCst);
                    });
                });
            } else {
                IS_TRANSITIONING_MINI.store(false, Ordering::SeqCst);
            }
        });
    });
}

fn exit_mini_mode_on_main(app: &AppHandle) {
    if !IS_MINI_MODE.load(Ordering::SeqCst) {
        return;
    }
    let Some(main_w) = app.get_webview_window("main") else {
        IS_MINI_MODE.store(false, Ordering::SeqCst);
        return;
    };

    let app_c = app.clone();
    let _ = main_w.run_on_main_thread(move || {
        let Some(win) = app_c.get_webview_window("main") else {
            return;
        };
        if !IS_MINI_MODE.swap(false, Ordering::SeqCst) {
            return;
        }
        IS_TRANSITIONING_MINI.store(true, Ordering::SeqCst);
        save_mini_bounds(&win, true);

        let _ = win.set_always_on_top(false);
        let _ = win.set_visible_on_all_workspaces(false);

        // Defer geometry and min-size restoration by one frame so Win32 border recalculation finishes
        // before resizing/maximizing/entering fullscreen, preventing WebView2 DXGI glitches.
        let app_step2 = app_c.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(45));
            if let Some(w2) = app_step2.get_webview_window("main") {
                let app_inner = app_step2.clone();
                let _ = w2.run_on_main_thread(move || {
                    let Some(win2) = app_inner.get_webview_window("main") else {
                        IS_TRANSITIONING_MINI.store(false, Ordering::SeqCst);
                        return;
                    };
                    let was_fs = MAIN_WAS_FULLSCREEN.load(Ordering::SeqCst);
                    let was_max = MAIN_WAS_MAXIMIZED.load(Ordering::SeqCst);

                    if was_fs {
                        let _ = win2.set_fullscreen(true);
                    } else if was_max {
                        let _ = win2.maximize();
                    } else if let Some((px, py, w, h)) = SAVED_MAIN_BOUNDS.lock().unwrap().take() {
                        let _ = win2.set_size(Size::Physical(PhysicalSize {
                            width: w.max(1024),
                            height: h.max(650),
                        }));
                        let _ = win2.set_position(Position::Physical(PhysicalPosition { x: px, y: py }));
                    } else {
                        let _ = win2.set_size(Size::Logical(LogicalSize {
                            width: 1366.0,
                            height: 850.0,
                        }));
                    }

                    let _ = win2.set_min_size(Some(Size::Logical(LogicalSize {
                        width: 1024.0,
                        height: 650.0,
                    })));
                    let _ = win2.unminimize();
                    let _ = win2.show();
                    let _ = win2.set_focus();

                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(300));
                        IS_TRANSITIONING_MINI.store(false, Ordering::SeqCst);
                    });
                });
            } else {
                IS_TRANSITIONING_MINI.store(false, Ordering::SeqCst);
            }
        });
    });
}

fn save_mini_bounds(win: &WebviewWindow, force: bool) {
    let now = store::now_millis();
    let prev = LAST_MINI_BOUNDS_SAVE_MS.load(Ordering::SeqCst);
    if !force && (now - prev) < 450 {
        return;
    }
    LAST_MINI_BOUNDS_SAVE_MS.store(now, Ordering::SeqCst);
    if let (Ok(pos), Ok(size)) = (win.outer_position(), win.inner_size()) {
        if size.width < 240 || size.height < 135 {
            return;
        }
        let bounds = MiniPlayerBounds {
            x: pos.x,
            y: pos.y,
            width: size.width,
            height: size.height,
        };
        tauri::async_runtime::spawn_blocking(move || {
            store::save_settings_patch(json!({ "miniPlayerBounds": bounds }));
        });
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
            if let Some(main_w) = app_handle.get_webview_window("main") {
                if IS_MINI_MODE.load(Ordering::SeqCst) {
                    *MINI_OPENED_BY.lock().unwrap() = None;
                    let _ = main_w.emit("mini:requestClose", ());
                } else {
                    *MINI_OPENED_BY.lock().unwrap() = Some("ctrl_m".to_string());
                    let _ = main_w.emit("mini:toggleGlobal", ());
                }
            }
        }
    });
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        let is_extended = (kb.flags & 0x01) != 0;
        let is_right_alt = kb.vkCode == VK_RMENU as u32
            || (kb.vkCode == VK_MENU as u32 && is_extended);
        if is_right_alt {
            let msg = wparam as u32;
            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                if !IS_RIGHT_ALT_HELD.swap(true, Ordering::SeqCst) {
                    if let Some(app) = GLOBAL_APP_HANDLE.lock().unwrap().as_ref() {
                        if !IS_MINI_MODE.load(Ordering::SeqCst) {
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
                        if let Some(main_w) = app.get_webview_window("main") {
                            let _ = main_w.emit("mini:requestClose", ());
                        }
                        exit_mini_mode_on_main(app);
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
async fn library_get() -> LibraryData {
    tokio::task::spawn_blocking(store::get_library)
        .await
        .unwrap_or_default()
}

#[tauri::command]
async fn library_scan_report() -> ScanReport {
    tokio::task::spawn_blocking(store::get_scan_report)
        .await
        .unwrap_or_default()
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
    let to_save = result.clone();
    let to_prev = result.clone();
    let _ = tokio::task::spawn_blocking(move || store::save_library(&to_save)).await;
    std::thread::spawn(move || preview_gen::enqueue_library(&to_prev));
    result
}

#[tauri::command]
async fn settings_get() -> Settings {
    tokio::task::spawn_blocking(store::get_settings)
        .await
        .unwrap_or_default()
}

#[tauri::command]
async fn settings_save(app: AppHandle, settings: Value) -> Settings {
    tokio::task::spawn_blocking(move || {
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
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn progress_get(file_path: String) -> Option<ProgressEntry> {
    tokio::task::spawn_blocking(move || store::get_progress(&file_path))
        .await
        .unwrap_or(None)
}

#[tauri::command]
async fn progress_get_all() -> HashMap<String, ProgressEntry> {
    tokio::task::spawn_blocking(store::get_all_progress)
        .await
        .unwrap_or_default()
}

#[tauri::command]
async fn progress_save(file_path: String, data: ProgressSaveInput) -> ProgressEntry {
    tokio::task::spawn_blocking(move || store::save_progress(&file_path, data))
        .await
        .unwrap_or_default()
}

#[tauri::command]
async fn watched_get_all() -> Vec<WatchedShow> {
    tokio::task::spawn_blocking(store::get_watched_shows)
        .await
        .unwrap_or_default()
}

#[tauri::command]
async fn watched_save(show_data: Value) -> Option<WatchedShow> {
    tokio::task::spawn_blocking(move || store::save_watched_show(show_data))
        .await
        .unwrap_or(None)
}

#[tauri::command]
async fn watched_set_rating(id: String, rating: Value) -> Option<WatchedShow> {
    tokio::task::spawn_blocking(move || store::set_watched_rating(&id, rating))
        .await
        .unwrap_or(None)
}

#[tauri::command]
async fn watched_remove(id: String) -> Vec<WatchedShow> {
    tokio::task::spawn_blocking(move || store::remove_watched_show(&id))
        .await
        .unwrap_or_default()
}

#[tauri::command]
async fn player_external(file_path: String) -> bool {
    tokio::task::spawn_blocking(move || {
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
        true
    })
    .await
    .unwrap_or(false)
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
async fn subtitles_get_pref(media_key: String) -> Option<Value> {
    tokio::task::spawn_blocking(move || store::get_subtitle_pref(&media_key))
        .await
        .unwrap_or(None)
}

#[tauri::command]
async fn subtitles_save_pref(media_key: String, pref: Value) -> Option<Value> {
    tokio::task::spawn_blocking(move || store::save_subtitle_pref(&media_key, pref))
        .await
        .unwrap_or(None)
}

#[tauri::command]
async fn subtitles_get_custom_files(file_path: String) -> Vec<String> {
    tokio::task::spawn_blocking(move || store::get_custom_subtitles(&file_path))
        .await
        .unwrap_or_default()
}

#[tauri::command]
async fn subtitles_save_custom_files(file_path: String, paths: Vec<String>) -> Vec<String> {
    tokio::task::spawn_blocking(move || store::save_custom_subtitles(&file_path, paths))
        .await
        .unwrap_or_default()
}

#[tauri::command]
async fn preview_has_frames(video_id: String) -> bool {
    tokio::task::spawn_blocking(move || preview_gen::has_preview_frames(&video_id))
        .await
        .unwrap_or(false)
}

#[tauri::command]
async fn player_playback_status(status: String) -> bool {
    tokio::task::spawn_blocking(move || {
        if status == "playing" {
            enable_power_blocker();
            thumbnails::pause_thumbnails();
            preview_gen::pause_for_playback();
        } else {
            thumbnails::resume_thumbnails();
            preview_gen::resume_after_playback();
            if status == "stopped" {
                cache_cleaner::schedule_post_playback_cleanup();
            }
        }
        true
    })
    .await
    .unwrap_or(true)
}

#[tauri::command]
async fn mini_open(app: AppHandle, data: Value) -> Result<bool, String> {
    let opened_alt = { MINI_OPENED_BY.lock().unwrap().as_deref() == Some("alt") };
    if opened_alt && !IS_RIGHT_ALT_HELD.load(Ordering::SeqCst) {
        *MINI_OPENED_BY.lock().unwrap() = None;
        if let Some(main_w) = app.get_webview_window("main") {
            let _ = main_w.emit("mini:requestClose", ());
        }
        return Ok(false);
    }
    if !opened_alt {
        *MINI_OPENED_BY.lock().unwrap() = Some("ctrl_m".to_string());
    }
    enter_mini_mode_on_main(&app, data);
    Ok(true)
}

#[tauri::command]
async fn mini_close(app: AppHandle, _data: Value) -> bool {
    *MINI_OPENED_BY.lock().unwrap() = None;
    IS_RIGHT_ALT_HELD.store(false, Ordering::SeqCst);
    exit_mini_mode_on_main(&app);
    true
}

#[tauri::command]
fn mini_get_init_data() -> Option<Value> {
    MINI_INIT_DATA.lock().unwrap().clone()
}

#[tauri::command]
fn window_start_drag(window: WebviewWindow) -> bool {
    window.start_dragging().is_ok()
}

#[tauri::command]
fn window_minimize(window: WebviewWindow) -> bool {
    window.minimize().is_ok()
}

#[tauri::command]
fn window_toggle_maximize(window: WebviewWindow) -> bool {
    if window.is_maximized().unwrap_or(false) {
        let _ = window.unmaximize();
        false
    } else {
        let _ = window.maximize();
        true
    }
}

#[tauri::command]
fn window_close(window: WebviewWindow) -> bool {
    window.close().is_ok()
}

#[tauri::command]
fn window_is_maximized(window: WebviewWindow) -> bool {
    window.is_maximized().unwrap_or(false)
}

#[tauri::command]
async fn volume_sync(window: WebviewWindow, app: AppHandle, vol_data: Value) -> bool {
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
        let muted = vol_data
            .get("isMuted")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let _ = tokio::task::spawn_blocking(move || {
            let curr = store::get_settings();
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
        })
        .await;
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
fn online_open_window(app: AppHandle, url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Empty URL".to_string());
    }
    let normalized = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{}", trimmed)
    };
    let parsed: tauri::Url = normalized.parse().map_err(|e| format!("Invalid URL: {}", e))?;
    if let Some(w) = app.get_webview_window("online_browser") {
        let _ = w.navigate(parsed);
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    WebviewWindowBuilder::new(&app, "online_browser", WebviewUrl::External(parsed))
        .title("NetFlixxy — Online Browser")
        .inner_size(1280.0, 800.0)
        .center()
        .build()
        .map_err(|e| format!("Failed to open online window: {}", e))?;
    Ok(())
}

#[tauri::command]
fn online_close_window(app: AppHandle) {
    if let Some(w) = app.get_webview_window("online_browser") {
        let _ = w.close();
    }
}

#[tauri::command]
async fn online_embed_open(
    app: AppHandle,
    url: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Empty URL".to_string());
    }
    let normalized = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{}", trimmed)
    };
    let parsed: tauri::Url = normalized.parse().map_err(|e| format!("Invalid URL: {}", e))?;

    let w = width.max(100.0);
    let h = height.max(100.0);

    if let Some(wv) = app.get_webview("online_embed") {
        let _ = wv.navigate(parsed);
        let _ = wv.set_position(Position::Logical(LogicalPosition::new(x, y)));
        let _ = wv.set_size(Size::Logical(LogicalSize::new(w, h)));
        let _ = wv.show();
        return Ok(());
    }

    let main_win = app.get_window("main").ok_or("Main window not found")?;
    let app_for_nav = app.clone();
    let builder = tauri::webview::WebviewBuilder::new("online_embed", WebviewUrl::External(parsed))
        .on_page_load(move |_wv, payload| {
            let current_url = payload.url().to_string();
            if let Some(main_w) = app_for_nav.get_webview_window("main") {
                let _ = main_w.emit("online:url-changed", current_url);
            }
        });

    main_win
        .add_child(
            builder,
            LogicalPosition::new(x, y),
            LogicalSize::new(w, h),
        )
        .map_err(|e| format!("Failed to embed online webview: {}", e))?;
    Ok(())
}

#[tauri::command]
async fn online_embed_bounds(app: AppHandle, x: f64, y: f64, width: f64, height: f64) {
    if let Some(wv) = app.get_webview("online_embed") {
        let w = width.max(100.0);
        let h = height.max(100.0);
        let _ = wv.set_position(Position::Logical(LogicalPosition::new(x, y)));
        let _ = wv.set_size(Size::Logical(LogicalSize::new(w, h)));
    }
}

#[tauri::command]
async fn online_embed_visibility(app: AppHandle, visible: bool) {
    if let Some(wv) = app.get_webview("online_embed") {
        if visible {
            let _ = wv.show();
        } else {
            let _ = wv.hide();
        }
    }
}

#[tauri::command]
async fn online_embed_nav(app: AppHandle, action: String) {
    if let Some(wv) = app.get_webview("online_embed") {
        let script = match action.as_str() {
            "back" => "window.history.back();",
            "forward" => "window.history.forward();",
            "reload" => "window.location.reload();",
            _ => return,
        };
        let _ = wv.eval(script);
    }
}

#[tauri::command]
async fn online_embed_close(app: AppHandle) {
    if let Some(wv) = app.get_webview("online_embed") {
        let _ = wv.close();
    }
}

#[tauri::command]
async fn phone_mode_get_status() -> PhoneModeStatus {
    tokio::task::spawn_blocking(stream_server::get_phone_mode_status)
        .await
        .unwrap_or_else(|_| stream_server::get_phone_mode_status())
}

#[tauri::command]
async fn phone_mode_refresh() -> PhoneModeStatus {
    tokio::task::spawn_blocking(stream_server::get_phone_mode_status)
        .await
        .unwrap_or_else(|_| stream_server::get_phone_mode_status())
}

#[tauri::command]
async fn phone_mode_toggle(enabled: bool) -> PhoneModeStatus {
    let status = tokio::task::spawn_blocking(move || {
        let settings = store::save_settings_patch(json!({ "phoneModeEnabled": enabled }));
        stream_server::set_phone_mode(enabled, settings.phone_mode_port)
    })
    .await
    .unwrap_or_else(|_| stream_server::get_phone_mode_status());
    if enabled {
        enable_power_blocker();
    }
    status
}

#[tauri::command]
async fn phone_mode_update_config(data: Value) -> PhoneModeStatus {
    tokio::task::spawn_blocking(move || {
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
    })
    .await
    .unwrap_or_else(|_| stream_server::get_phone_mode_status())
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
async fn discord_clear_presence() {
    let _ = tokio::task::spawn_blocking(discord_rpc::clear_activity).await;
}

pub fn run() {
    cache_cleaner::start_background_cleaner();
    std::thread::spawn(preview_gen::clean_old_preview_cache);

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if IS_QUITTING.load(Ordering::SeqCst) {
                if let Ok(exe) = std::env::current_exe() {
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        let _ = std::process::Command::new(exe).spawn();
                    });
                }
                return;
            }
            if let Some(main_w) = app.get_webview_window("main") {
                let valid_hwnd = main_w.hwnd().map(|h| !h.0.is_null()).unwrap_or(false);
                if valid_hwnd {
                    if IS_MINI_MODE.load(Ordering::SeqCst) {
                        exit_mini_mode_on_main(app);
                    }
                    bring_window_to_front(&main_w);
                    return;
                }
            }
            let _ = create_main_window(app);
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
            window_start_drag,
            window_minimize,
            window_toggle_maximize,
            window_close,
            window_is_maximized,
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
            online_open_window,
            online_close_window,
            online_embed_open,
            online_embed_bounds,
            online_embed_visibility,
            online_embed_nav,
            online_embed_close,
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

            // Background preview frame generation queue (off main UI thread)
            std::thread::spawn(|| {
                let lib = store::get_library();
                preview_gen::enqueue_library(&lib);
            });

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building NetFlixxy")
        .run(|app_handle, event| match event {
            tauri::RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed,
                ..
            } if label == "main" => {
                if !IS_QUITTING.swap(true, Ordering::SeqCst) {
                    disable_power_blocker();
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(350));
                        std::process::exit(0);
                    });
                    let exit_app = app_handle.clone();
                    std::thread::spawn(move || {
                        store::flush_progress_now();
                        discord_rpc::disconnect();
                        stream_server::shutdown_phone_mode();
                        exit_app.exit(0);
                    });
                }
            }
            tauri::RunEvent::Exit => {
                std::process::exit(0);
            }
            _ => {}
        });
}

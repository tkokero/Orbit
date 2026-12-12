//! Custom Orbit-themed tray popup window matching tray-menu.html and Orbit's active theme.
use crate::{
    Backend, capture_runtime, read_imported_art_bytes, snapshot_with_discovery, steam_art_file,
    steam_art_file_in_cache, theme_icon,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Instant,
};
use tauri::{LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};

const TRAY_LABEL_PREFIX: &str = "tray-menu-";
const MAX_COVER_BYTES: usize = 1024 * 1024;
const FOCUS_GRACE_MS: u128 = 450;
const TRAY_LABEL: &str = "tray-menu";
static CACHED_STATE: Mutex<Option<Arc<Value>>> = Mutex::new(None);
static PAINTED_STATE: Mutex<Option<Arc<Value>>> = Mutex::new(None);
static OPENING: AtomicBool = AtomicBool::new(false);
static RENDERER_READY: AtomicBool = AtomicBool::new(false);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static SAW_FOCUS: AtomicBool = AtomicBool::new(false);
static SHOW_AT: Mutex<Option<Instant>> = Mutex::new(None);
static ACTIVE_LABEL: Mutex<Option<String>> = Mutex::new(None);
static PRESENTATION: Mutex<Option<TrayPresentation>> = Mutex::new(None);

struct TrayPresentation {
    state: Arc<Value>,
    point: (f64, f64),
    area: WorkArea,
}

impl TrayPresentation {
    fn bounds(&self) -> PopupBounds {
        let items = self.state["items"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        popup_bounds(self.point, self.area, items)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WorkArea {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PopupBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub(crate) fn escape_win32_mnemonic(label: &str) -> String {
    label.replace('&', "&&")
}

pub(crate) fn popup_bounds(point: (f64, f64), area: WorkArea, items: &[Value]) -> PopupBounds {
    let width = 280.0_f64.min(area.width).max(160.0);
    let content_h: f64 = items.iter().fold(26.0, |acc, item| {
        acc + if item["type"].as_str() == Some("separator") {
            13.0
        } else {
            46.0
        }
    });
    let height = content_h.min(area.height).max(80.0);
    let max_x = area.x + (area.width - width).max(0.0);
    let max_y = area.y + (area.height - height).max(0.0);
    let x = (point.0 - width / 2.0).clamp(area.x, max_x).round();
    let y = (point.1 - height - 8.0).clamp(area.y, max_y).round();
    PopupBounds {
        x,
        y,
        width: width.round(),
        height: height.round(),
    }
}

fn cover_data_url(
    profile_root: &Path,
    steam_cache_canonical: Option<&Path>,
    steam_root: Option<&Path>,
    cover: &str,
) -> Option<String> {
    if cover.starts_with("data:image/") {
        return Some(cover.to_owned());
    }
    let bytes = if let Some(file) = cover.strip_prefix("/__orbit_imported_art/") {
        read_imported_art_bytes(profile_root, file).ok()?
    } else if let Some(rest) = cover.strip_prefix("/__orbit_steam_art/") {
        let (id, file) = rest.split_once('/')?;
        let path = steam_cache_canonical
            .and_then(|cache| steam_art_file_in_cache(cache, id, file))
            .or_else(|| steam_root.and_then(|root| steam_art_file(root, id, file)))?;
        let mut buf = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(MAX_COVER_BYTES as u64 + 1)
            .read_to_end(&mut buf)
            .ok()?;
        buf
    } else {
        return None;
    };
    if bytes.is_empty() || bytes.len() > MAX_COVER_BYTES {
        return None;
    }
    let mime = if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return None;
    };
    Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

pub(crate) fn build_items(
    games: &[Value],
    clip_status: &Value,
    resolve_cover: &dyn Fn(&str) -> Option<String>,
) -> Vec<Value> {
    let mut recent: Vec<&Value> = games
        .iter()
        .filter(|g| {
            g["hidden"] != true
                && g["kind"] != "tool"
                && g["lastPlayed"].as_f64().is_some_and(|n| n > 0.0)
                && (g["installed"] == true
                    || g["launcherAvailable"] == true
                    || g["directLaunchAvailable"] == true
                    || !g["robloxPlaceId"].is_null())
        })
        .collect();
    recent.sort_by(|a, b| {
        b["lastPlayed"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&a["lastPlayed"].as_f64().unwrap_or(0.0))
            .then_with(|| {
                a["title"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(b["title"].as_str().unwrap_or(""))
            })
    });

    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for g in recent {
        let Some(id) = g["id"].as_str() else {
            continue;
        };
        if !seen.insert(id.to_owned()) {
            continue;
        }
        let Some(title) = g["title"].as_str() else {
            continue;
        };
        let image = g["cover"].as_str().and_then(resolve_cover);
        items.push(json!({
            "id": format!("game:{id}"),
            "label": title,
            "icon": "game",
            "image": image,
            "command": { "type": "game", "id": id },
        }));
        if items.len() >= 5 {
            break;
        }
    }
    if !items.is_empty() {
        items.push(json!({ "type": "separator" }));
    }
    items.push(json!({ "id": "open", "label": "Open Orbit", "icon": "open" }));
    for (id, label) in [
        ("library", "Library"),
        ("downloads", "Downloads"),
        ("friends", "Friends"),
        ("settings", "Settings"),
    ] {
        items.push(json!({
            "id": id,
            "label": label,
            "icon": id,
            "command": { "type": "page", "page": id },
        }));
    }
    let phase = clip_status["phase"].as_str().unwrap_or("off");
    if matches!(phase, "recording" | "starting") {
        let saving = clip_status["saving"] == true;
        items.push(json!({ "type": "separator" }));
        items.push(json!({
            "id": "save",
            "label": "Save game clip",
            "icon": "save",
            "enabled": phase == "recording" && !saving,
        }));
        items.push(json!({
            "id": "stop",
            "label": "Stop clipping",
            "icon": "stop",
        }));
    }
    items.push(json!({ "type": "separator" }));
    items.push(json!({
        "id": "restart",
        "label": "Restart Orbit",
        "icon": "restart",
        "enabled": !capture_runtime::protects_active_work(clip_status),
    }));
    items.push(json!({ "id": "quit", "label": "Quit Orbit", "icon": "quit" }));
    items
}

pub(crate) fn build_tray_state(app: &tauri::AppHandle, backend: &Backend) -> Value {
    let clip_status = capture_runtime::status_snapshot(backend, app);
    let (games, theme_payload, profile_root) = match backend.profile.lock() {
        Ok(p) => {
            let games = snapshot_with_discovery(&p, None)
                .ok()
                .and_then(|s| s["games"].as_array().cloned())
                .unwrap_or_default();
            let theme = theme_icon::tray_menu_colors(&p.ui["values"]);
            (games, theme, p.root.clone())
        }
        Err(_) => (
            Vec::new(),
            theme_icon::tray_menu_colors(&Value::Null),
            backend.profile_root.clone(),
        ),
    };
    let steam_cache = backend.discovery.steam_cache_canonical.as_deref();
    let steam_root = backend.discovery.steam.as_deref();
    let items = build_items(&games, &clip_status, &|cover| {
        cover_data_url(&profile_root, steam_cache, steam_root, cover)
    });
    json!({
        "items": items,
        "colors": theme_payload["colors"],
        "light": theme_payload["light"],
    })
}

pub(crate) fn tray_tooltip(clip_status: &Value) -> &'static str {
    let phase = clip_status["phase"].as_str().unwrap_or("off");
    if matches!(phase, "recording" | "starting") {
        "Orbit · Clipping on"
    } else {
        "Orbit"
    }
}

#[cfg(windows)]
fn cursor_and_work_area(app: &tauri::AppHandle) -> ((f64, f64), WorkArea) {
    use windows_sys::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
        UI::WindowsAndMessaging::GetCursorPos,
    };
    let mut pt = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut pt);
    }
    let scale = app
        .available_monitors()
        .ok()
        .and_then(|monitors| {
            monitors.into_iter().find(|m| {
                let pos = m.position();
                let size = m.size();
                pt.x >= pos.x
                    && pt.x < pos.x + size.width as i32
                    && pt.y >= pos.y
                    && pt.y < pos.y + size.height as i32
            })
        })
        .map(|m| m.scale_factor())
        .or_else(|| {
            app.get_webview_window("main")
                .and_then(|w| w.scale_factor().ok())
        })
        .filter(|s| s.is_finite() && *s > 0.0)
        .unwrap_or_else(|| {
            app.primary_monitor()
                .ok()
                .flatten()
                .map(|m| m.scale_factor())
                .filter(|s| s.is_finite() && *s > 0.0)
                .unwrap_or(1.0)
        });
    let monitor = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let ok = unsafe { GetMonitorInfoW(monitor, &mut info) } != 0;
    if ok {
        let w = info.rcWork;
        (
            (pt.x as f64 / scale, pt.y as f64 / scale),
            WorkArea {
                x: w.left as f64 / scale,
                y: w.top as f64 / scale,
                width: ((w.right - w.left) as f64 / scale).max(320.0),
                height: ((w.bottom - w.top) as f64 / scale).max(240.0),
            },
        )
    } else {
        (
            (pt.x as f64 / scale, pt.y as f64 / scale),
            WorkArea {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1040.0,
            },
        )
    }
}

#[cfg(not(windows))]
fn cursor_and_work_area(_app: &tauri::AppHandle) -> ((f64, f64), WorkArea) {
    (
        (960.0, 960.0),
        WorkArea {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        },
    )
}

fn should_close_on_focus_loss(saw_focus: bool, shown_elapsed_ms: Option<u128>) -> bool {
    saw_focus || shown_elapsed_ms.is_some_and(|ms| ms >= FOCUS_GRACE_MS)
}

fn active_label() -> Option<String> {
    ACTIVE_LABEL.lock().ok().and_then(|g| g.clone())
}

fn is_valid_tray_window(window: &tauri::WebviewWindow) -> Result<String, String> {
    let label = window.label().to_owned();
    let url = window.url().map_err(|e| e.to_string())?;
    let local = (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
        || (["http", "https"].contains(&url.scheme()) && url.host_str() == Some("tauri.localhost"));
    if (label != "tray-menu" && !label.starts_with(TRAY_LABEL_PREFIX)) || !local {
        return Err("Untrusted tray popup caller.".into());
    }
    Ok(label)
}

pub(crate) fn close(app: &tauri::AppHandle) {
    GENERATION.fetch_add(1, Ordering::AcqRel);
    SAW_FOCUS.store(false, Ordering::Release);
    if let Ok(mut guard) = SHOW_AT.lock() {
        *guard = None;
    }
    let prev = ACTIVE_LABEL.lock().ok().and_then(|mut g| g.take());
    if let Some(label) = prev {
        if let Ok(mut guard) = PRESENTATION.lock() {
            *guard = None;
        }
        if let Some(win) = app.get_webview_window(&label) {
            let win_close = win.clone();
            let _ = win.run_on_main_thread(move || {
                let _ = win_close.hide();
            });
        }
    }
}

pub(crate) fn on_window_focus_change(app: &tauri::AppHandle, label: &str, focused: bool) {
    if active_label().as_deref() != Some(label) {
        return;
    }
    if focused {
        SAW_FOCUS.store(true, Ordering::Release);
        return;
    }
    let elapsed_ms = SHOW_AT
        .lock()
        .ok()
        .and_then(|g| *g)
        .map(|at| at.elapsed().as_millis());
    if should_close_on_focus_loss(SAW_FOCUS.load(Ordering::Acquire), elapsed_ms) {
        close(app);
    }
}

pub(crate) fn dispatch_action(app: &tauri::AppHandle, id: &str) {
    if id == "dismiss" {
        return;
    }
    if id == "open" {
        crate::ensure_and_open_main_window(app, None);
        return;
    }
    if matches!(id, "library" | "downloads" | "friends" | "settings") {
        crate::ensure_and_open_main_window(app, Some(json!({ "type": "page", "page": id })));
        return;
    }
    if let Some(game_id) = id.strip_prefix("game:") {
        crate::ensure_and_open_main_window(app, Some(json!({ "type": "game", "id": game_id })));
        return;
    }
    let backend = app.state::<Arc<Backend>>();
    match id {
        "save" => {
            let app_c = app.clone();
            let b = Arc::clone(backend.inner());
            std::thread::spawn(move || capture_runtime::tray_action(&b, &app_c, "clips:save"));
        }
        "stop" => {
            let app_c = app.clone();
            let b = Arc::clone(backend.inner());
            std::thread::spawn(move || capture_runtime::tray_action(&b, &app_c, "clips:stop"));
        }
        "restart" => {
            if crate::restart_from_tray(app, backend.inner()) {
                app.exit(0);
            }
        }
        "quit" => {
            crate::stop_services(backend.inner());
            app.exit(0);
        }
        _ => {}
    }
}

pub(crate) fn update(app: &tauri::AppHandle, backend: &Backend) {
    let state = Arc::new(build_tray_state(app, backend));
    if let Ok(mut cache) = CACHED_STATE.lock() {
        if cache.as_deref() == Some(state.as_ref()) {
            return;
        }
        *cache = Some(Arc::clone(&state));
    }
    let generation = GENERATION.load(Ordering::Acquire);
    let label = active_label();
    let view = app.clone();
    let _ = app.run_on_main_thread(move || {
        if GENERATION.load(Ordering::Acquire) != generation {
            return;
        }
        let Some(win) = view.get_webview_window(TRAY_LABEL) else {
            return;
        };
        let Some(latest) = CACHED_STATE.lock().ok().and_then(|cache| cache.clone()) else {
            return;
        };
        if label.is_none() {
            if RENDERER_READY.load(Ordering::Acquire) {
                paint_menu(&win, &latest);
            }
            return;
        }
        let changed = PRESENTATION.lock().ok().and_then(|mut presentation| {
            let current = presentation.as_mut()?;
            if current.state == latest {
                return None;
            }
            let previous = current.bounds();
            current.state = Arc::clone(&latest);
            Some((previous, current.bounds()))
        });
        if let Some((previous, bounds)) = changed {
            if bounds != previous {
                let _ = win.set_size(LogicalSize::new(bounds.width, bounds.height));
                let _ = win.set_position(LogicalPosition::new(bounds.x, bounds.y));
            }
            if RENDERER_READY.load(Ordering::Acquire) {
                paint_menu(&win, &latest);
            }
        }
    });
}

#[cfg(windows)]
pub(crate) fn prewarm(app: &tauri::AppHandle, profile_root: &Path) {
    let view = app.clone();
    let root = profile_root.to_path_buf();
    let _ = app.run_on_main_thread(move || {
        if view.get_webview_window(TRAY_LABEL).is_none() {
            let bounds = PopupBounds {
                x: 0.0,
                y: 0.0,
                width: 280.0,
                height: 160.0,
            };
            if let Err(error) = create_popup(&view, &root, bounds) {
                crate::crash_diag::record(&format!("Could not prepare Orbit tray menu: {error}"));
            }
        }
    });
}

#[tauri::command]
pub(crate) fn tray_popup_state(window: tauri::WebviewWindow) -> Result<Value, String> {
    is_valid_tray_window(&window)?;
    let state = PRESENTATION
        .lock()
        .ok()
        .and_then(|current| current.as_ref().map(|menu| menu.state.as_ref().clone()))
        .or_else(|| CACHED_STATE.lock().ok()?.as_deref().cloned())
        .unwrap_or_else(|| json!({ "items": [], "colors": {}, "light": false }));
    Ok(state)
}

#[tauri::command]
pub(crate) fn tray_popup_ready(window: tauri::WebviewWindow) -> Result<(), String> {
    let label = is_valid_tray_window(&window)?;
    let popup = window.clone();
    window
        .run_on_main_thread(move || {
            RENDERER_READY.store(true, Ordering::Release);
            if active_label().as_deref() != Some(label.as_str()) {
                if let Some(state) = CACHED_STATE.lock().ok().and_then(|cache| cache.clone()) {
                    paint_menu(&popup, &state);
                }
                return;
            }
            let menu = PRESENTATION.lock().ok().and_then(|current| {
                current
                    .as_ref()
                    .map(|menu| (Arc::clone(&menu.state), menu.bounds()))
            });
            if let Some((state, bounds)) = menu {
                show_menu(&popup, &state, bounds);
            }
        })
        .map_err(|error| error.to_string())
}

fn paint_menu(window: &tauri::WebviewWindow, state: &Arc<Value>) {
    let already_painted = PAINTED_STATE.lock().ok().is_some_and(|previous| {
        previous
            .as_ref()
            .is_some_and(|previous| Arc::ptr_eq(previous, state))
    });
    if !already_painted
        && window
            .eval(&format!("window.__orbitTrayEmit?.({state});"))
            .is_ok()
    {
        if let Ok(mut painted) = PAINTED_STATE.lock() {
            *painted = Some(Arc::clone(state));
        }
    }
}

fn show_menu(window: &tauri::WebviewWindow, state: &Arc<Value>, bounds: PopupBounds) {
    // Start the focus-loss grace period before showing or moving the window.
    SAW_FOCUS.store(false, Ordering::Release);
    if let Ok(mut guard) = SHOW_AT.lock() {
        *guard = Some(Instant::now());
    }
    let _ = window.set_position(LogicalPosition::new(bounds.x, bounds.y));
    let _ = window.set_size(LogicalSize::new(bounds.width, bounds.height));
    paint_menu(window, state);
    let _ = window.show();
    let _ = window.set_focus();
}

#[tauri::command]
pub(crate) fn tray_popup_choose(window: tauri::WebviewWindow, id: String) -> Result<(), String> {
    let label = is_valid_tray_window(&window)?;
    if active_label().as_deref() != Some(label.as_str()) {
        return Ok(());
    }
    let app = window.app_handle().clone();
    close(&app);
    dispatch_action(&app, &id);
    Ok(())
}

// The reservation follows the job from the worker to the event loop. A burst
// of clicks cannot invalidate its first request or enqueue more popup builds.
struct OpenReservation<'a>(&'a AtomicBool);

impl<'a> OpenReservation<'a> {
    fn try_acquire(opening: &'a AtomicBool) -> Option<Self> {
        if opening.swap(true, Ordering::AcqRel) {
            return None;
        }
        Some(Self(opening))
    }
}

impl Drop for OpenReservation<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub(crate) fn open_async(app: &tauri::AppHandle, backend: &Arc<Backend>) {
    if backend.smoke || active_label().is_some() {
        return;
    }
    let Some(reservation) = OpenReservation::try_acquire(&OPENING) else {
        return;
    };
    let ticket = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let (point, area) = cursor_and_work_area(app);
    let cached = CACHED_STATE.lock().ok().and_then(|cache| cache.clone());
    let view = app.clone();
    let root = backend.profile_root.clone();
    let open = move |state: Arc<Value>| {
        let _reservation = reservation;
        if GENERATION.load(Ordering::Acquire) != ticket {
            return;
        }
        let menu = TrayPresentation { state, point, area };
        if let Err(error) = open_on_main_thread(&view, &root, menu) {
            crate::crash_diag::record(&format!("Could not open Orbit tray menu: {error}"));
            close(&view);
        }
    };
    // Defer window creation out of the notification area's native callback.
    if let Some(state) = cached {
        let _ = app.run_on_main_thread(move || open(state));
        return;
    }
    let app_bg = app.clone();
    let backend = Arc::clone(backend);
    let _ = std::thread::Builder::new()
        .name("orbit-tray-open".into())
        .spawn(move || {
            if GENERATION.load(Ordering::Acquire) != ticket {
                return;
            }
            let state = Arc::new(build_tray_state(&app_bg, &backend));
            if let Ok(mut cache) = CACHED_STATE.lock() {
                cache.get_or_insert_with(|| Arc::clone(&state));
            }
            let _ = app_bg.run_on_main_thread(move || {
                let latest = CACHED_STATE.lock().ok().and_then(|cache| cache.clone());
                open(latest.unwrap_or(state));
            });
        });
}

fn open_on_main_thread(
    app: &tauri::AppHandle,
    profile_root: &Path,
    menu: TrayPresentation,
) -> Result<(), String> {
    let bounds = menu.bounds();
    let state = Arc::clone(&menu.state);
    let label = TRAY_LABEL.to_owned();
    SAW_FOCUS.store(false, Ordering::Release);
    if let Ok(mut guard) = ACTIVE_LABEL.lock() {
        *guard = Some(label.clone());
    }
    if let Ok(mut guard) = PRESENTATION.lock() {
        *guard = Some(menu);
    }

    if let Some(existing) = app.get_webview_window(&label) {
        if RENDERER_READY.load(Ordering::Acquire) {
            show_menu(&existing, &state, bounds);
        }
        return Ok(());
    }

    if let Ok(mut guard) = SHOW_AT.lock() {
        *guard = None;
    }

    create_popup(app, profile_root, bounds)
}

fn create_popup(
    app: &tauri::AppHandle,
    profile_root: &Path,
    bounds: PopupBounds,
) -> Result<(), String> {
    RENDERER_READY.store(false, Ordering::Release);
    if let Ok(mut painted) = PAINTED_STATE.lock() {
        *painted = None;
    }
    let init_script = r#"(() => {
  const { invoke } = window.__TAURI_INTERNALS__;
  const listeners = new Set();
  let shownState;
  window.__orbitTrayEmit = next => {
    const serialized = JSON.stringify(next);
    if (serialized === shownState) return;
    shownState = serialized;
    for (const fn of listeners) {
      try { fn(next); } catch {}
    }
  };
  window.orbitTray = {
    state: async () => {
      const state = await invoke('tray_popup_state');
      shownState = JSON.stringify(state);
      return state;
    },
    choose: id => invoke('tray_popup_choose', { id: String(id) }).catch(() => {}),
    onUpdate: fn => {
      if (typeof fn === 'function') listeners.add(fn);
    }
  };
  window.addEventListener('DOMContentLoaded', () => {
    Promise.resolve(window.trayReady).catch(() => {}).finally(() => {
      invoke('tray_popup_ready').catch(() => {});
    });
  });
})();"#;

    let data_dir = profile_root.join("webview2");
    let mut builder =
        WebviewWindowBuilder::new(app, TRAY_LABEL, WebviewUrl::App("tray-menu.html".into()))
            .title("Orbit")
            .data_directory(data_dir)
            .position(bounds.x, bounds.y)
            .inner_size(bounds.width, bounds.height)
            .decorations(false)
            .resizable(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .visible(false)
            .initialization_script(init_script)
            .on_navigation(|url| url.host_str() == Some("tauri.localhost"));
    #[cfg(not(target_os = "macos"))]
    {
        builder = builder.transparent(true).shadow(false);
    }
    builder.build().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_win32_ampersands_without_dropping_characters() {
        assert_eq!(
            escape_win32_mnemonic("Hot Dogs, Horseshoes & Hand Grenades"),
            "Hot Dogs, Horseshoes && Hand Grenades"
        );
    }

    #[test]
    fn builds_orbit_tray_items_preserving_special_titles_and_clip_actions() {
        let games = vec![
            json!({"id":"steam:450540","title":"Hot Dogs, Horseshoes & Hand Grenades","installed":true,"lastPlayed":200}),
            json!({"id":"roblox:1","title":"Roblox","robloxPlaceId":"1","lastPlayed":100}),
        ];
        let items = build_items(
            &games,
            &json!({"phase":"recording","saving":false}),
            &|_| None,
        );
        assert_eq!(items[0]["label"], "Hot Dogs, Horseshoes & Hand Grenades");
        assert!(items.iter().any(|i| i["label"] == "Open Orbit"));
        assert!(items.iter().any(|i| i["label"] == "Quit Orbit"));
        assert!(
            !items
                .iter()
                .any(|i| i["label"].as_str().is_some_and(|s| s.contains("Rust")))
        );
        assert!(
            items
                .iter()
                .any(|i| i["id"] == "save" && i["enabled"] == true)
        );
        assert!(items.iter().any(|i| i["id"] == "stop"));
        assert!(items.iter().any(|i| i["id"] == "restart" && i["enabled"] == false));
    }

    #[test]
    fn clamps_popup_bounds_within_monitor_work_area() {
        let items = vec![
            json!({"id":"open"}),
            json!({"type":"separator"}),
            json!({"id":"quit"}),
        ];
        let area = WorkArea {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1032.0,
        };
        let b = popup_bounds((1880.0, 1028.0), area, &items);
        assert_eq!(b.width, 280.0);
        assert_eq!(b.height, 131.0);
        assert_eq!(b.x, 1640.0);
        assert_eq!(b.y, 889.0);
    }

    #[test]
    fn rapid_clicks_share_one_pending_open_until_it_finishes() {
        let opening = AtomicBool::new(false);
        let first = OpenReservation::try_acquire(&opening).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..16 {
                scope.spawn(|| assert!(OpenReservation::try_acquire(&opening).is_none()));
            }
        });
        drop(first);
        assert!(OpenReservation::try_acquire(&opening).is_some());
    }

    #[test]
    fn focus_loss_respects_show_grace_window() {
        assert!(!should_close_on_focus_loss(false, None));
        assert!(!should_close_on_focus_loss(false, Some(150)));
        assert!(should_close_on_focus_loss(true, Some(10)));
        assert!(should_close_on_focus_loss(false, Some(450)));
    }
}

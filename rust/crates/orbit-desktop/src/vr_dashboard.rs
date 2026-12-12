//! Orbit VR dashboard, wrist watch, and captured-panel workspace host (talks to OrbitVR.exe).
use crate::{Backend, current_sessions, social};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    io::{BufRead, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager, PhysicalSize, WebviewUrl, WebviewWindowBuilder};

const PANEL_WIDTH: usize = 1536;
const PANEL_HEIGHT: usize = 960;
const WATCH_WIDTH: usize = 1024;
const WATCH_HEIGHT: usize = 512;
const CAPTURE_WIDTH: usize = 1920;
const CAPTURE_HEIGHT: usize = 1200;
const CAPTURE_TOOLBAR_CSS_Y: f64 = 584.0;
const CAPTURE_BAR_HEIGHT: usize = 105; // (640 - 584) / 640 * 1200 = 105
const CAPTURE_VIEW_HEIGHT: usize = CAPTURE_HEIGHT - CAPTURE_BAR_HEIGHT; // 1095
const LAYOUT_KEY: &str = "orbit-vr-layouts-v1";
const RECOVERY_KEY: &str = "orbit-vr-room-recovery-v1";
const WATCH_KEY: &str = "orbit-vr-watch-v1";
const ANCHORS: [&str; 5] = ["dashboard", "pinned", "wrist-left", "wrist-right", "head"];
const PANEL_WIN_LABEL: &str = "vr-panel";
const WATCH_WIN_LABEL: &str = "vr-watch";

static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);

// ---------------------------------------------------------------------------
// Protocol & Model Helpers
// ---------------------------------------------------------------------------

pub fn encode_command(value: &Value) -> Result<Vec<u8>, String> {
    let json = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    if json.len() > 16_000 {
        return Err("Overlay command is too large.".into());
    }
    let mut packet = Vec::with_capacity(5 + json.len());
    packet.extend_from_slice(&((json.len() + 1) as u32).to_le_bytes());
    packet.push(0);
    packet.extend_from_slice(&json);
    Ok(packet)
}

pub fn encode_panel_frame(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() != PANEL_WIDTH * PANEL_HEIGHT * 4 {
        return Err("Invalid overlay frame.".into());
    }
    let mut packet = Vec::with_capacity(13 + bytes.len());
    packet.extend_from_slice(&((bytes.len() + 9) as u32).to_le_bytes());
    packet.push(1);
    packet.extend_from_slice(&(PANEL_WIDTH as i32).to_le_bytes());
    packet.extend_from_slice(&(PANEL_HEIGHT as i32).to_le_bytes());
    packet.extend_from_slice(bytes);
    Ok(packet)
}

pub fn encode_capture_frame(id: u8, bytes: &[u8]) -> Result<Vec<u8>, String> {
    if !(1..=4).contains(&id) || bytes.len() != CAPTURE_WIDTH * CAPTURE_HEIGHT * 4 {
        return Err("Invalid capture panel frame.".into());
    }
    let mut packet = Vec::with_capacity(14 + bytes.len());
    packet.extend_from_slice(&((bytes.len() + 10) as u32).to_le_bytes());
    packet.push(2);
    packet.push(id);
    packet.extend_from_slice(&(CAPTURE_WIDTH as i32).to_le_bytes());
    packet.extend_from_slice(&(CAPTURE_HEIGHT as i32).to_le_bytes());
    packet.extend_from_slice(bytes);
    Ok(packet)
}

pub fn encode_watch_frame(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() != WATCH_WIDTH * WATCH_HEIGHT * 4 {
        return Err("Invalid watch frame.".into());
    }
    let mut packet = Vec::with_capacity(13 + bytes.len());
    packet.extend_from_slice(&((bytes.len() + 9) as u32).to_le_bytes());
    packet.push(3);
    packet.extend_from_slice(&(WATCH_WIDTH as i32).to_le_bytes());
    packet.extend_from_slice(&(WATCH_HEIGHT as i32).to_le_bytes());
    packet.extend_from_slice(bytes);
    Ok(packet)
}

fn clamp_f64(v: &Value, default: f64, min: f64, max: f64) -> f64 {
    v.as_f64()
        .filter(|n| n.is_finite())
        .map(|n| n.clamp(min, max))
        .unwrap_or(default)
}

fn valid_matrix(v: &Value) -> Option<[f64; 12]> {
    let arr = v.as_array()?;
    if arr.len() != 12 {
        return None;
    }
    let mut out = [0.0; 12];
    for (i, item) in arr.iter().enumerate() {
        let n = item.as_f64()?;
        if !n.is_finite() || n.abs() > 10_000.0 {
            return None;
        }
        out[i] = n;
    }
    Some(out)
}

fn normalize_placement(v: &Value) -> Value {
    let id = v["id"]
        .as_u64()
        .or_else(|| v["panelId"].as_u64())
        .map(|n| n.min(4))
        .unwrap_or(0);
    let anchor = v["anchor"]
        .as_str()
        .filter(|a| ANCHORS.contains(a))
        .unwrap_or("pinned");
    let mut obj = json!({
        "id": id,
        "anchor": anchor,
        "width": clamp_f64(&v["width"], 1.1, 0.18, 3.0),
        "alpha": clamp_f64(&v["alpha"], 1.0, 0.15, 1.0),
        "curve": clamp_f64(&v["curve"], 0.0, 0.0, 1.0),
        "x": clamp_f64(&v["x"], 0.0, -3.0, 3.0),
        "y": clamp_f64(&v["y"], 0.0, -3.0, 3.0),
        "z": clamp_f64(&v["z"], 0.0, -3.0, 3.0),
        "yaw": clamp_f64(&v["yaw"], 0.0, -180.0, 180.0),
        "pitch": clamp_f64(&v["pitch"], 0.0, -180.0, 180.0),
    });
    if let Some(basis) = valid_matrix(&v["basis"]) {
        obj["basis"] = json!(basis);
    }
    obj
}

fn normalize_layouts(raw: Option<&str>) -> Vec<Value> {
    let parsed: Option<Value> = raw.and_then(|s| serde_json::from_str(s).ok());
    let Some(items) = parsed.as_ref().and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter(|v| v["name"].is_string() && v["panels"].is_array())
        .take(12)
        .map(|v| {
            let name = v["name"]
                .as_str()
                .unwrap_or("Layout")
                .trim()
                .chars()
                .take(48)
                .collect::<String>();
            let name = if name.is_empty() {
                "Layout".to_owned()
            } else {
                name
            };
            let universe = v["universe"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(100)
                .collect::<String>();
            let panels: Vec<Value> = v["panels"]
                .as_array()
                .into_iter()
                .flatten()
                .take(5)
                .map(normalize_placement)
                .collect();
            let hud_anchor = v["hud"]["anchor"]
                .as_str()
                .filter(|a| ANCHORS.contains(a) && *a != "dashboard")
                .unwrap_or("wrist-left");
            json!({
                "name": name,
                "universe": universe,
                "panels": panels,
                "hud": {
                    "enabled": v["hud"]["enabled"] == true,
                    "anchor": hud_anchor,
                }
            })
        })
        .collect()
}

fn parse_recovery(raw: Option<&str>) -> Option<Value> {
    let r: Value = serde_json::from_str(raw?).ok()?;
    let universe = r["universe"].as_str()?.chars().take(100).collect::<String>();
    let before = valid_matrix(&r["before"])?;
    let target = valid_matrix(&r["target"])?;
    Some(json!({ "universe": universe, "before": before, "target": target }))
}

fn matrices_close(a: &[f64; 12], b: &[f64; 12]) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() <= 0.0001)
}

fn offset_matrix(m: &[f64; 12], height: f64, yaw: f64) -> Result<[f64; 12], String> {
    if !height.is_finite() || height.abs() > 0.5 || !yaw.is_finite() || yaw.abs() > 45.0 {
        return Err("Use a height step up to 50 cm or a turn up to 45°.".into());
    }
    let a = yaw.to_radians();
    let (c, s) = (a.cos(), a.sin());
    let r = [c, 0.0, s, 0.0, 0.0, 1.0, 0.0, height, -s, 0.0, c, 0.0];
    let mut out = [0.0; 12];
    for row in 0..3 {
        for col in 0..3 {
            for k in 0..3 {
                out[row * 4 + col] += m[row * 4 + k] * r[k * 4 + col];
            }
        }
        out[row * 4 + 3] = m[row * 4 + 3];
        for k in 0..3 {
            out[row * 4 + 3] += m[row * 4 + k] * r[k * 4 + 3];
        }
    }
    Ok(out)
}

fn normalize_watch_prefs(v: &Value, default_enabled: bool) -> Value {
    let style = if v["style"] == "watch" {
        "watch"
    } else {
        "toolbar"
    };
    let anchor = if v["anchor"] == "wrist-right" {
        "wrist-right"
    } else {
        "wrist-left"
    };
    let (min_w, max_w, def_w) = if style == "watch" {
        (0.05, 0.09, 0.065)
    } else {
        (0.10, 0.18, 0.14)
    };
    let width = v["width"]
        .as_f64()
        .filter(|w| w.is_finite())
        .map(|w| {
            let migrated = if style == "toolbar" && (w - 0.26).abs() < 1e-6 {
                0.14
            } else if style == "watch" && (w - 0.085).abs() < 1e-6 {
                0.065
            } else {
                w
            };
            migrated.clamp(min_w, max_w)
        })
        .unwrap_or(def_w);
    json!({
        "enabled": v["enabled"].as_bool().unwrap_or(default_enabled),
        "style": style,
        "anchor": anchor,
        "width": width,
    })
}

fn capture_point(x: f64, y: f64, width: u32, height: u32, view_height: f64) -> Option<(f64, f64)> {
    if !x.is_finite() || !y.is_finite() || width == 0 || height == 0 {
        return None;
    }
    let scale = (1024.0 / width as f64).min(view_height / height as f64);
    let w = width as f64 * scale;
    let h = height as f64 * scale;
    let left = (1024.0 - w) / 2.0;
    let top = (view_height - h) / 2.0;
    if x < left || x > left + w || y < top || y > top + h {
        return None;
    }
    Some(((x - left) / w, (y - top) / h))
}

fn watch_tool_allowed(input: &Value) -> Result<Value, String> {
    let kind = input["type"]
        .as_str()
        .ok_or("Choose a VR tool.")?;
    const ALLOWED: [&str; 10] = [
        "watch",
        "media",
        "interaction",
        "panels-visible",
        "panel-focus",
        "panel-visible",
        "capture-close",
        "placement",
        "capture-type",
        "dashboard",
    ];
    if !ALLOWED.contains(&kind) {
        return Err("This action belongs in the Orbit dashboard.".into());
    }
    if kind == "placement" {
        let pid = input["panelId"]
            .as_u64()
            .filter(|id| (1..=4).contains(id))
            .ok_or("Choose a screen.")?;
        let mut out = json!({ "type": "placement", "panelId": pid });
        if let Some(w) = input["width"].as_f64().filter(|n| n.is_finite()) {
            out["width"] = json!(w.clamp(0.18, 3.0));
        }
        if input["recenter"] == true {
            out["recenter"] = json!(true);
        }
        return Ok(out);
    }
    Ok(input.clone())
}

// ---------------------------------------------------------------------------
// Pipe Transport (commands first, round-robin newest pixels)
// ---------------------------------------------------------------------------

struct TransportInner {
    commands: VecDeque<Vec<u8>>,
    frames: BTreeMap<u8, Vec<u8>>,
    cursor: u8,
    closed: bool,
}

struct Transport {
    inner: Mutex<TransportInner>,
    wake: Condvar,
}

impl Transport {
    fn start(stdin: std::process::ChildStdin) -> Arc<Self> {
        let transport = Arc::new(Self {
            inner: Mutex::new(TransportInner {
                commands: VecDeque::new(),
                frames: BTreeMap::new(),
                cursor: 255,
                closed: false,
            }),
            wake: Condvar::new(),
        });
        let worker = Arc::clone(&transport);
        let _ = std::thread::Builder::new()
            .name("orbit-vr-writer".into())
            .spawn(move || {
                let mut writer = BufWriter::with_capacity(64 * 1024, stdin);
                loop {
                    let next = {
                        let mut guard = match worker.inner.lock() {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                        while !guard.closed
                            && guard.commands.is_empty()
                            && guard.frames.is_empty()
                        {
                            guard = match worker.wake.wait(guard) {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                        }
                        if guard.closed && guard.commands.is_empty() {
                            return;
                        }
                        if let Some(cmd) = guard.commands.pop_front() {
                            cmd
                        } else {
                            let id = guard
                                .frames
                                .keys()
                                .copied()
                                .find(|k| *k > guard.cursor)
                                .or_else(|| guard.frames.keys().copied().next())
                                .unwrap();
                            guard.cursor = id;
                            guard.frames.remove(&id).unwrap()
                        }
                    };
                    if writer.write_all(&next).is_err() || writer.flush().is_err() {
                        worker.close();
                        return;
                    }
                }
            });
        transport
    }

    fn command(&self, packet: Vec<u8>) {
        if let Ok(mut guard) = self.inner.lock()
            && !guard.closed
        {
            guard.commands.push_back(packet);
            self.wake.notify_one();
        }
    }

    fn frame(&self, id: u8, packet: Vec<u8>) {
        if let Ok(mut guard) = self.inner.lock()
            && !guard.closed
        {
            guard.frames.insert(id, packet);
            self.wake.notify_one();
        }
    }

    fn discard(&self, id: u8) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.frames.remove(&id);
        }
    }

    fn close(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.closed = true;
            guard.commands.clear();
            guard.frames.clear();
            self.wake.notify_all();
        }
    }
}

// ---------------------------------------------------------------------------
// Native Screen / Window / Offscreen-WebView Capture
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct SourceEntry {
    source_id: String,
    name: String,
    hwnd: Option<isize>,
    monitor_index: Option<usize>,
    identity: Option<String>,
    expires_at: Instant,
}

struct CapturePanel {
    id: u8,
    name: String,
    hwnd: Option<isize>,
    monitor_index: Option<usize>,
    identity: Option<String>,
    control: bool,
    visible: bool,
    video_width: u32,
    video_height: u32,
    placement: Value,
    latest_preview: Mutex<Option<(String, Instant)>>,
    stop_flag: Arc<AtomicBool>,
}

fn now_millis() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

#[cfg(windows)]
mod win_cap {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows_capture::encoder::{ImageEncoder, ImageEncoderPixelFormat, ImageFormat};
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, RECT},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
            CreateFontW, CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject, DrawTextW,
            EnumDisplayMonitors, FillRect, GetDC, GetMonitorInfoW, HALFTONE, HDC, HMONITOR,
            MONITORINFOEXW, ReleaseDC, SRCCOPY, SelectObject, SetBkMode, SetStretchBltMode,
            SetTextColor, StretchBlt, TRANSPARENT,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GWL_EXSTYLE, GetAncestor, GetClientRect, GetWindowLongPtrW,
            GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
            HWND_BOTTOM, IsIconic, IsWindow, IsWindowVisible, PW_RENDERFULLCONTENT,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos,
            WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
        },
    };

    #[link(name = "user32")]
    unsafe extern "system" {
        fn PrintWindow(hwnd: HWND, hdc_blt: HDC, n_flags: u32) -> i32;
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: HWND,
            dw_attribute: u32,
            pv_attribute: *const c_void,
            cb_attribute: u32,
        ) -> i32;
        fn DwmGetWindowAttribute(
            hwnd: HWND,
            dw_attribute: u32,
            pv_attribute: *mut c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    pub(super) struct ListedSource {
        pub(super) source_id: String,
        pub(super) name: String,
        pub(super) hwnd: Option<isize>,
        pub(super) monitor_index: Option<usize>,
        pub(super) preview: Option<String>,
    }

    fn parse_hex_color(hex: &str, fallback: (u8, u8, u8)) -> (u8, u8, u8) {
        let h = hex.strip_prefix('#').unwrap_or(hex);
        if h.len() != 6 {
            return fallback;
        }
        let Ok(r) = u8::from_str_radix(&h[0..2], 16) else {
            return fallback;
        };
        let Ok(g) = u8::from_str_radix(&h[2..4], 16) else {
            return fallback;
        };
        let Ok(b) = u8::from_str_radix(&h[4..6], 16) else {
            return fallback;
        };
        (r, g, b)
    }

    fn gdi_colorref((r, g, b): (u8, u8, u8)) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    struct DibBuffer {
        mem_dc: HDC,
        bitmap: *mut c_void,
        old_bmp: *mut c_void,
        bits: *mut u8,
        width: usize,
        height: usize,
    }

    impl DibBuffer {
        fn new(width: usize, height: usize) -> Option<Self> {
            let screen_dc = unsafe { GetDC(std::ptr::null_mut()) };
            if screen_dc.is_null() {
                return None;
            }
            let mem_dc = unsafe { CreateCompatibleDC(screen_dc) };
            unsafe { ReleaseDC(std::ptr::null_mut(), screen_dc) };
            if mem_dc.is_null() {
                return None;
            }
            let mut info = BITMAPINFO::default();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // Top-down BGRA
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bitmap = unsafe {
                CreateDIBSection(mem_dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0)
            };
            if bitmap.is_null() || bits.is_null() {
                unsafe { DeleteDC(mem_dc) };
                return None;
            }
            let old_bmp = unsafe { SelectObject(mem_dc, bitmap) };
            Some(Self {
                mem_dc,
                bitmap,
                old_bmp,
                bits: bits.cast::<u8>(),
                width,
                height,
            })
        }

        fn as_slice(&self) -> &[u8] {
            unsafe { std::slice::from_raw_parts(self.bits, self.width * self.height * 4) }
        }

        fn as_mut_slice(&mut self) -> &mut [u8] {
            unsafe { std::slice::from_raw_parts_mut(self.bits, self.width * self.height * 4) }
        }
    }

    impl Drop for DibBuffer {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.mem_dc, self.old_bmp);
                DeleteObject(self.bitmap);
                DeleteDC(self.mem_dc);
            }
        }
    }

    pub(super) fn cloak_offscreen_webview(hwnd_val: isize) {
        let hwnd = hwnd_val as HWND;
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next_ex = ex
                | (WS_EX_TOOLWINDOW as isize)
                | (WS_EX_NOACTIVATE as isize)
                | (WS_EX_TRANSPARENT as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex);
            let cloaked: u32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                13, // DWMWA_CLOAK
                (&cloaked as *const u32).cast(),
                size_of::<u32>() as u32,
            );
            let _ = SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }

    pub(super) fn capture_webview_panel_bgra(hwnd_val: isize) -> Option<Vec<u8>> {
        let hwnd = hwnd_val as HWND;
        if unsafe { IsWindow(hwnd) } == 0 {
            return None;
        }
        let mut rect = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
            return None;
        }
        let src_w = (rect.right - rect.left).max(1) as usize;
        let src_h = (rect.bottom - rect.top).max(1) as usize;
        let dib = DibBuffer::new(src_w, src_h)?;
        if unsafe { PrintWindow(hwnd, dib.mem_dc, PW_RENDERFULLCONTENT) } == 0 {
            return None;
        }
        let mut bytes = if src_w == PANEL_WIDTH && src_h == PANEL_HEIGHT {
            dib.as_slice().to_vec()
        } else {
            let scaled = DibBuffer::new(PANEL_WIDTH, PANEL_HEIGHT)?;
            unsafe {
                SetStretchBltMode(scaled.mem_dc, HALFTONE);
                StretchBlt(
                    scaled.mem_dc,
                    0,
                    0,
                    PANEL_WIDTH as i32,
                    PANEL_HEIGHT as i32,
                    dib.mem_dc,
                    0,
                    0,
                    src_w as i32,
                    src_h as i32,
                    SRCCOPY,
                );
            }
            scaled.as_slice().to_vec()
        };
        let has_color = bytes
            .chunks_exact(4)
            .step_by(64)
            .any(|px| (px[0] | px[1] | px[2]) != 0);
        if !has_color {
            return None;
        }
        apply_rounded_opaque_alpha(&mut bytes, PANEL_WIDTH, PANEL_HEIGHT, 42);
        Some(bytes)
    }

    pub(super) fn capture_webview_watch_bgra(
        hwnd_val: isize,
        rects: &[(f64, f64, f64, f64, f64)],
    ) -> Option<Vec<u8>> {
        let hwnd = hwnd_val as HWND;
        if unsafe { IsWindow(hwnd) } == 0 {
            return None;
        }
        let mut rect = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
            return None;
        }
        let src_w = (rect.right - rect.left).max(1) as usize;
        let src_h = (rect.bottom - rect.top).max(1) as usize;
        let dib = DibBuffer::new(src_w, src_h)?;
        if unsafe { PrintWindow(hwnd, dib.mem_dc, PW_RENDERFULLCONTENT) } == 0 {
            return None;
        }
        let mut bytes = if src_w == WATCH_WIDTH && src_h == WATCH_HEIGHT {
            dib.as_slice().to_vec()
        } else {
            let scaled = DibBuffer::new(WATCH_WIDTH, WATCH_HEIGHT)?;
            unsafe {
                SetStretchBltMode(scaled.mem_dc, HALFTONE);
                StretchBlt(
                    scaled.mem_dc,
                    0,
                    0,
                    WATCH_WIDTH as i32,
                    WATCH_HEIGHT as i32,
                    dib.mem_dc,
                    0,
                    0,
                    src_w as i32,
                    src_h as i32,
                    SRCCOPY,
                );
            }
            scaled.as_slice().to_vec()
        };
        let has_color = bytes
            .chunks_exact(4)
            .step_by(32)
            .any(|px| (px[0] | px[1] | px[2]) != 0);
        if !has_color {
            return None;
        }
        mask_watch_alpha(&mut bytes, WATCH_WIDTH, WATCH_HEIGHT, rects);
        Some(bytes)
    }

    fn point_in_rounded_rect(x: i32, y: i32, rx: f64, ry: f64, rw: f64, rh: f64, r: f64) -> bool {
        let px = x as f64 + 0.5;
        let py = y as f64 + 0.5;
        if px < rx || px >= rx + rw || py < ry || py >= ry + rh {
            return false;
        }
        let rad = r.min(rw / 2.0).min(rh / 2.0).max(0.0);
        if rad <= 0.5 {
            return true;
        }
        let cx = if px < rx + rad {
            rx + rad - px
        } else if px > rx + rw - rad {
            px - (rx + rw - rad)
        } else {
            return true;
        };
        let cy = if py < ry + rad {
            ry + rad - py
        } else if py > ry + rh - rad {
            py - (ry + rh - rad)
        } else {
            return true;
        };
        cx * cx + cy * cy <= rad * rad
    }

    fn apply_rounded_opaque_alpha(bytes: &mut [u8], w: usize, h: usize, radius: usize) {
        let r = radius as f64;
        for y in 0..h {
            let in_y_mid = y >= radius && y < h - radius;
            let row = y * w * 4;
            for x in 0..w {
                let inside = in_y_mid
                    || (x >= radius && x < w - radius)
                    || point_in_rounded_rect(x as i32, y as i32, 0.0, 0.0, w as f64, h as f64, r);
                let idx = row + x * 4;
                if inside {
                    bytes[idx + 3] = 255;
                } else {
                    bytes[idx..idx + 4].fill(0);
                }
            }
        }
    }

    fn mask_watch_alpha(
        bytes: &mut [u8],
        w: usize,
        h: usize,
        rects: &[(f64, f64, f64, f64, f64)],
    ) {
        if rects.is_empty() {
            // Fallback safe mask covering the whole watch canvas if DOM rects have not reported yet.
            apply_rounded_opaque_alpha(bytes, w, h, 38);
            return;
        }
        for y in 0..h {
            let row = y * w * 4;
            for x in 0..w {
                let inside = rects
                    .iter()
                    .any(|&(rx, ry, rw, rh, rad)| point_in_rounded_rect(x as i32, y as i32, rx, ry, rw, rh, rad));
                let idx = row + x * 4;
                if inside {
                    bytes[idx + 3] = 255;
                } else {
                    bytes[idx..idx + 4].fill(0);
                }
            }
        }
    }

    fn encode_jpeg_256x160(bgra: &[u8], width: usize, height: usize) -> Option<String> {
        let (tw, th) = (256usize, 160usize);
        let mut thumb = vec![0u8; tw * th * 4];
        for y in 0..th {
            let sy = y * height / th;
            for x in 0..tw {
                let sx = x * width / tw;
                let s_idx = (sy * width + sx) * 4;
                let d_idx = (y * tw + x) * 4;
                if let (Some(src), Some(dst)) = (bgra.get(s_idx..s_idx + 4), thumb.get_mut(d_idx..d_idx + 4)) {
                    dst.copy_from_slice(src);
                    dst[3] = 255;
                }
            }
        }
        let jpeg = ImageEncoder::new(ImageFormat::Jpeg, ImageEncoderPixelFormat::Bgra8)
            .ok()?
            .encode(&thumb, tw as u32, th as u32)
            .ok()?;
        Some(format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg)))
    }

    fn monitor_rects() -> Vec<(isize, String, RECT)> {
        struct State {
            out: Vec<(isize, String, RECT)>,
        }
        unsafe extern "system" fn visit(
            hm: HMONITOR,
            _: HDC,
            _: *mut RECT,
            data: LPARAM,
        ) -> i32 {
            let state = unsafe { &mut *(data as *mut State) };
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if unsafe { GetMonitorInfoW(hm, &mut info as *mut MONITORINFOEXW as *mut _) } != 0 {
                let idx = state.out.len() + 1;
                let primary = if info.monitorInfo.dwFlags & 1 != 0 {
                    " (Primary)"
                } else {
                    ""
                };
                state.out.push((
                    idx as isize,
                    format!("Display {idx}{primary}"),
                    info.monitorInfo.rcMonitor,
                ));
            }
            1
        }
        let mut state = State { out: Vec::new() };
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(visit),
                (&mut state as *mut State) as LPARAM,
            );
        }
        state.out
    }

    fn capture_hwnd_rect(hwnd_val: isize) -> Option<(DibBuffer, u32, u32)> {
        let hwnd = hwnd_val as HWND;
        if unsafe { IsWindow(hwnd) } == 0 || unsafe { IsIconic(hwnd) } != 0 {
            return None;
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
            return None;
        }
        let w = (rect.right - rect.left).clamp(1, 7680) as usize;
        let h = (rect.bottom - rect.top).clamp(1, 4320) as usize;
        let dib = DibBuffer::new(w, h)?;
        if unsafe { PrintWindow(hwnd, dib.mem_dc, PW_RENDERFULLCONTENT) } == 0 {
            let wdc = unsafe { GetDC(hwnd) };
            if wdc.is_null() {
                return None;
            }
            let ok = unsafe { bitblt_copy(dib.mem_dc, 0, 0, w as i32, h as i32, wdc, 0, 0) };
            unsafe { ReleaseDC(hwnd, wdc) };
            if !ok {
                return None;
            }
        }
        Some((dib, w as u32, h as u32))
    }

    unsafe fn bitblt_copy(
        dst: HDC,
        dx: i32,
        dy: i32,
        w: i32,
        h: i32,
        src: HDC,
        sx: i32,
        sy: i32,
    ) -> bool {
        unsafe {
            windows_sys::Win32::Graphics::Gdi::BitBlt(dst, dx, dy, w, h, src, sx, sy, SRCCOPY) != 0
        }
    }

    fn capture_monitor_rect(rc: RECT) -> Option<(DibBuffer, u32, u32)> {
        let w = (rc.right - rc.left).clamp(1, 7680) as usize;
        let h = (rc.bottom - rc.top).clamp(1, 4320) as usize;
        let dib = DibBuffer::new(w, h)?;
        let sdc = unsafe { GetDC(std::ptr::null_mut()) };
        if sdc.is_null() {
            return None;
        }
        let ok = unsafe { bitblt_copy(dib.mem_dc, 0, 0, w as i32, h as i32, sdc, rc.left, rc.top) };
        unsafe { ReleaseDC(std::ptr::null_mut(), sdc) };
        ok.then_some((dib, w as u32, h as u32))
    }

    pub(super) fn list_sources(exclude_pids: bool) -> Vec<ListedSource> {
        let mut results = Vec::new();
        for (idx, name, rc) in monitor_rects() {
            let preview = capture_monitor_rect(rc)
                .and_then(|(d, w, h)| encode_jpeg_256x160(d.as_slice(), w as usize, h as usize));
            results.push(ListedSource {
                source_id: format!("screen:{idx}:0"),
                name,
                hwnd: None,
                monitor_index: Some(idx as usize),
                preview,
            });
        }
        struct WinWalk {
            self_pid: u32,
            exclude_pids: bool,
            rows: Vec<(isize, String)>,
        }
        unsafe extern "system" fn visit_win(hwnd: HWND, data: LPARAM) -> i32 {
            let walk = unsafe { &mut *(data as *mut WinWalk) };
            if walk.rows.len() >= 64 {
                return 0;
            }
            if unsafe { IsWindowVisible(hwnd) } == 0
                || unsafe { IsIconic(hwnd) } != 0
                || unsafe { GetAncestor(hwnd, 2) } != hwnd
            {
                return 1;
            }
            let mut cloaked: u32 = 0;
            if unsafe {
                DwmGetWindowAttribute(
                    hwnd,
                    14, // DWMWA_CLOAKED
                    (&mut cloaked as *mut u32).cast(),
                    size_of::<u32>() as u32,
                )
            } == 0
                && cloaked != 0
            {
                return 1;
            }
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            if walk.exclude_pids && pid == walk.self_pid {
                return 1;
            }
            let len = unsafe { GetWindowTextLengthW(hwnd) };
            if len <= 0 {
                return 1;
            }
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut rect) } == 0
                || rect.right - rect.left < 60
                || rect.bottom - rect.top < 40
            {
                return 1;
            }
            let mut buf = vec![0u16; (len as usize) + 1];
            let read = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
            if read <= 0 {
                return 1;
            }
            let title = String::from_utf16_lossy(&buf[..read as usize]);
            if title == "Program Manager" {
                return 1;
            }
            walk.rows.push((hwnd as isize, title));
            1
        }
        let mut walk = WinWalk {
            self_pid: std::process::id(),
            exclude_pids,
            rows: Vec::new(),
        };
        unsafe {
            EnumWindows(Some(visit_win), (&mut walk as *mut WinWalk) as LPARAM);
        }
        for (hwnd, name) in walk.rows {
            let preview = capture_hwnd_rect(hwnd)
                .and_then(|(d, w, h)| encode_jpeg_256x160(d.as_slice(), w as usize, h as usize));
            results.push(ListedSource {
                source_id: format!("window:{hwnd}:0"),
                name: name.chars().take(120).collect(),
                hwnd: Some(hwnd),
                monitor_index: None,
                preview,
            });
        }
        results
    }

    pub(super) fn preview_for_source(hwnd: Option<isize>, monitor_index: Option<usize>) -> Option<String> {
        if let Some(h) = hwnd {
            let (d, w, h_px) = capture_hwnd_rect(h)?;
            encode_jpeg_256x160(d.as_slice(), w as usize, h_px as usize)
        } else if let Some(idx) = monitor_index {
            let (_, _, rc) = monitor_rects().into_iter().find(|(i, _, _)| *i as usize == idx)?;
            let (d, w, h_px) = capture_monitor_rect(rc)?;
            encode_jpeg_256x160(d.as_slice(), w as usize, h_px as usize)
        } else {
            None
        }
    }

    pub(super) fn capture_panel_frame(
        hwnd: Option<isize>,
        monitor_index: Option<usize>,
        theme: &Value,
        control: bool,
    ) -> Option<(Vec<u8>, u32, u32, Option<String>)> {
        let (src_dib, src_w, src_h) = if let Some(h) = hwnd {
            capture_hwnd_rect(h)?
        } else if let Some(idx) = monitor_index {
            let (_, _, rc) = monitor_rects().into_iter().find(|(i, _, _)| *i as usize == idx)?;
            capture_monitor_rect(rc)?
        } else {
            return None;
        };

        let bg = parse_hex_color(theme["background"].as_str().unwrap_or("#10141b"), (16, 20, 27));
        let surf = parse_hex_color(theme["surface"].as_str().unwrap_or("#19212c"), (25, 33, 44));
        let txt = parse_hex_color(theme["text"].as_str().unwrap_or("#eef4fc"), (238, 244, 252));
        let acc = parse_hex_color(theme["accent"].as_str().unwrap_or("#8cc5ff"), (140, 197, 255));

        let mut dst = DibBuffer::new(CAPTURE_WIDTH, CAPTURE_HEIGHT)?;
        let bg_brush = unsafe { CreateSolidBrush(gdi_colorref(bg)) };
        let bar_brush = unsafe { CreateSolidBrush(gdi_colorref(surf)) };
        let accent_brush = unsafe { CreateSolidBrush(gdi_colorref(acc)) };

        let full_rc = RECT {
            left: 0,
            top: 0,
            right: CAPTURE_WIDTH as i32,
            bottom: CAPTURE_HEIGHT as i32,
        };
        unsafe { FillRect(dst.mem_dc, &full_rc, bg_brush) };

        // Fit source inside 1920 x 1095 preserving proportions cleanly.
        let scale = (CAPTURE_WIDTH as f64 / src_w as f64)
            .min(CAPTURE_VIEW_HEIGHT as f64 / src_h as f64);
        let draw_w = ((src_w as f64 * scale).round() as i32).max(1);
        let draw_h = ((src_h as f64 * scale).round() as i32).max(1);
        let draw_x = ((CAPTURE_WIDTH as i32) - draw_w) / 2;
        let draw_y = ((CAPTURE_VIEW_HEIGHT as i32) - draw_h) / 2;
        unsafe {
            SetStretchBltMode(dst.mem_dc, HALFTONE);
            StretchBlt(
                dst.mem_dc,
                draw_x,
                draw_y,
                draw_w,
                draw_h,
                src_dib.mem_dc,
                0,
                0,
                src_w as i32,
                src_h as i32,
                SRCCOPY,
            );
        }

        // Paint Orbit's bottom screen-action toolbar matching vr-capture.cjs hit rects (x < 512 | < 768 | < 896 | >= 896 in 1024 coords -> 1.875x scale):
        let bar_rc = RECT {
            left: 0,
            top: CAPTURE_VIEW_HEIGHT as i32,
            right: CAPTURE_WIDTH as i32,
            bottom: CAPTURE_HEIGHT as i32,
        };
        unsafe { FillRect(dst.mem_dc, &bar_rc, bar_brush) };

        let buttons: [(&str, i32, i32, bool); 4] = [
            ("Move", 16, 944, control),
            ("Resize", 976, 1424, false),
            ("Hide", 1456, 1664, false),
            ("Close", 1696, 1904, false),
        ];
        let font_face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
        let font = unsafe {
            CreateFontW(
                38,
                0,
                0,
                0,
                700,
                0,
                0,
                0,
                1,
                0,
                0,
                4,
                0,
                font_face.as_ptr(),
            )
        };
        let old_font = if !font.is_null() {
            unsafe { SelectObject(dst.mem_dc, font.cast()) }
        } else {
            std::ptr::null_mut()
        };
        unsafe {
            SetBkMode(dst.mem_dc, TRANSPARENT as i32);
        }
        for (label, left, right, highlight) in buttons {
            let mut brc = RECT {
                left,
                top: (CAPTURE_VIEW_HEIGHT + 12) as i32,
                right,
                bottom: (CAPTURE_HEIGHT - 12) as i32,
            };
            unsafe {
                FillRect(dst.mem_dc, &brc, if highlight { accent_brush } else { bg_brush });
                SetTextColor(
                    dst.mem_dc,
                    gdi_colorref(if highlight { bg } else { txt }),
                );
                let mut wide: Vec<u16> = label.encode_utf16().collect();
                DrawTextW(
                    dst.mem_dc,
                    wide.as_mut_ptr(),
                    wide.len() as i32,
                    &mut brc,
                    0x0000_0001 | 0x0000_0004 | 0x0000_0020, // DT_CENTER | DT_VCENTER | DT_SINGLELINE
                );
            }
        }
        if !old_font.is_null() {
            unsafe { SelectObject(dst.mem_dc, old_font) };
        }
        if !font.is_null() {
            unsafe { DeleteObject(font.cast()) };
        }
        unsafe {
            DeleteObject(bg_brush.cast());
            DeleteObject(bar_brush.cast());
            DeleteObject(accent_brush.cast());
        }

        // GDI fills alpha=0 on DIB sections; force alpha=255 for premultiplied OpenVR upload.
        let slice = dst.as_mut_slice();
        for chunk in slice.chunks_exact_mut(4) {
            chunk[3] = 255;
        }
        let thumb = encode_jpeg_256x160(slice, CAPTURE_WIDTH, CAPTURE_HEIGHT);
        Some((slice.to_vec(), src_w, src_h, thumb))
    }
}

// ---------------------------------------------------------------------------
// Dashboard & Workspace Coordinator
// ---------------------------------------------------------------------------

struct LiveHelper {
    child: Child,
    transport: Arc<Transport>,
    requests: Mutex<HashMap<String, mpsc::Sender<Result<Value, String>>>>,
    pending_mode: Mutex<Option<(String, mpsc::Sender<Result<(), String>>)>>,
    stop_flag: Arc<AtomicBool>,
}

struct DashboardInner {
    phase: String,
    mode: String,
    visible: bool,
    watch_visible: bool,
    error: String,
    frames: u64,
    fixture: bool,
    installed: bool,
    helper: Option<Arc<LiveHelper>>,
    telemetry: Value,
    interaction: bool,
    captures_visible: bool,
    focused_panel: u8,
    selected_panel: u8,
    main_placement: Value,
    hud: Value,
    watch: Value,
    sources: HashMap<String, SourceEntry>,
    panels: BTreeMap<u8, Arc<CapturePanel>>,
    watch_mask_rects: Vec<(f64, f64, f64, f64, f64)>,
    opening: bool,
}

impl Default for DashboardInner {
    fn default() -> Self {
        Self {
            phase: "off".into(),
            mode: "dashboard".into(),
            visible: false,
            watch_visible: false,
            error: String::new(),
            frames: 0,
            fixture: false,
            installed: helper_dir().is_ok(),
            helper: None,
            telemetry: Value::Null,
            interaction: false,
            captures_visible: true,
            focused_panel: 0,
            selected_panel: 0,
            main_placement: normalize_placement(&json!({ "id": 0, "anchor": "dashboard" })),
            hud: json!({ "enabled": false, "anchor": "wrist-left" }),
            watch: normalize_watch_prefs(&Value::Null, false),
            sources: HashMap::new(),
            panels: BTreeMap::new(),
            watch_mask_rects: Vec::new(),
            opening: false,
        }
    }
}

pub(crate) struct VrDashboard {
    inner: Mutex<DashboardInner>,
    workspace_lock: Mutex<()>,
}

impl Default for VrDashboard {
    fn default() -> Self {
        Self {
            inner: Mutex::new(DashboardInner::default()),
            workspace_lock: Mutex::new(()),
        }
    }
}

pub(crate) fn helper_dir() -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("vr"));
    }
    candidates.push(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("src")
            .join("native")
            .join("vr"),
    );
    for dir in candidates {
        if dir.join("OrbitVR.exe").is_file() && dir.join("openvr_api.dll").is_file() {
            return Ok(dir);
        }
    }
    Err("Orbit VR helper files are missing. Reinstall Orbit to restore them.".into())
}

fn validate_vr_window(window: &tauri::WebviewWindow, expected_label: &str) -> Result<(), String> {
    let url = window.url().map_err(|e| e.to_string())?;
    let local = (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
        || (["http", "https"].contains(&url.scheme())
            && url.host_str() == Some("tauri.localhost"));
    if window.label() != expected_label || !local {
        return Err("Untrusted VR caller.".into());
    }
    Ok(())
}

fn ui_theme_json(values: &Value) -> Value {
    let c = crate::theme_icon::resolved_interface_theme(values);
    let hex = |rgb: [u8; 3]| format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
    let muted = [
        ((c.text[0] as f64 * 0.65) + (c.background[0] as f64 * 0.35)).round() as u8,
        ((c.text[1] as f64 * 0.65) + (c.background[1] as f64 * 0.35)).round() as u8,
        ((c.text[2] as f64 * 0.65) + (c.background[2] as f64 * 0.35)).round() as u8,
    ];
    json!({
        "background": hex(c.background),
        "surface": hex(c.surface),
        "text": hex(c.text),
        "muted": hex(muted),
        "accent": hex(c.accent),
    })
}

impl VrDashboard {
    pub(crate) fn snapshot(&self) -> Value {
        let Ok(g) = self.inner.lock() else {
            return json!({
                "phase": "off", "mode": "dashboard", "visible": false,
                "error": "", "frames": 0, "experimental": true,
                "installed": false, "running": false
            });
        };
        json!({
            "phase": g.phase,
            "mode": g.mode,
            "visible": g.visible,
            "error": g.error,
            "frames": g.frames,
            "experimental": true,
            "installed": g.installed,
            "running": g.helper.is_some() && matches!(g.phase.as_str(), "connecting" | "ready"),
        })
    }

    pub(crate) fn open(
        self: &Arc<Self>,
        app: &AppHandle,
        backend: &Arc<Backend>,
        fixture: bool,
    ) -> Result<Value, String> {
        {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| "VR service unavailable.")?;
            if g.opening {
                return Err("VR overlay is already starting.".into());
            }
            if g.helper.is_some() {
                drop(g);
                return self.set_mode(backend, "dashboard");
            }
            g.opening = true;
            g.phase = "connecting".into();
            g.mode = "dashboard".into();
            g.visible = false;
            g.error.clear();
            g.frames = 0;
            g.fixture = fixture;
            g.installed = true;
        }
        let res = self.start_inner(app, backend, fixture);
        if let Ok(mut g) = self.inner.lock() {
            g.opening = false;
            if let Err(ref err) = res {
                g.phase = "error".into();
                g.error = err.clone();
            }
        }
        if res.is_err() {
            let _ = self.stop(app, backend);
            if let Ok(mut g) = self.inner.lock()
                && let Err(ref err) = res
            {
                g.phase = "error".into();
                g.error = err.clone();
            }
        }
        res
    }

    fn start_inner(
        self: &Arc<Self>,
        app: &AppHandle,
        backend: &Arc<Backend>,
        fixture: bool,
    ) -> Result<Value, String> {
        let dir = helper_dir()?;
        let exe = dir.join("OrbitVR.exe");
        let saved_watch = backend
            .profile
            .lock()
            .ok()
            .and_then(|p| p.ui["values"][WATCH_KEY].as_str().map(str::to_owned));
        let watch_val = saved_watch
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or(Value::Null);
        let initial_watch = normalize_watch_prefs(&watch_val, false);
        if let Ok(mut g) = self.inner.lock() {
            g.watch = initial_watch.clone();
        }

        self.ensure_panel_webview(app, backend)?;

        let mut cmd = Command::new(&exe);
        cmd.current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if fixture {
            cmd.arg("--fixture");
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Could not start Orbit VR helper: {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or("Could not connect to Orbit VR input pipe.")?;
        let stdout = child
            .stdout
            .take()
            .ok_or("Could not connect to Orbit VR output pipe.")?;
        let transport = Transport::start(stdin);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let helper = Arc::new(LiveHelper {
            child,
            transport: Arc::clone(&transport),
            requests: Mutex::new(HashMap::new()),
            pending_mode: Mutex::new(None),
            stop_flag: Arc::clone(&stop_flag),
        });
        if let Ok(mut g) = self.inner.lock() {
            g.helper = Some(Arc::clone(&helper));
        }

        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let vr_for_read = Arc::clone(self);
        let app_for_read = app.clone();
        let backend_for_read = Arc::clone(backend);
        let helper_for_read = Arc::clone(&helper);
        let _ = std::thread::Builder::new()
            .name("orbit-vr-reader".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut ready_tx = Some(ready_tx);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) => break,
                        Ok(_) => {
                            if line.len() > 65_536 {
                                if let Some(tx) = ready_tx.take() {
                                    let _ = tx.send(Err("Invalid VR helper response.".into()));
                                }
                                break;
                            }
                            let trimmed = line.trim().trim_start_matches('\u{feff}');
                            if trimmed.is_empty() {
                                continue;
                            }
                            match serde_json::from_str::<Value>(trimmed) {
                                Ok(msg) => {
                                    vr_for_read.handle_helper_message(
                                        &app_for_read,
                                        &backend_for_read,
                                        &helper_for_read,
                                        &msg,
                                        &mut ready_tx,
                                    );
                                }
                                Err(_) => {
                                    if let Some(tx) = ready_tx.take() {
                                        let _ = tx.send(Err("Invalid VR helper response.".into()));
                                    }
                                    break;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
                if let Some(tx) = ready_tx.take() {
                    let _ = tx.send(Err("The VR helper stopped before connecting.".into()));
                }
                vr_for_read.on_helper_exit(&app_for_read, &helper_for_read);
            });

        match ready_rx.recv_timeout(Duration::from_secs(15)) {
            Ok(Ok(())) => {}
            Ok(Err(err)) => return Err(err),
            Err(_) => return Err("SteamVR did not respond. Start it and try again.".into()),
        }

        let mut watch_cmd = initial_watch;
        watch_cmd["type"] = json!("watch");
        watch_cmd["enabled"] = json!(false);
        let _ = self.rpc(&watch_cmd);

        let icon_file = dir.join("orbit.png");
        if icon_file.is_file()
            && let Ok(pkt) = encode_command(&json!({
                "type": "icon",
                "file": icon_file.to_string_lossy()
            }))
        {
            transport.command(pkt);
        }

        self.start_pump_loop(app, backend, &helper);
        Ok(self.snapshot())
    }

    fn on_helper_exit(&self, app: &AppHandle, dead: &Arc<LiveHelper>) {
        dead.stop_flag.store(true, Ordering::Release);
        dead.transport.close();
        let should_cleanup = {
            let Ok(mut g) = self.inner.lock() else {
                return;
            };
            if g.helper
                .as_ref()
                .is_none_or(|cur| !Arc::ptr_eq(cur, dead))
            {
                return;
            }
            g.helper = None;
            g.visible = false;
            g.watch_visible = false;
            if g.phase != "off" {
                g.phase = "off".into();
            }
            for panel in g.panels.values() {
                panel.stop_flag.store(true, Ordering::Release);
            }
            g.panels.clear();
            g.sources.clear();
            true
        };
        if should_cleanup {
            close_webview_if_open(app, PANEL_WIN_LABEL);
            close_webview_if_open(app, WATCH_WIN_LABEL);
            let _ = app.emit("orbit-vr-status", self.snapshot());
        }
    }

    fn handle_helper_message(
        self: &Arc<Self>,
        app: &AppHandle,
        backend: &Arc<Backend>,
        helper: &Arc<LiveHelper>,
        msg: &Value,
        ready_tx: &mut Option<mpsc::Sender<Result<(), String>>>,
    ) {
        let kind = msg["type"].as_str().unwrap_or_default();
        match kind {
            "ready" => {
                if let Ok(mut g) = self.inner.lock() {
                    g.phase = "ready".into();
                }
                if let Some(tx) = ready_tx.take() {
                    let _ = tx.send(Ok(()));
                }
                let _ = app.emit("orbit-vr-status", self.snapshot());
            }
            "fatal" => {
                let err = msg["message"]
                    .as_str()
                    .unwrap_or("SteamVR connection failed.")
                    .chars()
                    .take(500)
                    .collect::<String>();
                if let Ok(mut g) = self.inner.lock() {
                    g.phase = "error".into();
                    g.error = err.clone();
                }
                if let Some(tx) = ready_tx.take() {
                    let _ = tx.send(Err(err));
                }
                helper.transport.close();
                let _ = app.emit("orbit-vr-status", self.snapshot());
            }
            "error" => {
                let err = msg["message"]
                    .as_str()
                    .unwrap_or("Overlay error.")
                    .chars()
                    .take(500)
                    .collect::<String>();
                if let Ok(mut g) = self.inner.lock() {
                    g.error = err.clone();
                }
                if let Ok(mut pm) = helper.pending_mode.lock()
                    && let Some((_, tx)) = pm.take()
                {
                    let _ = tx.send(Err(err.clone()));
                }
                let _ = app.emit_to(PANEL_WIN_LABEL, "vr-panel:error", err);
                let _ = app.emit("orbit-vr-status", self.snapshot());
            }
            "reply" => {
                if let Some(req_id) = msg["requestId"].as_str()
                    && let Ok(mut reqs) = helper.requests.lock()
                    && let Some(tx) = reqs.remove(req_id)
                {
                    if let Some(err) = msg["error"].as_str() {
                        let _ = tx.send(Err(err.to_owned()));
                    } else {
                        let _ = tx.send(Ok(msg["data"].clone()));
                    }
                }
            }
            "telemetry" => {
                let should_send_panel = if let Ok(mut g) = self.inner.lock() {
                    g.telemetry = msg.clone();
                    g.visible
                } else {
                    false
                };
                self.push_watch_update(app, backend);
                if should_send_panel {
                    let _ = app.emit_to(PANEL_WIN_LABEL, "vr-panel:telemetry", msg);
                }
            }
            "watch" => {
                if let Ok(mut g) = self.inner.lock() {
                    let mut merged = g.watch.clone();
                    if let (Some(dst), Some(src)) = (merged.as_object_mut(), msg.as_object()) {
                        for (k, v) in src {
                            dst.insert(k.clone(), v.clone());
                        }
                    }
                    g.watch = normalize_watch_prefs(&merged, msg["enabled"] == true);
                    if g.watch["enabled"] != true || g.watch["style"] == "watch" {
                        g.focused_panel = 0;
                    }
                }
                self.push_watch_update(app, backend);
            }
            "watch-focus" => {
                if let Ok(mut g) = self.inner.lock() {
                    g.watch["armed"] = json!(msg["armed"] == true);
                }
                self.push_watch_update(app, backend);
            }
            "watch-visibility" => {
                let vis = msg["visible"] == true;
                if let Ok(mut g) = self.inner.lock() {
                    g.watch_visible = vis;
                }
                if vis {
                    let _ = self.ensure_watch_webview(app, backend);
                    self.push_watch_update(app, backend);
                } else {
                    helper.transport.discard(5);
                }
            }
            "panel-placement" => {
                if let Some(pid) = msg["panelId"].as_u64().map(|n| n as u8)
                    && let Ok(mut g) = self.inner.lock()
                {
                    if let Some(panel) = g.panels.get_mut(&pid)
                        && let Some(p) = Arc::get_mut(panel)
                    {
                        p.placement = normalize_placement(&msg["placement"]);
                    }
                    if let Some(fp) = msg["focusedPanel"].as_u64() {
                        g.focused_panel = fp as u8;
                    }
                }
                self.push_watch_update(app, backend);
            }
            "panel-visibility" => {
                if let Some(pid) = msg["panelId"].as_u64().map(|n| n as u8) {
                    let vis = msg["visible"] == true;
                    let panel = self
                        .inner
                        .lock()
                        .ok()
                        .and_then(|g| g.panels.get(&pid).cloned());
                    if let Some(panel) = panel {
                        // Sync capture loop visibility if panel exists
                        if let Ok(mut g) = self.inner.lock()
                            && let Some(p) = g.panels.get_mut(&pid)
                            && let Some(mp) = Arc::get_mut(p)
                        {
                            mp.visible = vis;
                        }
                        let _ = panel;
                        if !vis {
                            helper.transport.discard(pid);
                        }
                    }
                }
            }
            "visibility" => {
                let vis = msg["visible"] == true;
                if let Ok(mut g) = self.inner.lock() {
                    g.visible = vis;
                }
                if !vis {
                    helper.transport.discard(0);
                } else if let Ok(data) = self.panel_data(backend) {
                    let _ = app.emit_to(PANEL_WIN_LABEL, "vr-panel:update", data);
                }
                let _ = app.emit_to(PANEL_WIN_LABEL, "vr-panel:visible", vis);
                let _ = app.emit("orbit-vr-status", self.snapshot());
            }
            "mode" => {
                let next_mode = msg["mode"].as_str().unwrap_or("dashboard").to_owned();
                if let Ok(mut g) = self.inner.lock() {
                    g.mode = next_mode.clone();
                    if msg["placement"].is_object() {
                        g.main_placement = normalize_placement(&msg["placement"]);
                    } else {
                        g.main_placement["anchor"] = json!(next_mode);
                    }
                }
                if let Ok(mut pm) = helper.pending_mode.lock()
                    && let Some((expected, tx)) = pm.as_ref()
                    && expected == &next_mode
                {
                    let _ = tx.send(Ok(()));
                    *pm = None;
                }
                let _ = app.emit_to(PANEL_WIN_LABEL, "vr-panel:mode", &next_mode);
                let _ = app.emit("orbit-vr-status", self.snapshot());
            }
            "pointer" => {
                let panel_id = msg["panelId"].as_u64().unwrap_or(0) as u8;
                let event_type = msg["eventType"].as_str().unwrap_or_default();
                let x = msg["x"].as_f64().unwrap_or(0.0);
                let y = msg["y"].as_f64().unwrap_or(0.0);
                let delta = msg["delta"].as_f64().unwrap_or(0.0).clamp(-640.0, 640.0);
                if panel_id == 5 {
                    let _ = app.emit_to(
                        WATCH_WIN_LABEL,
                        "vr-watch:pointer",
                        json!({
                            "type": event_type,
                            "x": x.clamp(0.0, 1023.0),
                            "y": y.clamp(0.0, 511.0),
                        }),
                    );
                } else if panel_id == 0 {
                    if matches!(event_type, "move" | "down" | "click" | "scroll") {
                        let _ = app.emit_to(
                            PANEL_WIN_LABEL,
                            "vr-panel:pointer",
                            json!({
                                "type": event_type,
                                "x": x.clamp(0.0, 1023.0),
                                "y": y.clamp(0.0, 639.0),
                                "delta": delta,
                            }),
                        );
                    }
                } else {
                    self.handle_capture_pointer(app, backend, panel_id, msg);
                }
            }
            "keyboard" => {
                let ctx = msg["context"].as_str().unwrap_or_default();
                let panel_id = msg["panelId"].as_u64().unwrap_or(0) as u8;
                let text = msg["text"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(128)
                    .collect::<String>();
                if ctx == "layout" {
                    let short = text.chars().take(48).collect::<String>();
                    let _ = app.emit_to(PANEL_WIN_LABEL, "vr-panel:tool-keyboard", short);
                } else if panel_id > 0 {
                    if let Err(err) = self.capture_text(panel_id, &text) {
                        let _ = app.emit_to(PANEL_WIN_LABEL, "vr-panel:error", &err);
                        let _ = app.emit_to(WATCH_WIN_LABEL, "vr-watch:error", err);
                    }
                } else {
                    let _ = app.emit_to(PANEL_WIN_LABEL, "vr-panel:keyboard", text);
                }
            }
            "frame" => {
                if let Ok(mut g) = self.inner.lock() {
                    g.frames = g.frames.saturating_add(1);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn stop_on_shutdown(&self) {
        let helper = {
            let mut g = match self.inner.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            for panel in g.panels.values() {
                panel.stop_flag.store(true, Ordering::Release);
            }
            g.phase = "off".into();
            g.visible = false;
            g.watch_visible = false;
            g.panels.clear();
            g.sources.clear();
            g.helper.clone()
        };
        if let Some(ref h) = helper {
            h.stop_flag.store(true, Ordering::Release);
            if let Ok(pkt) = encode_command(&json!({ "type": "stop" })) {
                h.transport.command(pkt);
            }
            h.transport.close();
        }
        if let Ok(mut g) = self.inner.lock()
            && let Some(mut h) = g.helper.take()
            && let Some(inner_h) = Arc::get_mut(&mut h)
        {
            let deadline = Instant::now() + Duration::from_secs(1);
            while Instant::now() < deadline {
                if let Ok(Some(_)) = inner_h.child.try_wait() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            let _ = inner_h.child.kill();
            let _ = inner_h.child.wait();
        }
    }

    pub(crate) fn stop(&self, app: &AppHandle, backend: &Arc<Backend>) -> Result<Value, String> {
        let helper = {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| "VR service unavailable.")?;
            for panel in g.panels.values() {
                panel.stop_flag.store(true, Ordering::Release);
            }
            g.phase = "off".into();
            g.visible = false;
            g.watch_visible = false;
            g.interaction = false;
            g.focused_panel = 0;
            g.selected_panel = 0;
            g.hud = json!({ "enabled": false, "anchor": "wrist-left" });
            g.telemetry = Value::Null;
            g.panels.clear();
            g.sources.clear();
            g.helper.clone()
        };

        if let Some(ref h) = helper {
            let _ = self.restore_room_with_helper(h, backend);
            h.stop_flag.store(true, Ordering::Release);
            if let Ok(pkt) = encode_command(&json!({ "type": "stop" })) {
                h.transport.command(pkt);
            }
            h.transport.close();
        }
        if let Ok(mut g) = self.inner.lock() {
            if let Some(mut h) = g.helper.take()
                && let Some(inner_h) = Arc::get_mut(&mut h)
            {
                let deadline = Instant::now() + Duration::from_secs(2);
                while Instant::now() < deadline {
                    if let Ok(Some(_)) = inner_h.child.try_wait() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                let _ = inner_h.child.kill();
                let _ = inner_h.child.wait();
            }
        }
        close_webview_if_open(app, PANEL_WIN_LABEL);
        close_webview_if_open(app, WATCH_WIN_LABEL);
        let _ = app.emit("orbit-vr-status", self.snapshot());
        Ok(self.snapshot())
    }

    pub(crate) fn set_mode(&self, backend: &Arc<Backend>, value: &str) -> Result<Value, String> {
        if !ANCHORS.contains(&value) {
            return Err("Choose a panel position.".into());
        }
        let _ = backend;
        let helper = self
            .inner
            .lock()
            .ok()
            .and_then(|g| g.helper.clone())
            .ok_or("Open Orbit in VR first.")?;
        let (tx, rx) = mpsc::channel();
        {
            let mut pm = helper
                .pending_mode
                .lock()
                .map_err(|_| "VR mode unavailable.")?;
            if pm.is_some() {
                return Err("Wait for the current panel change.".into());
            }
            *pm = Some((value.to_owned(), tx));
        }
        let pkt = encode_command(&json!({ "type": "mode", "mode": value }))?;
        helper.transport.command(pkt);
        match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(())) => Ok(self.snapshot()),
            Ok(Err(e)) => Err(e),
            Err(_) => {
                if let Ok(mut pm) = helper.pending_mode.lock() {
                    *pm = None;
                }
                Err("SteamVR did not confirm the panel change.".into())
            }
        }
    }

    fn rpc(&self, command: &Value) -> Result<Value, String> {
        let helper = self
            .inner
            .lock()
            .ok()
            .and_then(|g| g.helper.clone())
            .ok_or("Open Orbit in VR first.")?;
        self.rpc_with_helper(&helper, command)
    }

    fn rpc_with_helper(&self, helper: &LiveHelper, command: &Value) -> Result<Value, String> {
        let req_id = format!("vr-{}", NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = mpsc::channel();
        {
            let mut reqs = helper
                .requests
                .lock()
                .map_err(|_| "VR helper unavailable.")?;
            if reqs.len() >= 16 {
                return Err("Wait for the current VR operation.".into());
            }
            reqs.insert(req_id.clone(), tx);
        }
        let mut payload = command.clone();
        if let Some(map) = payload.as_object_mut() {
            map.insert("requestId".into(), json!(req_id));
        }
        helper.transport.command(encode_command(&payload)?);
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(res) => res,
            Err(_) => {
                if let Ok(mut reqs) = helper.requests.lock() {
                    reqs.remove(&req_id);
                }
                Err("SteamVR did not confirm the operation.".into())
            }
        }
    }

    // -----------------------------------------------------------------------
    // Offscreen WebViews (vr-panel & vr-watch) & Frame Pump
    // -----------------------------------------------------------------------

    fn ensure_panel_webview(&self, app: &AppHandle, backend: &Arc<Backend>) -> Result<(), String> {
        if app.get_webview_window(PANEL_WIN_LABEL).is_some() {
            return Ok(());
        }
        let data_dir = backend.profile_root.join("webview2");
        let init_script = vr_panel_init_script();
        let builder = WebviewWindowBuilder::new(
            app,
            PANEL_WIN_LABEL,
            WebviewUrl::App("vr-panel.html".into()),
        )
        .title("Orbit VR Panel")
        .data_directory(data_dir)
        .inner_size(PANEL_WIDTH as f64, PANEL_HEIGHT as f64)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .focused(false)
        .visible(true)
        .initialization_script(&init_script)
        .on_navigation(|url| url.host_str() == Some("tauri.localhost"));
        #[cfg(not(target_os = "macos"))]
        let builder = builder.transparent(true).shadow(false);
        let win = builder.build().map_err(|e| e.to_string())?;
        let _ = win.set_size(PhysicalSize::new(PANEL_WIDTH as u32, PANEL_HEIGHT as u32));
        let scale = win.scale_factor().unwrap_or(1.0).max(0.5);
        let _ = win.set_zoom(1.5 / scale);
        #[cfg(windows)]
        if let Ok(hwnd) = win.hwnd() {
            win_cap::cloak_offscreen_webview(hwnd.0 as isize);
        }
        Ok(())
    }

    fn ensure_watch_webview(&self, app: &AppHandle, backend: &Arc<Backend>) -> Result<(), String> {
        if app.get_webview_window(WATCH_WIN_LABEL).is_some() {
            return Ok(());
        }
        let data_dir = backend.profile_root.join("webview2");
        let init_script = vr_watch_init_script();
        let builder = WebviewWindowBuilder::new(
            app,
            WATCH_WIN_LABEL,
            WebviewUrl::App("vr-watch.html".into()),
        )
        .title("Orbit Watch")
        .data_directory(data_dir)
        .inner_size(WATCH_WIDTH as f64, WATCH_HEIGHT as f64)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .focused(false)
        .visible(true)
        .initialization_script(&init_script)
        .on_navigation(|url| url.host_str() == Some("tauri.localhost"));
        #[cfg(not(target_os = "macos"))]
        let builder = builder.transparent(true).shadow(false);
        let win = builder.build().map_err(|e| e.to_string())?;
        let _ = win.set_size(PhysicalSize::new(WATCH_WIDTH as u32, WATCH_HEIGHT as u32));
        let scale = win.scale_factor().unwrap_or(1.0).max(0.5);
        let _ = win.set_zoom(1.0 / scale);
        #[cfg(windows)]
        if let Ok(hwnd) = win.hwnd() {
            win_cap::cloak_offscreen_webview(hwnd.0 as isize);
        }
        Ok(())
    }

    fn start_pump_loop(
        self: &Arc<Self>,
        app: &AppHandle,
        backend: &Arc<Backend>,
        helper: &Arc<LiveHelper>,
    ) {
        let vr = Arc::clone(self);
        let app = app.clone();
        let backend = Arc::clone(backend);
        let helper = Arc::clone(helper);
        let _ = std::thread::Builder::new()
            .name("orbit-vr-pump".into())
            .spawn(move || {
                let mut last_data_push = Instant::now() - Duration::from_secs(10);
                let mut last_theme_key = String::new();
                while !helper.stop_flag.load(Ordering::Acquire) {
                    let (vis, watch_vis, rects) = vr
                        .inner
                        .lock()
                        .map(|g| (g.visible, g.watch_visible, g.watch_mask_rects.clone()))
                        .unwrap_or((false, false, Vec::new()));
                    #[cfg(windows)]
                    {
                        if vis
                            && let Some(win) = app.get_webview_window(PANEL_WIN_LABEL)
                            && let Ok(hwnd) = win.hwnd()
                            && let Some(bgra) = win_cap::capture_webview_panel_bgra(hwnd.0 as isize)
                            && let Ok(pkt) = encode_panel_frame(&bgra)
                        {
                            helper.transport.frame(0, pkt);
                        }
                        if watch_vis
                            && let Some(win) = app.get_webview_window(WATCH_WIN_LABEL)
                            && let Ok(hwnd) = win.hwnd()
                            && let Some(bgra) =
                                win_cap::capture_webview_watch_bgra(hwnd.0 as isize, &rects)
                            && let Ok(pkt) = encode_watch_frame(&bgra)
                        {
                            helper.transport.frame(5, pkt);
                        }
                    }
                    if vis && last_data_push.elapsed() >= Duration::from_secs(3) {
                        last_data_push = Instant::now();
                        if let Ok(data) = vr.panel_data(&backend) {
                            let theme_str = serde_json::to_string(&data["theme"]).unwrap_or_default();
                            if theme_str != last_theme_key {
                                last_theme_key = theme_str;
                                let mut theme_cmd = data["theme"].clone();
                                theme_cmd["type"] = json!("hud-theme");
                                if let Ok(pkt) = encode_command(&theme_cmd) {
                                    helper.transport.command(pkt);
                                }
                            }
                            let _ = app.emit_to(PANEL_WIN_LABEL, "vr-panel:update", data);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(if vis || watch_vis { 36 } else { 140 }));
                }
            });
    }

    // -----------------------------------------------------------------------
    // Workspace State, Data & Actions
    // -----------------------------------------------------------------------

    pub(crate) fn panel_data(&self, backend: &Backend) -> Result<Value, String> {
        let p = backend
            .profile
            .lock()
            .map_err(|_| "Profile service unavailable.")?;
        let snap = crate::runtime_snapshot(backend, &p)?;
        let values = &p.ui["values"];
        let private_ids: Vec<String> = values["orbit-couch-home-v1"]
            .as_str()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .and_then(|v| {
                v["privateIds"].as_array().map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
            })
            .unwrap_or_default();
        let mut visible_ids = std::collections::HashSet::new();
        let mut games = Vec::new();
        for g in snap["games"].as_array().into_iter().flatten() {
            let Some(id) = g["id"].as_str() else {
                continue;
            };
            if g["hidden"] == true || private_ids.iter().any(|pid| pid == id) {
                continue;
            }
            visible_ids.insert(id.to_owned());
            let installed = g["installed"] == true;
            let playable = installed
                || g["alternateLaunch"] == true
                || g["launcherAvailable"] == true
                || g["directLaunchAvailable"] == true;
            let action_label = if installed
                || g["alternateLaunch"] == true
                || g["directLaunchAvailable"] == true
            {
                "Play"
            } else if g["launcherAvailable"] == true {
                "Open launcher"
            } else {
                "Not installed"
            };
            let collections: Vec<&str> = g["collections"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .take(30)
                .collect();
            let notes = p.library["preferences"][id]["notes"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(4000)
                .collect::<String>();
            games.push(json!({
                "id": id,
                "title": g["title"].as_str().unwrap_or_default().chars().take(300).collect::<String>(),
                "kind": g["kind"],
                "installed": installed,
                "playable": playable,
                "actionLabel": action_label,
                "favorite": g["favorite"] == true,
                "collections": collections,
                "cover": g["cover"],
                "hero": g["hero"],
                "lastPlayed": g["lastPlayed"].as_f64().unwrap_or(0.0),
                "notes": notes,
            }));
        }
        let sessions: Vec<Value> = current_sessions(backend)
            .into_iter()
            .filter(|s| s["id"].as_str().is_some_and(|id| visible_ids.contains(id)))
            .map(|s| {
                json!({
                    "id": s["id"],
                    "title": s["title"],
                    "seconds": s["seconds"].as_f64().unwrap_or(0.0).max(0.0),
                })
            })
            .collect();

        let social_snap = {
            let steam = backend
                .steam_friends
                .lock()
                .map(|sf| sf.snapshot())
                .unwrap_or(Value::Null);
            let remember = p.library["settings"]["rememberAccounts"] != false;
            let discord = backend.discord_friends.snapshot(remember);
            let hint = p.library["steamId"].as_str().unwrap_or_default();
            social::combine(steam, &discord, hint)
        };
        let friends: Vec<Value> = social_snap["friends"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|f| {
                matches!(
                    f["status"].as_str().unwrap_or_default(),
                    "online" | "playing" | "dnd"
                )
            })
            .take(60)
            .map(|f| {
                let mut providers = Vec::new();
                if f["steam"].is_object() {
                    providers.push("Steam");
                }
                if f["discord"].is_object() {
                    providers.push("Discord");
                }
                json!({
                    "id": f["id"],
                    "name": f["name"],
                    "activity": f["activity"].as_str().unwrap_or_default(),
                    "state": f["statusLabel"].as_str().or_else(|| f["status"].as_str()).unwrap_or("Online"),
                    "providers": providers,
                })
            })
            .collect();

        let downloads_raw = orbit_core::downloads::snapshot(
            snap["games"].as_array().map(Vec::as_slice).unwrap_or(&[]),
            &Value::Null,
            now_millis(),
        );
        let downloads: Vec<Value> = downloads_raw["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|d| d["id"].as_str().is_some_and(|id| visible_ids.contains(id)))
            .take(40)
            .map(|d| {
                let can_control = d["source"] == "Steam" && d["appId"].is_u64();
                json!({
                    "id": d["id"],
                    "title": d["title"],
                    "source": d["source"],
                    "canControl": can_control,
                    "active": d["progress"]["active"] == true,
                    "phase": d["progress"]["phase"].as_str().unwrap_or_default(),
                    "percent": d["progress"]["percent"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0),
                })
            })
            .collect();

        let theme = ui_theme_json(values);
        let mode = self
            .inner
            .lock()
            .map(|g| g.mode.clone())
            .unwrap_or_else(|_| "dashboard".into());
        Ok(json!({
            "games": games,
            "sessions": sessions,
            "friends": friends,
            "downloads": downloads,
            "theme": theme,
            "settings": { "mode": mode },
        }))
    }

    pub(crate) fn workspace_snapshot(&self, backend: &Backend) -> Value {
        let values = backend
            .profile
            .lock()
            .map(|p| p.ui["values"].clone())
            .unwrap_or(Value::Null);
        let layouts = normalize_layouts(values[LAYOUT_KEY].as_str());
        let recovery = parse_recovery(values[RECOVERY_KEY].as_str()).is_some();
        let g = self.inner.lock().ok();
        let panels: Vec<Value> = g
            .as_ref()
            .map(|inner| {
                inner
                    .panels
                    .values()
                    .map(|p| {
                        json!({
                            "id": p.id,
                            "name": p.name,
                            "kind": if p.hwnd.is_some() { "Window" } else { "Display" },
                            "control": p.control,
                            "canControl": p.hwnd.is_some(),
                            "width": p.video_width,
                            "height": p.video_height,
                            "placement": p.placement,
                            "visible": p.visible,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let capture_fps = (24usize / panels.len().max(1)).clamp(6, 24);
        json!({
            "watch": g.as_ref().map(|v| v.watch.clone()).unwrap_or(Value::Null),
            "capturesVisible": g.as_ref().is_none_or(|v| v.captures_visible),
            "interaction": g.as_ref().is_some_and(|v| v.interaction),
            "main": g.as_ref().map(|v| v.main_placement.clone()).unwrap_or(Value::Null),
            "telemetry": g.as_ref().map(|v| v.telemetry.clone()).unwrap_or(Value::Null),
            "panels": panels,
            "layouts": layouts,
            "recovery": recovery,
            "hud": g.as_ref().map(|v| v.hud.clone()).unwrap_or(Value::Null),
            "captureFps": capture_fps,
        })
    }

    fn watch_snapshot(&self, backend: &Backend) -> Value {
        let theme = backend
            .profile
            .lock()
            .map(|p| ui_theme_json(&p.ui["values"]))
            .unwrap_or_else(|_| ui_theme_json(&Value::Null));
        let previews = self.panel_previews_list(backend);
        let preview_map: HashMap<u8, (Option<String>, bool)> = previews
            .into_iter()
            .filter_map(|p| Some((p["id"].as_u64()? as u8, (p["preview"].as_str().map(str::to_owned), p["visible"] == true))))
            .collect();
        let g = self.inner.lock().ok();
        let panels: Vec<Value> = g
            .as_ref()
            .map(|inner| {
                inner
                    .panels
                    .values()
                    .map(|p| {
                        let (prev, vis) = preview_map
                            .get(&p.id)
                            .cloned()
                            .unwrap_or((None, p.visible));
                        json!({
                            "id": p.id,
                            "preview": prev,
                            "visible": vis,
                            "name": p.name,
                            "width": p.placement["width"],
                            "control": p.control,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        json!({
            "theme": theme,
            "telemetry": g.as_ref().map(|v| v.telemetry.clone()).unwrap_or(Value::Null),
            "watch": g.as_ref().map(|v| v.watch.clone()).unwrap_or(Value::Null),
            "panels": panels,
            "focusedPanel": g.as_ref().map(|v| v.focused_panel).unwrap_or(0),
            "selectedPanel": g.as_ref().map(|v| v.selected_panel).unwrap_or(0),
            "interaction": g.as_ref().is_some_and(|v| v.interaction),
            "capturesVisible": g.as_ref().is_none_or(|v| v.captures_visible),
        })
    }

    fn push_watch_update(&self, app: &AppHandle, backend: &Backend) {
        let vis = self.inner.lock().is_ok_and(|g| g.watch_visible);
        if vis {
            let _ = app.emit_to(WATCH_WIN_LABEL, "vr-watch:update", self.watch_snapshot(backend));
        }
    }

    fn panel_previews_list(&self, backend: &Backend) -> Vec<Value> {
        let _ = backend;
        let panels: Vec<Arc<CapturePanel>> = self
            .inner
            .lock()
            .map(|g| g.panels.values().cloned().collect())
            .unwrap_or_default();
        let mut out: Vec<Value> = panels
            .into_iter()
            .map(|p| {
                let preview = p
                    .latest_preview
                    .lock()
                    .ok()
                    .and_then(|guard| guard.as_ref().map(|(url, _)| url.clone()));
                json!({ "id": p.id, "preview": preview, "visible": p.visible })
            })
            .collect();
        let watch_enabled = self
            .inner
            .lock()
            .is_ok_and(|g| g.watch["enabled"] == true);
        out.push(json!({ "id": 0, "preview": Value::Null, "visible": watch_enabled }));
        out
    }

    fn list_sources(&self) -> Result<Vec<Value>, String> {
        let helper = self
            .inner
            .lock()
            .ok()
            .and_then(|g| g.helper.clone())
            .ok_or("Open Orbit in VR first.")?;
        let fixture = self.inner.lock().is_ok_and(|g| g.fixture);
        let mut out = Vec::new();
        let mut entries = HashMap::new();
        if fixture {
            for (sid, name, is_win) in [
                ("window:123:0", "Fixture window", true),
                ("screen:fixture:0", "Fixture display", false),
            ] {
                let token = format!("src-{}", NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed));
                entries.insert(
                    token.clone(),
                    SourceEntry {
                        source_id: sid.into(),
                        name: name.into(),
                        hwnd: is_win.then_some(123),
                        monitor_index: (!is_win).then_some(1),
                        identity: is_win.then_some("fixture:window".into()),
                        expires_at: Instant::now() + Duration::from_secs(60),
                    },
                );
                out.push(json!({
                    "token": token,
                    "name": name,
                    "kind": if is_win { "Window" } else { "Display" },
                    "preview": Value::Null,
                }));
            }
        } else {
            #[cfg(windows)]
            {
                let listed = win_cap::list_sources(true);
                for src in listed.into_iter().take(60) {
                    let identity = if let Some(h) = src.hwnd {
                        match self.rpc_with_helper(
                            &helper,
                            &json!({ "type": "window-identity", "hwnd": h.to_string() }),
                        ) {
                            Ok(v) => v["identity"].as_str().map(str::to_owned),
                            Err(_) => continue,
                        }
                    } else {
                        None
                    };
                    let token = format!("src-{}", NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed));
                    entries.insert(
                        token.clone(),
                        SourceEntry {
                            source_id: src.source_id,
                            name: src.name.clone(),
                            hwnd: src.hwnd,
                            monitor_index: src.monitor_index,
                            identity,
                            expires_at: Instant::now() + Duration::from_secs(60),
                        },
                    );
                    out.push(json!({
                        "token": token,
                        "name": src.name,
                        "kind": if src.hwnd.is_some() { "Window" } else { "Display" },
                        "preview": src.preview,
                    }));
                }
            }
        }
        if let Ok(mut g) = self.inner.lock() {
            g.sources = entries;
        }
        Ok(out)
    }

    fn source_previews(&self, tokens: &[String]) -> Result<Vec<Value>, String> {
        if tokens.len() > 80 {
            return Err("Choose visible capture sources.".into());
        }
        let helper = self
            .inner
            .lock()
            .ok()
            .and_then(|g| g.helper.clone())
            .ok_or("Open Orbit in VR first.")?;
        let now = Instant::now();
        let selected: Vec<(String, SourceEntry)> = {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| "VR service unavailable.")?;
            tokens
                .iter()
                .filter_map(|t| {
                    let e = g.sources.get_mut(t)?;
                    if e.expires_at <= now {
                        return None;
                    }
                    e.expires_at = now + Duration::from_secs(60);
                    Some((t.clone(), e.clone()))
                })
                .collect()
        };
        let mut out = Vec::with_capacity(selected.len());
        for (token, entry) in selected {
            let valid = if let (Some(h), Some(expected)) = (entry.hwnd, entry.identity.as_deref()) {
                self.rpc_with_helper(
                    &helper,
                    &json!({ "type": "window-identity", "hwnd": h.to_string() }),
                )
                .ok()
                .and_then(|v| v["identity"].as_str().map(|id| id == expected))
                .unwrap_or(false)
            } else {
                true
            };
            #[cfg(windows)]
            let preview = if valid {
                win_cap::preview_for_source(entry.hwnd, entry.monitor_index)
            } else {
                None
            };
            #[cfg(not(windows))]
            let preview: Option<String> = None;
            out.push(json!({ "token": token, "preview": preview, "available": valid }));
        }
        Ok(out)
    }

    fn open_capture_panel(
        self: &Arc<Self>,
        app: &AppHandle,
        backend: &Arc<Backend>,
        token: &str,
    ) -> Result<(), String> {
        let helper = self
            .inner
            .lock()
            .ok()
            .and_then(|g| g.helper.clone())
            .ok_or("Open Orbit in VR first.")?;
        let (entry, panel_id) = {
            let g = self
                .inner
                .lock()
                .map_err(|_| "VR service unavailable.")?;
            let entry = g
                .sources
                .get(token)
                .filter(|s| s.expires_at > Instant::now())
                .cloned()
                .ok_or("Refresh capture sources and choose again.")?;
            let id = (1u8..=4)
                .find(|id| !g.panels.contains_key(id))
                .ok_or("Close a panel before opening another. Four capture panels are supported.")?;
            (entry, id)
        };
        if let (Some(h), Some(expected)) = (entry.hwnd, entry.identity.as_deref()) {
            let cur = self.rpc_with_helper(
                &helper,
                &json!({ "type": "window-identity", "hwnd": h.to_string() }),
            )?;
            if cur["identity"].as_str() != Some(expected) {
                return Err("That window changed. Choose it again.".into());
            }
        }
        let placement = self.rpc_with_helper(
            &helper,
            &json!({
                "type": "panel-create",
                "panelId": panel_id,
                "x": (panel_id as f64 - 1.0) * 0.25,
            }),
        )?;
        let panel = Arc::new(CapturePanel {
            id: panel_id,
            name: entry.name.clone(),
            hwnd: entry.hwnd,
            monitor_index: entry.monitor_index,
            identity: entry.identity.clone(),
            control: false,
            visible: true,
            video_width: 1024,
            video_height: 640,
            placement: normalize_placement(&placement),
            latest_preview: Mutex::new(None),
            stop_flag: Arc::new(AtomicBool::new(false)),
        });
        if let Ok(mut g) = self.inner.lock() {
            g.panels.insert(panel_id, Arc::clone(&panel));
        }

        // Start adaptive-rate capture worker for this panel
        let vr_cap = Arc::clone(self);
        let helper_cap = Arc::clone(&helper);
        let panel_cap = Arc::clone(&panel);
        let backend_cap = Arc::clone(backend);
        let app_cap = app.clone();
        let _ = std::thread::Builder::new()
            .name(format!("orbit-vr-capture-{panel_id}"))
            .spawn(move || {
                let mut last_identity_check = Instant::now();
                while !panel_cap.stop_flag.load(Ordering::Acquire)
                    && !helper_cap.stop_flag.load(Ordering::Acquire)
                {
                    let (panel_count, active_vis) = vr_cap
                        .inner
                        .lock()
                        .map(|g| {
                            (
                                g.panels.len().max(1),
                                g.captures_visible
                                    && g.panels
                                        .get(&panel_cap.id)
                                        .is_some_and(|p| p.visible),
                            )
                        })
                        .unwrap_or((1, false));
                    if active_vis {
                        if let (Some(h), Some(expected)) =
                            (panel_cap.hwnd, panel_cap.identity.as_deref())
                            && last_identity_check.elapsed() >= Duration::from_secs(2)
                        {
                            last_identity_check = Instant::now();
                            let valid = vr_cap
                                .rpc_with_helper(
                                    &helper_cap,
                                    &json!({ "type": "window-identity", "hwnd": h.to_string() }),
                                )
                                .ok()
                                .and_then(|v| v["identity"].as_str().map(|id| id == expected))
                                .unwrap_or(false);
                            if !valid {
                                let _ = vr_cap.close_capture_panel(&app_cap, &backend_cap, panel_cap.id);
                                let _ = app_cap.emit_to(
                                    PANEL_WIN_LABEL,
                                    "vr-panel:error",
                                    "Capture stopped: the selected window closed, minimized, or changed.",
                                );
                                return;
                            }
                        }
                        #[cfg(windows)]
                        {
                            let theme = backend_cap
                                .profile
                                .lock()
                                .map(|p| ui_theme_json(&p.ui["values"]))
                                .unwrap_or(Value::Null);
                            let control = vr_cap
                                .inner
                                .lock()
                                .ok()
                                .and_then(|g| g.panels.get(&panel_cap.id).map(|p| p.control))
                                .unwrap_or(false);
                            if let Some((bytes, _sw, _sh, thumb)) = win_cap::capture_panel_frame(
                                panel_cap.hwnd,
                                panel_cap.monitor_index,
                                &theme,
                                control,
                            ) {
                                if let Some(t) = thumb
                                    && let Ok(mut lp) = panel_cap.latest_preview.lock()
                                {
                                    let refresh = lp
                                        .as_ref()
                                        .is_none_or(|(_, at)| at.elapsed() >= Duration::from_millis(500));
                                    if refresh {
                                        *lp = Some((t, Instant::now()));
                                    }
                                }
                                if let Ok(pkt) = encode_capture_frame(panel_cap.id, &bytes) {
                                    helper_cap.transport.frame(panel_cap.id, pkt);
                                }
                            }
                        }
                    }
                    let fps = (24usize / panel_count).clamp(6, 24) as u64;
                    std::thread::sleep(Duration::from_millis(1000 / fps));
                }
            });
        Ok(())
    }

    fn close_capture_panel(&self, app: &AppHandle, backend: &Arc<Backend>, id: u8) -> Result<(), String> {
        let (helper, was_focused) = {
            let mut g = self
                .inner
                .lock()
                .map_err(|_| "VR service unavailable.")?;
            let panel = g.panels.remove(&id);
            let focused = g.focused_panel == id;
            if focused {
                g.focused_panel = 0;
            }
            if g.selected_panel == id {
                g.selected_panel = 0;
            }
            if let Some(p) = panel {
                p.stop_flag.store(true, Ordering::Release);
            }
            (g.helper.clone(), focused)
        };
        if let Some(h) = helper {
            h.transport.discard(id);
            if was_focused {
                let _ = self.rpc_with_helper(&h, &json!({ "type": "panel-focus", "panelId": 0 }));
            }
            let _ = self.rpc_with_helper(&h, &json!({ "type": "panel-close", "panelId": id }));
        }
        self.push_watch_update(app, backend);
        Ok(())
    }

    fn handle_capture_pointer(
        self: &Arc<Self>,
        app: &AppHandle,
        backend: &Arc<Backend>,
        panel_id: u8,
        msg: &Value,
    ) {
        let (helper, panel) = match self.inner.lock() {
            Ok(g) => match g.panels.get(&panel_id) {
                Some(p) if p.visible => (g.helper.clone(), Arc::clone(p)),
                _ => return,
            },
            Err(_) => return,
        };
        let Some(helper) = helper else {
            return;
        };
        let kind = msg["eventType"].as_str().unwrap_or_default();
        let x = msg["x"].as_f64().unwrap_or(0.0);
        let y = msg["y"].as_f64().unwrap_or(0.0);
        if y >= CAPTURE_TOOLBAR_CSS_Y {
            let action = if x < 512.0 {
                "move"
            } else if x < 768.0 {
                "resize"
            } else if x < 896.0 {
                "hide"
            } else {
                "close"
            };
            if kind == "down" && (action == "move" || action == "resize") {
                let _ = self.rpc_with_helper(
                    &helper,
                    &json!({
                        "type": "panel-manipulate",
                        "panelId": panel_id,
                        "action": action,
                        "device": msg["device"],
                    }),
                );
            } else if kind == "click" && action == "hide" {
                let _ = self.workspace_action(
                    app,
                    backend,
                    &json!({ "type": "panel-visible", "panelId": panel_id, "visible": false }),
                );
            } else if kind == "click" && action == "close" {
                let _ = self.workspace_action(
                    app,
                    backend,
                    &json!({ "type": "capture-close", "panelId": panel_id }),
                );
            }
            return;
        }
        if !panel.control
            || panel.hwnd.is_none()
            || !matches!(kind, "click" | "scroll" | "move")
        {
            return;
        }
        let Some((px, py)) = capture_point(x, y, panel.video_width, panel.video_height, CAPTURE_TOOLBAR_CSS_Y) else {
            return;
        };
        let _ = self.rpc_with_helper(
            &helper,
            &json!({
                "type": "window-input",
                "hwnd": panel.hwnd.unwrap().to_string(),
                "identity": panel.identity,
                "enabled": true,
                "event": kind,
                "x": px,
                "y": py,
                "delta": msg["delta"].as_f64().unwrap_or(0.0).clamp(-640.0, 640.0),
            }),
        );
    }

    fn capture_text(&self, panel_id: u8, text: &str) -> Result<(), String> {
        let (helper, hwnd, identity, control) = {
            let g = self
                .inner
                .lock()
                .map_err(|_| "VR service unavailable.")?;
            let p = g
                .panels
                .get(&panel_id)
                .ok_or("Enable control for the selected window first.")?;
            (g.helper.clone(), p.hwnd, p.identity.clone(), p.control)
        };
        if !control || hwnd.is_none() {
            return Err("Enable control for the selected window first.".into());
        }
        let helper = helper.ok_or("Open Orbit in VR first.")?;
        self.rpc_with_helper(
            &helper,
            &json!({
                "type": "window-input",
                "hwnd": hwnd.unwrap().to_string(),
                "identity": identity,
                "enabled": true,
                "event": "text",
                "text": text,
            }),
        )?;
        Ok(())
    }

    fn restore_room_with_helper(&self, helper: &LiveHelper, backend: &Arc<Backend>) -> Result<(), String> {
        let raw = backend
            .profile
            .lock()
            .ok()
            .and_then(|p| p.ui["values"][RECOVERY_KEY].as_str().map(str::to_owned));
        let Some(rec) = parse_recovery(raw.as_deref()) else {
            return Ok(());
        };
        let current = self.rpc_with_helper(helper, &json!({ "type": "room-read" }))?;
        if current["universe"] != rec["universe"] {
            return Err("The tracking universe changed. Orbit did not overwrite room setup.".into());
        }
        let cur_mat = valid_matrix(&current["matrix"]).ok_or("Invalid room matrix.")?;
        let before = valid_matrix(&rec["before"]).ok_or("Invalid room backup.")?;
        let target = valid_matrix(&rec["target"]).ok_or("Invalid room target.")?;
        if matrices_close(&cur_mat, &before) {
            if let Ok(mut p) = backend.profile.lock() {
                let _ = p.save_ui(RECOVERY_KEY, None);
            }
            return Ok(());
        }
        if !matrices_close(&cur_mat, &target) {
            return Err(
                "Another tool changed room setup. Orbit kept its backup and left calibration untouched."
                    .into(),
            );
        }
        self.rpc_with_helper(
            helper,
            &json!({
                "type": "room-undo",
                "universe": rec["universe"],
                "expected": target,
                "target": before,
                "confirmed": true,
            }),
        )?;
        if let Ok(mut p) = backend.profile.lock() {
            let _ = p.save_ui(RECOVERY_KEY, None);
        }
        Ok(())
    }

    pub(crate) fn workspace_action(
        self: &Arc<Self>,
        app: &AppHandle,
        backend: &Arc<Backend>,
        input: &Value,
    ) -> Result<Value, String> {
        let kind = input["type"]
            .as_str()
            .ok_or("Choose a VR tool.")?;
        let read_only = matches!(
            kind,
            "state"
                | "panel-previews"
                | "source-previews"
                | "media"
                | "dashboard"
                | "panel-focus"
                | "panel-visible"
                | "panels-visible"
                | "source-dismiss"
        );
        let _guard = if read_only {
            None
        } else {
            Some(
                self.workspace_lock
                    .lock()
                    .map_err(|_| "VR workspace busy.")?,
            )
        };
        if self.inner.lock().is_ok_and(|g| g.helper.is_none()) {
            return Err("Open Orbit in VR first.".into());
        }
        match kind {
            "state" => Ok(self.workspace_snapshot(backend)),
            "source-dismiss" => {
                if let Ok(mut g) = self.inner.lock() {
                    g.sources.clear();
                }
                Ok(json!({}))
            }
            "panel-previews" => Ok(Value::Array(self.panel_previews_list(backend))),
            "sources" => Ok(Value::Array(self.list_sources()?)),
            "source-previews" => {
                let tokens: Vec<String> = input["tokens"]
                    .as_array()
                    .ok_or("Choose visible capture sources.")?
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                Ok(Value::Array(self.source_previews(&tokens)?))
            }
            "capture-open" => {
                let token = input["token"].as_str().unwrap_or_default();
                self.open_capture_panel(app, backend, token)?;
                self.push_watch_update(app, backend);
                Ok(self.workspace_snapshot(backend))
            }
            "capture-close" => {
                let pid = input["panelId"].as_u64().ok_or("Choose an open panel.")? as u8;
                self.close_capture_panel(app, backend, pid)?;
                Ok(self.workspace_snapshot(backend))
            }
            "capture-control" => {
                let pid = input["panelId"].as_u64().ok_or("Choose an open panel.")? as u8;
                let enable = input["enabled"] == true;
                let mut g = self
                    .inner
                    .lock()
                    .map_err(|_| "VR service unavailable.")?;
                let panel = g
                    .panels
                    .get_mut(&pid)
                    .ok_or("Choose an open panel.")?;
                if panel.hwnd.is_none() {
                    return Err("Only selected windows support control. Displays are view-only.".into());
                }
                if enable && input["confirmed"] != true {
                    return Err("Confirm that clicks will control the selected Windows app.".into());
                }
                if let Some(mp) = Arc::get_mut(panel) {
                    mp.control = enable;
                }
                drop(g);
                self.push_watch_update(app, backend);
                Ok(self.workspace_snapshot(backend))
            }
            "capture-type" => {
                let pid = input["panelId"].as_u64().ok_or("Choose an open panel.")? as u8;
                let has_control = self
                    .inner
                    .lock()
                    .ok()
                    .and_then(|g| g.panels.get(&pid).map(|p| p.control))
                    .unwrap_or(false);
                if !has_control {
                    return Err("Enable window control first.".into());
                }
                self.rpc(&json!({ "type": "keyboard", "panelId": pid, "text": "" }))?;
                Ok(self.workspace_snapshot(backend))
            }
            "watch" => {
                let current_watch = self
                    .inner
                    .lock()
                    .map(|g| g.watch.clone())
                    .unwrap_or(Value::Null);
                let mut merged = current_watch;
                if let (Some(dst), Some(src)) = (merged.as_object_mut(), input.as_object()) {
                    for (k, v) in src {
                        dst.insert(k.clone(), v.clone());
                    }
                }
                let normalized = normalize_watch_prefs(&merged, input["enabled"] != false);
                let mut rpc_cmd = normalized.clone();
                rpc_cmd["type"] = json!("watch");
                rpc_cmd["enabled"] = json!(input["enabled"] != false);
                let res = self.rpc(&rpc_cmd)?;
                if let Ok(mut g) = self.inner.lock() {
                    g.watch = res;
                }
                if let Ok(mut p) = backend.profile.lock() {
                    let _ = p.save_ui(WATCH_KEY, Some(&normalized.to_string()));
                }
                Ok(self.workspace_snapshot(backend))
            }
            "panel-visible" => {
                let pid = input["panelId"].as_u64().ok_or("Choose an open screen.")? as u8;
                let vis = input["visible"] == true;
                self.rpc(&json!({ "type": "panel-visible", "panelId": pid, "visible": vis }))?;
                if let Ok(mut g) = self.inner.lock() {
                    if !vis && g.focused_panel == pid {
                        g.focused_panel = 0;
                    }
                    if let Some(panel) = g.panels.get_mut(&pid)
                        && let Some(mp) = Arc::get_mut(panel)
                    {
                        mp.visible = vis;
                    }
                }
                self.push_watch_update(app, backend);
                Ok(self.workspace_snapshot(backend))
            }
            "panel-focus" => {
                let pid = input["panelId"].as_u64().unwrap_or(0) as u8;
                let need_show = self
                    .inner
                    .lock()
                    .ok()
                    .and_then(|g| g.panels.get(&pid).map(|p| !p.visible))
                    .unwrap_or(false);
                if need_show {
                    self.rpc(&json!({ "type": "panel-visible", "panelId": pid, "visible": true }))?;
                    if let Ok(mut g) = self.inner.lock()
                        && let Some(panel) = g.panels.get_mut(&pid)
                        && let Some(mp) = Arc::get_mut(panel)
                    {
                        mp.visible = true;
                    }
                }
                let res = self.rpc(&json!({ "type": "panel-focus", "panelId": pid }))?;
                let next_focus = res["panelId"].as_u64().unwrap_or(0) as u8;
                if let Ok(mut g) = self.inner.lock() {
                    g.focused_panel = next_focus;
                    if next_focus != 0 {
                        g.selected_panel = next_focus;
                    }
                }
                self.push_watch_update(app, backend);
                Ok(self.workspace_snapshot(backend))
            }
            "dashboard" => {
                self.set_mode(backend, "dashboard")?;
                if let Some(sec) = input["section"].as_str()
                    && matches!(sec, "panels" | "performance" | "tools")
                {
                    let _ = app.emit_to(
                        PANEL_WIN_LABEL,
                        "vr-panel:open-tools",
                        json!({ "tab": sec, "sources": input["sources"] == true }),
                    );
                }
                Ok(self.workspace_snapshot(backend))
            }
            "panels-visible" => {
                let enabled = input["enabled"] == true;
                let res = self.rpc(&json!({ "type": "panels-visible", "enabled": enabled }))?;
                let actual = res["enabled"] == true;
                if let Ok(mut g) = self.inner.lock() {
                    g.captures_visible = actual;
                    if !actual {
                        for p in g.panels.values_mut() {
                            if let Some(mp) = Arc::get_mut(p) {
                                mp.control = false;
                            }
                        }
                    }
                }
                self.push_watch_update(app, backend);
                Ok(self.workspace_snapshot(backend))
            }
            "layout-name" => {
                self.rpc(&json!({ "type": "keyboard", "context": "layout", "text": "" }))?;
                Ok(self.workspace_snapshot(backend))
            }
            "interaction" => {
                let enable = input["enabled"] == true;
                let need_pin = enable
                    && self
                        .inner
                        .lock()
                        .is_ok_and(|g| g.mode == "dashboard" && g.watch["enabled"] != true);
                if need_pin {
                    self.set_mode(backend, "pinned")?;
                }
                let res = self.rpc(&json!({ "type": "interaction", "enabled": enable }))?;
                let actual = res["enabled"] == true;
                if let Ok(mut g) = self.inner.lock() {
                    g.interaction = actual;
                    if !actual {
                        for p in g.panels.values_mut() {
                            if let Some(mp) = Arc::get_mut(p) {
                                mp.control = false;
                            }
                        }
                    }
                }
                self.push_watch_update(app, backend);
                Ok(self.workspace_snapshot(backend))
            }
            "placement" => {
                let pid = input["panelId"]
                    .as_u64()
                    .filter(|id| *id <= 4)
                    .ok_or("Choose an open panel.")? as u8;
                let old = {
                    let g = self
                        .inner
                        .lock()
                        .map_err(|_| "VR service unavailable.")?;
                    if pid == 0 {
                        g.main_placement.clone()
                    } else {
                        g.panels
                            .get(&pid)
                            .map(|p| p.placement.clone())
                            .ok_or("Choose an open panel.")?
                    }
                };
                let mut merged = old;
                if let (Some(dst), Some(src)) = (merged.as_object_mut(), input.as_object()) {
                    for (k, v) in src {
                        dst.insert(k.clone(), v.clone());
                    }
                }
                merged["id"] = json!(pid);
                let mut next = normalize_placement(&merged);
                if pid != 0 && next["anchor"] == "dashboard" {
                    return Err("Capture panels use a hand, head, or world anchor.".into());
                }
                next["type"] = json!("panel-update");
                next["panelId"] = json!(pid);
                next["recenter"] = json!(input["recenter"] == true);
                let res = self.rpc(&next)?;
                if let Ok(mut g) = self.inner.lock() {
                    if pid == 0 {
                        g.main_placement = normalize_placement(&res);
                    } else if let Some(p) = g.panels.get_mut(&pid)
                        && let Some(mp) = Arc::get_mut(p)
                    {
                        mp.placement = normalize_placement(&res);
                    }
                }
                let mut snap = self.workspace_snapshot(backend);
                snap["placement"] = res;
                Ok(snap)
            }
            "hud" => {
                let theme = backend
                    .profile
                    .lock()
                    .map(|p| ui_theme_json(&p.ui["values"]))
                    .unwrap_or_else(|_| ui_theme_json(&Value::Null));
                let cur_anchor = self
                    .inner
                    .lock()
                    .ok()
                    .and_then(|g| g.hud["anchor"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| "wrist-left".into());
                let next_anchor = input["anchor"]
                    .as_str()
                    .filter(|a| ANCHORS.contains(a) && *a != "dashboard")
                    .unwrap_or(&cur_anchor);
                let res = self.rpc(&json!({
                    "type": "hud",
                    "background": theme["background"],
                    "text": theme["text"],
                    "accent": theme["accent"],
                    "enabled": input["enabled"] == true,
                    "anchor": next_anchor,
                }))?;
                if let Ok(mut g) = self.inner.lock() {
                    g.hud = res;
                }
                Ok(self.workspace_snapshot(backend))
            }
            "layout-save" => {
                let name = input["name"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .chars()
                    .take(48)
                    .collect::<String>();
                if name.is_empty() {
                    return Err("Name this layout.".into());
                }
                let mut live = self.rpc(&json!({ "type": "layout" }))?;
                live["name"] = json!(name);
                let existing = backend
                    .profile
                    .lock()
                    .ok()
                    .and_then(|p| p.ui["values"][LAYOUT_KEY].as_str().map(str::to_owned));
                let mut saved: Vec<Value> = normalize_layouts(existing.as_deref())
                    .into_iter()
                    .filter(|l| l["name"] != name)
                    .collect();
                saved.insert(0, live);
                let normalized = normalize_layouts(Some(&Value::Array(saved).to_string()));
                if let Ok(mut p) = backend.profile.lock() {
                    p.save_ui(LAYOUT_KEY, Some(&Value::Array(normalized).to_string()))?;
                }
                Ok(self.workspace_snapshot(backend))
            }
            "layout-delete" => {
                let target = input["name"].as_str().unwrap_or_default();
                let existing = backend
                    .profile
                    .lock()
                    .ok()
                    .and_then(|p| p.ui["values"][LAYOUT_KEY].as_str().map(str::to_owned));
                let filtered: Vec<Value> = normalize_layouts(existing.as_deref())
                    .into_iter()
                    .filter(|l| l["name"] != target)
                    .collect();
                if let Ok(mut p) = backend.profile.lock() {
                    p.save_ui(LAYOUT_KEY, Some(&Value::Array(filtered).to_string()))?;
                }
                Ok(self.workspace_snapshot(backend))
            }
            "layout-load" => {
                let target = input["name"].as_str().unwrap_or_default();
                let existing = backend
                    .profile
                    .lock()
                    .ok()
                    .and_then(|p| p.ui["values"][LAYOUT_KEY].as_str().map(str::to_owned));
                let saved = normalize_layouts(existing.as_deref())
                    .into_iter()
                    .find(|l| l["name"] == target)
                    .ok_or("Layout not found.")?;
                let live = self.rpc(&json!({ "type": "layout" }))?;
                let same_universe = live["universe"] == saved["universe"];
                for p in saved["panels"].as_array().into_iter().flatten() {
                    let pid = p["id"].as_u64().unwrap_or(0) as u8;
                    if pid != 0 && self.inner.lock().is_ok_and(|g| !g.panels.contains_key(&pid)) {
                        continue;
                    }
                    let mut cmd = p.clone();
                    cmd["type"] = json!("panel-update");
                    cmd["panelId"] = json!(pid);
                    if !same_universe && let Some(m) = cmd.as_object_mut() {
                        m.remove("basis");
                    }
                    cmd["universe"] = json!(if same_universe {
                        saved["universe"].as_str().unwrap_or_default()
                    } else {
                        ""
                    });
                    cmd["recenter"] = json!(!same_universe);
                    let res = self.rpc(&cmd)?;
                    if let Ok(mut g) = self.inner.lock() {
                        if pid == 0 {
                            g.main_placement = normalize_placement(&res);
                        } else if let Some(cap) = g.panels.get_mut(&pid)
                            && let Some(mp) = Arc::get_mut(cap)
                        {
                            mp.placement = normalize_placement(&res);
                        }
                    }
                }
                let theme = backend
                    .profile
                    .lock()
                    .map(|p| ui_theme_json(&p.ui["values"]))
                    .unwrap_or_else(|_| ui_theme_json(&Value::Null));
                let hud_res = self.rpc(&json!({
                    "type": "hud",
                    "background": theme["background"],
                    "text": theme["text"],
                    "accent": theme["accent"],
                    "enabled": saved["hud"]["enabled"] == true,
                    "anchor": saved["hud"]["anchor"].as_str().unwrap_or("wrist-left"),
                }))?;
                if let Ok(mut g) = self.inner.lock() {
                    g.hud = hud_res;
                }
                let mut snap = self.workspace_snapshot(backend);
                snap["notice"] = json!("Layout applied to open panels. Choose capture sources again after each VR session.");
                Ok(snap)
            }
            "room-offset" => {
                if input["confirmed"] != true {
                    return Err("Stand still and confirm the playspace change.".into());
                }
                let current = self.rpc(&json!({ "type": "room-read" }))?;
                let cur_universe = current["universe"].as_str().unwrap_or_default().to_owned();
                let cur_mat = valid_matrix(&current["matrix"]).ok_or("Invalid room matrix.")?;
                let raw = backend
                    .profile
                    .lock()
                    .ok()
                    .and_then(|p| p.ui["values"][RECOVERY_KEY].as_str().map(str::to_owned));
                let old = parse_recovery(raw.as_deref());
                if let Some(ref rec) = old {
                    let old_t = valid_matrix(&rec["target"]).unwrap();
                    if rec["universe"].as_str() != Some(cur_universe.as_str())
                        || !matrices_close(&old_t, &cur_mat)
                    {
                        return Err("Room setup changed outside Orbit. Restore or review the saved offset before making another.".into());
                    }
                }
                let height = input["height"].as_f64().unwrap_or(0.0);
                let yaw = input["yaw"].as_f64().unwrap_or(0.0);
                let target = offset_matrix(&cur_mat, height, yaw)?;
                let before = old
                    .as_ref()
                    .and_then(|r| valid_matrix(&r["before"]))
                    .unwrap_or(cur_mat);
                let record = json!({
                    "universe": cur_universe,
                    "before": before,
                    "target": target,
                });
                if let Ok(mut p) = backend.profile.lock() {
                    p.save_ui(RECOVERY_KEY, Some(&record.to_string()))?;
                }
                self.rpc(&json!({
                    "type": "room-apply",
                    "universe": cur_universe,
                    "expected": cur_mat,
                    "target": target,
                    "confirmed": true,
                }))?;
                Ok(self.workspace_snapshot(backend))
            }
            "room-undo" => {
                if input["confirmed"] != true {
                    return Err("Stand still and confirm Undo.".into());
                }
                let helper = self
                    .inner
                    .lock()
                    .ok()
                    .and_then(|g| g.helper.clone())
                    .ok_or("Open Orbit in VR first.")?;
                self.restore_room_with_helper(&helper, backend)?;
                Ok(self.workspace_snapshot(backend))
            }
            "media" => {
                let action = input["action"].as_str().unwrap_or_default();
                self.rpc(&json!({ "type": "media", "action": action }))?;
                Ok(self.workspace_snapshot(backend))
            }
            "download" => {
                let action = input["action"]
                    .as_str()
                    .filter(|a| matches!(*a, "pause" | "resume" | "priority"))
                    .ok_or("Choose a download action.")?;
                let id = input["id"].as_str().ok_or("Choose a download action.")?;
                let app_id: u64 = id
                    .strip_prefix("steam:")
                    .and_then(|n| n.parse().ok())
                    .ok_or("Configure the Steam connection in Desktop mode.")?;
                let steam_root = backend
                    .discovery
                    .steam
                    .as_deref()
                    .ok_or("Steam could not be located.")?;
                let apps = backend
                    .profile
                    .lock()
                    .ok()
                    .and_then(|p| crate::runtime_snapshot(backend, &p).ok())
                    .map(|snap| {
                        let mut rows = Vec::new();
                        for g in snap["games"].as_array().into_iter().flatten() {
                            for v in g["versions"].as_array().into_iter().flatten() {
                                if v["source"] == "Steam"
                                    && let Some(num) = v["appId"].as_str().and_then(|s| s.parse::<u64>().ok())
                                {
                                    rows.push(json!({
                                        "gameId": g["id"],
                                        "versionId": v["id"],
                                        "appId": num,
                                        "title": g["title"],
                                        "installed": v["installed"] == true,
                                    }));
                                }
                            }
                        }
                        Value::Array(rows)
                    })
                    .unwrap_or_else(|| json!([]));
                let _ = backend.steam_controls.control(
                    Some(steam_root),
                    &json!({ "action": action, "appId": app_id }),
                    &apps,
                    backend.smoke,
                )?;
                if let Ok(data) = self.panel_data(backend) {
                    let _ = app.emit_to(PANEL_WIN_LABEL, "vr-panel:update", data);
                }
                Ok(self.workspace_snapshot(backend))
            }
            _ => Err("Unknown VR tool.".into()),
        }
    }
}

fn close_webview_if_open(app: &AppHandle, label: &str) {
    if let Some(win) = app.get_webview_window(label) {
        let _ = win.close();
    }
}

// ---------------------------------------------------------------------------
// Initialization Scripts & Tauri Commands for Offscreen VR WebViews
// ---------------------------------------------------------------------------

fn vr_panel_init_script() -> String {
    r#"(() => {
  if (window.orbitVR) return;
  const { invoke } = window.__TAURI_INTERNALS__;
  const listeners = new Map();
  const setupEvent = (channel) => (cb) => {
    if (!listeners.has(channel)) listeners.set(channel, new Set());
    listeners.get(channel).add(cb);
    if (window.__TAURI__?.event?.listen) {
      window.__TAURI__.event.listen(channel, e => cb(e.payload));
    }
    return () => listeners.get(channel)?.delete(cb);
  };
  const bindCoreEvents = () => {
    for (const ch of ['vr-panel:open-tools','vr-panel:tool-keyboard','vr-panel:telemetry','vr-panel:update','vr-panel:pointer','vr-panel:keyboard','vr-panel:error','vr-panel:mode','vr-panel:visible']) {
      if (window.__TAURI__?.event?.listen) {
        window.__TAURI__.event.listen(ch, e => {
          for (const fn of (listeners.get(ch) || [])) fn(e.payload);
        });
      }
    }
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', bindCoreEvents, { once: true });
  else bindCoreEvents();
  const call = (channel, input) => invoke('vr_panel_invoke', { channel, input: input === undefined ? null : input });
  window.orbitVR = {
    data: () => call('vr-panel:data'),
    workspace: (input) => call('vr-panel:workspace', input),
    stop: () => call('vr-panel:stop'),
    action: (input) => call('vr-panel:action', input),
    keyboard: (text) => call('vr-panel:keyboard', text),
    mode: (value) => call('vr-panel:mode', value),
    onOpenTools: setupEvent('vr-panel:open-tools'),
    onToolKeyboard: setupEvent('vr-panel:tool-keyboard'),
    onTelemetry: setupEvent('vr-panel:telemetry'),
    onUpdate: setupEvent('vr-panel:update'),
    onPointer: setupEvent('vr-panel:pointer'),
    onKeyboard: setupEvent('vr-panel:keyboard'),
    onError: setupEvent('vr-panel:error'),
    onMode: setupEvent('vr-panel:mode'),
    onVisible: setupEvent('vr-panel:visible')
  };
})();"#
    .to_owned()
}

fn vr_watch_init_script() -> String {
    r#"(() => {
  if (window.orbitWatch) return;
  const { invoke } = window.__TAURI_INTERNALS__;
  const listeners = new Map();
  const setupEvent = (channel) => (cb) => {
    if (!listeners.has(channel)) listeners.set(channel, new Set());
    listeners.get(channel).add(cb);
    return () => listeners.get(channel)?.delete(cb);
  };
  const syncMask = () => {
    const rects = [];
    for (const sel of ['.watch-face', '.strap.top', '.strap.bottom', '.toolbar']) {
      const node = document.querySelector(sel);
      if (!node) continue;
      const st = getComputedStyle(node);
      if (st.display === 'none' || st.visibility === 'hidden') continue;
      const r = node.getBoundingClientRect();
      if (r.width <= 1 || r.height <= 1) continue;
      const rad = parseFloat(st.borderRadius) || 0;
      rects.push([r.left, r.top, r.width, r.height, rad]);
    }
    invoke('vr_watch_invoke', { channel: 'vr-watch:mask', input: rects }).catch(() => {});
  };
  const init = () => {
    if (window.__TAURI__?.event?.listen) {
      for (const ch of ['vr-watch:error','vr-watch:update','vr-watch:pointer']) {
        window.__TAURI__.event.listen(ch, e => {
          for (const fn of (listeners.get(ch) || [])) fn(e.payload);
          if (ch === 'vr-watch:update') setTimeout(syncMask, 0);
        });
      }
    }
    const mo = new MutationObserver(() => syncMask());
    mo.observe(document.body, { attributes: true, subtree: true, childList: true });
    setTimeout(syncMask, 50);
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init, { once: true });
  else init();
  window.orbitWatch = {
    data: () => invoke('vr_watch_invoke', { channel: 'vr-watch:data', input: null }),
    tool: (v) => invoke('vr_watch_invoke', { channel: 'vr-watch:tool', input: v }).then(res => { setTimeout(syncMask, 0); return res; }),
    onError: setupEvent('vr-watch:error'),
    onUpdate: setupEvent('vr-watch:update'),
    onPointer: setupEvent('vr-watch:pointer')
  };
})();"#
    .to_owned()
}

#[tauri::command]
pub(crate) async fn vr_panel_invoke(
    channel: String,
    input: Value,
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Arc<Backend>>,
) -> Result<Value, String> {
    validate_vr_window(&window, PANEL_WIN_LABEL)?;
    let backend = Arc::clone(state.inner());
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || match channel.as_str() {
        "vr-panel:data" => backend.vr.panel_data(&backend),
        "vr-panel:workspace" => backend.vr.workspace_action(&app, &backend, &input),
        "vr-panel:stop" => {
            let vr = Arc::clone(&backend.vr);
            let app_stop = app.clone();
            let b_stop = Arc::clone(&backend);
            std::thread::spawn(move || {
                let _ = vr.stop(&app_stop, &b_stop);
            });
            Ok(json!({ "stopping": true }))
        }
        "vr-panel:keyboard" => {
            let text = input
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(128)
                .collect::<String>();
            if let Ok(g) = backend.vr.inner.lock()
                && let Some(ref h) = g.helper
                && let Ok(pkt) = encode_command(&json!({ "type": "keyboard", "text": text }))
            {
                h.transport.command(pkt);
            }
            Ok(Value::Null)
        }
        "vr-panel:mode" => {
            let mode = input.as_str().ok_or("Choose a panel position.")?;
            backend.vr.set_mode(&backend, mode)
        }
        "vr-panel:action" => {
            let kind = input["type"].as_str().unwrap_or_default();
            let id = input["id"]
                .as_str()
                .filter(|s| s.len() <= 2048)
                .ok_or("Invalid VR action.")?;
            match kind {
                "options" => {
                    let opts = crate::execute_command(
                        "launch-options:get".into(),
                        vec![json!(id)],
                        app.get_webview_window("main")
                            .ok_or("Main Orbit window is unavailable.")?,
                        Arc::clone(&backend),
                    )?;
                    let modes = crate::execute_command(
                        "launch:choices".into(),
                        vec![json!(id)],
                        app.get_webview_window("main")
                            .ok_or("Main Orbit window is unavailable.")?,
                        Arc::clone(&backend),
                    )?;
                    Ok(json!({
                        "selected": opts["selected"],
                        "items": opts["items"],
                        "modes": modes,
                    }))
                }
                "select" => crate::execute_command(
                    "launch-options:select".into(),
                    vec![json!({ "id": id, "optionId": input["optionId"] })],
                    app.get_webview_window("main")
                        .ok_or("Main Orbit window is unavailable.")?,
                    Arc::clone(&backend),
                ),
                "launch" => crate::execute_command(
                    "game:action".into(),
                    vec![json!(id), input["modeId"].clone(), json!({ "controller": false })],
                    app.get_webview_window("main")
                        .ok_or("Main Orbit window is unavailable.")?,
                    Arc::clone(&backend),
                ),
                _ => Err("Invalid VR action.".into()),
            }
        }
        _ => Err("Untrusted VR panel channel.".into()),
    })
    .await
    .map_err(|_| "VR panel task failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn vr_watch_invoke(
    channel: String,
    input: Value,
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Arc<Backend>>,
) -> Result<Value, String> {
    validate_vr_window(&window, WATCH_WIN_LABEL)?;
    let backend = Arc::clone(state.inner());
    let app = window.app_handle().clone();
    if channel == "vr-watch:mask" {
        if let Some(arr) = input.as_array() {
            let rects: Vec<(f64, f64, f64, f64, f64)> = arr
                .iter()
                .take(8)
                .filter_map(|row| {
                    let a = row.as_array()?;
                    Some((
                        a.first()?.as_f64()?,
                        a.get(1)?.as_f64()?,
                        a.get(2)?.as_f64()?,
                        a.get(3)?.as_f64()?,
                        a.get(4)?.as_f64()?,
                    ))
                })
                .collect();
            if let Ok(mut g) = backend.vr.inner.lock() {
                g.watch_mask_rects = rects;
            }
        }
        return Ok(Value::Null);
    }
    tauri::async_runtime::spawn_blocking(move || match channel.as_str() {
        "vr-watch:data" => Ok(backend.vr.watch_snapshot(&backend)),
        "vr-watch:tool" => {
            let allowed = watch_tool_allowed(&input)?;
            let _ = backend.vr.workspace_action(&app, &backend, &allowed)?;
            Ok(backend.vr.watch_snapshot(&backend))
        }
        _ => Err("Untrusted watch channel.".into()),
    })
    .await
    .map_err(|_| "Watch task failed.".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_protocol_packets_matching_orbit_vr_csharp_layout() {
        let cmd = encode_command(&json!({ "type": "stop" })).unwrap();
        assert_eq!(u32::from_le_bytes(cmd[0..4].try_into().unwrap()) as usize, cmd.len() - 4);
        assert_eq!(cmd[4], 0);
        assert_eq!(&cmd[5..], br#"{"type":"stop"}"#);

        let panel_frame = encode_panel_frame(&vec![0u8; PANEL_WIDTH * PANEL_HEIGHT * 4]).unwrap();
        assert_eq!(u32::from_le_bytes(panel_frame[0..4].try_into().unwrap()) as usize, panel_frame.len() - 4);
        assert_eq!(panel_frame[4], 1);
        assert_eq!(i32::from_le_bytes(panel_frame[5..9].try_into().unwrap()), PANEL_WIDTH as i32);
        assert_eq!(i32::from_le_bytes(panel_frame[9..13].try_into().unwrap()), PANEL_HEIGHT as i32);

        let cap = encode_capture_frame(2, &vec![0u8; CAPTURE_WIDTH * CAPTURE_HEIGHT * 4]).unwrap();
        assert_eq!(u32::from_le_bytes(cap[0..4].try_into().unwrap()) as usize, cap.len() - 4);
        assert_eq!(cap[4], 2);
        assert_eq!(cap[5], 2);
        assert_eq!(i32::from_le_bytes(cap[6..10].try_into().unwrap()), CAPTURE_WIDTH as i32);
        assert_eq!(i32::from_le_bytes(cap[10..14].try_into().unwrap()), CAPTURE_HEIGHT as i32);
        assert!(encode_capture_frame(0, &vec![0u8; CAPTURE_WIDTH * CAPTURE_HEIGHT * 4]).is_err());

        let watch = encode_watch_frame(&vec![0u8; WATCH_WIDTH * WATCH_HEIGHT * 4]).unwrap();
        assert_eq!(watch[4], 3);
        assert_eq!(i32::from_le_bytes(watch[5..9].try_into().unwrap()), WATCH_WIDTH as i32);
        assert_eq!(i32::from_le_bytes(watch[9..13].try_into().unwrap()), WATCH_HEIGHT as i32);
    }

    #[test]
    fn watch_allowlist_and_room_offset_enforce_limits_and_bounds() {
        assert!(watch_tool_allowed(&json!({ "type": "watch", "style": "watch" })).is_ok());
        assert!(watch_tool_allowed(&json!({ "type": "room-offset", "height": 0.05 })).is_err());
        let placed = watch_tool_allowed(&json!({ "type": "placement", "panelId": 2, "width": 9.0, "recenter": true })).unwrap();
        assert_eq!(placed["width"], 3.0);
        assert!(watch_tool_allowed(&json!({ "type": "placement", "panelId": 0 })).is_err());

        let base = [1.0, 0.0, 0.0, 0.1, 0.0, 1.0, 0.0, 0.2, 0.0, 0.0, 1.0, 0.3];
        let shifted = offset_matrix(&base, 0.05, 0.0).unwrap();
        assert!((shifted[7] - 0.25).abs() < 1e-6);
        assert!(offset_matrix(&base, 0.8, 0.0).is_err());
        assert!(offset_matrix(&base, 0.0, 60.0).is_err());

        assert!(capture_point(512.0, 292.0, 1920, 1080, CAPTURE_TOOLBAR_CSS_Y).is_some());
        assert!(capture_point(0.0, 600.0, 1920, 1080, CAPTURE_TOOLBAR_CSS_Y).is_none());
    }

    #[test]
    fn orbit_vr_fixture_handshake_and_panel_lifecycle_succeed_without_headset() {
        let Ok(dir) = helper_dir() else {
            return;
        };
        let mut cmd = Command::new(dir.join("OrbitVR.exe"));
        cmd.arg("--fixture")
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn().unwrap();
        let transport = Transport::start(child.stdin.take().unwrap());
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let ready: Value = serde_json::from_str(line.trim().trim_start_matches('\u{feff}')).unwrap();
        assert_eq!(ready["type"], "ready");
        assert_eq!(ready["fixture"], true);

        transport.command(encode_command(&json!({
            "type": "watch",
            "requestId": "req-1",
            "enabled": true,
            "anchor": "wrist-left",
            "style": "toolbar",
            "width": 0.14
        })).unwrap());
        let mut saw_reply = false;
        for _ in 0..8 {
            line.clear();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                break;
            }
            let val: Value = serde_json::from_str(line.trim().trim_start_matches('\u{feff}')).unwrap();
            if val["type"] == "reply" && val["requestId"] == "req-1" {
                saw_reply = true;
                assert_eq!(val["data"]["enabled"], true);
                assert_eq!(val["data"]["style"], "toolbar");
                break;
            }
        }
        assert!(saw_reply);

        transport.frame(0, encode_panel_frame(&vec![0u8; PANEL_WIDTH * PANEL_HEIGHT * 4]).unwrap());
        transport.command(encode_command(&json!({ "type": "stop" })).unwrap());
        transport.close();
        let status = child.wait().unwrap();
        assert!(status.success());
    }
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod clip_actions;
mod clip_capture;
mod clip_editor;
mod clip_media;
mod crash_diag;
mod theme_icon;
mod tray_popup;
mod custom_artwork;
mod desktop_shortcuts;
mod discord_friends;
mod discord_presence;
mod dpapi;
mod folders;
mod game_tracking;
mod launch_execution;
mod library_exports;
mod optimization;
mod public_services;
mod radar_live;
mod runtime_services;
mod rust_updates;
mod sessions;
mod single_instance;
mod social;
mod startup_media;
mod startup_presentation;
mod capture_audio;
mod capture_encoder;
mod capture_hotkeys;
mod capture_preview;
mod capture_runtime;
mod clip_recorder;
#[cfg(windows)]
mod replay_mp4;
mod clipboard_image;
mod fps_estimates;
mod gpu_settings;
mod installation_manager;
mod news_service;
mod steam_catalog;
mod steam_controls;
mod steam_friends;
mod steam_library;
mod steam_modes;
mod storage_measurements;
mod system_info;
mod vr_dashboard;
mod windows_discovery;
mod windows_startup;

#[cfg(windows)]
fn pick_executable_dialog(title: &str) -> Option<String> {
    let title = title.to_string();
    std::thread::spawn(move || {
        use std::ffi::c_void;
        use std::mem::size_of;

        #[repr(C)]
        struct OPENFILENAMEW {
            l_struct_size: u32,
            hwnd_owner: *mut c_void,
            h_instance: *mut c_void,
            lpstr_filter: *const u16,
            lpstr_custom_filter: *mut u16,
            n_max_cust_filter: u32,
            n_filter_index: u32,
            lpstr_file: *mut u16,
            n_max_file: u32,
            lpstr_file_title: *mut u16,
            n_max_file_title: u32,
            lpstr_initial_dir: *const u16,
            lpstr_title: *const u16,
            flags: u32,
            n_file_offset: u16,
            n_file_extension: u16,
            lpstr_def_ext: *const u16,
            l_cust_data: usize,
            lpfn_hook: *mut c_void,
            lp_template_name: *const u16,
            pv_reserved: *mut c_void,
            dw_reserved: u32,
            flags_ex: u32,
        }

        #[link(name = "comdlg32")]
        unsafe extern "system" {
            fn GetOpenFileNameW(lpofn: *mut c_void) -> i32;
        }

        #[link(name = "ole32")]
        unsafe extern "system" {
            fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
            fn CoUninitialize();
        }

        let co_init = unsafe {
            CoInitializeEx(
                std::ptr::null_mut(),
                0x2, /* COINIT_APARTMENTTHREADED */
            )
        };

        let mut file_buf = [0u16; 1024];
        let filter: Vec<u16> = "Game executable (*.exe)\0*.exe\0All files (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
        let title_utf16: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();

        let mut ofn = OPENFILENAMEW {
            l_struct_size: size_of::<OPENFILENAMEW>() as u32,
            hwnd_owner: std::ptr::null_mut(),
            h_instance: std::ptr::null_mut(),
            lpstr_filter: filter.as_ptr(),
            lpstr_custom_filter: std::ptr::null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: file_buf.as_mut_ptr(),
            n_max_file: file_buf.len() as u32,
            lpstr_file_title: std::ptr::null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: std::ptr::null(),
            lpstr_title: title_utf16.as_ptr(),
            flags: 0x00080000 | 0x00001000 | 0x00000800 | 0x00000008 | 0x02000000,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: std::ptr::null(),
            l_cust_data: 0,
            lpfn_hook: std::ptr::null_mut(),
            lp_template_name: std::ptr::null(),
            pv_reserved: std::ptr::null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };

        let ok = unsafe { GetOpenFileNameW((&mut ofn as *mut OPENFILENAMEW).cast()) };
        if co_init == 0 || co_init == 1 {
            unsafe {
                CoUninitialize();
            }
        }
        if ok != 0 {
            let len = file_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(file_buf.len());
            Some(String::from_utf16_lossy(&file_buf[..len]))
        } else {
            None
        }
    })
    .join()
    .ok()
    .flatten()
}

#[cfg(windows)]
fn pick_media_dialog(title: &str, filters: &str) -> Option<String> {
    let title = title.to_string();
    let filters = filters.to_string();
    std::thread::spawn(move || {
        use std::ffi::c_void;
        use std::mem::size_of;

        #[repr(C)]
        struct OPENFILENAMEW {
            l_struct_size: u32,
            hwnd_owner: *mut c_void,
            h_instance: *mut c_void,
            lpstr_filter: *const u16,
            lpstr_custom_filter: *mut u16,
            n_max_cust_filter: u32,
            n_filter_index: u32,
            lpstr_file: *mut u16,
            n_max_file: u32,
            lpstr_file_title: *mut u16,
            n_max_file_title: u32,
            lpstr_initial_dir: *const u16,
            lpstr_title: *const u16,
            flags: u32,
            n_file_offset: u16,
            n_file_extension: u16,
            lpstr_def_ext: *const u16,
            l_cust_data: usize,
            lpfn_hook: *mut c_void,
            lp_template_name: *const u16,
            pv_reserved: *mut c_void,
            dw_reserved: u32,
            flags_ex: u32,
        }

        #[link(name = "comdlg32")]
        unsafe extern "system" {
            fn GetOpenFileNameW(lpofn: *mut c_void) -> i32;
        }

        #[link(name = "ole32")]
        unsafe extern "system" {
            fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
            fn CoUninitialize();
        }

        let co_init = unsafe {
            CoInitializeEx(
                std::ptr::null_mut(),
                0x2, /* COINIT_APARTMENTTHREADED */
            )
        };

        let mut file_buf = [0u16; 1024];
        let filter: Vec<u16> = filters.encode_utf16().collect();
        let title_utf16: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();

        let mut ofn = OPENFILENAMEW {
            l_struct_size: size_of::<OPENFILENAMEW>() as u32,
            hwnd_owner: std::ptr::null_mut(),
            h_instance: std::ptr::null_mut(),
            lpstr_filter: filter.as_ptr(),
            lpstr_custom_filter: std::ptr::null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: file_buf.as_mut_ptr(),
            n_max_file: file_buf.len() as u32,
            lpstr_file_title: std::ptr::null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: std::ptr::null(),
            lpstr_title: title_utf16.as_ptr(),
            flags: 0x00080000 | 0x00001000 | 0x00000800 | 0x00000008 | 0x02000000,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: std::ptr::null(),
            l_cust_data: 0,
            lpfn_hook: std::ptr::null_mut(),
            lp_template_name: std::ptr::null(),
            pv_reserved: std::ptr::null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };

        let ok = unsafe { GetOpenFileNameW((&mut ofn as *mut OPENFILENAMEW).cast()) };
        if co_init == 0 || co_init == 1 {
            unsafe {
                CoUninitialize();
            }
        }
        if ok != 0 {
            let len = file_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(file_buf.len());
            Some(String::from_utf16_lossy(&file_buf[..len]))
        } else {
            None
        }
    })
    .join()
    .ok()
    .flatten()
}

#[cfg(not(windows))]
fn pick_executable_dialog(_title: &str) -> Option<String> {
    None
}

#[cfg(not(windows))]
fn pick_media_dialog(_title: &str, _filters: &str) -> Option<String> {
    None
}

#[cfg(windows)]
fn copy_to_clipboard(window: &tauri::WebviewWindow, text: &str) -> Result<(), String> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(owner: *mut std::ffi::c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(format: u32, memory: usize) -> usize;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> usize;
        fn GlobalLock(memory: usize) -> *mut std::ffi::c_void;
        fn GlobalUnlock(memory: usize) -> i32;
        fn GlobalFree(memory: usize) -> usize;
    }
    if text.len() > 1024 * 1024 || text.contains('\0') {
        return Err("This text cannot be copied.".into());
    }
    let owner = window.hwnd().map_err(|error| error.to_string())?.0.cast();
    let utf16: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // Windows owns the buffer only after SetClipboardData succeeds.
    unsafe {
        let memory = GlobalAlloc(0x0002, utf16.len() * 2);
        if memory == 0 {
            return Err("Orbit could not allocate clipboard memory.".into());
        }
        let target = GlobalLock(memory).cast::<u16>();
        if target.is_null() {
            GlobalFree(memory);
            return Err("Orbit could not write to clipboard memory.".into());
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), target, utf16.len());
        GlobalUnlock(memory);
        if OpenClipboard(owner) == 0 {
            GlobalFree(memory);
            return Err("The Windows clipboard is busy. Try again.".into());
        }
        let copied = EmptyClipboard() != 0 && SetClipboardData(13, memory) != 0;
        CloseClipboard();
        if !copied {
            GlobalFree(memory);
            return Err("Windows rejected the clipboard write.".into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn copy_to_clipboard(_window: &tauri::WebviewWindow, _text: &str) -> Result<(), String> {
    Err("Clipboard text copying is not connected on this platform.".into())
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

use orbit_core::{
    discovery::scan_installed_manifests_with_libraries,
    history::now_millis,
    launch::{LaunchPlan, plan_launch, stored_profile},
    library::merge_library,
    profile::Profile,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager};
struct Backend {
    profile: Arc<Mutex<Profile>>,
    discovery: LocalDiscovery,
    couch_fullscreen: Mutex<Option<bool>>,
    startup_window_icon_rgba: Arc<Vec<u8>>,
    startup_tray_icon_rgba: Arc<Vec<u8>>,
    download_telemetry: Mutex<orbit_core::downloads::DownloadTelemetryTracker>,
    sessions: Arc<sessions::Sessions>,
    tracker: Mutex<game_tracking::GameTracker>,
    stopped: std::sync::atomic::AtomicBool,
    guest: std::sync::atomic::AtomicBool,
    handoff: Mutex<Option<runtime_services::Handoff>>,
    steam_friends: Mutex<steam_friends::SteamFriends>,
    discord_friends: discord_friends::DiscordFriends,
    radar: Mutex<orbit_core::radar::Radar>,
    radar_attempt: Mutex<f64>,
    bulk: Mutex<orbit_core::bulk::BulkLibrary>,
    steam_controls: steam_controls::SteamControls,
    startup_media: Arc<Mutex<startup_media::StartupMedia>>,
    storage_measurements: storage_measurements::StorageMeasurements,
    clip_media: Arc<clip_media::ClipMedia>,
    clip_editor: clip_editor::ClipEditor,
    capture: capture_runtime::CaptureRuntime,
    cleanup_preview: Mutex<Option<Value>>,
    saves: Mutex<orbit_core::game_saves::GameSaves>,
    backup_preview: Mutex<Option<orbit_core::profile_backup::ProfileBackup>>,
    corrections: Mutex<orbit_core::activity_corrections::Corrections>,
    installer: Mutex<Option<PathBuf>>,
    presence: Arc<discord_presence::Presence>,
    update_state: Mutex<Value>,
    optimization: optimization::Optimization,
    gpu_settings: gpu_settings::GpuGameSettings,
    news: news_service::NewsService,
    installations: installation_manager::InstallationManager,
    recaps: runtime_services::RecapState,
    app_handle: Mutex<Option<tauri::AppHandle>>,
    tray: Mutex<Option<tauri::tray::TrayIcon>>,
    profile_root: PathBuf,
    library_revision: std::sync::atomic::AtomicU64,
    tray_refreshing: std::sync::atomic::AtomicBool,
    close_to_tray: std::sync::atomic::AtomicBool,
    tray_unload_gen: std::sync::atomic::AtomicU64,
    active_window_commands: std::sync::atomic::AtomicUsize,
    renderer_busy: std::sync::atomic::AtomicBool,
    ui_zoom_bits: std::sync::atomic::AtomicU64,
    vr: Arc<vr_dashboard::VrDashboard>,
    smoke: bool,
}
struct LocalDiscovery {
    steam: Option<PathBuf>,
    steam_cache_canonical: Option<PathBuf>,
    epic: Option<PathBuf>,
    appinfo: Mutex<HashMap<String, steam_catalog::SteamAppMeta>>,
    appinfo_mtime: Mutex<Option<std::time::SystemTime>>,
    steam_hint: Mutex<String>,
    extra_records: Mutex<Vec<Value>>,
    landscape_imported: Mutex<std::collections::HashSet<String>>,
    steam_cover_cache: Mutex<HashMap<String, bool>>,
    steam_hero_cache: Mutex<HashMap<String, bool>>,
    smoke: bool,
    last_scan: Mutex<Option<Instant>>,
    last_manifest_poll: Mutex<Option<Instant>>,
    refreshing: std::sync::atomic::AtomicBool,
}
fn fixed_drives(smoke: bool) -> Option<Vec<Value>> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
    };
    if smoke {
        return Some(vec![
            json!({"id":"C:","name":"Local drive","free":50_000_000_000u64,"total":100_000_000_000u64}),
        ]);
    }
    let drives = unsafe { GetLogicalDrives() };
    if drives == 0 {
        return None;
    }
    Some(
        (0..26u32)
            .filter(|letter| drives & (1 << letter) != 0)
            .filter_map(|letter| {
                let drive = b'A' + letter as u8;
                let root = [drive as u16, b':' as u16, b'\\' as u16, 0];
                // DRIVE_FIXED. Do not probe network or removable volumes.
                if unsafe { GetDriveTypeW(root.as_ptr()) } != 3 {
                    return None;
                }
                let (mut free, mut total) = (0, 0);
                let known = unsafe {
                    GetDiskFreeSpaceExW(root.as_ptr(), std::ptr::null_mut(), &mut total, &mut free)
                } != 0;
                Some(
                    json!({"id":format!("{}:",drive as char),"name":"Local drive",
           "free":known.then_some(free),"total":known.then_some(total)}),
                )
            })
            .collect(),
    )
}
fn image_dims_from_bytes(bytes: &[u8]) -> Option<(u32, u32)> {
    // WebP (VP8 / VP8L / VP8X)
    if bytes.len() >= 30 && bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return match bytes.get(12..16) {
            Some(b"VP8 ") if bytes.len() >= 30 && bytes[23] == 0x9d && bytes[24] == 0x01 && bytes[25] == 0x2a => {
                let w = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3fff);
                let h = u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3fff);
                (w > 0 && h > 0).then_some((w, h))
            }
            Some(b"VP8L") if bytes.len() >= 25 && bytes[20] == 0x2f => {
                let packed = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
                let w = (packed & 0x3fff) + 1;
                let h = ((packed >> 14) & 0x3fff) + 1;
                Some((w, h))
            }
            Some(b"VP8X") if bytes.len() >= 30 => {
                let w = 1 + (u32::from(bytes[24]) | (u32::from(bytes[25]) << 8) | (u32::from(bytes[26]) << 16));
                let h = 1 + (u32::from(bytes[27]) | (u32::from(bytes[28]) << 8) | (u32::from(bytes[29]) << 16));
                Some((w, h))
            }
            _ => None,
        };
    }
    // PNG (IHDR)
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.get(12..16) == Some(b"IHDR") {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return (w > 0 && h > 0).then_some((w, h));
    }
    // JPEG (SOF0 / SOF1 / SOF2)
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        let mut i = 2usize;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xff {
                i += 1;
                continue;
            }
            let m = bytes[i + 1];
            if matches!(m, 0xc0 | 0xc1 | 0xc2) {
                let h = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
                let w = u32::from(u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]));
                return (w > 0 && h > 0).then_some((w, h));
            }
            if m == 0xd8 || m == 0xd9 || m == 0x01 || (0xd0..=0xd7).contains(&m) {
                i += 2;
                continue;
            }
            if i + 3 >= bytes.len() {
                break;
            }
            let len = usize::from(u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]));
            if len < 2 {
                break;
            }
            i += 2 + len;
        }
    }
    None
}

fn image_is_landscape(path: &Path) -> bool {
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 32 * 1024];
    let Ok(n) = file.read(&mut buf) else {
        return false;
    };
    image_dims_from_bytes(&buf[..n]).is_some_and(|(w, h)| w > h)
}

fn valid_steam_cache_candidate(path: &Path) -> bool {
    path.symlink_metadata()
        .ok()
        .is_some_and(|m| m.is_file() && m.len() <= 4 * 1024 * 1024)
}

fn find_steam_art_in_app_dir(app_dir: &Path, file: &str, check_portrait: bool) -> Option<PathBuf> {
    let names: &[&str] = match file {
        "library_600x900.jpg" => &["library_600x900.jpg", "library_capsule.jpg"],
        "library_hero.jpg" => &["library_hero.jpg"],
        _ => return None,
    };
    let check_dir = |dir: &Path| -> Option<PathBuf> {
        for name in names {
            let candidate = dir.join(name);
            if valid_steam_cache_candidate(&candidate)
                && (!check_portrait || !image_is_landscape(&candidate))
            {
                return Some(candidate);
            }
        }
        None
    };
    if let Some(hit) = check_dir(app_dir) {
        return Some(hit);
    }
    // Modern Steam stores localized/hashed assets under appcache/librarycache/<appId>/<hash>/
    let Ok(entries) = std::fs::read_dir(app_dir) else {
        return None;
    };
    for entry in entries.flatten().take(16) {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() && !ft.is_symlink() {
            if let Some(hit) = check_dir(&entry.path()) {
                return Some(hit);
            }
        }
    }
    None
}

fn steam_art_file_in_cache(canonical_cache: &Path, id: &str, file: &str) -> Option<PathBuf> {
    if id.is_empty()
        || id.len() > 10
        || !id.bytes().all(|byte| byte.is_ascii_digit())
        || !matches!(file, "library_600x900.jpg" | "library_hero.jpg")
    {
        return None;
    }
    let app_dir = canonical_cache.join(id);
    if !app_dir.symlink_metadata().ok().is_some_and(|m| m.is_dir()) {
        return None;
    }
    find_steam_art_in_app_dir(&app_dir, file, file == "library_600x900.jpg")
}

pub(crate) fn steam_art_file(root: &Path, id: &str, file: &str) -> Option<PathBuf> {
    if id.is_empty()
        || id.len() > 10
        || !id.bytes().all(|byte| byte.is_ascii_digit())
        || !matches!(file, "library_600x900.jpg" | "library_hero.jpg")
    {
        return None;
    }
    let cache = root.join("appcache/librarycache");
    let canonical_root = root.canonicalize().ok()?;
    let canonical_cache = cache.canonicalize().ok()?;
    if !canonical_cache.starts_with(&canonical_root) {
        return None;
    }
    let found = find_steam_art_in_app_dir(&canonical_cache.join(id), file, file == "library_600x900.jpg")?;
    let path = found.canonicalize().ok()?;
    let metadata = path.metadata().ok()?;
    (path.starts_with(&canonical_cache) && metadata.is_file() && metadata.len() <= 4 * 1024 * 1024)
        .then_some(path)
}
impl LocalDiscovery {
    fn new(profile: &Profile, smoke: bool) -> Self {
        let (steam, epic) = if smoke {
            (
                Some(profile.root.join("fixture-steam")),
                Some(profile.root.join("fixture-epic")),
            )
        } else {
            let steam = profile.cache["steamRoot"]
                .as_str()
                .map(PathBuf::from)
                .filter(|path| path.is_absolute() && path.join("steamapps").is_dir())
                .or_else(windows_discovery::steam_registry_path)
                .or_else(|| {
                    std::env::var_os("ProgramFiles(x86)")
                        .or_else(|| std::env::var_os("ProgramFiles"))
                        .map(|path| PathBuf::from(path).join("Steam"))
                });
            let epic = std::env::var_os("ProgramData")
                .map(|path| PathBuf::from(path).join("Epic/EpicGamesLauncher/Data/Manifests"));
            (steam, epic)
        };
        let steam_cache_canonical = steam.as_deref().and_then(|root| {
            let canonical_root = root.canonicalize().ok()?;
            let canonical_cache = root.join("appcache/librarycache").canonicalize().ok()?;
            canonical_cache.starts_with(&canonical_root).then_some(canonical_cache)
        });
        let appinfo_mtime = if smoke {
            None
        } else {
            steam
                .as_deref()
                .and_then(|root| root.join("appcache/appinfo.vdf").metadata().ok()?.modified().ok())
        };
        let appinfo = if smoke {
            HashMap::new()
        } else {
            steam
                .as_deref()
                .map(steam_catalog::read_appinfo)
                .unwrap_or_default()
        };
        let steam_hint = if smoke {
            String::new()
        } else {
            steam
                .as_deref()
                .and_then(steam_catalog::steam_id_hint)
                .unwrap_or_default()
        };
        let landscape_imported = if smoke {
            std::collections::HashSet::new()
        } else {
            scan_landscape_imported_covers(profile)
        };
        Self {
            steam,
            steam_cache_canonical,
            epic,
            appinfo: Mutex::new(appinfo),
            appinfo_mtime: Mutex::new(appinfo_mtime),
            steam_hint: Mutex::new(steam_hint),
            extra_records: Mutex::new(Vec::new()),
            landscape_imported: Mutex::new(landscape_imported),
            steam_cover_cache: Mutex::new(HashMap::new()),
            steam_hero_cache: Mutex::new(HashMap::new()),
            smoke,
            last_scan: Mutex::new(None),
            last_manifest_poll: Mutex::new(None),
            refreshing: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn is_landscape_imported(&self, url: &str) -> bool {
        self.landscape_imported
            .lock()
            .ok()
            .is_some_and(|set| set.contains(url))
    }

    fn has_local_steam_art(&self, app_id: &str, file: &str) -> bool {
        if self.smoke || app_id.is_empty() {
            return false;
        }
        let cache_mutex = if file == "library_hero.jpg" {
            &self.steam_hero_cache
        } else {
            &self.steam_cover_cache
        };
        if let Ok(guard) = cache_mutex.lock()
            && let Some(&cached) = guard.get(app_id)
        {
            return cached;
        }
        let found = self
            .steam_cache_canonical
            .as_deref()
            .and_then(|c| steam_art_file_in_cache(c, app_id, file))
            .or_else(|| {
                self.steam
                    .as_deref()
                    .and_then(|root| steam_art_file(root, app_id, file))
            })
            .is_some();
        if let Ok(mut guard) = cache_mutex.lock() {
            guard.insert(app_id.to_owned(), found);
        }
        found
    }

    fn clear_cooldown(&self) {
        if let Ok(mut last) = self.last_scan.lock() {
            *last = None;
        }
        if let Ok(mut last) = self.last_manifest_poll.lock() {
            *last = None;
        }
    }

    fn enrich(&self, records: &mut [Value]) {
        if let Some(root) = &self.steam
            && let Ok(appinfo) = self.appinfo.lock()
            && !appinfo.is_empty()
        {
            steam_catalog::enrich_steam_records(records, root, &appinfo);
        }
    }

    fn steam_hint_value(&self) -> String {
        self.steam_hint
            .lock()
            .map(|hint| hint.clone())
            .unwrap_or_default()
    }

    fn poll_manifests_if_stale(&self, profile: &Mutex<Profile>, max_age: Duration) -> Result<(), String> {
        let mut last = self
            .last_manifest_poll
            .lock()
            .map_err(|_| "Discovery unavailable.")?;
        if last.is_some_and(|poll| poll.elapsed() < max_age) {
            return Ok(());
        }
        let result = self.poll_manifests(profile);
        if result.is_ok() {
            *last = Some(Instant::now());
        }
        result
    }

    fn poll_manifests(&self, profile: &Mutex<Profile>) -> Result<(), String> {
        let extra_steam = if self.smoke {
            Vec::new()
        } else {
            windows_discovery::discover_steam_libraries()
        };
        let mut scanned = scan_installed_manifests_with_libraries(
            self.steam.as_deref(),
            &extra_steam,
            self.epic.as_deref(),
        );
        if let Some(root) = &self.steam {
            let cache_dir = self.steam_cache_canonical.as_deref();
            for record in scanned
                .records
                .iter_mut()
                .filter(|record| record["source"] == "Steam")
            {
                for (key, file) in [
                    ("cover", "library_600x900.jpg"),
                    ("hero", "library_hero.jpg"),
                ] {
                    let id = record["appId"].as_str().unwrap_or_default();
                    let found = cache_dir
                        .and_then(|c| steam_art_file_in_cache(c, id, file))
                        .or_else(|| steam_art_file(root, id, file));
                    if found.is_some() {
                        record[key] = json!(format!("/__orbit_steam_art/{id}/{file}"));
                    }
                }
            }
            if let Ok(appinfo) = self.appinfo.lock()
                && !appinfo.is_empty()
            {
                steam_catalog::enrich_steam_records(&mut scanned.records, root, &appinfo);
            }
        }
        if let Ok(extras) = self.extra_records.lock()
            && !extras.is_empty()
        {
            let mut extra_by_id: HashMap<&str, &Value> = extras
                .iter()
                .filter_map(|r| Some((r["id"].as_str()?, r)))
                .collect();
            for record in &mut scanned.records {
                if let Some(ext) = record["id"].as_str().and_then(|id| extra_by_id.remove(id)) {
                    for field in [
                        "statsSource",
                        "statsUpdatedAt",
                        "achievements",
                        "description",
                        "appType",
                    ] {
                        if record[field].is_null() && !ext[field].is_null() {
                            record[field] = ext[field].clone();
                        }
                    }
                    if ext["playtimeKnown"] == true
                        && record["playtime"].as_u64().unwrap_or(0)
                            < ext["playtime"].as_u64().unwrap_or(0)
                    {
                        record["playtime"] = ext["playtime"].clone();
                        record["playtimeKnown"] = ext["playtimeKnown"].clone();
                        if !ext["playtimeRecent"].is_null() {
                            record["playtimeRecent"] = ext["playtimeRecent"].clone();
                        }
                        if !ext["statsSource"].is_null() {
                            record["statsSource"] = ext["statsSource"].clone();
                        }
                        if !ext["statsUpdatedAt"].is_null() {
                            record["statsUpdatedAt"] = ext["statsUpdatedAt"].clone();
                        }
                    }
                    if record["lastPlayed"].as_u64().unwrap_or(0)
                        < ext["lastPlayed"].as_u64().unwrap_or(0)
                    {
                        record["lastPlayed"] = ext["lastPlayed"].clone();
                    }
                }
            }
            for ext in extra_by_id.into_values() {
                scanned.records.push(ext.clone());
            }
        }
        profile
            .lock()
            .map_err(|_| "Profile service unavailable.")?
            .discovery = scanned;
        Ok(())
    }

    fn refresh_steam_local_stats(&self, profile: &Mutex<Profile>) -> Result<(), String> {
        let Some(root) = &self.steam else {
            return Ok(());
        };
        let appinfo = self
            .appinfo
            .lock()
            .map_err(|_| "App catalog unavailable.")?
            .clone();
        if appinfo.is_empty() {
            return Ok(());
        }
        let history_rows = steam_catalog::local_history_records(root, &appinfo);
        if history_rows.is_empty() {
            return Ok(());
        }
        if let Ok(mut extras_guard) = self.extra_records.lock() {
            let mut by_id: HashMap<String, Value> = extras_guard
                .iter()
                .filter_map(|r| Some((r["id"].as_str()?.to_owned(), r.clone())))
                .collect();
            for row in history_rows {
                if let Some(id) = row["id"].as_str() {
                    by_id.insert(id.to_owned(), row);
                }
            }
            *extras_guard = by_id.into_values().collect();
        }
        self.poll_manifests(profile)
    }

    fn refresh(&self, profile: &Mutex<Profile>) -> Result<(), String> {
        self.refresh_with_max_age(profile, Duration::from_secs(45))
    }

    fn refresh_for_launch(&self, profile: &Mutex<Profile>) -> Result<(), String> {
        self.refresh_with_max_age(profile, Duration::from_secs(2))
    }

    fn refresh_with_max_age(&self, profile: &Mutex<Profile>, max_age: Duration) -> Result<(), String> {
        let mut last = self
            .last_scan
            .lock()
            .map_err(|_| "Discovery unavailable.")?;
        if last.is_some_and(|scan| scan.elapsed() < max_age) {
            return Ok(());
        }
        let extra_steam = if self.smoke {
            Vec::new()
        } else {
            windows_discovery::discover_steam_libraries()
        };
        let mut scanned = scan_installed_manifests_with_libraries(
            self.steam.as_deref(),
            &extra_steam,
            self.epic.as_deref(),
        );
        let mut collected_extras = Vec::new();
        if let Some(root) = &self.steam {
            let cache_dir = self.steam_cache_canonical.as_deref();
            for record in scanned
                .records
                .iter_mut()
                .filter(|record| record["source"] == "Steam")
            {
                for (key, file) in [
                    ("cover", "library_600x900.jpg"),
                    ("hero", "library_hero.jpg"),
                ] {
                    let id = record["appId"].as_str().unwrap_or_default();
                    let found = cache_dir
                        .and_then(|c| steam_art_file_in_cache(c, id, file))
                        .or_else(|| steam_art_file(root, id, file));
                    if found.is_some() {
                        record[key] = json!(format!("/__orbit_steam_art/{id}/{file}"));
                    }
                }
            }
            if !self.smoke {
                let current_mtime = root
                    .join("appcache/appinfo.vdf")
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok());
                let mtime_changed = self
                    .appinfo_mtime
                    .lock()
                    .ok()
                    .is_some_and(|g| *g != current_mtime);
                if mtime_changed {
                    let fresh_info = steam_catalog::read_appinfo(root);
                    if !fresh_info.is_empty() {
                        if let Ok(mut guard) = self.appinfo.lock() {
                            *guard = fresh_info;
                        }
                        if let Ok(mut guard) = self.appinfo_mtime.lock() {
                            *guard = current_mtime;
                        }
                    }
                }
                if let Some(hint) = steam_catalog::steam_id_hint(root)
                    && let Ok(mut guard) = self.steam_hint.lock()
                {
                    *guard = hint;
                }
                let appinfo = self
                    .appinfo
                    .lock()
                    .map_err(|_| "App catalog unavailable.")?;
                let history_rows = steam_catalog::local_history_records(root, &appinfo);
                collected_extras.extend(history_rows.clone());
                let mut history_by_id: HashMap<String, Value> = history_rows
                    .into_iter()
                    .filter_map(|row| Some((row["id"].as_str()?.to_owned(), row)))
                    .collect();
                for record in &mut scanned.records {
                    if let Some(hist) = record["id"]
                        .as_str()
                        .and_then(|id| history_by_id.remove(id))
                    {
                        for field in [
                            "playtime",
                            "playtimeKnown",
                            "playtimeRecent",
                            "statsSource",
                            "statsUpdatedAt",
                            "achievements",
                            "description",
                            "lastPlayed",
                            "appType",
                        ] {
                            if record[field].is_null() && !hist[field].is_null() {
                                record[field] = hist[field].clone();
                            }
                        }
                    }
                }
                scanned.records.extend(history_by_id.into_values());
                steam_catalog::enrich_steam_records(&mut scanned.records, root, &appinfo);
            }
        }
        if !self.smoke {
            let mut seen_ids: std::collections::HashSet<String> = scanned
                .records
                .iter()
                .filter_map(|r| r["id"].as_str().map(str::to_owned))
                .collect();
            for row in windows_discovery::discover_additional() {
                if let Some(id) = row["id"].as_str()
                    && seen_ids.insert(id.to_owned())
                {
                    collected_extras.push(row.clone());
                    scanned.records.push(row);
                }
            }
        }
        if let Ok(mut extras_guard) = self.extra_records.lock() {
            *extras_guard = collected_extras;
        }
        profile
            .lock()
            .map_err(|_| "Profile service unavailable.")?
            .discovery = scanned;
        *last = Some(Instant::now());
        Ok(())
    }
}
fn trusted(window: &tauri::WebviewWindow) -> Result<(), String> {
    let url = window.url().map_err(|e| e.to_string())?;
    let local = (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
        || (["http", "https"].contains(&url.scheme()) && url.host_str() == Some("tauri.localhost"));
    if window.label() != "main" || !local {
        return Err("Untrusted preview caller.".into());
    }
    Ok(())
}
fn current_display(window: &tauri::WebviewWindow) -> Result<Value, String> {
    use sha2::{Digest, Sha256};
    let monitor = window
        .current_monitor()
        .map_err(|e| e.to_string())?
        .ok_or("The current display is unavailable.")?;
    let identity = monitor
        .name()
        .cloned()
        .unwrap_or_else(|| format!("{}-{}", monitor.position().x, monitor.position().y));
    let id = format!("display-{:x}", Sha256::digest(identity.as_bytes()));
    Ok(
        json!({"id":id,"width":monitor.size().width,"height":monitor.size().height,"scaleFactor":monitor.scale_factor()}),
    )
}
fn runtime_snapshot(backend: &Backend, p: &Profile) -> Result<Value, String> {
    let mut result = snapshot_with_discovery(p, Some(&backend.discovery))?;
    let tracker = backend
        .tracker
        .lock()
        .map_err(|_| "Game tracking unavailable.")?;
    for game in result["games"].as_array_mut().into_iter().flatten() {
        tracker.decorate(p, game);
    }
    Ok(result)
}
fn current_sessions(backend: &Backend) -> Vec<Value> {
    let mut result = backend
        .tracker
        .lock()
        .map(|t| t.snapshot())
        .unwrap_or_default();
    for row in backend.sessions.snapshot() {
        if !result.iter().any(|saved| saved["id"] == row["id"]) {
            result.push(row);
        }
    }
    result
}
fn stop_services(backend: &Backend) {
    if backend
        .stopped
        .swap(true, std::sync::atomic::Ordering::AcqRel)
    {
        return;
    }
    single_instance::signal_stop(&backend.profile_root);
    backend.vr.stop_on_shutdown();
    capture_runtime::stop(backend);
    backend.presence.stop();
    if let Ok(mut profile) = backend.profile.lock() {
        if let Ok(mut tracker) = backend.tracker.lock() {
            if let Err(error) = tracker.flush(&mut profile, now_millis()) {
                eprintln!("Could not save tracking checkpoint: {error}");
            }
        }
    }
}
fn settings(p: &Profile) -> Result<Value, String> {
    let mut settings: Value =
        serde_json::from_str(include_str!("../../../fixtures/settings-defaults.json"))
            .map_err(|e| e.to_string())?;
    if let Some(map) = p.library["settings"].as_object() {
        for (k, v) in map {
            settings[k] = v.clone();
        }
    }
    let startup = windows_startup::enabled();
    settings["startupAvailable"] = json!(matches!(startup, Ok(Some(_))));
    settings["launchAtLogin"] = json!(matches!(startup, Ok(Some(true))));
    settings["startupNote"] = json!(match startup {
        Ok(Some(_)) => String::new(),
        Ok(None) => "Launch at login is available in the installed Orbit Rust app.".into(),
        Err(error) => error,
    });
    Ok(settings)
}
fn scan_landscape_imported_covers(profile: &Profile) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let art_dir = profile.root.join("imported-artwork");
    if !art_dir.is_dir() {
        return out;
    }
    let mut urls = std::collections::HashSet::new();
    if let Some(records) = profile.cache["records"].as_array() {
        for r in records {
            if let Some(c) = r["cover"].as_str()
                && c.starts_with("/__orbit_imported_art/")
            {
                urls.insert(c);
            }
        }
    }
    if let Some(map) = profile.cache["importedArtwork"].as_object() {
        for entry in map.values() {
            if let Some(c) = entry["cover"].as_str()
                && c.starts_with("/__orbit_imported_art/")
            {
                urls.insert(c);
            }
        }
    }
    for url in urls {
        if let Some(file) = url.strip_prefix("/__orbit_imported_art/")
            && !file.contains(['/', '\\'])
            && image_is_landscape(&art_dir.join(file))
        {
            out.insert(url.to_owned());
        }
    }
    out
}

fn steam_app_id_for_game(game: &Value) -> Option<&str> {
    if let Some(versions) = game["versions"].as_array() {
        for v in versions {
            if v["source"] == "Steam"
                && let Some(id) = v["appId"].as_str()
                && !id.is_empty()
            {
                return Some(id);
            }
        }
    }
    game["id"].as_str().and_then(|id| id.strip_prefix("steam:"))
}

fn populate_cached_achievements(backend: &Backend, game: &mut Value) {
    let has_items = game["achievements"]["items"]
        .as_array()
        .is_some_and(|items| !items.is_empty());
    if has_items {
        return;
    }
    if let Some(achievements) = backend.discovery.steam.as_deref().and_then(|root| {
        steam_app_id_for_game(game).and_then(|app_id| steam_catalog::cached_achievements(root, app_id))
    }) {
        game["achievements"] = achievements;
    }
}

fn snapshot(p: &Profile) -> Result<Value, String> {
    snapshot_with_discovery(p, None)
}
fn snapshot_with_discovery(p: &Profile, discovery: Option<&LocalDiscovery>) -> Result<Value, String> {
    let mut records = p.cache["records"].as_array().cloned().unwrap_or_default();
    if let Some(disc) = discovery {
        disc.enrich(&mut records);
    }
    let mut discovered = HashMap::<&str, Vec<usize>>::new();
    for (index, record) in p.discovery.records.iter().enumerate() {
        if let Some(id) = record["id"].as_str() {
            discovered.entry(id).or_default().push(index);
        }
    }
    let mut overlaid = vec![false; p.discovery.records.len()];
    for record in &mut records {
        if matches!(record["source"].as_str(), Some("Steam" | "Epic Games"))
            && let Some(manifest) = record["manifestFile"].as_str().map(Path::new)
            && let Some(parent) = manifest.parent()
            && parent.is_dir()
            && !manifest.exists()
        {
            record["installed"] = json!(false);
            record["location"] = Value::Null;
            record["sizeBytes"] = json!(0);
            record["installationProgress"] = Value::Null;
            record["gameExecutables"] = json!([]);
            record["executable"] = Value::Null;
            record["directLaunch"] = Value::Null;
        }
        let found = record["id"].as_str().and_then(|id| {
            let candidates = discovered.get_mut(id)?;
            let manifest = record["manifestFile"].as_str();
            let matching = manifest.and_then(|manifest| {
                candidates.iter().position(|&index| {
                    p.discovery.records[index]["manifestFile"]
                        .as_str()
                        .is_some_and(|path| path.eq_ignore_ascii_case(manifest))
                })
            });
            let installed = || {
                candidates
                    .iter()
                    .position(|&index| p.discovery.records[index]["installed"] == true)
            };
            let candidate = matching.or_else(installed).or_else(|| candidates.len().checked_sub(1))?;
            let index = candidates.remove(candidate);
            overlaid[index] = true;
            Some(&p.discovery.records[index])
        });
        if let Some(found) = found {
            // Generated paths belong to this installation, not to its previous library folder.
            // User launch profiles are stored separately in preferences and remain untouched.
            let moved = record["location"] != found["location"];
            if moved || found["installed"] != true {
                for field in ["gameExecutables", "executable", "directLaunch", "launcherExecutable"] {
                    record[field] = Value::Null;
                }
            }
            // Keep titles and saved metadata so local discovery cannot move game preferences.
            for field in ["installed", "location", "installationProgress", "sizeBytes", "manifestFile"] {
                record[field] = found[field].clone();
            }
            for field in ["launch", "installUrl", "executable", "directLaunch", "launcherExecutable"] {
                if !found[field].is_null() {
                    record[field] = found[field].clone();
                }
            }
            for field in ["appType", "titleVerified", "gameExecutables", "statsSource", "statsUpdatedAt", "achievements", "description"] {
                if !found[field].is_null() {
                    record[field] = found[field].clone();
                }
            }
            if found["playtimeKnown"] == true
                && record["playtime"].as_u64().unwrap_or(0) < found["playtime"].as_u64().unwrap_or(0)
            {
                record["playtime"] = found["playtime"].clone();
                record["playtimeKnown"] = found["playtimeKnown"].clone();
                if !found["playtimeRecent"].is_null() {
                    record["playtimeRecent"] = found["playtimeRecent"].clone();
                }
            }
            if record["lastPlayed"].as_u64().unwrap_or(0) < found["lastPlayed"].as_u64().unwrap_or(0) {
                record["lastPlayed"] = found["lastPlayed"].clone();
            }
            for field in ["cover", "hero"] {
                let replace = record[field].is_null()
                    || record[field].as_str().is_some_and(|value| {
                        value.starts_with("https://cdn.akamai.steamstatic.com/")
                            || (field == "cover"
                                && discovery.is_some_and(|d| d.is_landscape_imported(value))
                                && found[field]
                                    .as_str()
                                    .is_some_and(|f| f.starts_with("/__orbit_steam_art/")))
                    });
                if replace && !found[field].is_null() {
                    record[field] = found[field].clone();
                }
            }
            let cur_title = record["title"].as_str().unwrap_or("");
            let found_title = found["title"].as_str().unwrap_or("");
            let is_placeholder = cur_title.starts_with("appid_")
                || cur_title.starts_with("Steam app ")
                || (!record["legacyTitle"].is_null() && found["titleVerified"] == true);
            if record["title"] == found["legacyTitle"]
                || (is_placeholder && !found_title.is_empty() && !found_title.starts_with("appid_"))
            {
                if record["legacyTitle"].is_null() && cur_title.starts_with("appid_") {
                    record["legacyTitle"] = record["title"].clone();
                }
                record["title"] = found["title"].clone();
                if !found["legacyTitle"].is_null() {
                    record["legacyTitle"] = found["legacyTitle"].clone();
                }
            }
        }
    }
    records.extend(p.library["imports"].as_array().into_iter().flatten().cloned());
    let capacity = 30_000usize.saturating_sub(records.len());
    records.extend(
        p.discovery
            .records
            .iter()
            .zip(overlaid)
            .filter(|(record, overlaid)| !overlaid && record["id"].is_string())
            .take(capacity)
            .map(|(record, _)| record.clone()),
    );
    let experiences = orbit_core::roblox::library_entries(&p.library["roblox"], &records);
    records.extend(experiences);
    let mut games = merge_library(&records, &p.library["preferences"])?;
    for game in &mut games {
        let Some(id) = game["id"].as_str().map(str::to_owned) else {
            continue;
        };
        let store_time = game["playtimeKnown"] == true;
        game["storePlaytimeKnown"] = json!(store_time);
        let local = &p.playtime["totals"][&id];
        if let Some(seconds) = local["seconds"]
            .as_f64()
            .filter(|seconds| (0.0..1e10).contains(seconds))
        {
            if !store_time {
                game["playtime"] = json!(seconds / 60.0);
                game["playtimeKnown"] = json!(true);
                game["localPlaytime"] = json!(true);
                game["statsSource"] = json!("Orbit (local)");
                game["lastPlayed"] = json!(
                    game["lastPlayed"]
                        .as_f64()
                        .unwrap_or_default()
                        .max(local["lastPlayed"].as_f64().unwrap_or_default())
                );
            }
        }
        for kind in ["cover", "hero"] {
            if let Some(art) = p.cache["importedArtwork"][&id][kind].as_str() {
                game[kind] = json!(art);
            }
        }
        // Prefer local portrait covers over landscape fallback banners when Steam has one cached.
        if let Some(disc) = discovery
            && let Some(app_id) = steam_app_id_for_game(game).map(str::to_owned)
        {
            let cover_is_banner = game["cover"]
                .as_str()
                .is_some_and(|c| c.starts_with("https://cdn.akamai.steamstatic.com/") || disc.is_landscape_imported(c));
            if (game["cover"].is_null() || cover_is_banner)
                && disc.has_local_steam_art(&app_id, "library_600x900.jpg")
            {
                game["cover"] = json!(format!("/__orbit_steam_art/{app_id}/library_600x900.jpg"));
            }
            let hero_is_remote = game["hero"]
                .as_str()
                .is_some_and(|h| h.starts_with("https://cdn.akamai.steamstatic.com/"));
            if (game["hero"].is_null() || hero_is_remote)
                && disc.has_local_steam_art(&app_id, "library_hero.jpg")
            {
                game["hero"] = json!(format!("/__orbit_steam_art/{app_id}/library_hero.jpg"));
            }
        }
        custom_artwork::apply(p, &id, game);
        game["addedAt"] = p.library["addedAt"][&id].clone();
    }
    let settings = settings(p)?;
    let offline = p.library["settings"]["offlineMode"] == true;

    const STORES: &[&str] = &[
        "Steam",
        "Epic Games",
        "GOG",
        "EA",
        "Battle.net",
        "Ubisoft Connect",
        "Xbox",
        "Roblox",
        "Minecraft",
        "Other",
    ];
    let sources: Vec<Value> = STORES
        .iter()
        .map(|&name| {
            let count = games
                .iter()
                .filter(|g| {
                    g["sources"]
                        .as_array()
                        .map_or(false, |s| s.iter().any(|v| v == name))
                })
                .count();
            json!({ "name": name, "games": count })
        })
        .collect();

    let mut connections = Vec::new();
    let steam_count = games
        .iter()
        .filter(|g| {
            g["sources"]
                .as_array()
                .map_or(false, |s| s.iter().any(|v| v == "Steam"))
        })
        .count();
    let steam_connected = p.library["steamAccountVerified"] == true;
    let steam_status = if steam_connected && steam_count > 0 {
        format!(
            "Steam web account connected; {} titles in library",
            steam_count
        )
    } else if steam_count > 0 {
        format!(
            "Local Steam installation connected; {} titles in library",
            steam_count
        )
    } else {
        "No local Steam installation found.".into()
    };
    connections.push(json!({ "source": "Steam", "count": steam_count, "status": steam_status }));

    let epic_count = games
        .iter()
        .filter(|g| {
            g["sources"]
                .as_array()
                .map_or(false, |s| s.iter().any(|v| v == "Epic Games"))
        })
        .count();
    let epic_status = if epic_count > 0 {
        format!(
            "Local Epic Games installation connected; {} titles found",
            epic_count
        )
    } else {
        "No local Epic Games installation found.".into()
    };
    connections.push(json!({ "source": "Epic Games", "count": epic_count, "status": epic_status }));

    for store in ["EA", "Battle.net", "GOG", "Xbox", "Ubisoft Connect"] {
        let count = games
            .iter()
            .filter(|g| {
                g["sources"]
                    .as_array()
                    .map_or(false, |s| s.iter().any(|v| v == store))
            })
            .count();
        let status = if count > 0 {
            format!("Local installations connected; {} titles found", count)
        } else {
            "No local library data found; online account is not connected".into()
        };
        connections.push(json!({ "source": store, "count": count, "status": status }));
    }

    let steam_id = p.library["steamId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            discovery
                .map(LocalDiscovery::steam_hint_value)
                .unwrap_or_default()
        });
    Ok(
        json!({"games":games,"offline":offline,"cached":true,"warnings":p.discovery.warnings,"settings":settings,"scannedAt":p.cache["scannedAt"],"steamId":steam_id,"connections":connections,"sources":sources,"coverStatus":{}}),
    )
}
#[cfg(test)]
mod discovery_snapshot_tests {
    use super::*;

    #[test]
    fn moved_standalone_games_and_tools_keep_the_fresh_executable_and_arguments() {
        let root = std::env::temp_dir().join(format!("orbit-standalone-move-{}", std::process::id()));
        for kind in ["game", "tool"] {
            let mut profile = Profile::open(&root.join(kind)).unwrap();
            let old = json!({"id":"standalone:fixture","title":"Fixture","source":"Standalone","origin":"shortcut",
                "kind":kind,"installed":true,"location":"C:\\Old","executable":"C:\\Old\\Fixture.exe",
                "directLaunch":{"file":"C:\\Old\\Fixture.exe","args":["--old"]},"launcherExecutable":"C:\\Old\\Fixture.exe"});
            let mut fresh = old.clone();
            fresh["location"] = json!(r"D:\Reinstalled");
            fresh["executable"] = json!(r"D:\Reinstalled\New.exe");
            fresh["launcherExecutable"] = json!(r"D:\Reinstalled\New.exe");
            fresh["directLaunch"] = json!({"file":r"D:\Reinstalled\New.exe","args":["--new"]});
            profile.cache["records"] = json!([old]);
            profile.discovery.records = vec![fresh.clone()];
            let game = snapshot(&profile).unwrap()["games"][0].clone();
            for field in ["location", "executable", "directLaunch", "launcherExecutable"] {
                assert_eq!(game["versions"][0][field], fresh[field]);
            }
            assert_eq!(game["kind"], kind);
            assert!(matches!(plan_launch(&game, &Value::Null, None).unwrap(),
                LaunchPlan::Executable {path,..} if path == Path::new(r"D:\Reinstalled\New.exe")));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn moved_and_reinstalled_games_and_tools_use_fresh_manifests_and_keep_preferences() {
        let root = std::env::temp_dir().join(format!("orbit-install-lifecycle-{}", std::process::id()));
        for source in ["Steam", "Epic Games"] {
            for kind in ["game", "tool"] {
                let case = root.join(format!("{source}-{kind}"));
                let a = case.join("A");
                let b = case.join("B");
                let epic = case.join("EpicManifests");
                let dir = |library: &Path| if source == "Steam" {
                    library.join("steamapps").join("common").join("Fixture")
                } else { library.join("Fixture") };
                let manifest = |library: &Path| if source == "Steam" {
                    library.join("steamapps/appmanifest_12345.acf")
                } else { epic.join("fixture.item") };
                let write_install = |library: &Path, item: &str| {
                    std::fs::create_dir_all(dir(library)).unwrap();
                    std::fs::create_dir_all(manifest(library).parent().unwrap()).unwrap();
                    std::fs::write(dir(library).join("Fixture.exe"), b"MZ").unwrap();
                    let text = if source == "Steam" {
                        r#""AppState" { "appid" "12345" "name" "Fixture" "installdir" "Fixture" "StateFlags" "4" }"#.into()
                    } else {
                        json!({"AppName":"Fixture","DisplayName":"Fixture","CatalogNamespace":"store",
                            "CatalogItemId":item,"InstallLocation":dir(library),"LaunchExecutable":"Fixture.exe"}).to_string()
                    };
                    std::fs::write(manifest(library), text).unwrap();
                };
                let scan = || scan_installed_manifests_with_libraries(
                    (source == "Steam").then_some(a.as_path()),
                    if source == "Steam" { std::slice::from_ref(&b) } else { &[] },
                    (source == "Epic Games").then_some(epic.as_path()),
                );
                write_install(&a, "old-item");
                let mut profile = Profile::open(&case.join("profile")).unwrap();
                profile.discovery = scan();
                let mut cached = profile.discovery.records[0].clone();
                cached["kind"] = json!(kind);
                cached["cover"] = json!("/saved-artwork.webp");
                cached["gameExecutables"] = json!([dir(&a).join("Fixture.exe")]);
                cached["directLaunch"] = json!({"file":dir(&a).join("Fixture.exe"),"args":[]});
                profile.cache["records"] = json!([cached.clone()]);
                let id = snapshot(&profile).unwrap()["games"][0]["id"].as_str().unwrap().to_owned();
                let preferences = json!({"favorite":true,"notes":"Retain notes","collections":["Saved collection"],
                    "launchProfiles":[{"id":"custom","executable":"C:\\Custom\\User.exe","args":["--saved"]}]});
                profile.library["preferences"][&id] = preferences.clone();
                profile.save_library(profile.library.clone()).unwrap();

                // An unavailable manifest directory must not be treated as an uninstall.
                if source == "Steam" {
                    std::fs::rename(a.join("steamapps"), a.join("unavailable")).unwrap();
                    profile.discovery = scan();
                    assert_eq!(snapshot(&profile).unwrap()["games"][0]["installed"], true);
                    std::fs::rename(a.join("unavailable"), a.join("steamapps")).unwrap();
                }
                std::fs::remove_file(manifest(&a)).unwrap();
                write_install(&b, "new-item");
                std::fs::remove_file(dir(&a).join("Fixture.exe")).unwrap();
                profile.discovery = scan();
                let fresh = snapshot(&profile).unwrap();
                let game = &fresh["games"][0];
                assert_eq!(game["kind"], kind);
                assert_eq!(game["installed"], true);
                assert_eq!(game["versions"][0]["location"], json!(dir(&b)));
                assert!(game["versions"][0]["directLaunch"].is_null());
                assert_eq!(game["favorite"], true);
                assert_eq!(game["notes"], "Retain notes");
                assert_eq!(game["cover"], "/saved-artwork.webp");
                if source == "Epic Games" {
                    assert!(game["versions"][0]["launch"].as_str().unwrap().contains("new-item"));
                    let executables = game["versions"][0]["gameExecutables"].as_array().unwrap();
                    assert_eq!(executables.len(), 1);
                    assert_eq!(
                        std::fs::canonicalize(executables[0].as_str().unwrap()).unwrap(),
                        std::fs::canonicalize(dir(&b).join("Fixture.exe")).unwrap(),
                    );
                } else {
                    assert!(game["versions"][0]["gameExecutables"].is_null());
                }
                assert!(matches!(plan_launch(game, &Value::Null, None).unwrap(), LaunchPlan::StoreUri { install:false, .. }));

                profile.cache["records"] = json!([game["versions"][0].clone()]);
                std::fs::remove_file(manifest(&b)).unwrap();
                profile.discovery = scan();
                assert_eq!(snapshot(&profile).unwrap()["games"][0]["installed"], false);
                write_install(&b, "reinstalled-item");
                profile.discovery = scan();
                assert_eq!(snapshot(&profile).unwrap()["games"][0]["installed"], true);
                assert_eq!(profile.library["preferences"][&id], preferences);
                let reopened = Profile::open(&case.join("profile")).unwrap();
                assert_eq!(reopened.library["preferences"][&id], preferences);
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn installed_steam_copy_keeps_launch_route_during_secondary_paused_transfer() {
        let root = std::env::temp_dir().join(format!("orbit-discovery-snapshot-{}", std::process::id()));
        let installed_library = root.join("installed");
        let pending_library = root.join("pending");
        let installed_dir = installed_library.join("steamapps/common/Wallpaper");
        let pending_dir = pending_library.join("steamapps/common/Wallpaper");
        std::fs::create_dir_all(&installed_dir).unwrap();
        std::fs::create_dir_all(&pending_dir).unwrap();
        std::fs::write(installed_dir.join("wallpaper64.exe"), b"MZ").unwrap();
        for (library, flags) in [(&installed_library, 4), (&pending_library, 514)] {
            std::fs::write(
                library.join("steamapps/appmanifest_431960.acf"),
                format!(r#""AppState" {{ "appid" "431960" "name" "Wallpaper Engine" "installdir" "Wallpaper" "StateFlags" "{flags}" "BytesToDownload" "200" "BytesDownloaded" "20" }}"#),
            )
            .unwrap();
        }
        let mut profile = Profile::open(&root.join("profile")).unwrap();
        profile.discovery = scan_installed_manifests_with_libraries(
            Some(&installed_library),
            std::slice::from_ref(&pending_library),
            None,
        );
        assert_eq!(profile.discovery.records.len(), 2);
        let installed = profile.discovery.records[0].clone();
        let pending = profile.discovery.records[1].clone();
        assert_eq!(installed["installed"], true);
        assert_eq!(pending["installed"], false);
        let mut saved = installed.clone();
        saved["cover"] = json!("/fixture-cover.webp");
        for cached in [vec![saved], vec![pending.clone()], vec![]] {
            let saved_cover = cached.first().map(|row| row["cover"].clone());
            profile.cache["records"] = json!(cached);
            let snapshot = snapshot(&profile).unwrap();
            let game = &snapshot["games"][0];
            assert_eq!(game["installed"], true);
            assert_eq!(game["selectedInstalled"], true);
            assert_eq!(game["versions"][0]["location"], installed["location"]);
            assert_eq!(game["versions"][0]["manifestFile"], installed["manifestFile"]);
            if saved_cover.as_ref().is_some_and(|cover| cover == "/fixture-cover.webp") {
                assert_eq!(game["cover"], "/fixture-cover.webp");
            }
            assert!(matches!(
                plan_launch(game, &Value::Null, None).unwrap(),
                LaunchPlan::StoreUri { install: false, .. }
            ));
            let downloads = orbit_core::downloads::snapshot(
                snapshot["games"].as_array().unwrap(), &Value::Null, 0.0,
            );
            assert_eq!(downloads["items"].as_array().unwrap().len(), 1);
            assert_eq!(downloads["items"][0]["progress"]["paused"], true);
            assert_eq!(downloads["items"][0]["destination"], pending["location"]);
        }

        profile.discovery.records[1]["installed"] = json!(true);
        profile.discovery.records[1]["installationProgress"] = Value::Null;
        let snapshot = snapshot(&profile).unwrap();
        assert_eq!(snapshot["games"][0]["versions"].as_array().unwrap().len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }
}

fn steam_app_id(game: &Value) -> Result<u32, String> {
    game["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|copy| copy["source"] == "Steam" || copy["equivalentSteamId"].is_string())
        .and_then(|copy| {
            if copy["source"] == "Steam" {
                copy["appId"].as_str()
            } else {
                copy["equivalentSteamId"].as_str()
            }
        })
        .and_then(|id| id.parse().ok())
        .ok_or("No Steam store match for this game.".into())
}
fn game_by_id(profile: &Profile, id: &str) -> Result<Value, String> {
    snapshot(profile)?["games"]
        .as_array()
        .unwrap()
        .iter()
        .find(|game| game["id"] == id)
        .cloned()
        .ok_or_else(|| "Game is not in the library.".into())
}

fn diagnose_launch_route(p: &Profile, game: &Value, id: &str) -> Result<Value, String> {
    let pref = &p.library["preferences"][id];
    let plan = plan_launch(game, pref, None);
    let check = plan.and_then(|plan| launch_execution::execute(&plan, true));
    let issues = check
        .err()
        .map(|detail| json!({"title": "Launch route", "detail": detail, "action": "locate"}));
    Ok(json!({
        "title": game["title"],
        "issues": issues.into_iter().collect::<Vec<_>>(),
        "note": "Checks the configured route and local files."
    }))
}

fn launch_requires_discovery_refresh(game: &Value, preference: &Value, mode: Option<&str>) -> bool {
    let Ok(profile) = orbit_core::launch::selected_profile(preference) else { return false };
    if profile["executable"].as_str().is_some_and(|path| !path.is_empty())
        || orbit_core::launch::stored_profile(profile).is_err()
        || game["versions"][0]["origin"] == "manual"
    {
        return false;
    }
    // Validate without spawning. A failed route gets one discovery attempt before dispatch;
    // an execution error is never retried, which could otherwise start a game twice.
    plan_launch(game, preference, mode)
        .and_then(|plan| launch_execution::execute(&plan, true))
        .is_err()
}

#[cfg(test)]
mod launch_refresh_tests {
    use super::*;
    #[test]
    fn only_broken_detected_routes_request_refresh_and_user_overrides_are_preserved() {
        let root = std::env::temp_dir().join(format!("orbit-launch-refresh-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join("Fixture.exe");
        let mut game = json!({"selected":"fixture","versions":[{"id":"fixture","source":"Standalone",
            "origin":"shortcut","installed":true,"directLaunch":{"file":target}}]});
        assert!(launch_requires_discovery_refresh(&game, &Value::Null, None));
        std::fs::write(&target, b"Inert fixture; never executed").unwrap();
        assert!(!launch_requires_discovery_refresh(&game, &Value::Null, None));
        std::fs::remove_file(&target).unwrap();
        let preference = json!({"profile":{"executable":target}});
        assert!(!launch_requires_discovery_refresh(&game, &preference, None));
        game["versions"][0]["origin"] = json!("manual");
        assert!(!launch_requires_discovery_refresh(&game, &Value::Null, None));
        std::fs::remove_dir(root).unwrap();
    }
}

fn trigger_background_refresh(app: &tauri::AppHandle, backend: &Arc<Backend>) {
    if backend.smoke {
        return;
    }
    let stale = backend
        .discovery
        .last_scan
        .lock()
        .ok()
        .is_some_and(|g| g.is_none_or(|t| t.elapsed() >= Duration::from_secs(45)));
    if !stale
        || backend
            .discovery
            .refreshing
            .swap(true, std::sync::atomic::Ordering::AcqRel)
    {
        return;
    }
    let b = Arc::clone(backend);
    let app_handle = app.clone();
    let _ = std::thread::Builder::new()
        .name("orbit-discovery-refresh".into())
        .spawn(move || {
            struct Guard<'a>(&'a std::sync::atomic::AtomicBool);
            impl Drop for Guard<'_> {
                fn drop(&mut self) {
                    self.0.store(false, std::sync::atomic::Ordering::Release);
                }
            }
            let _guard = Guard(&b.discovery.refreshing);
            if b.stopped.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            if b.discovery.refresh(&b.profile).is_ok() {
                b.library_revision
                    .fetch_add(1, std::sync::atomic::Ordering::Release);
                if let Ok(p) = b.profile.lock()
                    && let Ok(updated) = runtime_snapshot(&b, &p)
                {
                    drop(p);
                    let _ = app_handle.emit_to("main", "orbit-library-update", &updated);
                    refresh_tray_async(&app_handle, &b);
                }
            }
        });
}

fn announce_library(window: &tauri::WebviewWindow, updated: &Value) {
    if let Some(backend) = window.try_state::<Arc<Backend>>() {
        backend
            .library_revision
            .fetch_add(1, std::sync::atomic::Ordering::Release);
        refresh_tray_async(&window.app_handle(), backend.inner());
    }
    let _ = window.emit_to("main", "orbit-library-update", updated);
}

fn store_install_plan(version: &Value) -> Result<LaunchPlan, String> {
    let id = version["id"]
        .as_str()
        .ok_or("This installation choice changed. Open the menu again.")?;
    if version["installed"] != false || !version["installUrl"].is_string() {
        return Err("This installation choice changed. Open the menu again.".into());
    }
    let entry = json!({"selected":id,"versions":[version]});
    match plan_launch(&entry, &Value::Null, None)? {
        plan @ LaunchPlan::StoreUri { install: true, .. } => Ok(plan),
        _ => Err("Choose an installation through the original store.".into()),
    }
}

fn activate_couch_fullscreen(
    window: &tauri::WebviewWindow,
    previous: &Mutex<Option<bool>>,
    requested: Option<&Value>,
    smoke: bool,
) -> Result<Value, String> {
    let requested = requested
        .map(|value| value.as_bool().ok_or("Invalid fullscreen request."))
        .transpose()?;
    if smoke {
        return Ok(json!(false));
    }
    let mut previous = previous.lock().map_err(|_| "Fullscreen unavailable.")?;
    let current = window.is_fullscreen().map_err(|error| error.to_string())?;
    let (target, resume) = match requested {
        Some(true) => (true, previous.or(Some(current))),
        Some(false) => (previous.unwrap_or(current), None),
        None => (!current, *previous),
    };
    if current != target {
        window
            .set_fullscreen(target)
            .map_err(|error| error.to_string())?;
    }
    *previous = resume;
    Ok(json!(true))
}
#[tauri::command]
async fn orbit_bootstrap(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Arc<Backend>>,
) -> Result<Value, String> {
    trusted(&window)?;
    let backend = state.inner().clone();
    let reopened = window
        .state::<startup_presentation::StartupPresentation>()
        .is_reopened();
    tauri::async_runtime::spawn_blocking(move || {
        let p = backend
            .profile
            .lock()
            .map_err(|_| "Profile service unavailable.")?;
        let restarted = std::env::args_os().any(|arg| arg == "--restart-orbit" || arg == "--updated");
        let auto_report = std::env::args_os().any(|arg| arg == "--report");
        Ok(json!({
            "values": p.ui_values(),
            "snapshot": snapshot_with_discovery(&p, Some(&backend.discovery))?,
            "smoke": backend.smoke,
            "login": std::env::args_os().any(|arg| arg == "--login"),
            "restarted": restarted,
            "reopened": reopened,
            "autoReport": auto_report
        }))
    })
    .await
    .map_err(|_| "Profile service stopped.".to_string())?
}
fn execute_command(
    name: String,
    args: Vec<Value>,
    window: tauri::WebviewWindow,
    backend: Arc<Backend>,
) -> Result<Value, String> {
    trusted(&window)?;
    if name == "library:get" {
        if backend.smoke {
            backend.discovery.refresh(&backend.profile)?;
        } else {
            let _ = backend
                .discovery
                .poll_manifests_if_stale(&backend.profile, Duration::from_secs(10));
            trigger_background_refresh(&window.app_handle(), &backend);
        }
    }
    if !backend.smoke && matches!(name.as_str(), "game:action" | "launch:diagnose" | "game:shortcut") {
        let needs_refresh = args.first().and_then(Value::as_str).is_some_and(|id| {
            backend.profile.lock().ok().is_some_and(|p| {
                p.library["settings"]["autoDiscover"] != false && game_by_id(&p, id).is_ok_and(|game| launch_requires_discovery_refresh(
                    &game, &p.library["preferences"][id],
                    if name == "game:action" { args.get(1).and_then(Value::as_str) } else { None },
                ))
            })
        });
        if needs_refresh && backend.discovery.refresh_for_launch(&backend.profile).is_ok() {
            backend.library_revision.fetch_add(1, std::sync::atomic::Ordering::Release);
            if let Ok(p) = backend.profile.lock()
                && let Ok(updated) = runtime_snapshot(&backend, &p)
            {
                let _ = window.emit("orbit-library-update", &updated);
            }
        }
    }
    let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
    let mut p = backend
        .profile
        .lock()
        .map_err(|_| "Profile service unavailable.")?;
    match name.as_str() {
        "social:get"
        | "social:refresh"
        | "social:connect-steam"
        | "social:connect-discord"
        | "social:disconnect"
        | "social:image"
        | "social:profile"
        | "social:open-client"
        | "social:activity" => {
            let saved_hint = orbit_core::electron_migration::read_migration_receipt(&p.root)
                .and_then(|r| r["steamFriends"]["steamIdHint"].as_str().map(str::to_owned))
                .unwrap_or_default();
            let lib_hint = p.library["steamId"].as_str().unwrap_or_default().to_owned();
            let hint = if !lib_hint.is_empty() { lib_hint } else { saved_hint };
            let offline = p.library["settings"]["offlineMode"] == true;
            let remember = p.library["settings"]["rememberAccounts"] != false;
            drop(p);
            let input = arg(0);
            let discord = &backend.discord_friends;
            let data = match name.as_str() {
                "social:connect-discord" => {
                    if backend.smoke {
                        return Err("Account linking is disabled in test runs.".into());
                    }
                    if offline {
                        return Err("Turn off Offline mode to connect Discord friends.".into());
                    }
                    discord.connect(remember && input["remember"] == true)?
                }
                "social:get" if !offline && !backend.smoke => discord.resume(remember),
                "social:refresh" if !offline && !backend.smoke => discord.refresh(remember),
                "social:disconnect" if input == "discord" && !backend.smoke => {
                    discord.disconnect()?
                }
                _ => discord.snapshot(remember && !backend.smoke),
            };
            let result = social::command(
                &name,
                &input,
                &backend.steam_friends,
                &data,
                &backend.profile_root,
                &hint,
                remember,
                offline,
                backend.smoke,
            )?;
            if name == "social:connect-steam" && !backend.smoke {
                let _ = orbit_core::electron_migration::clear_reauth_field(
                    &backend.profile_root,
                    "steamFriends",
                );
            }
            Ok(result)
        }
        "ui:open-link" => {
            drop(p);
            social::open_web(&arg(0), backend.smoke)
        }
        "library:export" | "catalog:export" | "report:preview" | "report:export" => {
            let input = arg(0);
            if name == "report:export" {
                drop(p);
                return if backend.smoke { Ok(json!(false)) } else { library_exports::export_report(&window, &input) };
            }
            let current = runtime_snapshot(&backend,&p)?;
            if name == "report:preview" {
                return library_exports::preview_report(&current["games"], &p.library["preferences"], &current["settings"], input["includeTitles"] == true);
            }
            drop(p);
            if backend.smoke {
                return Ok(if name == "library:export" { Value::Null } else { json!(false) });
            }
            if name == "library:export" {
                library_exports::export_library(&window, &current["games"])
            } else {
                library_exports::export_table(&window, &current["games"], input["hidden"] == true)
            }
        }
        "system:info" => {
            drop(p);
            let drives = fixed_drives(backend.smoke);
            Ok(system_info::snapshot(backend.smoke, drives.as_deref()))
        }
        "storage:usage" => {
            let root = p.root.clone();
            drop(p);
            orbit_core::cache_storage::usage(&root)
        }
        "storage:cancel" => {
            backend.storage_measurements.cancel();
            Ok(json!(true))
        }
        "storage:list" | "storage:action" | "storage:measure" => {
            let library = runtime_snapshot(&backend,&p)?;
            let preferences = p.library["preferences"].clone();
            drop(p);
            let drives = fixed_drives(backend.smoke);
            let mut storage = orbit_core::storage::snapshot(
                library["games"].as_array().map(Vec::as_slice).unwrap_or(&[]),
                &preferences,
                drives.as_deref(),
                now_millis(),
                |path| {
                    let drive = path.to_str().and_then(|path| path.get(..2));
                    drive.is_some_and(|id| {
                        drives.as_ref().is_some_and(|drives| {
                            drives.iter().any(|drive| {
                                drive["id"]
                                    .as_str()
                                    .is_some_and(|value| value.eq_ignore_ascii_case(id))
                            })
                        })
                    }) && path.is_dir()
                },
            );
            if name == "storage:list" {
                backend.storage_measurements.apply(&mut storage);
                return Ok(storage);
            }
            let input = arg(0);
            let id = (if name == "storage:measure" { input.as_str() } else { input["id"].as_str() }).ok_or("Choose a storage entry.")?;
            let row = storage["installations"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .find(|row| row["id"] == id)
                .ok_or("This storage entry changed. Refresh Storage.")?;
            if name == "storage:measure" {
                if backend.smoke || row["available"] != true {
                    return Err("The game folder is unavailable for measurement.".into());
                }
                let location = row["location"].as_str().ok_or("The game folder is unavailable.")?;
                return backend.storage_measurements.measure(id, Path::new(location));
            }
            let destination = match input["action"].as_str() {
                Some("folder") if row["available"] == true => row["location"].as_str(),
                Some("manage") => Some(
                    if row["sources"]
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or(&[])
                        .iter()
                        .any(|s| s == "Steam")
                    {
                        "steam://open/main"
                    } else if row["sources"]
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or(&[])
                        .iter()
                        .any(|s| s == "Epic Games")
                    {
                        "com.epicgames.launcher://library"
                    } else {
                        "ms-settings:appsfeatures"
                    },
                ),
                _ => None,
            }
            .ok_or("This storage action is unavailable.")?;
            social::open_target(destination, backend.smoke)?;
            Ok(json!(true))
        }
        "clips:get" | "clips:open" | "clips:media" | "clips:reveal" | "clips:delete" => {
            use tauri::Manager;
            if p.library["settings"]["guestMode"] == true {
                return Err("Clips are unavailable in Guest mode.".into());
            }
            let default = window.path().video_dir().map_err(|error| error.to_string())?.join("Orbit Clips");
            let folder = orbit_core::clips::folder(&p, &default, backend.smoke);
            drop(p);
            if name == "clips:get" {
                let mut result=orbit_core::clips::list(&folder)?;
                if let Some(items) = result["items"].as_array_mut() {
                    for item in items {
                        item["hasDraft"]=json!(clip_editor::has_draft(&folder,item["name"].as_str().unwrap_or("")));
                    }
                }
                result["status"]=capture_runtime::status(&backend,&window)?;
                Ok(result)
            } else {
                let input = arg(0);
                if name=="clips:reveal" && input.is_null(){social::open_target(folder.to_str().ok_or("The recordings folder is unavailable.")?,backend.smoke)?;return Ok(json!(true));}
                let path = orbit_core::clips::file(&folder, input.as_str().ok_or("Choose a saved recording.")?)?;
                if name == "clips:delete" {
                    if backend.smoke {return Err("Deleting recordings is disabled in test runs.".into());}
                    clip_actions::recycle(&path)?;
                      let metadata=folder.join(".orbit");
                      let metadata_safe=std::fs::symlink_metadata(&metadata).ok().is_some_and(|meta|{use std::os::windows::fs::MetadataExt;meta.is_dir()&&meta.file_attributes()&0x400==0});
                    let fname = path.file_name().unwrap_or_default().to_string_lossy();
                    for sidecar in [metadata.join(format!("{fname}.json")),
                        metadata.join(format!("{fname}.draft.json")),
                        folder.join(format!("{fname}.json"))] {
                          if sidecar.parent()==Some(folder.as_path())||metadata_safe {if sidecar.is_file() {
                            let meta=std::fs::symlink_metadata(&sidecar).map_err(|error|error.to_string())?;
                            use std::os::windows::fs::MetadataExt;
                              if meta.file_attributes() & 0x400==0 {clip_actions::recycle(&sidecar)?;}
                          }
                        }
                    }
                    return Ok(json!({"deleted":true}));
                }
                if name == "clips:media" { return backend.clip_media.register(path).map(Value::String); }
                if name == "clips:reveal" {
                    if !backend.smoke {
                        let argument = format!("/select,\"{}\"", path.display());
                        std::process::Command::new("explorer.exe").arg(argument).spawn()
                            .map_err(|error| format!("Windows could not reveal the recording: {error}"))?;
                    }
                    return Ok(json!(true));
                }
                social::open_target(path.to_str().ok_or("The recording path is unavailable.")?, backend.smoke)?;
                Ok(json!(true))
            }
        }
        "calendar:choose-image" => {
            drop(p);
            let chosen = pick_media_dialog("Choose release preview", "Images (*.png;*.jpg;*.jpeg;*.webp)\0*.png;*.jpg;*.jpeg;*.webp\0All files (*.*)\0*.*\0\0");
            match chosen {
                Some(path) => {
                    let bytes = std::fs::read(&path).map_err(|e| format!("Failed to read image: {e}"))?;
                    if bytes.len() > 15 * 1024 * 1024 {
                        return Err("Choose an image under 15 MB.".into());
                    }
                    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                        "image/png"
                    } else if bytes.starts_with(b"\xff\xd8\xff") {
                        "image/jpeg"
                    } else if bytes.starts_with(b"RIFF") && bytes.len() > 12 && &bytes[8..12] == b"WEBP" {
                        "image/webp"
                    } else if path.to_ascii_lowercase().ends_with(".webp") {
                        "image/webp"
                    } else if path.to_ascii_lowercase().ends_with(".jpg") || path.to_ascii_lowercase().ends_with(".jpeg") {
                        "image/jpeg"
                    } else {
                        "image/png"
                    };
                    let b64 = base64_encode(&bytes);
                    Ok(json!(format!("data:{mime};base64,{b64}")))
                }
                None => Ok(Value::Null),
            }
        }
        "calendar:get" | "calendar:save" | "calendar:remove" | "calendar:image"
        | "calendar:open" => {
            let offline=backend.smoke||p.library["settings"]["offlineMode"]==true;
            drop(p);
            let mut radar = backend.radar.lock().map_err(|_| "Radar is unavailable.")?;
            let input = arg(0);
            let id = input.as_str().unwrap_or_default();
            match name.as_str() {
                "calendar:get" => {
                    let mut result=radar.snapshot();let now=now_millis();let mut attempt=backend.radar_attempt.lock().map_err(|_|"Radar refresh unavailable.")?;
                    let due=now-result["checkedAt"].as_f64().unwrap_or(0.0)>=radar_live::FEED_TTL_MS;
                    if !offline&&(input==true||(due&&now-*attempt>60_000.0)){
                        *attempt=now;
                        let refresh=radar_live::refresh(&result)?;
                        let mut errors=vec![];
                        let steam=match refresh.steam{Ok(feed)=>Some(feed),Err(error)=>{errors.push(error);None}};
                        let platforms=match refresh.platforms{Ok(feed)=>Some(feed),Err(error)=>{errors.push(error);None}};
                        let still_online=backend.profile.lock().ok().is_some_and(|p|p.library["settings"]["offlineMode"]!=true);
                        if still_online{radar.apply_feeds(steam,platforms)?;result=radar.snapshot();if !errors.is_empty(){result["error"]=json!(errors.join(" "));}}
                    }
                    result["offline"]=json!(offline);result["localOnly"]=json!(offline);result["stale"]=json!(now-result["checkedAt"].as_f64().unwrap_or(0.0)>=radar_live::FEED_TTL_MS);
                    Ok(result)
                },
                "calendar:save" => radar.save(&input),
                "calendar:remove" => radar.remove(id),
                "calendar:image" => Ok(json!(radar.image(id))),
                _ => {
                    let url = radar.link(id)?.to_owned();
                    drop(radar);
                    social::open_web(&json!(url), backend.smoke)
                }
            }
        }
        "library:get" => runtime_snapshot(&backend,&p),
        "wishlist:get" => p.wishlist_snapshot(
            arg(0).as_str().ok_or("Choose a supported region.")?,
            now_millis(),
        ),
        "wishlist:save" => p.save_wishlist(&arg(0)),
        "wishlist:remove" => Ok(json!(
            p.remove_wishlist(arg(0).as_str().ok_or("Choose a wishlist entry.")?)?
        )),
        "wishlist:open" => {
            let url = p.wishlist_url(arg(0).as_str().ok_or("Choose a wishlist entry.")?)?;
            drop(p);
            social::open_web(&json!(url), backend.smoke)
        }
        "downloads:list" => {
            let library = runtime_snapshot(&backend, &p)?;
            let mut snap = orbit_core::downloads::snapshot(
                library["games"].as_array().map(Vec::as_slice).unwrap_or(&[]),
                &p.library["downloadHistory"],
                now_millis(),
            );
            let history = p.library["downloadHistory"].clone();
            drop(p);
            let steam_live = backend.steam_controls.quick_queue(
                backend.discovery.steam.as_deref(),
                backend.smoke,
            );
            snap["steamConnected"] = json!(steam_live.is_some());
            if let Some(steam_q) = steam_live {
                snap["steamOverview"] = steam_q["overview"].clone();
                if let (Some(items), Some(cef_items)) = (
                    snap.get_mut("items").and_then(Value::as_array_mut),
                    steam_q["items"].as_array(),
                ) {
                    for item in items.iter_mut() {
                        if item["source"] != "Steam" {
                            continue;
                        }
                        let app_num = item["appId"].as_u64().or_else(|| item["appId"].as_str().and_then(|s| s.parse::<u64>().ok()));
                        let Some(app_num) = app_num else { continue };
                        if let Some(cef) = cef_items.iter().find(|r| r["appid"].as_u64() == Some(app_num)) {
                            if let Some(prog) = item.get_mut("progress").and_then(Value::as_object_mut) {
                                prog.insert("telemetrySource".into(), json!("steam_cef"));
                                prog.insert("confirmed".into(), json!(true));
                                prog.insert("active".into(), cef["active"].clone());
                                prog.insert("paused".into(), cef["paused"].clone());
                                if let Some(qi) = cef.get("queue_index") {
                                    prog.insert("queueIndex".into(), qi.clone());
                                }
                                if cef["downloaded_bytes"].as_f64().is_some_and(|v| v >= 0.0) {
                                    prog.insert("done".into(), cef["downloaded_bytes"].clone());
                                    prog.insert("downloadedBytes".into(), cef["downloaded_bytes"].clone());
                                }
                                if cef["total_bytes"].as_f64().is_some_and(|v| v > 0.0) {
                                    prog.insert("total".into(), cef["total_bytes"].clone());
                                    prog.insert("downloadTotalBytes".into(), cef["total_bytes"].clone());
                                }
                                if !cef["percent"].is_null() {
                                    prog.insert("percent".into(), cef["percent"].clone());
                                }
                                prog.insert("bytesPerSecond".into(), cef["rate"].clone());
                                prog.insert("diskBytesPerSecond".into(), cef["diskRate"].clone());
                                if !cef["etaSeconds"].is_null() {
                                    prog.insert("etaSeconds".into(), cef["etaSeconds"].clone());
                                }
                                if let Some(stage) = cef["stage"].as_str() {
                                    prog.insert("stage".into(), json!(stage));
                                }
                                if let Some(label) = cef["stageLabel"].as_str() {
                                    prog.insert("stageLabel".into(), json!(label));
                                }
                                if !cef["installedBytes"].is_null() {
                                    prog.insert("installedBytes".into(), cef["installedBytes"].clone());
                                    prog.insert("installTotalBytes".into(), cef["installTotalBytes"].clone());
                                }
                                prog.insert("sampledAt".into(), json!(now_millis()));
                            }
                        }
                    }
                    let total_cef_rate: f64 = cef_items.iter().filter_map(|r| r["rate"].as_f64()).sum();
                    if total_cef_rate > 0.0 {
                        snap["rate"] = json!(total_cef_rate);
                    }
                }
            }
            snap["native"] = json!(backend.installations.snapshot());
            let _ = history;
            if let Ok(mut tracker) = backend.download_telemetry.lock() {
                tracker.record_and_enrich(&mut snap, now_millis());
            }
            Ok(snap)
        }
        "downloads:clear" => {
            let mut next = p.library.clone();
            next["downloadHistory"] = json!([]);
            p.save_library(next)?;
            backend.installations.clear_finished();
            let _ = window.emit("orbit-downloads-changed", true);
            Ok(json!(true))
        }
        "game:repair-image" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            let game = game_by_id(&p, id)?;
            let cover = game["cover"].as_str().map(|s| s.to_string());
            Ok(json!(cover))
        }
        "library:repair-images" => {
            drop(p);
            backend.discovery.clear_cooldown();
            backend.discovery.refresh(&backend.profile)?;
            backend
                .library_revision
                .fetch_add(1, std::sync::atomic::Ordering::Release);
            let p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            runtime_snapshot(&backend,&p)
        }
        "playtime:start" => {
            let id = arg(0);
            let id=id.as_str().ok_or("Choose a game.")?;let game=game_by_id(&p,id)?;
            backend.tracker.lock().map_err(|_|"Game tracking unavailable.")?.start_manual(&mut p,&game,now_millis())?;
            runtime_snapshot(&backend,&p)
        }
        "playtime:stop" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;game_by_id(&p,id)?;
            backend.tracker.lock().map_err(|_|"Game tracking unavailable.")?.stop_manual(&mut p,id,now_millis())?;
            runtime_snapshot(&backend,&p)
        }
        "playtime:configure" | "sessions:configure" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            game_by_id(&p,id)?;
            if name=="playtime:configure"&&p.library["settings"]["localPlaytime"] == false {
                return Err("Enable local playtime in Privacy settings first.".into());
            }
            drop(p);
            if backend.smoke{return Ok(Value::Null);}
            let exe = pick_executable_dialog("Choose the game executable for playtime tracking");
            let mut p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            if let Some(exe_path) = exe {
                let mut updated_profile = p.library["preferences"][id]["profile"].clone();
                if !updated_profile.is_object() {
                    updated_profile = json!({});
                }
                updated_profile["executable"] = json!(exe_path);
                p.save_launch_profile(id, &updated_profile)?;
            }
            runtime_snapshot(&backend,&p)
        }
        "settings:get" => settings(&p),
        "settings:update" => {
            let input = arg(0);
            let launch_at_login = input["launchAtLogin"].as_bool();
            let only_launch_at_login = launch_at_login.is_some()
                && input.as_object().is_some_and(|fields| fields.len() == 1);
            if !only_launch_at_login {
                if input.get("localPlaytime").is_some() || input.get("recordHistory").is_some() {
                    backend.tracker.lock().map_err(|_| "Game tracking unavailable.")?.flush(&mut p, now_millis())?;
                }
                p.save_connection_settings(&input)?;
                backend.close_to_tray.store(
                    p.library["settings"]["closeToTray"] != false,
                    std::sync::atomic::Ordering::Release,
                );
                if input["recordHistory"] == false {
                    backend.recaps.clear();
                }
                if input["autoDiscover"] == true {
                    backend.discovery.clear_cooldown();
                }
            }
            if let Some(enabled) = launch_at_login {
                drop(p);
                windows_startup::set(enabled)?;
                let p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
                return settings(&p);
            }
            if input["rememberAccounts"] == false && !backend.smoke {
                let mut next = p.library.clone();
                next["steamId"] = json!("");
                next["steamAccountVerified"] = json!(false);
                next["steamConnected"] = json!(false);
                p.save_library(next)?;
            }
            let result = settings(&p)?;
            let root = p.root.clone();
            drop(p);
            backend.presence.wake();
            if !backend.smoke {
                if input["offlineMode"] == true {
                    backend.discord_friends.pause();
                }
                if input["rememberAccounts"] == false {
                    steam_library::forget(&root)?;
                    let _ = steam_friends::SteamFriends::forget(&root);
                    if let Ok(mut sf) = backend.steam_friends.lock() {
                        *sf = steam_friends::SteamFriends::default();
                    }
                    backend.discord_friends.forget()?;
                } else if (input["autoConnectAccounts"] == true || input["offlineMode"] == false)
                    && result["offlineMode"] != true
                    && result["rememberAccounts"] != false
                    && result["autoConnectAccounts"] != false
                {
                    let b = Arc::clone(&backend);
                    std::thread::spawn(move || {
                        let _ = b.discord_friends.resume(true);
                    });
                }
            }
            Ok(result)
        }
        "accessibility:get" => Ok(p.accessibility()),
        "accessibility:save" => {
            let input = arg(0);
            let next = Profile::validate_accessibility(&input)?;
            let previous = p.accessibility();
            if next["scale"] != previous["scale"] {
                window
                    .set_zoom(next["scale"].as_f64().unwrap())
                    .map_err(|error| error.to_string())?;
            }
            match p.save_accessibility(&input) {
                Ok(saved) => Ok(saved),
                Err(error) => {
                    if next["scale"] != previous["scale"] {
                        let _ = window.set_zoom(previous["scale"].as_f64().unwrap());
                    }
                    Err(error)
                }
            }
        }
        "ui:save" => {
            let input = arg(0);
            let key = input["key"].as_str().ok_or("Choose a preference.")?;
            let value = if input["value"].is_null() {
                None
            } else {
                Some(input["value"].as_str().ok_or("Invalid preference value.")?)
            };
            p.save_ui(key, value)?;
            let next_zoom = p.accessibility()["scale"].as_f64().unwrap_or(1.0);
            backend
                .ui_zoom_bits
                .store(next_zoom.to_bits(), std::sync::atomic::Ordering::Release);
            if !backend.smoke
                && matches!(
                    key,
                    "orbit-themes-v1" | "orbit-super-dark" | "orbit-app-icon-v1"
                )
            {
                drop(p);
                tray_popup::update(&window.app_handle(), &backend);
                return Ok(json!(true));
            }
            Ok(json!(true))
        }
        "game:preference" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            let game = game_by_id(&p, id)?;
            let changes = arg(1);
            if let Some(preferred) = changes.get("preferred") {
                if !game["versions"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
                    .iter()
                    .any(|version| preferred.is_string() && version["id"] == *preferred)
                {
                    return Err("Choose an available game copy.".into());
                }
            }
            p.save_preferences(id, changes.as_object().ok_or("Choose a preference.")?)?;
            let updated = runtime_snapshot(&backend,&p)?;
            drop(p);
            announce_library(&window, &updated);
            Ok(updated)
        }
        "profile:get" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            game_by_id(&p, id)?;
            stored_profile(&p.library["preferences"][id]["profile"])
        }
        "profile:save" => {
            let input = arg(0);
            let id = input["id"].as_str().ok_or("Choose a game.")?;
            let current = runtime_snapshot(&backend,&p)?;
            let games = current["games"].as_array().ok_or("Library snapshot unavailable.")?;
            if !games.iter().any(|game| game["id"] == id) {
                return Err("Game is not in the library.".into());
            }
            let profile = stored_profile(&input["value"])?;
            if profile["tools"].as_array().map(Vec::as_slice).unwrap_or(&[]).iter().any(|tool| {
                tool == id
                    || !games
                        .iter()
                        .any(|entry| entry["id"] == *tool && entry["kind"] == "tool")
            }) {
                return Err("Choose supporting tools only.".into());
            }
            p.save_launch_profile(id, &profile)
        }
        "launch:choices" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            let preference = &p.library["preferences"][id];
            let profile = if arg(1) == true { &preference["profile"] } else { orbit_core::launch::selected_profile(preference)? };
            let selected = profile["launchChoice"]
                .as_str()
                .unwrap_or("ask")
                .to_owned();
            let prompt_only = arg(2) == true;
            if prompt_only && selected != "ask" {
                return Ok(json!({"selected":selected,"choices":[],"ask":false}));
            }
            let game = game_by_id(&p, id)?;
            drop(p);
            let mut choices = Vec::new();
            let mut routes = std::collections::HashSet::new();
            if let Some(versions) = game["versions"].as_array() {
                for version in versions {
                    if version["source"] == "Steam" {
                        let app_id = version["appId"]
                            .as_str()
                            .and_then(|s| s.parse::<u32>().ok())
                            .or_else(|| version["appId"].as_u64().map(|n| n as u32));
                        if let Some(app_id) = app_id {
                            let title = game["title"].as_str().unwrap_or("Game");
                            let location = version["location"].as_str().map(Path::new);
                            if let Some(steam_root) = &backend.discovery.steam {
                                let modes = steam_modes::get_steam_launch_modes(
                                    steam_root, app_id, title, location,
                                );
                                for mode in modes {
                                    if prompt_only && !routes.insert((
                                        (app_id, location.map(Path::to_path_buf)),
                                        mode.executable.to_ascii_lowercase(),
                                        mode.args.clone(),
                                        mode.working_dir.to_ascii_lowercase(),
                                        mode.mode_type.to_ascii_lowercase(),
                                        mode.label.trim().to_lowercase(),
                                    )) {
                                        continue;
                                    }
                                    let mode_id = format!(
                                        "{}:{}",
                                        version["id"].as_str().unwrap_or_default(),
                                        mode.id
                                    );
                                    choices.push(json!({
                                        "id": mode_id,
                                        "label": mode.label,
                                        "detail": if mode.args.is_empty() { mode.executable } else { format!("{} {}", mode.executable, mode.args.join(" ")) }
                                    }));
                                }
                            }
                        }
                    }
                }
            }
            let mut label_counts = std::collections::HashMap::new();
            for choice in &choices {
                let label = choice["label"].as_str().unwrap_or("Launch").trim().to_lowercase();
                *label_counts.entry(label).or_insert(0usize) += 1;
            }
            let mut label_indices = std::collections::HashMap::new();
            for choice in &mut choices {
                let label = choice["label"].as_str().unwrap_or("Launch").trim();
                let key = label.to_lowercase();
                if label_counts[&key] > 1 {
                    let index = label_indices.entry(key).or_insert(0usize);
                    *index += 1;
                    choice["label"] = json!(format!("{label} · Option {index}"));
                }
            }
            let ask = selected == "ask" && choices.len() > 1;
            Ok(json!({"title":game["title"],"selected":selected,"choices":choices,"ask":ask}))
        }
        "launch:diagnose" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            let game = game_by_id(&p, id)?;
            diagnose_launch_route(&p,&game,id)
        }
        "install:choices" => {
            let id = arg(0);
            if id.is_null() {
                return Ok(json!({"title":"Install a game","launchable":false,"choices":[]}));
            }
            let id = id.as_str().ok_or("Choose a game.")?;
            let game = game_by_id(&p, id)?;
            let launchable = matches!(
                plan_launch(&game, &p.library["preferences"][id], None),
                Ok(LaunchPlan::Executable { .. })
            );
            let choices: Vec<_> = game["versions"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .filter(|version| store_install_plan(version).is_ok())
                .map(|version| json!({"id":version["id"], "label":version["source"]}))
                .collect();
            Ok(json!({"title":game["title"],"launchable":launchable,"choices":choices}))
        }
        "install:store" => {
            let input = arg(0);
            let game = game_by_id(&p, input["id"].as_str().ok_or("Choose a game.")?)?;
            let version_id = input["versionId"]
                .as_str()
                .ok_or("Choose an installation.")?;
            let version = game["versions"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .find(|version| version["id"] == version_id)
                .ok_or("This installation choice changed. Open the menu again.")?;
            let plan = store_install_plan(version)?;
            let source = version["source"].as_str().unwrap_or("the original store");
            drop(p);
            launch_execution::execute(&plan, backend.smoke)?;
            Ok(
                json!({"message":format!("Install request sent to {source}. Complete setup there.")}),
            )
        }
        "steam:bridge" => {
            let include_folders = arg(0)["folders"] != false;
            let games = runtime_snapshot(&backend, &p)?["games"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let mut apps_vec = Vec::new();
            for g in &games {
                for v in g["versions"].as_array().into_iter().flatten() {
                    if v["source"] == "Steam"
                        && let Some(app_num) = v["appId"].as_str().and_then(|s| s.parse::<u64>().ok())
                    {
                        apps_vec.push(json!({
                            "gameId": g["id"],
                            "versionId": v["id"],
                            "appId": app_num,
                            "title": g["title"],
                            "installed": v["installed"] == true,
                        }));
                    }
                }
            }
            drop(p);
            Ok(backend.steam_controls.status(
                backend.discovery.steam.as_deref(),
                Value::Array(apps_vec),
                include_folders,
                backend.smoke,
            ))
        }
        "steam:bridge-start" => {
            if backend.smoke {
                return Ok(json!(false));
            }
            if !current_sessions(&backend).is_empty() {
                return Err("Close running games before restarting Steam.".into());
            }
            let steam_root = backend.discovery.steam.as_deref().ok_or("Steam could not be located.")?;
            let exe = steam_root.join("steam.exe");
            if !exe.is_file() {
                return Err("Steam could not be located.".into());
            }
            drop(p);
            let _ = std::process::Command::new(&exe)
                .arg("-shutdown")
                .spawn();
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(500));
                let output = std::process::Command::new("tasklist.exe")
                    .args(["/FI", "IMAGENAME eq steam.exe", "/FO", "CSV", "/NH"])
                    .output();
                if let Ok(out) = output {
                    let text = String::from_utf8_lossy(&out.stdout);
                    if !text.to_ascii_lowercase().contains("steam.exe") {
                        break;
                    }
                }
            }
            std::process::Command::new(&exe)
                .args(["-silent", "-cef-enable-debugging", "-cef-remote-debugging-address=127.0.0.1"])
                .spawn()
                .map_err(|e| format!("Could not start Steam: {e}"))?;

            let start = Instant::now();
            let mut connected = false;
            while start.elapsed() < Duration::from_secs(15) {
                std::thread::sleep(Duration::from_millis(500));
                let status = backend.steam_controls.status(Some(steam_root), json!([]), false, false);
                if status["connected"] == true {
                    connected = true;
                    break;
                }
            }
            if !connected {
                return Err("Steam started, but its experimental bridge is not ready. Try Refresh.".into());
            }
            Ok(json!(true))
        }
        "steam:queue" => {
            drop(p);
            backend.steam_controls.queue(
                backend.discovery.steam.as_deref(),
                backend.smoke,
            )
        }
        "steam:control" => {
            let input = arg(0);
            let action = input["action"].as_str().ok_or("Unknown Steam control.")?;
            let games = runtime_snapshot(&backend, &p)?["games"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let mut apps_vec = Vec::new();
            for g in &games {
                for v in g["versions"].as_array().into_iter().flatten() {
                    if v["source"] == "Steam"
                        && let Some(app_num) = v["appId"].as_str().and_then(|s| s.parse::<u64>().ok())
                    {
                        apps_vec.push(json!({
                            "gameId": g["id"],
                            "appId": app_num,
                        }));
                    }
                }
            }
            let apps = Value::Array(apps_vec);
            drop(p);
            if matches!(action, "install" | "move" | "uninstall") {
                if input["confirmed"] != true {
                    return Err("Confirm this Steam operation first.".into());
                }
                let app_num = input["appId"].as_u64();
                let target_game_id = app_num.and_then(|aid| {
                    apps.as_array()?
                        .iter()
                        .find(|a| a["appId"].as_u64() == Some(aid))
                        .and_then(|a| a["gameId"].as_str())
                        .map(str::to_owned)
                });
                if let Some(gid) = target_game_id
                    && current_sessions(&backend).iter().any(|s| s["id"] == gid)
                {
                    return Err("Close this game before changing its installation.".into());
                }
                if action != "uninstall" && !backend.smoke {
                    let st = backend.steam_controls.status(
                        backend.discovery.steam.as_deref(),
                        json!([]),
                        true,
                        false,
                    );
                    let folder_idx = input["folder"].as_u64();
                    let mounted = st["folders"]
                        .as_array()
                        .is_some_and(|fs| {
                            fs.iter().any(|f| {
                                f["nFolderIndex"].as_u64() == folder_idx
                                    && f["bIsMounted"] != false
                            })
                        });
                    if !mounted {
                        return Err("This Steam library folder is no longer available.".into());
                    }
                }
            }
            let result = backend.steam_controls.control(
                backend.discovery.steam.as_deref(),
                &input,
                &apps,
                backend.smoke,
            )?;
            let _ = window.emit("orbit-downloads-changed", true);
            Ok(result)
        }
        "steam:folder-space" => {
            drop(p);
            if backend.smoke {
                return Ok(json!([
                    {"index": 0, "available": true, "free": 120u64 * 1024 * 1024 * 1024, "total": 1000u64 * 1024 * 1024 * 1024},
                    {"index": 1, "available": true, "free": 450u64 * 1024 * 1024 * 1024, "total": 2000u64 * 1024 * 1024 * 1024},
                    {"index": 2, "available": true, "free": 70u64 * 1024 * 1024 * 1024, "total": 500u64 * 1024 * 1024 * 1024}
                ]));
            }
            let mut rows = Vec::new();
            if let Some(steam_root) = backend.discovery.steam.as_deref() {
                let vdf_path = steam_root.join("steamapps/libraryfolders.vdf");
                if let Ok(content) = std::fs::read_to_string(&vdf_path) {
                    let mut current_idx: Option<u32> = None;
                    for line in content.lines() {
                        let trimmed = line.trim();
                        if let Some(unquoted) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                            if let Ok(idx) = unquoted.parse::<u32>() {
                                current_idx = Some(idx);
                                continue;
                            }
                        }
                        if let Some(idx) = current_idx {
                            if trimmed.starts_with("\"path\"") {
                                let parts: Vec<&str> = trimmed.split('"').filter(|s| !s.trim().is_empty()).collect();
                                if parts.len() >= 2 {
                                    let folder_path = parts[1].replace("\\\\", "\\");
                                    if !folder_path.is_empty() {
                                        let colon_pos = folder_path.find(':').unwrap_or(folder_path.len());
                                        let root_part = if colon_pos < folder_path.len() {
                                            &folder_path[..colon_pos + 2.min(folder_path.len() - colon_pos)]
                                        } else {
                                            &folder_path[..]
                                        };
                                        let root_dir: Vec<u16> = root_part
                                            .encode_utf16()
                                            .chain(std::iter::once(0))
                                            .collect();
                                        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
                                        let mut free_bytes_available: u64 = 0;
                                        let mut total_number_of_bytes: u64 = 0;
                                        let mut total_number_of_free_bytes: u64 = 0;
                                        let ok = unsafe {
                                            GetDiskFreeSpaceExW(
                                                root_dir.as_ptr(),
                                                &mut free_bytes_available,
                                                &mut total_number_of_bytes,
                                                &mut total_number_of_free_bytes,
                                            )
                                        };
                                        if ok != 0 {
                                            rows.push(json!({
                                                "index": idx,
                                                "available": true,
                                                "free": free_bytes_available,
                                                "total": total_number_of_bytes,
                                            }));
                                        }
                                    }
                                    current_idx = None;
                                }
                            }
                        }
                    }
                }
            }
            Ok(json!(rows))
        }
        "steam:folder-add" => {
            drop(p);
            if backend.smoke {
                return Ok(json!(false));
            }
            let Some(folder) = folders::choose(&window, "Choose Steam library folder")? else {
                return Ok(json!(false));
            };
            let meta = std::fs::symlink_metadata(&folder)
                .map_err(|_| "Could not read this folder.".to_string())?;
            if !meta.is_dir() || meta.file_type().is_symlink() || folder.parent().is_none() {
                return Err("Choose a dedicated Steam library folder, not a drive root or link.".into());
            }
            let folder_str = folder.to_string_lossy().into_owned();
            backend.steam_controls.control(
                backend.discovery.steam.as_deref(),
                &json!({ "action": "addFolder", "path": folder_str }),
                &json!([]),
                false,
            )?;
            Ok(json!(true))
        }
        "steam:connect" => {
            if backend.smoke || p.library["settings"]["offlineMode"] == true {
                return Err("Turn off Offline mode to connect Steam.".into());
            }
            let root_dir = p.root.clone();
            let remember = p.library["settings"]["rememberAccounts"] != false;
            drop(p);
            let app_ids = connect_steam_web(window.app_handle(), &root_dir, remember)?;
            let mut imported = Vec::new();
            let mut unresolved = 0usize;
            for app_id in app_ids.into_iter().take(20_000) {
                let id_str = app_id.to_string();
                let cached_meta = backend
                    .discovery
                    .appinfo
                    .lock()
                    .ok()
                    .and_then(|map| map.get(&id_str).cloned());
                let (title, app_type) = if let Some(meta) = cached_meta {
                    (meta.name, meta.app_type)
                } else if let Ok(data) = public_services::store_app(app_id) {
                    (
                        data["name"].as_str().unwrap_or_default().to_owned(),
                        data["type"].as_str().unwrap_or_default().to_owned(),
                    )
                } else {
                    unresolved += 1;
                    continue;
                };
                if !app_type.is_empty()
                    && !matches!(
                        app_type.to_ascii_lowercase().as_str(),
                        "game" | "application" | "demo" | "mod"
                    )
                {
                    continue;
                }
                if title.trim().is_empty() {
                    unresolved += 1;
                    continue;
                }
                let art = format!("https://cdn.akamai.steamstatic.com/steam/apps/{id_str}");
                imported.push(json!({
                    "id": format!("steam:{id_str}"),
                    "appId": id_str,
                    "title": title,
                    "source": "Steam",
                    "origin": "steam-account",
                    "ownershipVerified": true,
                    "installed": false,
                    "catalogNote": "Owned app returned by your signed-in Steam account.",
                    "launch": format!("steam://rungameid/{id_str}"),
                    "installUrl": format!("steam://install/{id_str}"),
                    "cover": format!("{art}/library_600x900.jpg"),
                    "hero": format!("{art}/library_hero.jpg"),
                }));
            }
            let mut p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            let mut next = p.library.clone();
            if let Some(imports) = next["imports"].as_array_mut() {
                imports.retain(|r| r["origin"] != "steam-account");
                imports.extend(imported);
            }
            next["steamConnected"] = json!(true);
            next["steamUnresolved"] = json!(unresolved);
            next["preferences"]["steamConnected"] = json!(true);
            p.save_library(next)?;
            let _ = orbit_core::electron_migration::clear_reauth_field(
                &p.root,
                "steamAccount",
            );
            drop(p);
            let _ = backend.discovery.refresh(&backend.profile);
            let p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            runtime_snapshot(&backend, &p)
        }
        "steam:sync" => {
            let input = arg(0);
            if backend.smoke||p.library["settings"]["offlineMode"]==true{return Err("Turn off Offline mode to sync your Steam account.".into());}
            let root=p.root.clone();let remember=p.library["settings"]["rememberAccounts"]!=false;
            let account=p.library["steamId"].clone();
            drop(p);
            let result=steam_library::fetch(&input,&root,remember)?;
            let mut p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            if p.library["settings"]["offlineMode"]==true||p.library["steamId"]!=account{return Err("The Steam connection changed. Try syncing again.".into());}
            steam_library::apply(&mut p,result)?;
            let _ = orbit_core::electron_migration::clear_reauth_field(
                &p.root,
                "steamAccount",
            );
            drop(p);
            let _ = backend.discovery.refresh(&backend.profile);
            let p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            runtime_snapshot(&backend,&p)
        }
        "epic:sync" => {
            if backend.smoke {
                return Ok(Value::Null);
            }
            drop(p);
            let exe = match pick_executable_dialog("Choose your signed-in Legendary executable") {
                Some(e) => e,
                None => return Ok(Value::Null),
            };
            let exe_path = PathBuf::from(&exe);
            let fname = exe_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !fname.starts_with("legendary") || !fname.ends_with(".exe") || !exe_path.is_file() {
                return Err("Choose legendary.exe from the official Legendary release.".into());
            }
            let mut cmd = std::process::Command::new(&exe_path);
            cmd.args(["list", "--json"]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            let out = cmd
                .output()
                .map_err(|_| "Legendary could not fetch your Epic library. Run \"legendary auth\" to sign in, then try again.".to_string())?;
            if !out.status.success() || out.stdout.len() > 30 * 1024 * 1024 {
                return Err("Legendary could not fetch your Epic library. Run \"legendary auth\" to sign in, then try again.".into());
            }
            let entries: Value = serde_json::from_slice(&out.stdout)
                .map_err(|_| "Legendary did not return a JSON library. Update Legendary and try again.".to_string())?;
            let arr = entries
                .as_array()
                .ok_or("Unexpected Legendary library format.")?;
            let mut rows = Vec::new();
            for g in arr.iter().take(30_000) {
                if !g["metadata"]["mainGameItem"].is_null() {
                    continue;
                }
                let (Some(app_name), Some(title)) =
                    (g["app_name"].as_str(), g["app_title"].as_str())
                else {
                    continue;
                };
                if app_name.is_empty() || title.trim().is_empty() {
                    continue;
                }
                let ns = g["metadata"]["namespace"].as_str().unwrap_or("");
                let cid = g["metadata"]["id"].as_str().unwrap_or("");
                let parts: Vec<&str> = [ns, cid, app_name]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                let launch_id = parts.join(":");
                let encoded = launch_id.replace(':', "%3A");
                rows.push(json!({
                    "id": format!("epic:{app_name}"),
                    "appId": app_name,
                    "title": title.trim(),
                    "source": "Epic Games",
                    "origin": "legendary",
                    "installed": false,
                    "launch": format!("com.epicgames.launcher://apps/{encoded}?action=launch&silent=true"),
                    "installUrl": "com.epicgames.launcher://library",
                }));
            }
            let mut p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            let mut next = p.library.clone();
            if let Some(imports) = next["imports"].as_array_mut() {
                imports.retain(|r| r["origin"] != "legendary");
                imports.extend(rows);
            }
            p.save_library(next)?;
            drop(p);
            let _ = backend.discovery.refresh(&backend.profile);
            let p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            runtime_snapshot(&backend, &p)
        }
        "roblox:get" => Ok(orbit_core::roblox::saved_experiences(&p.library["roblox"])),
        "roblox:launch" => {
            let input = arg(0);
            let id = input["id"].as_str().ok_or("Choose a saved Roblox experience.")?;
            let target = orbit_core::roblox::launch_target(&p.library["roblox"], id, input["browser"] == true)
                .ok_or("That Roblox experience is unavailable.")?;
            drop(p);
            social::open_target(&target, backend.smoke)?;
            Ok(json!({"message":"Opening Roblox experience"}))
        }
        "game:action" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            let raw_mode = arg(1);
            let raw_mode = if raw_mode.is_null() {
                None
            } else {
                Some(
                    raw_mode
                        .as_str()
                        .filter(|mode| mode.len() <= 2048)
                        .ok_or("Invalid launch mode.")?,
                )
            };
            let controller = arg(2)["controller"] == true;
            let game = game_by_id(&p, id)?;
            if let Some(place_id) = game["robloxPlaceId"].as_str().filter(|id| !id.is_empty()) {
                let target = orbit_core::roblox::launch_target(&p.library["roblox"], place_id, false)
                    .ok_or("That Roblox experience is unavailable.")?;
                drop(p);
                social::open_target(&target, backend.smoke)?;
                return Ok(json!({"message":"Opening Roblox experience","controllerHandoff":false}));
            }
            let saved_choice = p.library["preferences"][id]["launchOptions"]["selected"]
                .as_str()
                .filter(|s| *s != "default")
                .and_then(|sel| {
                    p.library["preferences"][id]["launchOptions"]["items"]
                        .as_array()
                        .and_then(|items| items.iter().find(|it| it["id"].as_str() == Some(sel)))
                        .and_then(|it| it["profile"]["launchChoice"].as_str())
                })
                .or_else(|| p.library["preferences"][id]["profile"]["launchChoice"].as_str())
                .map(str::to_owned);
            let requested = raw_mode.or(saved_choice.as_deref());
            let steam_route = requested.and_then(|mode| {
                let (version_id, mode_id) = mode.rsplit_once(':')?;
                game["versions"].as_array()?.iter().find(|v| {
                    v["source"] == "Steam" && v["id"] == version_id
                }).map(|version| (version, mode_id))
            });
            let core_mode = if steam_route.is_some() { Some("steam") } else { raw_mode };
            let mut plan = plan_launch(&game, &p.library["preferences"][id], core_mode)?;
            let mut steam_app_env: Option<String> = None;
            if let Some((version, mode_id)) = steam_route
                && !matches!(plan, LaunchPlan::Executable { .. })
            {
                {
                    let app_id = version["appId"]
                        .as_str()
                        .and_then(|s| s.parse::<u32>().ok())
                        .or_else(|| version["appId"].as_u64().map(|n| n as u32));
                    if let Some(app_id) = app_id {
                        let title = game["title"].as_str().unwrap_or("Game");
                        let location = version["location"]
                            .as_str()
                            .map(|l| Path::new(l.strip_prefix(r"\\?\").unwrap_or(l)));
                        if let Some(steam_root) = &backend.discovery.steam {
                            let modes = steam_modes::get_steam_launch_modes(
                                steam_root, app_id, title, location,
                            );
                            let found_mode = modes.iter().find(|sm| sm.id == mode_id).ok_or("Saved Steam launch mode is unavailable. Choose another mode in Launch options.")?; {
                                let profile = orbit_core::launch::selected_profile(&p.library["preferences"][id])?;
                                let user_args: Vec<String> = profile["args"]
                                    .as_array()
                                    .map(|a| {
                                        a.iter()
                                            .filter_map(Value::as_str)
                                            .map(str::to_owned)
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                let mut combined_args = found_mode.args.clone();
                                combined_args.extend(user_args);
                                if let Some((exe_path, cwd)) = location.and_then(|loc| {
                                    steam_modes::resolve_mode_executable(found_mode, loc)
                                }) {
                                    steam_app_env = Some(app_id.to_string());
                                    plan = LaunchPlan::Executable {
                                        path: exe_path,
                                        args: combined_args,
                                        cwd: Some(cwd),
                                    };
                                } else if !combined_args.is_empty() {
                                    let args_joined = combined_args.join(" ");
                                    plan = LaunchPlan::StoreUri {
                                        uri: format!("steam://rungameid/{app_id}//{args_joined}/"),
                                        install: false,
                                        installed_location: location.map(PathBuf::from),
                                    };
                                }
                            }
                        }
                    }
                }
            }
            let minimize = p.library["settings"]["minimizeOnPlay"] == true && !controller;
            let install = matches!(&plan, LaunchPlan::StoreUri { install: true, .. });
            let title = game["title"].as_str().unwrap_or("game");
            let source = game["versions"][0]["source"]
                .as_str()
                .unwrap_or("its launcher");
            drop(p);
            let child = if let Some(ref app_env) = steam_app_env {
                launch_execution::execute_with_env(
                    &plan,
                    backend.smoke,
                    &[("SteamAppId", app_env.as_str()), ("SteamGameId", app_env.as_str())],
                )?
            } else {
                launch_execution::execute(&plan, backend.smoke)?
            };
            if controller&&!install&&!backend.smoke{*backend.handoff.lock().map_err(|_|"Controller handoff unavailable.")?=Some(runtime_services::Handoff::new(id.to_owned()));}
            if !backend.smoke && !install {
                // The native request has already succeeded. A failed history write is not a failed launch.
                if let Ok(mut p) = backend.profile.lock() {
                    if let Err(error) = p.record_launch(id, now_millis() as u64) {
                        eprintln!("Could not save last opened time: {error}");
                    }
                }
                if let Some(child) = child.filter(|_| game["kind"] == "game") {
                    if let LaunchPlan::Executable{path,..}=&plan{
                        backend.tracker.lock().map_err(|_|"Game tracking unavailable.")?.register_direct(id,title,child.id(),path);
                    }
                    backend
                        .sessions
                        .track(window.clone(), id.to_owned(), title.to_owned(), child,
                            game["sources"].as_array().is_some_and(|sources| sources.iter().any(|source| source == "Roblox"))
                                || matches!(&plan, LaunchPlan::Executable { path, .. }
                                    if path.to_str().is_some_and(game_tracking::is_roblox_player)));
                }
                if minimize {
                    let _ = window.minimize();
                }
            }
            let message = if install {
                format!("Opening {source} to install {title}")
            } else {
                format!("Opening {title} via {source}")
            };
            Ok(json!({"message":message,"controllerHandoff":controller&&!install&&!backend.smoke}))
        }
        "couch:fullscreen" => {
            drop(p);
            activate_couch_fullscreen(
                &window,
                &backend.couch_fullscreen,
                args.first(),
                backend.smoke,
            )
        }
        "couch:watch" => {
            let id = arg(0);
            if !id.is_null() {
                game_by_id(&p, id.as_str().ok_or("Choose a game.")?)?;
            }
            *backend.handoff.lock().map_err(|_|"Controller handoff unavailable.")?=id.as_str().map(|id|runtime_services::Handoff::new(id.into()));
            Ok(json!(true))
        }
        "couch:handoff-cancel" => {let id=arg(0);let mut watch=backend.handoff.lock().map_err(|_|"Controller handoff unavailable.")?;if watch.as_ref().is_some_and(|w|id.is_null()||id==w.id){*watch=None;}Ok(json!(true))},
        "couch:handoff-switch" => {
            let input=arg(0);let id=input.as_str().ok_or("Choose a running game.")?;drop(p);
            if backend.smoke{return Err("Game handoff is disabled in test runs.".into());}
            let mut watch=backend.handoff.lock().map_err(|_|"Controller handoff unavailable.")?;
            let watch=watch.as_mut().filter(|w|w.id==id).ok_or("This controller handoff is no longer active.")?;
            backend.tracker.lock().map_err(|_|"Game tracking unavailable.")?.window_action(id,false)?;watch.switched=true;
            let _=window.emit("orbit-couch-handoff",json!({"id":id,"phase":"playing"}));Ok(json!(true))
        },
        "game:details" => {
            let id = arg(0);
            let mut game = runtime_snapshot(&backend,&p)?["games"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .find(|g| g["id"] == id)
                .cloned()
                .ok_or("Game is not in the cached library.")?;
            populate_cached_achievements(&backend, &mut game);
            if game["kind"] == "game" {
                let mut stats = p.history.summary(id.as_str(), now_millis());
                stats["showStreaks"] = json!(p.library["settings"]["launchStreaks"] != false);
                game["sessionStats"] = stats;
            }
            Ok(game)
        }
        "history:get" => {
            let id = arg(0);
            if !id.is_null() && !id.is_string() {
                return Err("Choose a game.".into());
            }
            let game = id.as_str().filter(|id| !id.is_empty());
            if let Some(id) = game {
                if !p.history.has_game(id)
                    && !runtime_snapshot(&backend,&p)?["games"]
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or(&[])
                        .iter()
                        .any(|g| g["id"] == id)
                {
                    return Err("Game is not in the cached library or recorded history.".into());
                }
            }
            let mut result = p.history.snapshot(game, now_millis());
            let active=backend.tracker.lock().map_err(|_|"Game tracking unavailable.")?.active_history_ids();
            if let Some(rows) = result["sessions"].as_array_mut() {
                for row in rows {
                    row["running"]=json!(row["sourceIds"].as_array().is_some_and(|ids|ids.iter().any(|id|id.as_str().is_some_and(|id|active.contains(id)))));
                }
            }
            result["enabled"] = json!(p.library["settings"]["recordHistory"] != false);
            result["trackingAvailable"] = json!(true);
            result["canEdit"] = json!(true);
            result["undo"] = orbit_core::activity_corrections::undo_info(&p,now_millis());
            result["showStreaks"] = json!(p.library["settings"]["launchStreaks"] != false);
            Ok(result)
        }
        "game:hero" => {
            let id = arg(0);
            Ok(runtime_snapshot(&backend,&p)?["games"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .find(|g| g["id"] == id)
                .map(|g| g["hero"].clone())
                .unwrap_or(Value::Null))
        }
        "game:icon" => {
            let id = arg(0);
            let game = game_by_id(&p, id.as_str().ok_or("Choose a game.")?)?;
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            let root = p.root.clone();
            drop(p);
            Ok(backend
                .news
                .game_icon(&game, backend.discovery.steam.as_deref(), &root, offline)
                .map(Value::String)
                .unwrap_or(Value::Null))
        }
        "collections:get" => Ok(p.collection_names()),
        "collections:details" => Ok(p.collection_details()),
        "collections:save" => {
            let result = p.save_collection(&arg(0))?;
            let updated = runtime_snapshot(&backend,&p)?;
            drop(p);
            announce_library(&window, &updated);
            Ok(result)
        }
        "collections:edit" => {
            let mut result = p.edit_collection(&arg(0))?;
            let updated = runtime_snapshot(&backend,&p)?;
            drop(p);
            announce_library(&window, &updated);
            result["library"] = updated;
            Ok(result)
        }
        "collections:assign" => {
            let input = arg(0);
            let id = input["id"].as_str().ok_or("Choose a game.")?;
            game_by_id(&p, id)?;
            p.assign_collections(id, &input["names"])?;
            let updated = runtime_snapshot(&backend,&p)?;
            drop(p);
            announce_library(&window, &updated);
            Ok(updated)
        }
        "personal:get" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            game_by_id(&p, id)?;
            Ok(p.personal(id))
        }
        "personal:save" => {
            let input = arg(0);
            let id = input["id"].as_str().ok_or("Choose a game.")?;
            game_by_id(&p, id)?;
            let saved = p.save_personal(id, &input["value"])?;
            let updated = runtime_snapshot(&backend,&p)?;
            drop(p);
            announce_library(&window, &updated);
            Ok(saved)
        }
        "tags:save" => {
            let input = arg(0);
            let id = input["id"].as_str().ok_or("Choose a game.")?;
            game_by_id(&p, id)?;
            p.save_tags(id, &input["tags"])?;
            let updated = runtime_snapshot(&backend,&p)?;
            drop(p);
            announce_library(&window, &updated);
            Ok(updated)
        }
        "privacy:summary" => {
            let saved_friends = backend.discord_friends.snapshot(true)["saved"] == true
                || steam_friends::SteamFriends::has_saved(&p.root);
            Ok(p.privacy_summary(saved_friends))
        }
        "privacy:clear" => {
            let input = arg(0);
            if input["confirmed"] != true {
                return Err("Choose and confirm what to clear.".into());
            }
            let kind = input["kind"]
                .as_str()
                .ok_or("Choose and confirm what to clear.")?;
            if !["history", "notes", "hours", "accounts"].contains(&kind) {
                return Err("Choose and confirm what to clear.".into());
            }
            if kind == "accounts" && !backend.smoke {
                steam_library::forget(&p.root)?;
                let _ = steam_friends::SteamFriends::forget(&p.root);
                if let Ok(mut sf) = backend.steam_friends.lock() {
                    *sf = steam_friends::SteamFriends::default();
                }
                let _ = orbit_core::electron_migration::clear_reauth_field(&p.root, "steamFriends");
                let _ = orbit_core::electron_migration::clear_reauth_field(&p.root, "steamAccount");
                let _ = backend.discord_friends.forget();
                let _ = backend.discord_friends.disconnect();
            }
            p.clear_private(kind)?;
            if kind=="history"{backend.tracker.lock().map_err(|_|"Game tracking unavailable.")?.reset_history();}
            if kind=="hours"{backend.tracker.lock().map_err(|_|"Game tracking unavailable.")?.reset_playtime();}
            let updated = runtime_snapshot(&backend,&p)?;
            drop(p);
            announce_library(&window, &updated);
            Ok(updated)
        }
        "recaps:get" => {
            let id = arg(0);
            let id_str = id.as_str().filter(|s| !s.is_empty());
            if let Some(gid) = id_str {
                if !p.history.has_game(gid) {
                    game_by_id(&p, gid)?;
                }
            }
            let s = settings(&p)?;
            let enabled = s["recordHistory"] != false;
            let snap = p.history.snapshot(id_str, now_millis());
            let library_games = runtime_snapshot(&backend, &p)?["games"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let by_id: HashMap<&str, &Value> = library_games
                .iter()
                .filter_map(|g| Some((g["id"].as_str()?, g)))
                .collect();
            let sessions_slice = snap["sessions"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mut items = Vec::new();
            for sess in sessions_slice {
                if sess["running"] == true {
                    continue;
                }
                let sid = sess["id"].as_str().unwrap_or_default();
                let gid = sess["gameId"].as_str().unwrap_or_default();
                let ended_at = sess["endedAt"].as_f64().unwrap_or(0.0);
                let next_started = sessions_slice
                    .iter()
                    .filter(|r| r["gameId"] == gid && r["startedAt"].as_f64().unwrap_or(0.0) > ended_at)
                    .filter_map(|r| r["startedAt"].as_f64())
                    .fold(f64::INFINITY, f64::min);
                let game_ref = by_id.get(gid).copied();
                items.push(json!({
                    "id": sid,
                    "gameId": gid,
                    "title": sess["title"],
                    "startedAt": sess["startedAt"],
                    "endedAt": ended_at,
                    "seconds": sess["seconds"],
                    "achievements": backend.recaps.achievement_delta(sid, game_ref, ended_at),
                    "backup": backend.recaps.backup_status(gid, ended_at, next_started),
                    "available": game_ref.is_some(),
                }));
                if items.len() >= 20 {
                    break;
                }
            }
            Ok(json!({
                "enabled": enabled,
                "items": items
            }))
        }
        "announcements:get" => {
            let mut snap = p.announcements.snapshot(
                env!("CARGO_PKG_VERSION"),
                now_millis(),
                backend.smoke || p.library["settings"]["offlineMode"] == true,
            );
            let allowed = !backend.smoke
                && window.is_visible().unwrap_or(false)
                && window.is_focused().unwrap_or(false)
                && current_sessions(&backend).is_empty();
            snap["autoAllowed"] = json!(allowed);
            Ok(snap)
        }
        "announcements:read" => {
            let id = arg(0);
            let id_str = id.as_str().ok_or("Choose an announcement.")?;
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            p.mark_announcement_read(
                id_str,
                env!("CARGO_PKG_VERSION"),
                now_millis(),
                offline,
            )
        }
        "announcements:release" => {
            let id = arg(0);
            let id_str = id.as_str().ok_or("Choose an announcement.")?;
            let url = p.announcements.release_url(id_str, env!("CARGO_PKG_VERSION"), now_millis())?;
            drop(p);
            social::open_web(&json!(url), backend.smoke)?;
            Ok(json!(true))
        }
        "library:bulk" => {
            let input = arg(0);
            let games = runtime_snapshot(&backend,&p)?["games"].as_array().cloned().unwrap_or_default();
            let collections: Vec<String> = p.library["collections"]
                .as_array()
                .map(|arr| arr.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default();
            let mut prefs = p.library["preferences"].clone();
            let (count, token) = backend
                .bulk
                .lock()
                .map_err(|e| e.to_string())?
                .update(&input, &games, &collections, &mut prefs, now_millis())?;
            if count > 0 {
                p.save_preferences_direct(prefs)?;
            }
            let updated = runtime_snapshot(&backend,&p)?;
            drop(p);
            announce_library(&window, &updated);
            Ok(json!({
                "count": count,
                "token": token,
                "library": updated
            }))
        }
        "library:undo" => {
            let token = arg(0);
            let token_str = token.as_str().ok_or("Choose a bulk action to undo.")?;
            let games = runtime_snapshot(&backend,&p)?["games"].as_array().cloned().unwrap_or_default();
            let collections: Vec<String> = p.library["collections"]
                .as_array()
                .map(|arr| arr.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default();
            let mut prefs = p.library["preferences"].clone();
            let count = backend
                .bulk
                .lock()
                .map_err(|e| e.to_string())?
                .restore(token_str, &games, &collections, &mut prefs, now_millis())?;
            p.save_preferences_direct(prefs)?;
            let updated = runtime_snapshot(&backend,&p)?;
            drop(p);
            announce_library(&window, &updated);
            Ok(json!({
                "count": count,
                "library": updated
            }))
        }
        "smart:get" => Ok(p.library["smartCollections"]
            .as_array()
            .cloned()
            .map(Value::Array)
            .unwrap_or(json!([]))),
        "setup:get" => Ok(p.setup_state()),
        "setup:save" => p.save_setup(&arg(0)),
        "intro:get" | "intro:choose" | "intro:save" | "intro:discard" | "intro:remove" => {
            drop(p);
            let selected = if name == "intro:choose" {
                if backend.smoke {
                    return Ok(Value::Null);
                }
                pick_media_dialog("Choose startup video", "Startup video (*.mp4;*.webm)\0*.mp4;*.webm\0\0")
            } else {
                None
            };
            let mut media = backend.startup_media.lock().map_err(|_| "Startup video service unavailable.")?;
            match name.as_str() {
                "intro:get" => media.get(),
                "intro:choose" => selected.as_deref().map_or(Ok(Value::Null), |path| media.stage(Path::new(path))),
                "intro:save" => media.commit(&arg(0)),
                "intro:discard" => media.discard(&arg(0)),
                _ => media.remove(),
            }
        }
        "font:get" => Ok(p.library["customFont"].clone()),
        "sessions:get" => Ok(json!(current_sessions(&backend))),
        "display:current" => current_display(&window),
        "updates:status" => Ok(backend.update_state.lock().map_err(|_|"Update status unavailable.")?.clone()),
        "updates:notes" => {
            let current: Value =
                serde_json::from_str(include_str!("../../../../src/release-notes.json"))
                    .map_err(|e| e.to_string())?;
            let available=backend.update_state.lock().map_err(|_|"Update status unavailable.")?.clone();
            Ok(json!({"current":current,"available":available}))
        }
        "news:shelf" => {
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            let games = runtime_snapshot(&backend, &p)?["games"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            drop(p);
            Ok(backend.news.shelf(&games, &arg(0), offline))
        }
        "game:add" => {
            let input = arg(0);
            let title = input["title"].as_str().filter(|t| !t.trim().is_empty()).ok_or("Enter a game title.")?;
            drop(p);
            let exe = match pick_executable_dialog("Choose game executable") {
                Some(e) => e,
                None => return Ok(Value::Null),
            };
            if !exe.to_ascii_lowercase().ends_with(".exe") {
                return Err("Choose an .exe file.".into());
            }
            let exe_path = PathBuf::from(&exe);
            let location = exe_path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let source = input["source"].as_str().unwrap_or("Other");
            let kind = match input["kind"].as_str() {
                Some("tool") => "tool",
                _ => "game",
            };
            let id = format!("manual:{}", exe.to_ascii_lowercase());
            let record = json!({
                "id": id,
                "title": title.trim(),
                "source": source,
                "kind": kind,
                "executable": exe,
                "location": location,
                "installed": true,
                "origin": "manual"
            });
            let mut p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            p.add_manual_game(record)?;
            drop(p);
            backend.discovery.clear_cooldown();
            backend.discovery.refresh(&backend.profile)?;
            backend
                .library_revision
                .fetch_add(1, std::sync::atomic::Ordering::Release);
            let p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            let snapshot = runtime_snapshot(&backend,&p)?;
            drop(p);
            refresh_tray_async(&window.app_handle(), &backend);
            Ok(snapshot)
        }
        "game:locate" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            let game = game_by_id(&p, id)?;
            let title = game["title"].as_str().unwrap_or("game");
            drop(p);
            let exe = match pick_executable_dialog(&format!("Choose {title} executable")) {
                Some(e) => e,
                None => return Ok(Value::Null),
            };
            if !exe.to_ascii_lowercase().ends_with(".exe") {
                return Err("Choose an .exe file.".into());
            }
            let mut p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            let version = &p.library["preferences"][id]["profile"];
            let mut updated_profile = version.clone();
            if !updated_profile.is_object() {
                updated_profile = json!({});
            }
            updated_profile["executable"] = json!(exe);
            p.save_launch_profile(id, &updated_profile)?;
            drop(p);
            backend.discovery.clear_cooldown();
            backend.discovery.refresh(&backend.profile)?;
            backend
                .library_revision
                .fetch_add(1, std::sync::atomic::Ordering::Release);
            let p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            let snapshot = runtime_snapshot(&backend,&p)?;
            drop(p);
            refresh_tray_async(&window.app_handle(), &backend);
            Ok(snapshot)
        }
        "game:folder" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            let game = game_by_id(&p, id)?;
            let location = game["versions"]
                .as_array()
                .and_then(|v| v.iter().find(|ver| ver["installed"] == true && ver["location"].is_string()))
                .and_then(|ver| ver["location"].as_str())
                .ok_or("No available installation folder.")?;
            let path = PathBuf::from(location);
            if !path.exists() {
                return Err("Installation folder does not exist.".into());
            }
            drop(p);
            #[cfg(windows)]
            {
                std::process::Command::new("explorer.exe")
                    .arg(&path)
                    .spawn()
                    .map_err(|e| e.to_string())?;
            }
            Ok(Value::Null)
        }
        "library:remove" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            let current = runtime_snapshot(&backend, &p)?;
            let versions = current["games"].as_array().into_iter().flatten()
                .find(|game| game["id"] == id)
                .and_then(|game| game["versions"].as_array())
                .ok_or("Choose a library entry to remove.")?;
            p.remove_game(id, versions)?;
            backend
                .library_revision
                .fetch_add(1, std::sync::atomic::Ordering::Release);
            runtime_snapshot(&backend,&p)
        }
        "data:open" => {
            let folder = p.root.to_string_lossy().into_owned();
            drop(p);
            social::open_target(&folder, backend.smoke)?;
            Ok(json!(true))
        }
        "downloads:open" => {
            let source = arg(0);
            let source_str = source.as_str().unwrap_or_default();
            let url = match source_str {
                "Steam" => "steam://nav/downloads",
                "Epic Games" => "com.epicgames.launcher://library",
                _ => return Err("Open this game's launcher to see installation progress.".into()),
            };
            drop(p);
            social::open_target(url, backend.smoke)?;
            Ok(json!(true))
        }
        "help:open" => {
            let link_name = arg(0);
            let url = match link_name.as_str().unwrap_or_default() {
                "steamKey" => "https://steamcommunity.com/dev/apikey",
                "steamPrivacy" => "https://steamcommunity.com/my/edit/settings",
                "legendary" => "https://github.com/legendary-gl/legendary#quickstart",
                _ => return Err("Unknown help link.".into()),
            };
            drop(p);
            social::open_target(url, backend.smoke)?;
            Ok(json!(true))
        }
        "licenses:open" => {
            if backend.smoke {
                return Ok(json!(true));
            }
            drop(p);
            let exe = std::env::current_exe().map_err(|error| error.to_string())?;
            let license = exe.parent().ok_or("Could not find the Orbit installation.")?.join("LICENSE.txt");
            if !license.is_file() {
                return Err("The Orbit license file is missing from this installation.".into());
            }
            social::open_target(license.to_str().ok_or("The license path is unavailable.")?, false)?;
            Ok(json!(true))
        }
        "support:issue" => {
            drop(p);
            social::open_target("https://github.com/tkokero/Orbit/issues", backend.smoke)?;
            Ok(json!(true))
        }
        "steam:settings" => {
            drop(p);
            social::open_target("steam://open/settings", backend.smoke)?;
            Ok(json!(true))
        }
        "ui:copy-text" => {
            drop(p);
            let input = arg(0);
            let text = input.as_str().ok_or("Choose text to copy.")?;
            if !backend.smoke {
                copy_to_clipboard(&window, text)?;
            }
            Ok(json!(true))
        }
        "ui:copy-image" => {
            let input = arg(0);
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            let root = p.root.clone();
            drop(p);
            if backend.smoke {
                return Ok(json!(true));
            }
            let bytes = if let Some(data_url) = input["dataUrl"].as_str() {
                let b64 = data_url
                    .split_once("base64,")
                    .map(|(_, s)| s)
                    .ok_or("Unsupported image data.")?;
                use base64::Engine;
                base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .map_err(|_| "Could not decode image data.".to_string())?
            } else if let Some(url) = input["url"].as_str() {
                if let Some(rest) = url.strip_prefix("/__orbit_steam_art/")
                    && let Some((id, file)) = rest.split_once('/')
                    && let Some(steam_root) = backend.discovery.steam.as_deref()
                    && let Some(path) = steam_art_file(steam_root, id, file)
                {
                    std::fs::read(path).map_err(|_| "Could not read Steam artwork.".to_string())?
                } else if let Some(name) = url.strip_prefix("/__orbit_imported_art/") {
                    let art_dir = root.join("imported-artwork");
                    let canon_dir = art_dir.canonicalize().map_err(|_| "Artwork unavailable.")?;
                    let canon_file = art_dir.join(name).canonicalize().map_err(|_| "Artwork unavailable.")?;
                    if !canon_file.starts_with(&canon_dir) {
                        return Err("Artwork unavailable.".into());
                    }
                    std::fs::read(canon_file).map_err(|_| "Could not read artwork file.".to_string())?
                } else if let Some(b64) = url.split_once("base64,").map(|(_, s)| s) {
                    use base64::Engine;
                    base64::engine::general_purpose::STANDARD
                        .decode(b64)
                        .map_err(|_| "Could not decode image data.".to_string())?
                } else if url.starts_with("https://") {
                    if offline {
                        return Err("Turn off Offline mode to copy online images.".into());
                    }
                    public_services::request_url_bytes(url, 4 * 1024 * 1024)?
                } else {
                    return Err("Point at a loaded image to copy.".into());
                }
            } else {
                return Err("Point at a loaded image to copy.".into());
            };
            clipboard_image::copy_image_bytes_to_clipboard(&bytes)?;
            Ok(json!(true))
        }
        "ui:edit" => Err("Use the editor context menu action.".into()),
        "game:copy-title" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            let game = game_by_id(&p, id)?;
            let title = game["title"].as_str().unwrap_or_default().to_owned();
            drop(p);
            if !backend.smoke {
                copy_to_clipboard(&window, &title)?;
            }
            Ok(json!(true))
        }
        "game:shortcut" => {
            let input=arg(0);let id=input.as_str().ok_or("Choose a game.")?;let game=game_by_id(&p,id)?;
            let plan=plan_launch(&game,&p.library["preferences"][id],None)?;drop(p);
            let desktop=window.path().desktop_dir().map_err(|_|"The Windows Desktop folder is unavailable.")?;
            desktop_shortcuts::create(&desktop,game["title"].as_str().unwrap_or("Game"),&plan,backend.smoke)
        }
        "menu:items" | "menu:entry" | "menu:background" => {
            let input = arg(0);
            let game_id = if name == "menu:entry" {
                input.as_str()
            } else {
                input["id"].as_str()
            };
            if let Some(id) = game_id {
                let game = game_by_id(&p, id)?;
                let is_tool = game["kind"] == "tool";
                let is_installed = game["installed"] == true;
                let is_hidden = game["hidden"] == true;
                let collections = p.library["collections"].as_array().cloned().unwrap_or_default();
                let pref_collections = p.library["preferences"][id]["collections"].as_array().cloned().unwrap_or_default();
                let col_items: Vec<_> = collections.iter().filter_map(|c| c.as_str()).map(|col_name| {
                    json!({
                        "label": col_name,
                        "type": "checkbox",
                        "checked": pref_collections.iter().any(|pc| pc == col_name),
                        "command": { "action": "collection", "name": col_name }
                    })
                }).collect();
                let mut items = Vec::new();
                if !col_items.is_empty() {
                    items.push(json!({
                        "label": "Collections",
                        "submenu": col_items
                    }));
                }
                items.push(json!({ "id": "artwork", "label": "Customize artwork…" }));
                items.push(json!({ "type": "separator" }));
                items.push(json!({
                    "label": "Files & installation",
                    "submenu": [
                        { "id": "folder", "label": if is_installed { "Open game folder" } else { "Open launcher folder" }, "enabled": is_installed },
                        { "id": "locate", "label": "Locate executable…" },
                        { "id": "shortcut", "label": "Create desktop shortcut", "enabled": is_installed }
                    ]
                }));
                items.push(json!({
                    "label": "Artwork & organization",
                    "submenu": [
                        { "id": "artwork", "label": "Customize artwork…" },
                        { "id": "repair", "label": "Find replacement cover" },
                        { "id": "move", "label": if is_tool { "Move to Games" } else { "Move to Tools" } }
                    ]
                }));
                items.push(json!({ "type": "separator" }));
                items.push(json!({ "id": "copy-title", "label": "Copy title" }));
                items.push(json!({ "id": "hide", "label": if is_hidden { "Unhide game" } else { "Hide game" } }));
                items.push(json!({ "id": "remove", "label": "Remove from library…" }));
                Ok(json!(items))
            } else {
                Ok(json!([
                    { "id": "manage-collections", "label": "Manage collections…" },
                    { "id": "hidden-games", "label": "Show hidden games" },
                    { "type": "separator" },
                    { "id": "library-health", "label": "Check library…" },
                    { "id": "cleanup", "label": "Review library cleanup…" },
                    { "id": "export-table", "label": "Export library table…" }
                ]))
            }
        }
        "store:open" => {
            let id = arg(0);
            let id_str = id.as_str().map(|s| s.to_string()).or_else(|| id.as_u64().map(|n| n.to_string())).ok_or("Invalid Steam game.")?;
            if !id_str.chars().all(|c| c.is_ascii_digit()) {
                return Err("Invalid Steam game.".into());
            }
            let url = format!("https://store.steampowered.com/app/{id_str}/");
            drop(p);
            social::open_target(&url, backend.smoke)?;
            Ok(json!(true))
        }
        "store:icon" => {
            let id = arg(0);
            let id_str = id.as_str().ok_or("Choose a deal.")?;
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            drop(p);
            Ok(backend
                .news
                .store_icon(id_str, offline)
                .map(Value::String)
                .unwrap_or(Value::Null))
        }
        "store:deals" => {
            let input = arg(0);
            let country = input.as_str().unwrap_or("US");
            if backend.smoke || p.library["settings"]["offlineMode"] == true {
                return Err("Turn off Offline mode to refresh Steam deals.".into());
            }
            drop(p);
            let deals = public_services::deals(country)?;
            backend.news.record_deals(&deals);
            Ok(deals)
        }
        "system:check" => {
            let input=arg(0);
            let game=game_by_id(&p,input.as_str().ok_or("Choose a game.")?)?;
            let app=steam_app_id(&game)?;
            if backend.smoke || p.library["settings"]["offlineMode"]==true{return Err("Turn off Offline mode to load game requirements.".into());}
            drop(p);
            let data=public_services::store_app(app)?;
            let drives=fixed_drives(false);
            Ok(public_services::requirements(&data,system_info::snapshot(false,drives.as_deref())))
        }
        "fps:source" => {
            let id = arg(0);
            let game = game_by_id(&p, id.as_str().ok_or("Choose a game.")?)?;
            let title = game["title"].as_str().unwrap_or_default();
            let url = fps_estimates::reference_url(title)
                .ok_or("No publisher FPS reference for this game.")?;
            drop(p);
            social::open_web(&json!(url), backend.smoke)?;
            Ok(json!(true))
        }
        "fps:hardware" => {
            let id = arg(0);
            let game = game_by_id(&p, id.as_str().ok_or("Choose a game.")?)?;
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            drop(p);
            let drives = fixed_drives(backend.smoke);
            fps_estimates::hardware_estimate(&game, backend.smoke, offline, drives.as_deref())
        }
        "launch-options:get" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            let _game = game_by_id(&p, id)?;
            let saved = p.library["preferences"][id]["launchOptions"].clone();
            let selected = saved["selected"].as_str().unwrap_or("default");
            let items = saved["items"].as_array().cloned().unwrap_or_default();
            let base = p.library["preferences"][id]["profile"].clone();
            Ok(json!({
                "version": 1,
                "selected": selected,
                "items": items,
                "base": base
            }))
        }
        "launch-options:edit" => {
            let input = arg(0);
            let id = input["id"].as_str().ok_or("Choose a game.")?;
            let _game = game_by_id(&p, id)?;
            let val = input["value"].clone();
            let mut opts = p.library["preferences"][id]["launchOptions"].clone();
            if !opts.is_object() {
                opts = json!({ "version": 1, "selected": "default", "items": [] });
            }
            let name_str = val["name"].as_str().unwrap_or("Option").trim();
            let mut items = opts["items"].as_array().cloned().unwrap_or_default();
            let opt_id = val["id"].as_str().map(|s| s.to_string()).unwrap_or_else(|| format!("option-{}", now_millis() as u64));
            let new_item = json!({
                "id": opt_id,
                "name": name_str,
                "profile": val["profile"]
            });
            if let Some(pos) = items.iter().position(|i| i["id"] == opt_id) {
                items[pos] = new_item;
            } else {
                items.push(new_item);
            }
            opts["items"] = json!(items);
            let mut prefs = p.library["preferences"][id].clone();
            if !prefs.is_object() { prefs = json!({}); }
            prefs["launchOptions"] = opts.clone();
            if let Some(map) = prefs.as_object() {
                p.save_preferences(id, map)?;
            }
            Ok(opts)
        }
        "launch-options:select" => {
            let input = arg(0);
            let id = input["id"].as_str().ok_or("Choose a game.")?;
            let _game = game_by_id(&p, id)?;
            let opt_id = input["optionId"].as_str().unwrap_or("default");
            let mut opts = p.library["preferences"][id]["launchOptions"].clone();
            if !opts.is_object() { opts = json!({ "version": 1, "selected": "default", "items": [] }); }
            opts["selected"] = json!(opt_id);
            let mut prefs = p.library["preferences"][id].clone();
            if !prefs.is_object() { prefs = json!({}); }
            prefs["launchOptions"] = opts.clone();
            if let Some(map) = prefs.as_object() {
                p.save_preferences(id, map)?;
            }
            Ok(opts)
        }
        "launch-options:remove" => {
            let input = arg(0);
            let id = input["id"].as_str().ok_or("Choose a game.")?;
            let _game = game_by_id(&p, id)?;
            let opt_id = input["optionId"].as_str().ok_or("Choose an option.")?;
            let mut opts = p.library["preferences"][id]["launchOptions"].clone();
            if opts.is_object() {
                let mut items = opts["items"].as_array().cloned().unwrap_or_default();
                items.retain(|i| i["id"] != opt_id);
                opts["items"] = json!(items);
                if opts["selected"] == opt_id {
                    opts["selected"] = json!("default");
                }
                let mut prefs = p.library["preferences"][id].clone();
                if !prefs.is_object() { prefs = json!({}); }
                prefs["launchOptions"] = opts.clone();
                if let Some(map) = prefs.as_object() {
                    p.save_preferences(id, map)?;
                }
            }
            Ok(opts)
        }
        "launch:client" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            let game = game_by_id(&p, id)?;
            let source = game["versions"][0]["source"].as_str().unwrap_or("Steam");
            let url = match source {
                "Steam" => "steam://open/main",
                "Epic Games" => "com.epicgames.launcher://library",
                _ => "ms-settings:appsfeatures",
            };
            drop(p);
            social::open_target(url, backend.smoke)?;
            Ok(json!({"message": "Launcher opened."}))
        }
        "library:import" => {
            drop(p);
            let file = pick_media_dialog("Import a game library", "Game library JSON (*.json)\0*.json\0All files (*.*)\0*.*\0\0");
            match file {
                Some(path) => {
                    let bytes = std::fs::read(&path).map_err(|e| format!("Failed to read file: {e}"))?;
                    if bytes.len() > 20 * 1024 * 1024 {
                        return Err("Library file must be under 20 MB.".into());
                    }
                    let json: Value = serde_json::from_slice(&bytes).map_err(|e| format!("Invalid JSON: {e}"))?;
                    let mut p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
                    if let Some(games) = json.as_array().or_else(|| json["games"].as_array()) {
                        for g in games {
                            let _ = p.add_manual_game(g.clone());
                        }
                    }
                    drop(p);
                    backend.discovery.clear_cooldown();
                    backend.discovery.refresh(&backend.profile)?;
                    backend
                        .library_revision
                        .fetch_add(1, std::sync::atomic::Ordering::Release);
                    let p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
                    let snapshot = runtime_snapshot(&backend,&p)?;
                    drop(p);
                    refresh_tray_async(&window.app_handle(), &backend);
                    Ok(snapshot)
                }
                None => Ok(Value::Null),
            }
        }
        "library:health" => {
            let games = runtime_snapshot(&backend,&p)?["games"].as_array().cloned().unwrap_or_default();
            Ok(orbit_core::library_health::health(&games,&p.library["preferences"]))
        }
        "metadata:load" => {
            let input=arg(0);
            let id=input.as_str().ok_or("Choose a game.")?.to_owned();
            let game=game_by_id(&p,&id)?;
            let app=steam_app_id(&game)?;
            if backend.smoke || p.library["settings"]["offlineMode"]==true{return Err("Turn off Offline mode to load store information.".into());}
            drop(p);
            let metadata=public_services::metadata(&public_services::store_app(app)?);
            let mut p=backend.profile.lock().map_err(|_|"Profile unavailable.")?;
            if let Some(map) = json!({"metadata":metadata}).as_object() {
                p.save_preferences(&id, map)?;
            }
            runtime_snapshot(&backend,&p)
        }
        "news:get" | "news:open" => {
            let input = arg(0);
            let id = input["id"].as_str().ok_or("Choose a game.")?;
            let game = game_by_id(&p, id)?;
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            let Ok(app) = steam_app_id(&game) else {
                if name == "news:get" {
                    return Ok(json!({ "supported": false, "posts": [] }));
                }
                return Err("No supported announcement feed is linked to this game.".into());
            };
            let title = game["title"].as_str().unwrap_or("Game").to_owned();
            drop(p);
            if name == "news:get" {
                let (_, news) = backend.news.get_news(app, offline, input["refresh"] == true)?;
                return Ok(news);
            }
            let post_id = input["postId"]
                .as_str()
                .ok_or("This announcement is no longer available.")?;
            backend.news.open_post(app, post_id, &title, offline)
        }
        "news:image" => {
            let input = arg(0);
            let id = input["id"].as_str().ok_or("Choose a game.")?;
            let post_id = input["postId"].as_str().unwrap_or_default();
            let game = game_by_id(&p, id)?;
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            let Ok(app) = steam_app_id(&game) else {
                return Ok(Value::Null);
            };
            drop(p);
            Ok(backend
                .news
                .news_image(app, post_id, offline)
                .map(Value::String)
                .unwrap_or(Value::Null))
        }
        "news:article-image" => {
            let input = arg(0);
            let id = input["id"].as_str().ok_or("Choose a game.")?;
            let post_id = input["postId"].as_str().unwrap_or_default();
            let Some(index) = input["index"].as_u64().map(|n| n as usize) else {
                return Ok(Value::Null);
            };
            let game = game_by_id(&p, id)?;
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            let Ok(app) = steam_app_id(&game) else {
                return Ok(Value::Null);
            };
            drop(p);
            Ok(backend
                .news
                .article_image(app, post_id, index, offline)
                .map(Value::String)
                .unwrap_or(Value::Null))
        }
        "news:external" => {
            let input = arg(0);
            if let Some(url) = input["url"].as_str().or_else(|| input.as_str()) {
                drop(p);
                social::open_web(&json!(url), backend.smoke)?;
            } else if let (Some(id), Some(post_id)) = (input["id"].as_str(), input["postId"].as_str()) {
                let game = game_by_id(&p, id)?;
                let app = steam_app_id(&game)?;
                let post = backend
                    .news
                    .find_post(app, post_id)
                    .ok_or("Refresh game news first.")?;
                drop(p);
                social::open_web(&json!(post.url), backend.smoke)?;
            }
            Ok(json!(true))
        }
        "news:link" => {
            let input = arg(0);
            if let Some(url) = input["url"].as_str().or_else(|| input.as_str()) {
                drop(p);
                social::open_web(&json!(url), backend.smoke)?;
                return Ok(json!(true));
            }
            let id = input["id"].as_str().ok_or("Choose a game.")?;
            let post_id = input["postId"].as_str().unwrap_or_default();
            let index = input["index"]
                .as_u64()
                .ok_or("This article link is no longer available.")? as usize;
            let game = game_by_id(&p, id)?;
            let app = steam_app_id(&game)?;
            drop(p);
            let link = backend.news.article_link(app, post_id, index)?;
            social::open_web(&json!(link), backend.smoke)?;
            Ok(json!(true))
        }
        "installer:open" => {
            drop(p);
            *backend.installer.lock().map_err(|_|"Installer unavailable.")?=None;
            if backend.smoke {return Ok(Value::Null);}
            let Some(path)=pick_media_dialog("Choose game installer","Installers (*.exe;*.msi)\0*.exe;*.msi\0\0") else{return Ok(Value::Null)};
            let path=PathBuf::from(path);
            if !path.is_file() || !path.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("exe")||s.eq_ignore_ascii_case("msi")){
                return Err("Choose an existing EXE or MSI installer.".into());
            }
            let token=path.to_string_lossy().to_string();
            let result=json!({"token":token,"name":path.file_name().unwrap_or_default().to_string_lossy(),"location":path.parent().map(|parent|parent.to_string_lossy()).unwrap_or_default()});
            *backend.installer.lock().map_err(|_|"Installer unavailable.")?=Some(path);
            Ok(result)
        }
        "installer:run" => {
            let input=arg(0);
            if input["confirmed"]!=true {return Err("Confirm the installer before running it.".into());}
            let mut staged=backend.installer.lock().map_err(|_|"Installer unavailable.")?;
            let path=staged.as_ref().filter(|path|input["token"].as_str()==path.to_str()).ok_or("Choose the installer again.")?;
            let path=path.to_str().ok_or("The installer path is unavailable.")?;
            drop(p);
            social::open_target(path,backend.smoke)?;
            *staged=None;
            Ok(json!({"message":"Installer opened in Windows."}))
        }
        "installer:store" => {
            let source = arg(0);
            let source_str = source.as_str().unwrap_or("Steam");
            let url = match source_str {
                "Steam" => "steam://open/main",
                "Epic Games" => "com.epicgames.launcher://library",
                _ => "ms-settings:appsfeatures",
            };
            drop(p);
            social::open_target(url, backend.smoke)?;
            Ok(json!(true))
        }
        "uninstall:choices" => {
            let id = arg(0);
            let id_str = id.as_str().ok_or("Choose a game.")?;
            let game = game_by_id(&p, id_str)?;
            drop(p);
            backend.installations.uninstall_choices(&game)
        }
        "uninstall:run" => {
            let input = arg(0);
            let token = input["token"]
                .as_str()
                .ok_or("This uninstall request expired. Open Uninstall again.")?;
            let choice = input["choice"]
                .as_str()
                .ok_or("Choose an installed copy to uninstall.")?;
            let (game_id, location) = backend.installations.peek_game_id_and_location(token, choice)?;
            let games = runtime_snapshot(&backend, &p)?["games"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            drop(p);
            let sessions = current_sessions(&backend);
            if sessions.iter().any(|s| s["id"] == game_id) {
                return Err("Close the game before uninstalling it.".into());
            }
            if !location.is_empty() {
                let loc_low = location.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
                let running_ids: HashSet<&str> = sessions.iter().filter_map(|s| s["id"].as_str()).collect();
                let shared_running = games.iter().any(|g| {
                    g["id"].as_str().is_some_and(|gid| running_ids.contains(gid))
                        && g["versions"].as_array().into_iter().flatten().any(|v| {
                            v["installed"] == true
                                && v["location"]
                                    .as_str()
                                    .is_some_and(|l| l.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase() == loc_low)
                        })
                });
                if shared_running {
                    return Err("Close the game before uninstalling it.".into());
                }
            }
            backend
                .installations
                .run_uninstall(token, choice, input["confirmed"] == true, backend.smoke)
        }
        "downloads:start" => {
            let offline = p.library["settings"]["offlineMode"] == true;
            drop(p);
            let url = arg(0);
            let url_str = url.as_str().ok_or("Enter an HTTPS installer URL.")?;
            backend
                .installations
                .start_download(url_str, offline, backend.smoke, window.clone())
        }
        "downloads:cancel" => {
            drop(p);
            let id = arg(0);
            let id_str = id.as_str().ok_or("Choose a download to cancel.")?;
            backend.installations.cancel(id_str)
        }
        "downloads:retry" => {
            let offline = p.library["settings"]["offlineMode"] == true;
            drop(p);
            let id = arg(0);
            let id_str = id.as_str().ok_or("Choose a download to retry.")?;
            backend
                .installations
                .retry(id_str, offline, backend.smoke, window.clone())
        }
        "downloads:reveal" => {
            drop(p);
            let id = arg(0);
            let id_str = id.as_str().ok_or("Choose a download location to open.")?;
            let path = backend.installations.location_path(id_str)?;
            if !backend.smoke {
                if path.is_file() {
                    let argument = format!("/select,\"{}\"", path.display());
                    std::process::Command::new("explorer.exe")
                        .arg(argument)
                        .spawn()
                        .map_err(|error| format!("Windows could not open that location: {error}"))?;
                } else if let Some(s) = path.to_str() {
                    social::open_target(s, backend.smoke)?;
                }
            }
            Ok(json!(true))
        }
        "downloads:installer" => {
            drop(p);
            let id = arg(0);
            let id_str = id.as_str().ok_or("Choose a downloaded installer.")?;
            let path = backend.installations.downloaded_file(id_str)?;
            let token = path.to_string_lossy().to_string();
            let result = json!({
                "token": token,
                "name": path.file_name().and_then(|s| s.to_str()).unwrap_or("installer.exe"),
                "location": path.parent().and_then(|s| s.to_str()).unwrap_or_default(),
            });
            *backend.installer.lock().map_err(|_| "Installer unavailable.")? = Some(path);
            Ok(result)
        }
        "storage:clean" => {
            let games=runtime_snapshot(&backend,&p)?["games"].as_array().cloned().unwrap_or_default();
            orbit_core::cache_storage::clean_unused(&p,&games)
        }
        "artwork:get" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            game_by_id(&p, id)?;
            custom_artwork::command("artwork:get",&json!(id),&mut p)
        }
        "artwork:set" | "artwork:reset" => {
            let input=arg(0);
            let id=input["id"].as_str().ok_or("Choose a game.")?;
            game_by_id(&p,id)?;
            let art=custom_artwork::command(&name,&input,&mut p)?;
            let library = runtime_snapshot(&backend,&p)?;
            drop(p);
            backend
                .library_revision
                .fetch_add(1, std::sync::atomic::Ordering::Release);
            refresh_tray_async(&window.app_handle(), &backend);
            Ok(json!({"art":art,"library":library}))
        }
        "theme:image" => {
            drop(p);
            let chosen = pick_media_dialog("Choose theme background", "Images (*.png;*.jpg;*.jpeg;*.webp)\0*.png;*.jpg;*.jpeg;*.webp\0All files (*.*)\0*.*\0\0");
            match chosen {
                Some(path) => {
                    let bytes = std::fs::read(&path).map_err(|e| format!("Failed to read image: {e}"))?;
                    if bytes.len() > 15 * 1024 * 1024 {
                        return Err("Choose an image under 15 MB.".into());
                    }
                    let b64 = base64_encode(&bytes);
                    Ok(json!({
                        "data": format!("data:image/png;base64,{b64}"),
                        "size": bytes.len()
                    }))
                }
                None => Ok(Value::Null),
            }
        }
        "theme:import" => {
            drop(p);
            let chosen = pick_media_dialog("Import Orbit theme", "Orbit theme JSON (*.json)\0*.json\0All files (*.*)\0*.*\0\0");
            match chosen {
                Some(path) => {
                    let bytes = std::fs::read(&path).map_err(|e| format!("Failed to read theme: {e}"))?;
                    if bytes.len() > 2 * 1024 * 1024 {
                        return Err("Theme files must be under 2 MB.".into());
                    }
                    let theme: Value = serde_json::from_slice(&bytes).map_err(|e| format!("Invalid theme JSON: {e}"))?;
                    Ok(theme)
                }
                None => Ok(Value::Null),
            }
        }
        "theme:export" => {
            drop(p);
            library_exports::export_theme(&window, &arg(0), backend.smoke)
        }
        "font:choose" => {
            drop(p);
            if backend.smoke { return Ok(Value::Null); }
            let chosen = pick_media_dialog("Choose interface font", "Fonts (*.ttf;*.otf;*.woff;*.woff2)\0*.ttf;*.otf;*.woff;*.woff2\0\0");
            match chosen {
                None => Ok(Value::Null),
                Some(path) => {
                    use base64::Engine;
                    let file = std::fs::File::open(&path).map_err(|error| error.to_string())?;
                    if file.metadata().map_err(|error| error.to_string())?.len() > 2 * 1024 * 1024 {
                        return Err("Choose a font smaller than 2 MB.".into());
                    }
                    use std::io::Read;
                    let mut bytes = Vec::new();
                    file.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
                    if bytes.len() > 2 * 1024 * 1024 { return Err("Choose a font smaller than 2 MB.".into()); }
                    let signature = bytes.get(..4).ok_or("Choose a supported font.")?;
                    if ![b"OTTO".as_slice(), b"wOFF", b"wOF2", &[0,1,0,0]].contains(&signature) {
                        return Err("Choose a TTF, OTF, WOFF, or WOFF2 font.".into());
                    }
                    let name = Path::new(&path).file_stem().and_then(|name| name.to_str()).unwrap_or("Custom font");
                    Ok(json!({"name":name,"data":base64::engine::general_purpose::STANDARD.encode(bytes)}))
                }
            }
        }
        "font:save" => {
            use base64::Engine;
            let input = arg(0);
            if !input.is_null() {
                let data = input["data"].as_str().filter(|data| data.len() <= 2_800_000).ok_or("Choose a supported font.")?;
                let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "Invalid font data.")?;
                let signature = bytes.get(..4).ok_or("Invalid font data.")?;
                if bytes.len() > 2 * 1024 * 1024 || ![b"OTTO".as_slice(),b"wOFF",b"wOF2",&[0,1,0,0]].contains(&signature)
                    || !input["name"].as_str().is_some_and(|name| !name.is_empty() && name.len() <= 300) {
                    return Err("Choose a supported font.".into());
                }
            }
            let font = if input.is_null() { Value::Null } else { json!({"name":input["name"],"data":input["data"]}) };
            let mut next = p.library.clone();
            next["customFont"] = font.clone();
            p.save_library(next)?;
            Ok(font)
        }
        "discord:get" => Ok(backend.presence.snapshot(&p.library["discord"])),
        "discord:save" => {
            let mut incoming=p.library["discord"].as_object().cloned().unwrap_or_default();
            let input=arg(0);
            let changes=input.as_object().ok_or("Choose Discord presence settings.")?;
            incoming.extend(changes.clone());
            let config=discord_presence::config(&Value::Object(incoming));
            let mut next=p.library.clone();next["discord"]=config.clone();
            p.save_library(next)?;
            backend.presence.wake();
            Ok(backend.presence.snapshot(&config))
        }
        "discord:context" => {
            let guest=arg(0)["guest"]==true;
            let mut tracker=backend.tracker.lock().map_err(|_|"Game tracking unavailable.")?;
            if guest&&!backend.guest.load(std::sync::atomic::Ordering::Acquire){tracker.flush(&mut p,now_millis())?;}
            tracker.set_guest(guest);drop(tracker);
            backend.guest.store(guest,std::sync::atomic::Ordering::Release);
            backend.presence.set_context(&arg(0));
            Ok(json!(true))
        }
        "discord:portal" => {
            drop(p);
            social::open_target("https://discord.com/developers/applications", backend.smoke)?;
            Ok(json!(true))
        }
        "roblox:save" | "roblox:remove" | "roblox:mode" => {
            let result = p.change_roblox(&name, &arg(0))?;
            let updated = runtime_snapshot(&backend,&p)?;
            drop(p);
            announce_library(&window, &updated);
            Ok(result)
        }
        "roblox:icon" => {
            let raw = arg(0);
            let key = raw.as_str().unwrap_or_default();
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            let place_id = p.library["roblox"]["games"]
                .as_array()
                .and_then(|arr| arr.iter().find(|g| g["id"] == key || g["placeId"] == key))
                .and_then(|g| g["placeId"].as_str().or_else(|| g["id"].as_str()))
                .or_else(|| key.strip_prefix("roblox:experience:"))
                .or_else(|| (!key.is_empty()).then_some(key))
                .map(str::to_owned);
            drop(p);
            Ok(place_id
                .and_then(|pid| backend.news.roblox_icon(&pid, offline))
                .map(Value::String)
                .unwrap_or(Value::Null))
        }
        "saves:list" | "saves:folder" | "saves:backup" | "saves:preview" | "saves:restore" | "saves:schedule" => {
            let input=arg(0);
            let id=input.as_str().or_else(||input["id"].as_str()).ok_or("Choose a game.")?.to_string();
            game_by_id(&p,&id)?;
            if p.library["settings"]["guestMode"]==true{return Err("Save backups are unavailable in Guest mode.".into());}
            if name!="saves:list"&&backend.sessions.snapshot().iter().any(|row|row["id"]==id){return Err("Close the game before changing its saves.".into());}
            drop(p);
            if name=="saves:folder" {
                if backend.smoke{return Ok(Value::Null);}
                let Some(path)=folders::choose(&window,"Choose this game's save folder")? else{return Ok(Value::Null);};
                return backend.saves.lock().map_err(|_|"Save backups unavailable.")?.set_folder(&id,&path);
            }
            let mut saves=backend.saves.lock().map_err(|_|"Save backups unavailable.")?;
            match name.as_str(){
                "saves:list"=>saves.list(&id),
                "saves:backup"=>saves.create(&id),
                "saves:preview"=>saves.preview(&id,input["key"].as_str().ok_or("Choose a backup." )?),
                "saves:schedule"=>saves.set_schedule(&id,&input["value"],true),
                _=>{
                    if input["closed"]!=true{return Err("Confirm the game is closed before restoring.".into());}
                    saves.restore(&id,input["token"].as_str().ok_or("Preview this backup first.")?,input["overwriteNewer"]==true)
                }
            }
        }
        "backup:export" => {
            let backup=orbit_core::profile_backup::ProfileBackup::capture(&p,&arg(0))?;
            drop(p);
            if backend.smoke {return Ok(Value::Null);}
            let Some(path)=library_exports::choose_profile_backup(&window,true)? else{return Ok(Value::Null)};
            backup.write(&path)?;
            Ok(json!(true))
        }
        "backup:preview" => {
            *backend.backup_preview.lock().map_err(|_|"Backup preview unavailable.")?=None;
            drop(p);
            if backend.smoke {return Ok(Value::Null);}
            let Some(path)=library_exports::choose_profile_backup(&window,false)? else{return Ok(Value::Null)};
            let backup=orbit_core::profile_backup::ProfileBackup::read(&path)?;
            let summary=backup.summary();
            *backend.backup_preview.lock().map_err(|_|"Backup preview unavailable.")?=Some(backup);
            Ok(summary)
        }
        "backup:restore" => {
            if !current_sessions(&backend).is_empty()||backend.tracker.lock().map_err(|_|"Game tracking unavailable.")?.has_manual_timer(None) {return Err("Close running games and stop timers before restoring a backup.".into());}
            let mut staged=backend.backup_preview.lock().map_err(|_|"Backup preview unavailable.")?;
            let backup=staged.as_ref().ok_or("Preview the backup before restoring it.")?;
            let ui=backup.restore(&mut p,&arg(0))?;
            *staged=None;
            Ok(json!({"ui":ui,"library":runtime_snapshot(&backend,&p)?}))
        }
        "cleanup:preview" => {
            let games=runtime_snapshot(&backend,&p)?["games"].as_array().cloned().unwrap_or_default();
            let result=orbit_core::library_health::cleanup_preview(&games,&p.library["preferences"]);
            *backend.cleanup_preview.lock().map_err(|_|"Library review unavailable.")?=Some(result.clone());
            Ok(result)
        }
        "cleanup:apply" => {
            let games=runtime_snapshot(&backend,&p)?["games"].as_array().cloned().unwrap_or_default();
            let mut staged=backend.cleanup_preview.lock().map_err(|_|"Library review unavailable.")?;
            let preview=staged.as_ref().ok_or("Review library cleanup before hiding entries.")?;
            orbit_core::library_health::apply_cleanup(&mut p,&games,preview,&arg(0))?;
            *staged=None;
            let result=runtime_snapshot(&backend,&p)?;drop(p);announce_library(&window,&result);Ok(result)
        }
        "profile:choose" => {
            drop(p);
            if backend.smoke {
                return Ok(Value::Null);
            }
            Ok(json!(pick_executable_dialog("Choose preferred executable")))
        }
        "profile:folder" => {
            let folder = p.root.to_string_lossy().into_owned();
            drop(p);
            social::open_target(&folder, backend.smoke)?;
            Ok(json!(true))
        }
        "sessions:diagnose" => {
            let id = arg(0);
            let id = id.as_str().ok_or("Choose a game.")?;
            let game = game_by_id(&p, id)?;
            drop(p);
            let processes=if backend.smoke{vec![]}else{game_tracking::processes()?};
            let p = backend.profile.lock().map_err(|_| "Profile service unavailable.")?;
            Ok(game_tracking::report(&game,&p,&processes,now_millis()))
        }
        "sessions:focus" | "sessions:close" => {
            let input=arg(0);
            let id=input.as_str().or_else(||input["id"].as_str()).ok_or("Choose a running game.")?;
            drop(p);
            if backend.smoke { return Err("Game window actions are disabled in test runs.".into()); }
            let tracker=backend.tracker.lock().map_err(|_|"Game tracking unavailable.")?;
            if name=="sessions:close"&&arg(1)==true{tracker.force_close(id)?;}else{tracker.window_action(id,name=="sessions:close")?;}
            Ok(json!(true))
        }
        "history:review" | "history:apply" | "history:undo" => {
            let active=backend.tracker.lock().map_err(|_|"Game tracking unavailable.")?.active_history_ids();
            let mut changes=backend.corrections.lock().map_err(|_|"Activity changes unavailable.")?;
            let input=arg(0);
            if changes.touches_active(&p,&name,&input,&active.into_iter().collect(),now_millis()){return Err("Wait until this session finishes before changing it.".into());}
            let result=match name.as_str(){
                "history:review"=>changes.review(&p,input,now_millis())?,
                "history:apply"=>changes.apply(&mut p,input.as_str().ok_or("Review this change again.")?,now_millis())?,
                _=>changes.undo(&mut p,input.as_str().ok_or("Choose a change to undo.")?,now_millis())?,
            };
            if name!="history:review" {let library=runtime_snapshot(&backend,&p)?;drop(p);announce_library(&window,&library);}
            Ok(result)
        }
        "vr:status" => {
            let games = runtime_snapshot(&backend, &p)?["games"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            drop(p);
            let tool = games.iter().find(|g| {
                g["kind"] == "tool"
                    && g["installed"] == true
                    && g["versions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|v| v["source"] == "Steam" && v["appId"] == "250820")
            });
            let available = tool.is_some();
            let running = if !backend.smoke {
                game_tracking::processes()
                    .unwrap_or_default()
                    .into_iter()
                    .any(|proc_info| {
                        proc_info.path.as_deref().is_some_and(|path| {
                            Path::new(path)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.eq_ignore_ascii_case("vrserver.exe"))
                        })
                    })
            } else {
                false
            };
            Ok(json!({
                "available": available,
                "installed": available,
                "running": running,
                "toolId": tool.and_then(|t| t["id"].as_str()),
                "title": "SteamVR",
            }))
        }
        "vr:open" => {
            let games = runtime_snapshot(&backend, &p)?["games"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let tool = games.iter().find(|g| {
                g["kind"] == "tool"
                    && g["installed"] == true
                    && g["versions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|v| v["source"] == "Steam" && v["appId"] == "250820")
            });
            let Some(tool_val) = tool else {
                return Err("Install SteamVR through Steam, then refresh Orbit.".into());
            };
            let tool_id = tool_val["id"].as_str().unwrap_or_default().to_owned();
            let tool_prefs = p.library["preferences"][&tool_id].clone();
            drop(p);
            let running = !backend.smoke
                && game_tracking::processes()
                    .unwrap_or_default()
                    .into_iter()
                    .any(|proc_info| {
                        proc_info.path.as_deref().is_some_and(|path| {
                            Path::new(path)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.eq_ignore_ascii_case("vrserver.exe"))
                        })
                    });
            if running {
                return Ok(json!({ "message": "SteamVR is already running." }));
            }
            let plan = plan_launch(tool_val, &tool_prefs, None)?;
            launch_execution::execute(&plan, backend.smoke)?;
            Ok(json!({ "message": "Opening SteamVR..." }))
        }
        "vr-dashboard:status" => Ok(backend.vr.snapshot()),
        "vr-dashboard:open" => {
            let vr_smoke = std::env::args_os().any(|a| a == "--vr-dashboard-smoke");
            if backend.smoke && !vr_smoke {
                return Err("Native VR checks are opt-in.".into());
            }
            let guest_mode = p.library["settings"]["guestMode"] == true
                || backend.guest.load(std::sync::atomic::Ordering::Acquire);
            drop(p);
            if !backend.smoke {
                if guest_mode {
                    return Err("Leave Guest mode before opening Orbit VR.".into());
                }
                let steamvr_running = game_tracking::processes()
                    .unwrap_or_default()
                    .into_iter()
                    .any(|proc_info| {
                        proc_info.path.as_deref().is_some_and(|path| {
                            Path::new(path)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.eq_ignore_ascii_case("vrserver.exe"))
                        })
                    });
                if !steamvr_running {
                    return Err("Start SteamVR first, then open Orbit in VR.".into());
                }
            }
            backend.vr.open(&window.app_handle(), &backend, vr_smoke)
        }
        "vr-dashboard:stop" => {
            drop(p);
            backend.vr.stop(&window.app_handle(), &backend)
        }
        "vr-dashboard:mode" => {
            let mode = arg(0);
            let mode = mode.as_str().ok_or("Choose a panel position.")?;
            drop(p);
            backend.vr.set_mode(&backend, mode)
        }
        "gpu-settings:installed" | "gpu-settings:game" | "gpu-settings:preview" | "gpu-settings:apply" | "gpu-settings:open" | "gpu-settings:cancel" => {
            if name == "gpu-settings:cancel" {
                drop(p);
                backend.gpu_settings.cancel_read();
                return Ok(json!(true));
            }
            if name == "gpu-settings:installed" {
                drop(p);
                return Ok(backend.gpu_settings.installed());
            }
            if name == "gpu-settings:open" {
                drop(p);
                let provider = arg(0);
                return backend
                    .gpu_settings
                    .open(provider.as_str().unwrap_or_default());
            }
            let input = arg(0);
            let id = input
                .as_str()
                .or_else(|| input["id"].as_str())
                .ok_or("Choose a game.")?
                .to_owned();
            let game = game_by_id(&p, &id)?;
            if name == "gpu-settings:game" {
                let preferred = p.library["preferences"][&id]["gpuPreset"].clone();
                let refresh = input["refresh"] == true;
                drop(p);
                let mut res = backend.gpu_settings.game(&game, refresh)?;
                res["preferredPreset"] = preferred;
                return Ok(res);
            }
            if p.library["settings"]["guestMode"] == true
                || backend.guest.load(std::sync::atomic::Ordering::Acquire)
            {
                return Err("Graphics changes are unavailable in Guest mode.".into());
            }
            backend.optimization.assert_no_backup(&id)?;
            if name == "gpu-settings:preview" {
                let preset = input["preset"]
                    .as_str()
                    .ok_or("Choose an available NVIDIA preset.")?
                    .to_owned();
                drop(p);
                let preview = backend.gpu_settings.preview(&game, &preset)?;
                if let Ok(mut p) = backend.profile.lock()
                    && p.library["preferences"][&id]["gpuPreset"] != preset
                {
                    let _ = p.save_gpu_preset(&id, &preset);
                }
                return Ok(preview);
            }
            let token = input["token"]
                .as_str()
                .ok_or("This NVIDIA review expired. Review the preset again.")?
                .to_owned();
            drop(p);
            backend.gpu_settings.apply(&game, &token, &|| {
                if backend.smoke || current_sessions(&backend).iter().any(|s| s["id"] == id) {
                    Err("Close the game before applying NVIDIA presets.".into())
                } else {
                    Ok(())
                }
            })
        }
        "optimization:search" | "optimization:cancel" | "optimization:game"
        | "optimization:folder" | "optimization:choose" | "optimization:preview"
        | "optimization:apply" | "optimization:restore" | "optimization:name" => {
            if name=="optimization:cancel"{backend.optimization.cancel();return Ok(json!(true));}
            if name=="optimization:search"{let games=runtime_snapshot(&backend,&p)?["games"].clone();drop(p);return backend.optimization.search(&games);}
            let input=arg(0);let id=input.as_str().or_else(||input["id"].as_str()).ok_or("Choose a game.")?;
            let game=game_by_id(&p,id)?;
            if p.library["settings"]["guestMode"]==true||backend.guest.load(std::sync::atomic::Ordering::Acquire){return Err("Graphics changes are unavailable in Guest mode.".into());}
            if matches!(name.as_str(),"optimization:apply"|"optimization:restore")&&(backend.smoke||current_sessions(&backend).iter().any(|s|s["id"]==id)){return Err("Close the game before applying or restoring graphics settings.".into());}
            drop(p);
            match name.as_str(){
                "optimization:game"=>backend.optimization.game(&game),
                "optimization:preview"=>backend.optimization.preview(&game,&input),
                "optimization:apply"=>backend.optimization.apply(&game,&input),
                "optimization:restore"=>backend.optimization.restore(&game),
                "optimization:name"=>backend.optimization.rename(&game,&input),
                "optimization:folder"=>{let path=backend.optimization.folder(&game,input["fileToken"].as_str().ok_or("Choose a config.")?)?;social::open_target(path.to_str().ok_or("The settings folder is unavailable.")?,backend.smoke)?;Ok(json!(true))},
                _=>{if backend.smoke{return Ok(Value::Null);}let Some(file)=pick_media_dialog("Choose this game's graphics settings","Settings (*.ini)\0*.ini\0\0")else{return Ok(Value::Null);};backend.optimization.register(&game,Path::new(&file))}
            }
        }
        "updates:check" => {
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            let auto_download = p.library["settings"]["autoUpdates"] != false;
            drop(p);
            let result = rust_updates::check(offline);
            *backend.update_state.lock().map_err(|_| "Update status unavailable.")? =
                result.clone();
            if !offline
                && !backend.smoke
                && auto_download
                && result["phase"] == "available"
                && result["manual"] == false
            {
                let bg = Arc::clone(&backend);
                let win = window.clone();
                std::thread::spawn(move || {
                    let mut st = match bg.update_state.lock() {
                        Ok(g) => g.clone(),
                        Err(_) => return,
                    };
                    if rust_updates::download_and_stage(&bg.profile_root, &mut st, |next| {
                        if let Ok(mut g) = bg.update_state.lock() {
                            *g = next.clone();
                        }
                        let _ = win.emit("orbit-updates-status", next.clone());
                    })
                    .is_ok()
                    {
                        if let Ok(mut g) = bg.update_state.lock() {
                            *g = st.clone();
                        }
                        let _ = win.emit("orbit-updates-status", st);
                    }
                });
            }
            Ok(result)
        }
        "updates:installer" => {
            let status = backend
                .update_state
                .lock()
                .map_err(|_| "Update status unavailable.")?
                .clone();
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            drop(p);
            let page = rust_updates::installer_destination(&status, offline)?;
            social::open_web(&json!(page), backend.smoke)?;
            Ok(json!(true))
        }
        "updates:postpone" => {
            let minutes = arg(0).as_u64().unwrap_or(60);
            drop(p);
            let mut guard = backend
                .update_state
                .lock()
                .map_err(|_| "Update status unavailable.")?;
            let next = rust_updates::postpone(&mut guard, minutes, now_millis() as u64)?;
            let _ = window.emit("orbit-updates-status", next.clone());
            Ok(next)
        }
        "updates:install" => {
            drop(p);
            let busy = capture_runtime::status(&backend, &window)
                .is_ok_and(|status| capture_runtime::protects_active_work(&status));
            if busy {
                return Err("Finish the current recording before installing an Orbit update.".into());
            }
            let status = backend
                .update_state
                .lock()
                .map_err(|_| "Update status unavailable.")?
                .clone();
            if status["downloaded"] == true && !backend.smoke {
                let mut restarting = status.clone();
                restarting["phase"] = json!("restarting");
                restarting["message"] = json!("Saving and restarting Orbit…");
                if let Ok(mut g) = backend.update_state.lock() {
                    *g = restarting.clone();
                }
                let _ = window.emit("orbit-updates-status", restarting.clone());
                let automatic = arg(0)["automatic"] == true;
                let background = automatic && !current_sessions(&backend).is_empty();
                if let Err(err) = rust_updates::launch_staged_installer(
                    &backend.profile_root,
                    &status,
                    background,
                ) {
                    if let Ok(mut g) = backend.update_state.lock() {
                        g["phase"] = json!("error");
                        g["message"] = json!(err.clone());
                    }
                    return Err(err);
                }
                let app = window.app_handle().clone();
                stop_services(&backend);
                app.exit(0);
                return Ok(restarting);
            }
            let page = rust_updates::release_page(&status)
                .map(str::to_owned)
                .ok_or("Check for an Orbit update before installing.")?;
            social::open_web(&json!(page), backend.smoke)?;
            Ok(status)
        }
        "app:renderer-busy" => {
            let busy = arg(0).as_bool().ok_or("Expected a renderer busy flag.")?;
            backend.renderer_busy.store(busy, std::sync::atomic::Ordering::Release);
            Ok(Value::Null)
        }
        "app:restart" => {
            drop(p);
            let busy = capture_runtime::status(&backend, &window)
                .is_ok_and(|status| capture_runtime::protects_active_work(&status));
            if busy {
                return Err("Finish the current recording before restarting Orbit.".into());
            }
            let app = window.app_handle().clone();
            if !backend.smoke {
                spawn_restart_process()?;
                stop_services(&backend);
                app.exit(0);
            }
            Ok(json!(true))
        }
        "clips:inspect" | "clips:inspect-close" | "clips:export-begin" | "clips:export-write"
        | "clips:export-finish" | "clips:draft-read" | "clips:draft-write" => {
            if p.library["settings"]["guestMode"]==true{return Err("Clips are unavailable in Guest mode.".into());}
            let default=window.path().video_dir().map_err(|e|e.to_string())?.join("Orbit Clips");
            let folder=orbit_core::clips::folder(&p,&default,backend.smoke);drop(p);
            backend.clip_editor.command(&name,&args,&folder,&window,backend.smoke)
        }
        "clips:storage" | "clips:sources" | "clips:source-preview" | "clips:folder" => {
            if p.library["settings"]["guestMode"]==true{return Err("Clips are unavailable in Guest mode.".into());}
            let default=window.path().video_dir().map_err(|e|e.to_string())?.join("Orbit Clips");
            let folder=orbit_core::clips::folder(&p,&default,backend.smoke);
            match name.as_str(){
                "clips:storage"=>{drop(p);clip_capture::storage(&folder)},
                "clips:source-preview"=>{let input=arg(0);drop(p);capture_preview::preview(input.as_str().ok_or("Choose a capture source.")?,backend.smoke).map(Value::String)},
                "clips:sources"=>{drop(p);clip_capture::sources(&window,backend.smoke)},
                _=>{drop(p);let status=capture_runtime::status(&backend,&window)?;if status["armed"]==true||["recording","starting","stopping"].contains(&status["phase"].as_str().unwrap_or("")){return Err("Stop clipping before changing the recordings folder.".into());}if backend.smoke{return Ok(Value::Null);}
                    let Some(folder)=folders::choose(&window,"Choose recordings folder")? else{return Ok(Value::Null);};
                    let mut p=backend.profile.lock().map_err(|_|"Profile service unavailable.")?;
                    clip_capture::set_folder(&mut p,&folder)
                }
            }
        }
        "clips:configure" | "clips:audio-sources" | "clips:arm" | "clips:start" | "clips:stop" | "clips:save" => {drop(p);capture_runtime::command(&backend,&window,&name,&args)},
        "wishlist:check" => {
            let input = arg(0);
            let country = input["country"].as_str().unwrap_or("US");
            if backend.smoke||p.library["settings"]["offlineMode"]==true{return Err("Turn off Offline mode to check wishlist prices.".into());}
            let saved=p.wishlist_snapshot(country,now_millis())?;drop(p);
            let refresh=radar_live::check_wishlist(&saved,&input)?;
            let mut p=backend.profile.lock().map_err(|_|"Profile service unavailable.")?;
            if p.library["settings"]["offlineMode"]==true{return Err("Wishlist check paused in Offline mode.".into());}
            let mut next=p.library.clone();if radar_live::merge_prices(&mut next,&refresh)?{p.save_library(next)?;}
            let mut result=p.wishlist_snapshot(&refresh.country,now_millis())?;result["errors"]=json!(refresh.errors);Ok(result)
        }
        "smart:save" => p.save_smart_collection(&arg(0)),
        "game:achievement-image" => {
            let id = arg(0);
            let ach_id = arg(1);
            let mut game = game_by_id(&p, id.as_str().ok_or("Choose a game.")?)?;
            populate_cached_achievements(&backend, &mut game);
            let offline = backend.smoke || p.library["settings"]["offlineMode"] == true;
            drop(p);
            Ok(ach_id
                .as_str()
                .and_then(|aid| backend.news.achievement_image(&game, aid, offline))
                .map(Value::String)
                .unwrap_or(Value::Null))
        }
        "window:control" => {
            drop(p);
            match arg(0).as_str() {
                Some("minimize") => window.minimize(),
                Some("maximize") => {
                    if window.is_maximized().unwrap_or(false) {
                        window.unmaximize()
                    } else {
                        window.maximize()
                    }
                }
                Some("close") => window.close(),
                Some("drag") => window.start_dragging(),
                _ => return Err("Unknown preview window action.".into()),
            }
            .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        _ => Err(format!(
            "{} is not connected in this Rust preview yet.",
            name.split(':').next().unwrap_or("This feature")
        )),
    }
}
#[tauri::command]
fn clip_export_read(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Arc<Backend>>,
    id: String,
    start: u64,
    end: u64,
) -> Result<tauri::ipc::Response, String> {
    trusted(&window)?;
    if state
        .profile
        .lock()
        .map_err(|_| "Profile service unavailable.")?
        .library["settings"]["guestMode"]
        == true
    {
        return Err("Clips are unavailable in Guest mode.".into());
    }
    state
        .clip_editor
        .read(&id, start, end)
        .map(tauri::ipc::Response::new)
}
struct ActiveWindowCommand<'a>(&'a std::sync::atomic::AtomicUsize);

impl ActiveWindowCommand<'_> {
    fn start(commands: &std::sync::atomic::AtomicUsize) -> ActiveWindowCommand<'_> {
        commands.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        ActiveWindowCommand(commands)
    }
}

impl Drop for ActiveWindowCommand<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

#[tauri::command]
async fn orbit_command(
    name: String,
    args: Vec<Value>,
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Arc<Backend>>,
) -> Result<Value, String> {
    let backend = Arc::clone(&state);
    tauri::async_runtime::spawn_blocking(move || {
        let _command = ActiveWindowCommand::start(&backend.active_window_commands);
        execute_command(name, args, window, Arc::clone(&backend))
    })
    .await
    .map_err(|_| "Profile service stopped.".to_string())?
}
#[tauri::command]
fn smoke_report(
    mut report: Value,
    window: tauri::WebviewWindow,
    state: tauri::State<Arc<Backend>>,
) -> Result<(), String> {
    trusted(&window)?;
    if !state.smoke {
        return Err("Fixture reports are disabled.".into());
    }
    if !report.is_object() {
        return Err("Expected a fixture report object.".into());
    }
    let visible = window.is_visible().map_err(|e| e.to_string())?;
    report["windowVisible"] = json!(visible);
    if visible {
        report["passed"] = json!(false);
    }
    let path = std::env::args()
        .collect::<Vec<_>>()
        .windows(2)
        .find(|w| w[0] == "--report")
        .map(|w| PathBuf::from(&w[1]))
        .ok_or("No fixture report path.")?;
    std::fs::write(
        path,
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
#[tauri::command]
async fn steam_art(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Arc<Backend>>,
    id: String,
    file: String,
) -> Result<tauri::ipc::Response, String> {
    trusted(&window)?;
    let backend = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let unavailable = || "Steam artwork is unavailable.".to_string();
        let path = backend
            .discovery
            .steam_cache_canonical
            .as_deref()
            .and_then(|cache| steam_art_file_in_cache(cache, &id, &file))
            .or_else(|| {
                backend
                    .discovery
                    .steam
                    .as_deref()
                    .and_then(|root| steam_art_file(root, &id, &file))
            })
            .ok_or_else(unavailable)?;
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(|_| unavailable())?
            .take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| unavailable())?;
        let valid_img = bytes.starts_with(&[0xff, 0xd8, 0xff])
            || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"));
        if !valid_img || bytes.len() > 4 * 1024 * 1024 {
            return Err(unavailable());
        }
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await
    .map_err(|_| "Artwork service unavailable.".to_string())?
}
#[tauri::command]
async fn imported_art(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Arc<Backend>>,
    file: String,
) -> Result<tauri::ipc::Response, String> {
    trusted(&window)?;
    let profile = state
        .inner()
        .profile_root
        .canonicalize()
        .unwrap_or_else(|_| state.inner().profile_root.clone());
    tauri::async_runtime::spawn_blocking(move || read_imported_art_bytes(&profile, &file))
        .await
        .map_err(|_| "Artwork service unavailable.".to_string())?
        .map(tauri::ipc::Response::new)
}

fn read_imported_art_bytes(profile: &Path, file: &str) -> Result<Vec<u8>, String> {
    let canonical_profile = profile.canonicalize().unwrap_or_else(|_| profile.to_path_buf());
    let invalid = || "Imported artwork is unavailable.".to_string();
    let (hash, extension) = file.split_once('.').ok_or_else(invalid)?;
    if hash.len() != 64
        || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        || !matches!(extension, "jpg" | "webp" | "png")
    {
        return Err(invalid());
    }
    if let Ok(bytes) = custom_artwork::asset(&canonical_profile, file) {
        return Ok(bytes);
    }
    let cache = canonical_profile
        .join("imported-artwork")
        .canonicalize()
        .map_err(|_| invalid())?;
    let path = cache.join(file).canonicalize().map_err(|_| invalid())?;
    if !cache.starts_with(&canonical_profile)
        || path.parent() != Some(cache.as_path())
        || !path.is_file()
    {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| invalid())?
        .take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    let recognized = match extension {
        "jpg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        _ => false,
    };
    if !recognized || bytes.len() > 4 * 1024 * 1024 {
        return Err(invalid());
    }
    Ok(bytes)
}

#[cfg(test)]
mod art_tests {
    use super::*;

    #[test]
    fn read_imported_art_accepts_non_canonical_profile_root() {
        let dir = std::env::temp_dir().join(format!("orbit-art-test-{}", std::process::id()));
        let art_dir = dir.join("imported-artwork");
        std::fs::create_dir_all(&art_dir).unwrap();
        let file = format!("{}.webp", "a".repeat(64));
        let mut payload = b"RIFF\x00\x00\x00\x00WEBP".to_vec();
        payload.extend_from_slice(b"VP8 ");
        std::fs::write(art_dir.join(&file), &payload).unwrap();
        let bytes = read_imported_art_bytes(&dir, &file).unwrap();
        assert_eq!(bytes, payload);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn steam_art_finds_hashed_library_capsule_and_prefers_portrait() {
        let dir = std::env::temp_dir().join(format!("orbit-steam-art-test-{}", std::process::id()));
        let hashed = dir.join("appcache/librarycache/3712080/2f6605abc");
        std::fs::create_dir_all(&hashed).unwrap();
        // Minimal WebP VP8L 300x450 portrait inside hashed folder
        let mut portrait = b"RIFF\x18\x00\x00\x00WEBPVP8L\x0d\x00\x00\x00".to_vec();
        let packed: u32 = (300 - 1) | ((450 - 1) << 14);
        portrait.push(0x2f);
        portrait.extend_from_slice(&packed.to_le_bytes());
        portrait.resize(32, 0);
        let target = hashed.join("library_capsule.jpg");
        std::fs::write(&target, &portrait).unwrap();
        assert_eq!(image_dims_from_bytes(&portrait), Some((300, 450)));
        assert!(!image_is_landscape(&target));
        let found = steam_art_file(&dir, "3712080", "library_600x900.jpg").unwrap();
        assert!(found.ends_with("library_capsule.jpg"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn handoff_electron_steam_friends(
    steam_id: &str,
    encrypted_b64: &str,
    dest: &Path,
) -> Result<bool, String> {
    use base64::Engine;
    if steam_id.len() != 17 || !steam_id.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(false);
    }
    let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(encrypted_b64.trim()) else {
        return Ok(false);
    };
    // Chromium/Electron safeStorage prefixes ("v10", "v11", "v20") are AES-GCM encrypted under Chromium Local State.
    if raw.starts_with(b"v10") || raw.starts_with(b"v11") || raw.starts_with(b"v20") {
        return Ok(false);
    }
    let Ok(mut plain) = dpapi::transform(&raw, false) else {
        return Ok(false);
    };
    let valid_key = std::str::from_utf8(&plain)
        .ok()
        .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_owned);
    let res = if let Some(key) = valid_key {
        let vault = dpapi::encode_steam_pair(steam_id, &key)?;
        dpapi::save_vault(dest, steam_friends::FRIENDS_SECRET_FILE, &vault)?;
        Ok(true)
    } else {
        Ok(false)
    };
    plain.fill(0);
    res
}

fn check_import(profile: &Profile, report: &Path) -> Result<(), String> {
    let library = snapshot(profile)?;
    let games = library["games"].as_array().unwrap();
    let history = profile.history.snapshot(None, now_millis());
    let radar = orbit_core::radar::Radar::open(profile).snapshot();
    let counts = json!({
        "games":games.len(),
        "gamesWithPlaytime":games.iter().filter(|game|game["playtimeKnown"]==true).count(),
        "gamesWithImportedArtwork":games.iter().filter(|game|["cover","hero"].into_iter().any(|key|game[key].as_str().is_some_and(|url|url.starts_with("/__orbit_imported_art/")))).count(),
        "activityRows":history["sessions"].as_array().map_or(0,Vec::len),
        "recentReleases":radar["games"].as_array().map_or(0,Vec::len),
        "wishlistEntries":profile.library["wishlist"].as_array().map_or(0,Vec::len),
        "interfacePreferences":profile.ui_values().as_object().map_or(0,|values|values.len()),
    });
    std::fs::write(
        report,
        serde_json::to_vec_pretty(&counts).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())
}
fn connect_steam_web(
    app: &tauri::AppHandle,
    profile_root: &Path,
    remember: bool,
) -> Result<Vec<u32>, String> {
    use std::sync::{Condvar, Mutex};
    let state: Arc<(Mutex<Option<Result<Vec<u32>, String>>>, Condvar)> =
        Arc::new((Mutex::new(None), Condvar::new()));
    let state_nav = Arc::clone(&state);
    let state_close = Arc::clone(&state);
    let data_dir = if remember {
        profile_root.join("steam-account-webview2")
    } else {
        profile_root.join("steam-account-ephemeral")
    };
    if !remember {
        let _ = std::fs::remove_dir_all(&data_dir);
    }
    let app_for_win = app.clone();
    let dir_clone = data_dir.clone();
    let built: Arc<Mutex<Option<Result<(), String>>>> = Arc::new(Mutex::new(None));
    let built_cb = Arc::clone(&built);
    let built_wait = Arc::clone(&built);
    let _ = app.run_on_main_thread(move || {
        if let Some(existing) = app_for_win.get_webview_window("steam-connect") {
            let _ = existing.close();
        }
        let url: tauri::Url = "https://store.steampowered.com/login/?redir=account%2F"
            .parse()
            .unwrap();
        let checking = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let builder = tauri::WebviewWindowBuilder::new(
            &app_for_win,
            "steam-connect",
            tauri::WebviewUrl::External(url),
        )
        .title("Connect Steam to Orbit")
        .inner_size(1040.0, 800.0)
        .data_directory(dir_clone)
        .on_navigation(|nav_url| {
            nav_url.scheme() == "https"
                && nav_url.host_str().is_some_and(|h| {
                    h == "steamcommunity.com"
                        || h.ends_with(".steamcommunity.com")
                        || h == "steampowered.com"
                        || h.ends_with(".steampowered.com")
                })
        })
        .on_page_load(move |win, payload| {
            if !matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                return;
            }
            if checking.swap(true, std::sync::atomic::Ordering::AcqRel) {
                return;
            }
            let st = Arc::clone(&state_nav);
            let chk = Arc::clone(&checking);
            std::thread::spawn(move || {
                let mut found_apps: Option<Vec<u32>> = None;
                let store_url: tauri::Url = "https://store.steampowered.com".parse().unwrap();
                if let Ok(cookies) = win.cookies_for_url(store_url) {
                    let has_login = cookies.iter().any(|c| c.name() == "steamLoginSecure");
                    if has_login {
                        let header = cookies
                            .iter()
                            .map(|c| format!("{}={}", c.name(), c.value()))
                            .collect::<Vec<_>>()
                            .join("; ");
                        if let Ok(data) = public_services::request_with_cookie(
                            "store.steampowered.com",
                            &format!(
                                "/dynamicstore/userdata/?l=english&t={}",
                                now_millis() as u64
                            ),
                            &header,
                            8 * 1024 * 1024,
                        ) && let Some(arr) = data["rgOwnedApps"].as_array()
                            && !arr.is_empty()
                        {
                            let ids: Vec<u32> = arr
                                .iter()
                                .filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()))
                                .filter(|&n| n > 0 && n != 228980)
                                .collect();
                            if !ids.is_empty() {
                                found_apps = Some(ids);
                            }
                        }
                    }
                }
                if let Some(ids) = found_apps {
                    if let Ok(mut guard) = st.0.lock()
                        && guard.is_none()
                    {
                        *guard = Some(Ok(ids));
                        st.1.notify_all();
                    }
                    let _ = win.close();
                } else {
                    chk.store(false, std::sync::atomic::Ordering::Release);
                }
            });
        });
        let res = builder.build();
        match res {
            Ok(w) => {
                let rgba = app_for_win.state::<Arc<Backend>>().startup_window_icon_rgba.clone();
                let _ = w.set_icon(tauri::image::Image::new(rgba.as_ref(), 128, 128).to_owned());
                let st = Arc::clone(&state_close);
                w.on_window_event(move |event| {
                    if matches!(event, tauri::WindowEvent::Destroyed)
                        && let Ok(mut guard) = st.0.lock()
                        && guard.is_none()
                    {
                        *guard = Some(Err(
                            "Steam sign-in was closed before the library could be imported.".into(),
                        ));
                        st.1.notify_all();
                    }
                });
                if let Ok(mut g) = built_cb.lock() {
                    *g = Some(Ok(()));
                }
            }
            Err(e) => {
                if let Ok(mut g) = built_cb.lock() {
                    *g = Some(Err(format!("Steam sign-in could not be opened: {e}")));
                }
                if let Ok(mut guard) = state_close.0.lock()
                    && guard.is_none()
                {
                    *guard = Some(Err("Steam sign-in could not be opened.".into()));
                    state_close.1.notify_all();
                }
            }
        }
    });

    // Wait briefly for window build check then wait for user completion (up to 5 minutes).
    for _ in 0..50 {
        if let Ok(g) = built_wait.lock()
            && let Some(res) = g.as_ref()
        {
            match res {
                Ok(()) => break,
                Err(e) => return Err(e.clone()),
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut guard = state
        .0
        .lock()
        .map_err(|_| "Steam sign-in interrupted.".to_string())?;
    while guard.is_none() {
        let (next_guard, timeout) = state
            .1
            .wait_timeout(guard, Duration::from_secs(300))
            .map_err(|_| "Steam sign-in interrupted.".to_string())?;
        guard = next_guard;
        if timeout.timed_out() && guard.is_none() {
            return Err("Steam sign-in timed out.".into());
        }
    }
    let outcome = guard.take().unwrap();
    if !remember {
        let _ = std::fs::remove_dir_all(&data_dir);
    }
    outcome
}

fn spawn_restart_process() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(exe);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--profile"
            && let Some(p) = args.get(i + 1)
        {
            cmd.arg("--profile").arg(p);
            i += 2;
            continue;
        }
        i += 1;
    }
    cmd.arg("--restart-orbit");
    cmd.spawn().map_err(|e| e.to_string())?;
    Ok(())
}

fn ensure_window_system_menu(window: &tauri::WebviewWindow) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GWL_STYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WS_MAXIMIZEBOX,
            WS_MINIMIZEBOX, WS_SYSMENU,
        };
        if let Ok(raw) = window.hwnd() {
            let hwnd = raw.0 as HWND;
            unsafe {
                let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
                let desired = style | (WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX) as isize;
                if style != desired {
                    SetWindowLongPtrW(hwnd, GWL_STYLE, desired);
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
    }
}

pub(crate) fn refresh_tray_async(app: &tauri::AppHandle, backend: &Arc<Backend>) {
    if backend.smoke
        || backend
            .stopped
            .load(std::sync::atomic::Ordering::Acquire)
        || backend
            .tray_refreshing
            .swap(true, std::sync::atomic::Ordering::AcqRel)
    {
        return;
    }
    let app = app.clone();
    let backend = Arc::clone(backend);
    let _ = std::thread::Builder::new()
        .name("orbit-tray-refresh".into())
        .spawn(move || {
            struct Guard<'a>(&'a std::sync::atomic::AtomicBool);
            impl Drop for Guard<'_> {
                fn drop(&mut self) {
                    self.0.store(false, std::sync::atomic::Ordering::Release);
                }
            }
            let _guard = Guard(&backend.tray_refreshing);
            let clip_status = capture_runtime::status_snapshot(&backend, &app);
            let tip = tray_popup::tray_tooltip(&clip_status);
            if let Ok(guard) = backend.tray.lock()
                && let Some(tray) = guard.as_ref()
            {
                let _ = tray.set_tooltip(Some(tip));
                #[cfg(not(windows))]
                if let Ok(fresh) = build_tray_menu(&app, &backend) {
                    let _ = tray.set_menu(Some(fresh));
                }
            }
            tray_popup::update(&app, &backend);
        });
}

#[cfg_attr(windows, allow(dead_code))]
fn build_tray_menu(
    app: &tauri::AppHandle,
    backend: &Backend,
) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{MenuBuilder, MenuItem, PredefinedMenuItem};
    let mut builder = MenuBuilder::new(app);
    let mut recent_items: Vec<(String, String)> = Vec::new();
    if let Ok(p) = backend.profile.lock()
        && let Ok(snap) = snapshot_with_discovery(&p, None)
        && let Some(games) = snap["games"].as_array()
    {
        let mut played: Vec<&Value> = games
            .iter()
            .filter(|g| {
                g["hidden"] != true
                    && g["kind"] != "tool"
                    && g["lastPlayed"].as_f64().is_some_and(|n| n > 0.0)
                    && (g["installed"] == true
                        || g["launcherAvailable"] == true
                        || !g["robloxPlaceId"].is_null())
            })
            .collect();
        played.sort_by(|a, b| {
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
        for g in played.into_iter().take(5) {
            if let (Some(id), Some(title)) = (g["id"].as_str(), g["title"].as_str()) {
                recent_items.push((id.to_owned(), title.to_owned()));
            }
        }
    }
    for (id, title) in &recent_items {
        let escaped = tray_popup::escape_win32_mnemonic(title);
        let item = MenuItem::with_id(app, format!("tray:game:{id}"), &escaped, true, None::<&str>)?;
        builder = builder.item(&item);
    }
    if !recent_items.is_empty() {
        builder = builder.item(&PredefinedMenuItem::separator(app)?);
    }
    let open = MenuItem::with_id(app, "tray:open", "Open Orbit", true, None::<&str>)?;
    let lib = MenuItem::with_id(app, "tray:page:library", "Library", true, None::<&str>)?;
    let dls = MenuItem::with_id(app, "tray:page:downloads", "Downloads", true, None::<&str>)?;
    let friends = MenuItem::with_id(app, "tray:page:friends", "Friends", true, None::<&str>)?;
    let cfg = MenuItem::with_id(app, "tray:page:settings", "Settings", true, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let restart = MenuItem::with_id(app, "tray:restart", "Restart Orbit", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "tray:quit", "Quit Orbit", true, None::<&str>)?;
    builder
        .item(&open)
        .item(&lib)
        .item(&dls)
        .item(&friends)
        .item(&cfg)
        .item(&sep2)
        .item(&restart)
        .item(&quit)
        .build()
}

fn restart_from_tray(app: &tauri::AppHandle, backend: &Backend) -> bool {
    if capture_runtime::protects_active_work(&capture_runtime::status_snapshot(backend, app))
        || spawn_restart_process().is_err()
    {
        return false;
    }
    stop_services(backend);
    true
}

fn tray_window_work_active(app: &tauri::AppHandle, backend: &Backend) -> bool {
    backend.renderer_busy.load(std::sync::atomic::Ordering::Acquire)
        || backend.active_window_commands.load(std::sync::atomic::Ordering::Acquire) != 0
        || backend
            .handoff
            .try_lock()
            .map_or(true, |watch| watch.as_ref().is_some_and(runtime_services::Handoff::protects_renderer))
        || !app.state::<startup_presentation::StartupPresentation>().is_released()
}

fn schedule_tray_unload(app: tauri::AppHandle, backend: Arc<Backend>) {
    use std::sync::{atomic::Ordering, mpsc};

    let unload_gen = backend.tray_unload_gen.fetch_add(1, Ordering::AcqRel) + 1;
    std::thread::spawn(move || {
        let cancelled = move |backend: &Backend| {
            backend.stopped.load(Ordering::Acquire)
                || backend.tray_unload_gen.load(Ordering::Acquire) != unload_gen
        };
        std::thread::sleep(Duration::from_millis(1850));
        if cancelled(&backend) {
            return;
        }
        if let Some(window) = app.get_webview_window("main")
            && !window.is_visible().unwrap_or(true)
        {
            let _ = window.eval("window.__orbitSaveResume?.();");
        }
        let mut delay = Duration::from_millis(150);
        loop {
            std::thread::sleep(delay);
            delay = Duration::from_millis(500);
            if cancelled(&backend) {
                return;
            }
            let Some(window) = app.get_webview_window("main") else {
                return;
            };
            if window.is_visible().unwrap_or(true) {
                return;
            }
            if tray_window_work_active(&app, &backend)
                || backend.installations.snapshot().iter().any(|job| job["phase"] == "Download")
                || capture_runtime::protects_active_work(&capture_runtime::status_snapshot(&backend, &app))
            {
                continue;
            }

            let (done, result) = mpsc::channel();
            let window_main = window.clone();
            let app_main = app.clone();
            let backend_main = Arc::clone(&backend);
            if window.run_on_main_thread(move || {
                let finished = cancelled(&backend_main)
                    || window_main.is_visible().unwrap_or(true)
                    || (!tray_window_work_active(&app_main, &backend_main)
                        && window_main.destroy().is_ok());
                let _ = done.send(finished);
            }).is_err()
                || result.recv_timeout(Duration::from_secs(2)).unwrap_or(true)
            {
                return;
            }
        }
    });
}

fn ensure_and_open_main_window(app: &tauri::AppHandle, command: Option<Value>) {
    let backend = app.state::<Arc<Backend>>();
    backend
        .tray_unload_gen
        .fetch_add(1, std::sync::atomic::Ordering::Release);
    if let Some(window) = app.get_webview_window("main") {
        startup_presentation::open(&window);
        if let Some(cmd) = command {
            let script = format!("window.orbitTrayActions?.run({cmd}).catch(()=>{{}});");
            let _ = window.eval(&script);
        }
        return;
    }
    let presentation = app.state::<startup_presentation::StartupPresentation>();
    let _ = presentation.prepare_reopen(command);
    let Some(win_cfg) = app.config().app.windows.first() else {
        return;
    };
    let data_dir = backend.profile_root.join("webview2");
    let zoom = f64::from_bits(
        backend
            .ui_zoom_bits
            .load(std::sync::atomic::Ordering::Acquire),
    );
    if let Ok(builder) = tauri::WebviewWindowBuilder::from_config(app, win_cfg) {
        if let Ok(new_win) = builder.data_directory(data_dir).visible(false).build() {
            let icon_rgba = app.state::<Arc<Backend>>().startup_window_icon_rgba.clone();
            let _ = new_win.set_icon(tauri::image::Image::new(icon_rgba.as_ref(), 128, 128).to_owned());
            ensure_window_system_menu(&new_win);
            if zoom != 1.0 {
                let _ = new_win.set_zoom(zoom);
            }
            startup_presentation::start_watchdog(new_win);
        }
    }
}

fn main() {
    crash_diag::init(None);
    #[cfg(windows)]
    theme_icon::set_process_app_user_model_id();
    let args: Vec<_> = std::env::args().collect();
    if let Some(pair)=args.windows(2).find(|v|v[0]=="--capture-fixture") {
        if let Err(error)=capture_encoder::fixture(Path::new(&pair[1])) { eprintln!("{error}");std::process::exit(1); }
        return;
    }
    let smoke = args.iter().any(|s| s == "--smoke");
    let has_explicit_profile = args.windows(2).any(|w| w[0] == "--profile");
    let root = args
        .windows(2)
        .find(|w| w[0] == "--profile")
        .map(|w| PathBuf::from(&w[1]))
        .unwrap_or_else(|| {
            std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("Orbit")
        });
    if args.iter().any(|arg| arg == "--rollback") {
        match rust_updates::rollback_to_previous(&root) {
            Ok(ver) => {
                println!("Restored Orbit {ver}.");
                return;
            }
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
    }
    if !smoke
        && !has_explicit_profile
        && let Some(legacy_rust) = orbit_core::electron_migration::default_legacy_rust_profile()
    {
        if let Err(err) =
            orbit_core::electron_migration::promote_legacy_rust_profile(&legacy_rust, &root)
        {
            eprintln!("Previous preview profile promotion skipped: {err}");
        }
    }
    if !smoke
        && !has_explicit_profile
        && let Some(electron_src) = orbit_core::electron_migration::default_electron_source()
    {
        if let Err(err) = orbit_core::electron_migration::migrate_electron_profile(
            &electron_src,
            &root,
            &handoff_electron_steam_friends,
        ) {
            eprintln!("Electron profile migration skipped: {err}");
        }
    }
    if args.iter().any(|arg| arg == "--check-import") {
        let profile = match Profile::open(&root) {
            Ok(p) => p,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1)
            }
        };
        let result = args
            .windows(2)
            .find(|args| args[0] == "--report")
            .ok_or_else(|| "A validation report path is required.".to_string())
            .and_then(|args| check_import(&profile, Path::new(&args[1])));
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    let is_updated = args.iter().any(|arg| arg == "--updated");
    let restarted = args.iter().any(|arg| arg == "--restart-orbit" || arg == "--updated");
    let _instance_lock = if !smoke {
        match single_instance::acquire_or_activate(&root, restarted) {
            Some(lock) => Some(lock),
            None => return,
        }
    } else {
        None
    };
    let profile = match Profile::open(&root) {
        Ok(p) => p,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1)
        }
    };
    if !smoke {
        rust_updates::mark_boot_verified(&profile.root);
        if !has_explicit_profile
            && (is_updated || orbit_core::electron_migration::read_migration_receipt(&profile.root).is_some())
        {
            let _ = windows_startup::migrate_from_electron_run_key();
        }
    }
    let profile_root = profile.root.clone();
    let update_resume = rust_updates::consume_update_restart_with_legacy(
        &profile_root,
        orbit_core::electron_migration::default_electron_source().as_deref(),
        is_updated,
        now_millis(),
    );
    let start_hidden_background =
        !smoke && is_updated && (update_resume.background || args.iter().any(|a| a == "--background"));
    let mut context = tauri::generate_context!();
    // Keep WebView2 cookies, localStorage and caches inside the selected preview profile.
    context.config_mut().app.windows[0].data_directory = Some(profile.root.join("webview2"));
    let minimize_on_login = !is_updated
        && args.iter().any(|arg| arg == "--login")
        && profile.library["settings"]["startMinimized"] == true;
    let initial_zoom = profile.accessibility()["scale"].as_f64().unwrap_or(1.0);
    let discovery = LocalDiscovery::new(&profile, smoke);
    let radar = orbit_core::radar::Radar::open(&profile);
    let saves = orbit_core::game_saves::GameSaves::new(&profile.root);
    let optimization = optimization::Optimization::new(profile.root.clone());
    let gpu_settings = gpu_settings::GpuGameSettings::new(profile.root.clone(), smoke);
    let installations = installation_manager::InstallationManager::new(&profile.root);
    let discord_directory = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|parent| parent.join("discord")))
        .unwrap_or_default();
    let discord_friends =
        discord_friends::DiscordFriends::new(discord_directory, profile.root.clone());
    let mut initial_steam_friends = steam_friends::SteamFriends::default();
    let reauth_state = orbit_core::electron_migration::read_reauth_state(&profile.root);
    if reauth_state["steamFriends"]["required"] == true
        && !steam_friends::SteamFriends::has_saved(&profile.root)
    {
        if let Some(reason) = reauth_state["steamFriends"]["reason"].as_str() {
            initial_steam_friends.set_reauth_notice(Some(reason.to_owned()));
        }
    }
    let startup_media = Arc::new(Mutex::new(startup_media::StartupMedia::new(&profile.root)));
    let protocol_media = Arc::clone(&startup_media);
    let clip_media = Arc::new(clip_media::ClipMedia::default());
    let clip_protocol = Arc::clone(&clip_media);
    let app = tauri::Builder::default()
        .manage(startup_presentation::StartupPresentation::new(
            smoke,
            minimize_on_login,
            start_hidden_background,
        ))
        .register_asynchronous_uri_scheme_protocol(
            "orbit-clips",
            move |_context, request, responder| {
                let media = Arc::clone(&clip_protocol);
                tauri::async_runtime::spawn_blocking(move || {
                    responder.respond(media.respond(request))
                });
            },
        )
        .register_asynchronous_uri_scheme_protocol(
            "orbit-intro",
            move |_context, request, responder| {
                let media = Arc::clone(&protocol_media);
                tauri::async_runtime::spawn_blocking(move || {
                    let response = match media.lock() {
                        Ok(media) => media.respond(request),
                        Err(_) => tauri::http::Response::builder()
                            .status(503)
                            .body(Vec::new())
                            .unwrap(),
                    };
                    responder.respond(response);
                });
            },
        )
        .manage(Arc::new({
            let startup_palette = theme_icon::palette_from_values(&profile.ui["values"]);
            let startup_window_icon_rgba = Arc::new(theme_icon::render_rgba(&startup_palette, 128));
            let startup_tray_icon_rgba = Arc::new(theme_icon::render_rgba(&startup_palette, 32));
            let close_to_tray_init = profile.library["settings"]["closeToTray"] != false;
            crash_diag::init(Some(&profile.root));
            if !smoke {
                let prof_root = profile.root.clone();
                let pal = startup_palette.clone();
                std::thread::spawn(move || {
                    if let Some(ico) = theme_icon::ensure_cached_ico(&prof_root, &pal) {
                        #[cfg(windows)]
                        theme_icon::update_orbit_shortcuts_icon(&ico);
                    }
                });
            }
            Backend {
                profile: Arc::new(Mutex::new(profile)),
                discovery,
                couch_fullscreen: Mutex::new(None),
                startup_window_icon_rgba,
                startup_tray_icon_rgba,
                download_telemetry: Mutex::new(orbit_core::downloads::DownloadTelemetryTracker::default()),
            sessions: Arc::new(sessions::Sessions::default()),
            tracker: Mutex::new(game_tracking::GameTracker::default()),
            stopped: std::sync::atomic::AtomicBool::new(false),
            guest: std::sync::atomic::AtomicBool::new(false),
            handoff: Mutex::new(None),
            steam_friends: Mutex::new(initial_steam_friends),
            discord_friends,
            radar: Mutex::new(radar),
            radar_attempt: Mutex::new(0.0),
            bulk: Mutex::new(orbit_core::bulk::BulkLibrary::new()),
            steam_controls: steam_controls::SteamControls::default(),
            startup_media,
            clip_media,
            clip_editor: clip_editor::ClipEditor::default(),
            capture: capture_runtime::CaptureRuntime::default(),
            cleanup_preview: Mutex::new(None),
            saves: Mutex::new(saves),
            backup_preview: Mutex::new(None),
            corrections: Mutex::new(orbit_core::activity_corrections::Corrections::default()),
            installer: Mutex::new(None),
            presence: Arc::new(discord_presence::Presence::default()),
            update_state: Mutex::new(rust_updates::idle()),
            optimization,
            gpu_settings,
            news: news_service::NewsService::default(),
            installations,
            recaps: runtime_services::RecapState::default(),
            app_handle: Mutex::new(None),
            tray: Mutex::new(None),
            profile_root: profile_root.clone(),
            library_revision: std::sync::atomic::AtomicU64::new(0),
            tray_refreshing: std::sync::atomic::AtomicBool::new(false),
            close_to_tray: std::sync::atomic::AtomicBool::new(close_to_tray_init),
            tray_unload_gen: std::sync::atomic::AtomicU64::new(0),
            active_window_commands: std::sync::atomic::AtomicUsize::new(0),
            renderer_busy: std::sync::atomic::AtomicBool::new(false),
            ui_zoom_bits: std::sync::atomic::AtomicU64::new(initial_zoom.to_bits()),
            storage_measurements: storage_measurements::StorageMeasurements::default(),
            vr: Arc::new(vr_dashboard::VrDashboard::default()),
            smoke,
        }}))
        .invoke_handler(tauri::generate_handler![
            startup_presentation::orbit_startup_ready,
            orbit_bootstrap,
            orbit_command,
            vr_dashboard::vr_panel_invoke,
            vr_dashboard::vr_watch_invoke,
            tray_popup::tray_popup_state,
            tray_popup::tray_popup_ready,
            tray_popup::tray_popup_choose,
            steam_art,
            imported_art,
            clip_export_read,
            smoke_report
        ])
        .setup(move |app| {
            let Some(w) = app.get_webview_window("main") else {
                return Ok(());
            };
            let win_rgba = app.state::<Arc<Backend>>().startup_window_icon_rgba.clone();
            let _ = w.set_icon(tauri::image::Image::new(win_rgba.as_ref(), 128, 128).to_owned());
            ensure_window_system_menu(&w);
            if initial_zoom != 1.0 {
                w.set_zoom(initial_zoom)?;
            }
            if !smoke {
                let backend = Arc::clone(app.state::<Arc<Backend>>().inner());
                if let Ok(mut guard) = backend.app_handle.lock() {
                    *guard = Some(app.handle().clone());
                }
                let si_app = app.handle().clone();
                let si_backend = Arc::clone(&backend);
                single_instance::start_server(
                    &backend.profile_root,
                    move || si_backend.stopped.load(std::sync::atomic::Ordering::Acquire),
                    move || {
                        let app_main = si_app.clone();
                        let _ = si_app.run_on_main_thread(move || ensure_and_open_main_window(&app_main, None));
                    },
                );
                trigger_background_refresh(app.handle(), &backend);
                runtime_services::start(Arc::clone(&backend), w.clone())?;
                capture_runtime::start(Arc::clone(&backend), w.clone())?;
                let source = Arc::clone(&backend);
                let source_app = app.handle().clone();
                let notify_app = app.handle().clone();
                backend.presence.start(
                    move || {
                        let profile = source.profile.lock().ok()?;
                        let mut sessions = current_sessions(&source);
                        for session in &mut sessions {
                            let hidden = profile.library["preferences"]
                                [session["id"].as_str().unwrap_or("")]["hidden"]
                                == true;
                            session["hidden"] = json!(hidden);
                        }
                        let visible = source_app
                            .get_webview_window("main")
                            .is_some_and(|view| {
                                view.is_visible().unwrap_or(false)
                                    && !view.is_minimized().unwrap_or(false)
                            });
                        Some(discord_presence::Input {
                            config: profile.library["discord"].clone(),
                            paused: source.smoke
                                || profile.library["settings"]["offlineMode"] == true,
                            visible,
                            sessions,
                        })
                    },
                    move |value| {
                        let _ = notify_app.emit("orbit-discord-update", value);
                    },
                )?;
                let mut tray_builder = tauri::tray::TrayIconBuilder::with_id("orbit-rust")
                    .tooltip("Orbit")
                    .show_menu_on_left_click(false)
                    .on_menu_event(|app, event| {
                        let id = event.id.as_ref();
                        if id == "tray:open" {
                            ensure_and_open_main_window(app, None);
                        } else if let Some(page) = id.strip_prefix("tray:page:") {
                            ensure_and_open_main_window(
                                app,
                                Some(json!({ "type": "page", "page": page })),
                            );
                        } else if let Some(game_id) = id.strip_prefix("tray:game:") {
                            ensure_and_open_main_window(
                                app,
                                Some(json!({ "type": "game", "id": game_id })),
                            );
                        } else if id == "tray:restart" {
                            let backend = app.state::<Arc<Backend>>();
                            if restart_from_tray(app, backend.inner()) {
                                app.exit(0);
                            }
                        } else if id == "tray:quit" {
                            stop_services(app.state::<Arc<Backend>>().inner());
                            app.exit(0);
                        }
                    })
                    .on_tray_icon_event(|tray, event| {
                        let app = tray.app_handle();
                        match event {
                            tauri::tray::TrayIconEvent::DoubleClick {
                                button: tauri::tray::MouseButton::Left,
                                ..
                            }
                            | tauri::tray::TrayIconEvent::Click {
                                button: tauri::tray::MouseButton::Left,
                                button_state: tauri::tray::MouseButtonState::Up,
                                ..
                            } => {
                                tray_popup::close(app);
                                ensure_and_open_main_window(app, None);
                            }
                            tauri::tray::TrayIconEvent::Click {
                                button: tauri::tray::MouseButton::Right,
                                button_state: tauri::tray::MouseButtonState::Up,
                                ..
                            } => {
                                let backend = app.state::<Arc<Backend>>();
                                tray_popup::open_async(app, backend.inner());
                            }
                            _ => {}
                        }
                    });
                #[cfg(not(windows))]
                {
                    let menu = build_tray_menu(app.handle(), &backend)?;
                    tray_builder = tray_builder.menu(&menu);
                }
                tray_builder = tray_builder.icon(
                    tauri::image::Image::new(backend.startup_tray_icon_rgba.as_ref(), 32, 32).to_owned(),
                );
                let built_tray = tray_builder.build(app)?;
                if let Ok(mut guard) = backend.tray.lock() {
                    *guard = Some(built_tray);
                }
                startup_presentation::start_watchdog(w.clone());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Focused(focused) = event {
                tray_popup::on_window_focus_change(&window.app_handle(), window.label(), *focused);
            }
            if matches!(
                event,
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::ScaleFactorChanged { .. }
            ) {
                if let Some(view) = window.get_webview_window(window.label()) {
                    if let Ok(display) = current_display(&view) {
                        let _ = window.emit("orbit-desktop-display", display);
                    }
                }
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() != "main" {
                    return;
                }
                let backend = window.state::<Arc<Backend>>();
                let keep = !backend.smoke
                    && backend
                        .close_to_tray
                        .load(std::sync::atomic::Ordering::Acquire);
                if keep {
                    api.prevent_close();
                    if let Some(view) = window.get_webview_window(window.label()) {
                        let _ = view.eval("window.__orbitSaveResume?.();");
                    }
                    let _ = window.hide();
                    let app = window.app_handle().clone();
                    let b = Arc::clone(backend.inner());
                    refresh_tray_async(&app, &b);
                    #[cfg(windows)]
                    tray_popup::prewarm(&app, &b.profile_root);
                    schedule_tray_unload(app, b);
                } else {
                    stop_services(&backend);
                }
            }
        })
        .build(context)
        .expect("Orbit preview could not start");
    app.run(|app_handle, event| {
        if let tauri::RunEvent::ExitRequested { api, code, .. } = event
            && code.is_none()
            && !app_handle
                .state::<Arc<Backend>>()
                .stopped
                .load(std::sync::atomic::Ordering::Acquire)
        {
            api.prevent_exit();
        }
    });
}

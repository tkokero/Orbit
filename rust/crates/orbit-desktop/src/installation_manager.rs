//! Publisher HTTPS installer downloads (with Win32 Save dialog & cancel) and game uninstaller discovery/execution.
use crate::windows_discovery;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::c_void,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tauri::Emitter;

#[cfg(windows)]
use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES,
    WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts,
};

const MAX_DOWNLOAD_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const MAX_JOBS: usize = 32;
const UNINSTALL_TTL_MS: u128 = 600_000;

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn next_id(prefix: &str) -> String {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    format!("{prefix}-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed))
}

struct WinHttpHandle(*mut c_void);
impl WinHttpHandle {
    #[cfg(windows)]
    fn new(ptr: *mut c_void) -> Result<Self, String> {
        if ptr.is_null() {
            Err("Windows networking request failed.".into())
        } else {
            Ok(Self(ptr))
        }
    }
}
impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        #[cfg(windows)]
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn validate_public_https(raw: &str) -> Result<tauri::Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err("Enter an HTTPS installer URL.".into());
    }
    let url = tauri::Url::parse(trimmed).map_err(|_| "Enter a valid HTTPS installer URL.")?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return Err("Use a direct HTTPS link without sign-in details or a custom port.".into());
    }
    let host = url.host_str().ok_or("Enter a valid HTTPS installer URL.")?;
    let low = host.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    if !low.contains('.')
        || low.parse::<std::net::IpAddr>().is_ok()
        || ["localhost", "local", "internal", "test", "invalid"]
            .iter()
            .any(|tld| low == *tld || low.ends_with(&format!(".{tld}")))
    {
        return Err("Use a public publisher HTTPS link.".into());
    }
    Ok(url)
}

pub fn validate_installer_url(raw: &str) -> Result<(String, String, String), String> {
    let url = validate_public_https(raw)?;
    let path_lower = url.path().to_ascii_lowercase();
    let ext = if path_lower.ends_with(".exe") {
        "exe"
    } else if path_lower.ends_with(".msi") {
        "msi"
    } else {
        return Err("Choose a direct HTTPS .exe or .msi link.".into());
    };
    let raw_name = url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .filter(|s| !s.is_empty())
        .unwrap_or("installer.exe");
    let clean_name: String = raw_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    let clean_name = if clean_name.to_ascii_lowercase().ends_with(&format!(".{ext}")) {
        clean_name
    } else {
        format!("installer.{ext}")
    };
    Ok((url.to_string(), clean_name, ext.to_owned()))
}

#[cfg(windows)]
pub fn pick_save_dialog(default_name: &str, ext: &str) -> Option<PathBuf> {
    let default_name = default_name.to_owned();
    let ext = ext.to_owned();
    std::thread::spawn(move || {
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
            fn GetSaveFileNameW(lpofn: *mut c_void) -> i32;
        }
        #[link(name = "ole32")]
        unsafe extern "system" {
            fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
            fn CoUninitialize();
        }
        let co_init = unsafe { CoInitializeEx(null_mut(), 0x2) };
        let downloads_dir = std::env::var_os("USERPROFILE")
            .map(|u| PathBuf::from(u).join("Downloads"))
            .filter(|d| d.is_dir());
        let initial_path = downloads_dir
            .as_ref()
            .map(|d| d.join(&default_name))
            .unwrap_or_else(|| PathBuf::from(&default_name));
        let mut buf = vec![0u16; 1024];
        for (i, unit) in initial_path.to_string_lossy().encode_utf16().take(1020).enumerate() {
            buf[i] = unit;
        }
        let filter_str = format!("Installer (*.{ext})\0*.{ext}\0All files (*.*)\0*.*\0\0");
        let filter: Vec<u16> = filter_str.encode_utf16().collect();
        let title_w = wide("Save game installer");
        let def_ext_w = wide(&ext);
        let init_dir_w = downloads_dir.as_ref().map(|d| wide(&d.to_string_lossy()));
        let mut ofn = OPENFILENAMEW {
            l_struct_size: size_of::<OPENFILENAMEW>() as u32,
            hwnd_owner: null_mut(),
            h_instance: null_mut(),
            lpstr_filter: filter.as_ptr(),
            lpstr_custom_filter: null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: buf.as_mut_ptr(),
            n_max_file: buf.len() as u32,
            lpstr_file_title: null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: init_dir_w.as_ref().map_or(null(), |w| w.as_ptr()),
            lpstr_title: title_w.as_ptr(),
            flags: 0x0008_0000 | 0x0000_0002 | 0x0000_0800 | 0x0000_0008,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: def_ext_w.as_ptr(),
            l_cust_data: 0,
            lpfn_hook: null_mut(),
            lp_template_name: null(),
            pv_reserved: null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };
        let ok = unsafe { GetSaveFileNameW((&mut ofn as *mut OPENFILENAMEW).cast()) };
        if co_init == 0 || co_init == 1 {
            unsafe { CoUninitialize() };
        }
        if ok == 0 {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let p = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
        Some(p)
    })
    .join()
    .ok()
    .flatten()
}

#[cfg(not(windows))]
pub fn pick_save_dialog(_default_name: &str, _ext: &str) -> Option<PathBuf> {
    None
}

#[derive(Clone)]
struct DownloadJob {
    id: String,
    title: String,
    url: String,
    dest: PathBuf,
    phase: String,
    stage: String,
    stage_label: String,
    done: u64,
    total: u64,
    bytes_per_sec: u64,
    disk_bytes_per_sec: u64,
    peak_bytes_per_sec: u64,
    started_at: u64,
    active_ms: u64,
    error: Option<String>,
    at: u128,
    cancel: Arc<AtomicBool>,
}

impl DownloadJob {
    fn to_json(&self) -> Value {
        let percent = if self.total > 0 {
            let clamped = self.done.min(self.total);
            if clamped == self.total {
                Some(serde_json::json!(100))
            } else if (clamped as u128 * 100) % self.total as u128 == 0 {
                Some(serde_json::json!((clamped as u128 * 100 / self.total as u128) as u64))
            } else {
                Some(serde_json::json!((((clamped as f64 / self.total as f64) * 10000.0).round() / 100.0).min(99.99)))
            }
        } else if self.phase == "Completed" {
            Some(serde_json::json!(100))
        } else {
            None
        };
        let average_bps = (self.active_ms >= 500 && self.done > 0)
            .then(|| ((self.done as f64 * 1000.0) / self.active_ms as f64).round() as u64);
        let eta_seconds = (self.phase == "Download" && self.total > self.done && self.bytes_per_sec > 0)
            .then(|| (self.total - self.done) / self.bytes_per_sec.max(1));
        json!({
            "id": self.id,
            "title": self.title,
            "file": self.dest.to_string_lossy(),
            "destination": self.dest.to_string_lossy(),
            "location": self.dest.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            "phase": self.phase,
            "stage": self.stage,
            "stageLabel": self.stage_label,
            "provider": "HTTPS Installer",
            "confirmed": true,
            "telemetrySource": "orbit_https",
            "done": self.done,
            "total": self.total,
            "percent": percent,
            "bytesPerSecond": self.bytes_per_sec,
            "diskBytesPerSecond": self.disk_bytes_per_sec,
            "peakBytesPerSecond": self.peak_bytes_per_sec,
            "averageBytesPerSecond": average_bps,
            "elapsedSeconds": self.active_ms / 1000,
            "etaSeconds": eta_seconds,
            "startedAt": self.started_at,
            "canRetry": matches!(self.phase.as_str(), "Failed" | "Cancelled") && !self.url.is_empty(),
            "completed": self.phase == "Completed",
            "error": self.error,
            "at": self.at as u64,
        })
    }
}

#[derive(Clone)]
struct UninstallChoice {
    id: String,
    label: String,
    handler: String,
    location: String,
    note: String,
    action: String,
    route: String,
    version_id: Option<String>,
    exe_or_guid: Option<String>,
    args: Vec<String>,
}

struct PendingRemoval {
    game_id: String,
    choices: Vec<UninstallChoice>,
    expires: u128,
}

pub struct InstallationManager {
    folder: PathBuf,
    jobs: Arc<Mutex<Vec<DownloadJob>>>,
    removals: Mutex<HashMap<String, PendingRemoval>>,
}

impl InstallationManager {
    pub fn new(profile_root: &Path) -> Self {
        let mut jobs = Vec::new();
        let state_file = profile_root.join("installer-downloads.json");
        if let Ok(meta) = fs::metadata(&state_file)
            && meta.is_file()
            && meta.len() <= 512 * 1024
            && let Ok(bytes) = fs::read(&state_file)
            && let Ok(Value::Array(rows)) = serde_json::from_slice::<Value>(&bytes)
        {
            for r in rows.into_iter().take(MAX_JOBS) {
                let (Some(id), Some(title), Some(file), Some(phase)) = (
                    r["id"].as_str(),
                    r["title"].as_str(),
                    r["file"].as_str(),
                    r["phase"].as_str(),
                ) else {
                    continue;
                };
                if phase == "Download" || phase == "Downloading" {
                    continue;
                }
                let stage_default = if phase == "Completed" {
                    ("completed", "Ready to install")
                } else if phase == "Cancelled" {
                    ("cancelled", "Download cancelled")
                } else {
                    ("failed", "Download failed")
                };
                jobs.push(DownloadJob {
                    id: id.to_owned(),
                    title: title.to_owned(),
                    url: r["url"].as_str().unwrap_or_default().to_owned(),
                    dest: PathBuf::from(file),
                    phase: phase.to_owned(),
                    stage: stage_default.0.into(),
                    stage_label: stage_default.1.into(),
                    done: r["done"].as_u64().unwrap_or(0),
                    total: r["total"].as_u64().unwrap_or(0),
                    bytes_per_sec: 0,
                    disk_bytes_per_sec: 0,
                    peak_bytes_per_sec: r["peakBytesPerSecond"].as_u64().unwrap_or(0),
                    started_at: r["startedAt"].as_u64().unwrap_or(0),
                    active_ms: r["elapsedSeconds"].as_u64().unwrap_or(0).saturating_mul(1000),
                    error: r["error"].as_str().map(str::to_owned),
                    at: r["at"].as_u64().unwrap_or(0) as u128,
                    cancel: Arc::new(AtomicBool::new(false)),
                });
            }
        }
        Self {
            folder: profile_root.to_path_buf(),
            jobs: Arc::new(Mutex::new(jobs)),
            removals: Mutex::new(HashMap::new()),
        }
    }

    fn persist_jobs(folder: &Path, jobs: &[DownloadJob]) {
        let rows: Vec<Value> = jobs
            .iter()
            .filter(|j| j.phase != "Download")
            .take(MAX_JOBS)
            .map(|j| {
                let mut v = j.to_json();
                v["url"] = json!(j.url);
                v
            })
            .collect();
        if let Ok(bytes) = serde_json::to_vec_pretty(&rows) {
            let _ = fs::write(folder.join("installer-downloads.json"), bytes);
        }
    }

    pub fn snapshot(&self) -> Vec<Value> {
        self.jobs
            .lock()
            .map(|jobs| jobs.iter().map(DownloadJob::to_json).collect())
            .unwrap_or_default()
    }

    pub fn clear_finished(&self) {
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.retain(|j| j.phase == "Download");
            Self::persist_jobs(&self.folder, &jobs);
        }
    }

    pub fn start_download(
        &self,
        raw_url: &str,
        offline: bool,
        smoke: bool,
        window: tauri::WebviewWindow,
    ) -> Result<Value, String> {
        if offline {
            return Err("Go online to download an installer.".into());
        }
        let (url, clean_name, ext) = validate_installer_url(raw_url)?;
        if smoke {
            return Ok(Value::Null);
        }
        let Some(dest) = pick_save_dialog(&clean_name, &ext) else {
            return Ok(Value::Null);
        };
        let mut active_count = 0usize;
        if let Ok(jobs) = self.jobs.lock() {
            active_count = jobs.iter().filter(|j| j.phase == "Download").count();
        }
        if active_count >= 4 {
            return Err("Wait for a current installer download to finish.".into());
        }
        let id = next_id("dl");
        let title = dest
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&clean_name)
            .to_owned();
        let cancel = Arc::new(AtomicBool::new(false));
        let job = DownloadJob {
            id: id.clone(),
            title: title.clone(),
            url: url.clone(),
            dest: dest.clone(),
            phase: "Download".into(),
            stage: "preparing".into(),
            stage_label: "Preparing download".into(),
            done: 0,
            total: 0,
            bytes_per_sec: 0,
            disk_bytes_per_sec: 0,
            peak_bytes_per_sec: 0,
            started_at: now_ms() as u64,
            active_ms: 0,
            error: None,
            at: now_ms(),
            cancel: cancel.clone(),
        };
        {
            let mut jobs = self.jobs.lock().map_err(|_| "Downloads unavailable.")?;
            jobs.insert(0, job.clone());
            if jobs.len() > MAX_JOBS {
                jobs.truncate(MAX_JOBS);
            }
        }
        let _ = window.emit("orbit-downloads-changed", true);

        let jobs_arc = Arc::clone(&self.jobs);
        let folder = self.folder.clone();
        let job_id = id.clone();
        std::thread::spawn(move || {
            let result = stream_https_installer(&url, &dest, &job_id, &cancel, &jobs_arc, &window);
            if let Ok(mut jobs) = jobs_arc.lock() {
                if let Some(j) = jobs.iter_mut().find(|j| j.id == job_id) {
                    j.bytes_per_sec = 0;
                    j.at = now_ms();
                    match result {
                        Ok(total) => {
                            j.phase = "Completed".into();
                            j.stage = "completed".into();
                            j.stage_label = "Ready to install".into();
                            j.done = total;
                            j.total = total;
                            j.disk_bytes_per_sec = 0;
                        }
                        Err(err) => {
                            j.disk_bytes_per_sec = 0;
                            if cancel.load(Ordering::Acquire) {
                                j.phase = "Cancelled".into();
                                j.stage = "cancelled".into();
                                j.stage_label = "Download cancelled".into();
                                j.error = None;
                            } else {
                                j.phase = "Failed".into();
                                j.stage = "failed".into();
                                j.stage_label = "Download failed".into();
                                j.error = Some(err);
                            }
                        }
                    }
                }
                Self::persist_jobs(&folder, &jobs);
            }
            let _ = window.emit("orbit-downloads-changed", true);
        });
        Ok(job.to_json())
    }

    pub fn cancel(&self, id: &str) -> Result<Value, String> {
        if let Ok(jobs) = self.jobs.lock() {
            if let Some(j) = jobs.iter().find(|j| j.id == id) {
                j.cancel.store(true, Ordering::Release);
            }
        }
        Ok(json!(self.snapshot()))
    }

    pub fn retry(&self, id: &str, offline: bool, smoke: bool, window: tauri::WebviewWindow) -> Result<Value, String> {
        if offline {
            return Err("Go online to retry downloading an installer.".into());
        }
        if smoke {
            return Ok(json!(self.snapshot()));
        }
        let (url, dest, title) = {
            let jobs = self.jobs.lock().map_err(|_| "Downloads unavailable.")?;
            let old = jobs
                .iter()
                .find(|j| j.id == id)
                .ok_or("Download entry could not be found.")?;
            if old.phase == "Download" {
                return Err("This download is already active.".into());
            }
            if old.url.is_empty() {
                return Err("Original download link is unavailable.".into());
            }
            let _ = validate_public_https(&old.url)?;
            (old.url.clone(), old.dest.clone(), old.title.clone())
        };
        let new_id = next_id("dl");
        let cancel = Arc::new(AtomicBool::new(false));
        let job = DownloadJob {
            id: new_id.clone(),
            title,
            url: url.clone(),
            dest: dest.clone(),
            phase: "Download".into(),
            stage: "preparing".into(),
            stage_label: "Preparing retry".into(),
            done: 0,
            total: 0,
            bytes_per_sec: 0,
            disk_bytes_per_sec: 0,
            peak_bytes_per_sec: 0,
            started_at: now_ms() as u64,
            active_ms: 0,
            error: None,
            at: now_ms(),
            cancel: cancel.clone(),
        };
        {
            let mut jobs = self.jobs.lock().map_err(|_| "Downloads unavailable.")?;
            jobs.retain(|j| j.id != id);
            jobs.insert(0, job.clone());
            if jobs.len() > MAX_JOBS {
                jobs.truncate(MAX_JOBS);
            }
            Self::persist_jobs(&self.folder, &jobs);
        }
        let _ = window.emit("orbit-downloads-changed", true);
        let jobs_arc = Arc::clone(&self.jobs);
        let folder = self.folder.clone();
        let job_id = new_id;
        std::thread::spawn(move || {
            let result = stream_https_installer(&url, &dest, &job_id, &cancel, &jobs_arc, &window);
            if let Ok(mut jobs) = jobs_arc.lock() {
                if let Some(j) = jobs.iter_mut().find(|j| j.id == job_id) {
                    j.bytes_per_sec = 0;
                    j.disk_bytes_per_sec = 0;
                    j.at = now_ms();
                    match result {
                        Ok(total) => {
                            j.phase = "Completed".into();
                            j.stage = "completed".into();
                            j.stage_label = "Ready to install".into();
                            j.done = total;
                            j.total = total;
                        }
                        Err(err) => {
                            if cancel.load(Ordering::Acquire) {
                                j.phase = "Cancelled".into();
                                j.stage = "cancelled".into();
                                j.stage_label = "Download cancelled".into();
                                j.error = None;
                            } else {
                                j.phase = "Failed".into();
                                j.stage = "failed".into();
                                j.stage_label = "Download failed".into();
                                j.error = Some(err);
                            }
                        }
                    }
                }
                Self::persist_jobs(&folder, &jobs);
            }
            let _ = window.emit("orbit-downloads-changed", true);
        });
        Ok(json!(job.to_json()))
    }

    pub fn location_path(&self, id: &str) -> Result<PathBuf, String> {
        let jobs = self.jobs.lock().map_err(|_| "Downloads unavailable.")?;
        let job = jobs.iter().find(|j| j.id == id).ok_or("Download entry not found.")?;
        if job.dest.exists() {
            return Ok(job.dest.clone());
        }
        job.dest
            .parent()
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .ok_or_else(|| "Download folder is no longer available.".into())
    }

    pub fn downloaded_file(&self, id: &str) -> Result<PathBuf, String> {
        let jobs = self.jobs.lock().map_err(|_| "Downloads unavailable.")?;
        let job = jobs
            .iter()
            .find(|j| j.id == id && j.phase == "Completed")
            .ok_or("This installer download is not completed.")?;
        if !job.dest.is_file() {
            return Err("This downloaded installer file is no longer available.".into());
        }
        Ok(job.dest.clone())
    }

    pub fn uninstall_choices(&self, game: &Value) -> Result<Value, String> {
        let game_id = game["id"].as_str().ok_or("Choose a game.")?;
        let entries = windows_discovery::read_uninstall_entries();
        let mut choices = Vec::new();
        for v in game["versions"].as_array().into_iter().flatten() {
            if v["installed"] != true {
                continue;
            }
            let version_id = v["id"].as_str().map(str::to_owned);
            let source = v["source"].as_str().unwrap_or("Windows");
            let location = v["location"].as_str().unwrap_or_default();
            if source == "Steam" {
                let app_id = v["appId"].as_str()
                    .or_else(|| version_id.as_deref().and_then(|id| id.strip_prefix("steam:")))
                    .filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()));
                let Some(app_id) = app_id.map(str::to_owned) else { continue };
                choices.push(UninstallChoice {
                    id: next_id("rm"),
                    label: "Steam".into(),
                    handler: "Steam client".into(),
                    location: location.to_owned(),
                    note: "Removes this Steam installation through Steam.".into(),
                    action: "Uninstall in Steam".into(),
                    route: "steam".into(),
                    version_id,
                    exe_or_guid: Some(app_id),
                    args: Vec::new(),
                });
                continue;
            }
            if source == "Epic Games" {
                choices.push(UninstallChoice {
                    id: next_id("rm"),
                    label: "Epic Games".into(),
                    handler: "Epic Games Launcher".into(),
                    location: location.to_owned(),
                    note: "Open Epic Games Launcher to uninstall this copy.".into(),
                    action: "Open Epic Games".into(),
                    route: "epic".into(),
                    version_id,
                    exe_or_guid: None,
                    args: Vec::new(),
                });
                continue;
            }
            if !location.is_empty()
                && let Some(found) = match_uninstall_entry(&entries, location, game["title"].as_str().unwrap_or(""))
            {
                let (exe, args, handler) = found;
                choices.push(UninstallChoice {
                    id: next_id("rm"),
                    label: source.to_owned(),
                    handler,
                    location: location.to_owned(),
                    note: "Runs the registered Windows uninstaller for this game.".into(),
                    action: "Uninstall".into(),
                    route: "native".into(),
                    version_id,
                    exe_or_guid: Some(exe),
                    args,
                });
                continue;
            }
            choices.push(UninstallChoice {
                id: next_id("rm"),
                label: source.to_owned(),
                handler: "Windows Installed apps".into(),
                location: location.to_owned(),
                note: "Open Windows Installed apps to remove this installation.".into(),
                action: "Open Windows settings".into(),
                route: "windows".into(),
                version_id,
                exe_or_guid: None,
                args: Vec::new(),
            });
        }
        let token = next_id("uninstall");
        let json_choices: Vec<Value> = choices
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "label": c.label,
                    "handler": c.handler,
                    "location": c.location,
                    "note": c.note,
                    "action": c.action,
                    "route": c.route,
                    "versionId": c.version_id,
                })
            })
            .collect();
        let now = now_ms();
        let mut removals = self.removals.lock().map_err(|_| "Uninstall service unavailable.")?;
        removals.retain(|_, p| p.expires >= now);
        while removals.len() >= 16 {
            if let Some(k) = removals.keys().next().cloned() {
                removals.remove(&k);
            } else {
                break;
            }
        }
        removals.insert(
            token.clone(),
            PendingRemoval {
                game_id: game_id.to_owned(),
                choices,
                expires: now + UNINSTALL_TTL_MS,
            },
        );
        Ok(json!({
            "token": token,
            "title": game["title"],
            "choices": json_choices,
        }))
    }

    pub fn peek_game_id_and_location(&self, token: &str, choice_id: &str) -> Result<(String, String), String> {
        let now = now_ms();
        let removals = self.removals.lock().map_err(|_| "Uninstall service unavailable.")?;
        let pending = removals
            .get(token)
            .filter(|p| p.expires >= now)
            .ok_or("This uninstall request expired. Open Uninstall again.")?;
        let choice = pending
            .choices
            .iter()
            .find(|c| c.id == choice_id)
            .ok_or("Choose an installed copy to uninstall.")?;
        Ok((pending.game_id.clone(), choice.location.clone()))
    }

    pub fn run_uninstall(&self, token: &str, choice_id: &str, confirmed: bool, smoke: bool) -> Result<Value, String> {
        if !confirmed {
            return Err("Confirm uninstalling this game first.".into());
        }
        let now = now_ms();
        let pending = self
            .removals
            .lock()
            .map_err(|_| "Uninstall service unavailable.")?
            .remove(token)
            .filter(|p| p.expires >= now)
            .ok_or("This uninstall request expired. Open Uninstall again.")?;
        let choice = pending
            .choices
            .into_iter()
            .find(|c| c.id == choice_id)
            .ok_or("Choose an installed copy to uninstall.")?;
        match choice.route.as_str() {
            "epic" => {
                crate::social::open_target("com.epicgames.launcher://library", smoke)?;
                Ok(json!({ "message": "Opened Epic Games Launcher. Uninstall the game from your library." }))
            }
            "windows" => {
                crate::social::open_target("ms-settings:appsfeatures", smoke)?;
                Ok(json!({ "message": "Opened Windows Installed apps." }))
            }
            "native" => {
                let exe = choice
                    .exe_or_guid
                    .ok_or("The game uninstaller path is unavailable.")?;
                if !smoke {
                    Command::new(&exe)
                        .args(&choice.args)
                        .spawn()
                        .map_err(|_| "Could not start the Windows uninstaller.".to_string())?;
                }
                Ok(json!({ "message": "Uninstaller opened in Windows." }))
            }
            "steam" => {
                let app_id = choice.exe_or_guid.ok_or("The Steam app ID is unavailable.")?;
                crate::social::open_target(&format!("steam://uninstall/{app_id}"), smoke)?;
                Ok(json!({ "message": "Confirm the uninstall in Steam." }))
            }
            _ => Err("This uninstall option is unavailable.".into()),
        }
    }
}

fn match_uninstall_entry(
    entries: &[windows_discovery::UninstallEntry],
    location: &str,
    title: &str,
) -> Option<(String, Vec<String>, String)> {
    let loc_norm = location.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
    let title_low = title.trim().to_ascii_lowercase();
    for e in entries {
        if e.system_component || e.uninstall_string.is_empty() {
            continue;
        }
        let loc_match = !e.install_location.is_empty()
            && e.install_location
                .replace('/', "\\")
                .trim_end_matches('\\')
                .to_ascii_lowercase()
                == loc_norm;
        let path_match = e.uninstall_string.to_ascii_lowercase().contains(&loc_norm);
        let name_match = !title_low.is_empty() && e.display_name.to_ascii_lowercase() == title_low;
        if !(loc_match || path_match || name_match) {
            continue;
        }
        let raw = e.uninstall_string.trim();
        let low = raw.to_ascii_lowercase();
        if low.contains("msiexec")
            && let Some(pos) = raw.find('{')
            && let Some(end) = raw[pos..].find('}')
        {
            let guid = &raw[pos..=pos + end];
            if guid.len() == 38
                && guid[1..37]
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || b == b'-')
            {
                return Some((
                    "msiexec.exe".into(),
                    vec!["/x".into(), guid.to_owned()],
                    "Windows Installer".into(),
                ));
            }
        }
        let exe = if let Some(rest) = raw.strip_prefix('"') {
            rest.split('"').next().unwrap_or("")
        } else {
            raw.split_whitespace().next().unwrap_or("")
        };
        let exe_path = Path::new(exe);
        if exe_path.is_absolute()
            && exe_path.is_file()
            && exe_path.extension().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("exe"))
            && let Ok(real_loc) = fs::canonicalize(location)
            && let Ok(real_exe) = fs::canonicalize(exe_path)
            && real_exe.starts_with(&real_loc)
        {
            let name = exe_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Uninstaller")
                .to_owned();
            return Some((real_exe.to_string_lossy().into_owned(), Vec::new(), name));
        }
    }
    None
}

#[cfg(windows)]
fn stream_https_installer(
    initial_url: &str,
    dest: &Path,
    job_id: &str,
    cancel: &AtomicBool,
    jobs: &Mutex<Vec<DownloadJob>>,
    window: &tauri::WebviewWindow,
) -> Result<u64, String> {
    let part_path = dest.with_file_name(format!(".orbit-part-{job_id}.tmp"));
    let cleanup = || {
        let _ = fs::remove_file(&part_path);
    };
    let res = (|| -> Result<u64, String> {
        let mut cur_url = validate_public_https(initial_url)?;
        for _ in 0..=5 {
            if cancel.load(Ordering::Acquire) {
                return Err("Download cancelled.".into());
            }
            let host = cur_url.host_str().ok_or("Invalid URL host.")?.to_owned();
            let path_q = match cur_url.query() {
                Some(q) => format!("{}?{}", cur_url.path(), q),
                None => cur_url.path().to_owned(),
            };
            unsafe {
                let agent = wide("Orbit");
                let session = WinHttpHandle::new(WinHttpOpen(
                    agent.as_ptr(),
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                    null(),
                    null(),
                    0,
                ))?;
                WinHttpSetTimeouts(session.0, 10_000, 10_000, 30_000, 30_000);
                let host_w = wide(&host);
                let method_w = wide("GET");
                let path_w = wide(&path_q);
                let conn = WinHttpHandle::new(WinHttpConnect(session.0, host_w.as_ptr(), 443, 0))?;
                let req = WinHttpHandle::new(WinHttpOpenRequest(
                    conn.0,
                    method_w.as_ptr(),
                    path_w.as_ptr(),
                    null(),
                    null(),
                    null(),
                    WINHTTP_FLAG_SECURE,
                ))?;
                let disabled =
                    WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
                if WinHttpSetOption(
                    req.0,
                    WINHTTP_OPTION_DISABLE_FEATURE,
                    (&raw const disabled).cast(),
                    4,
                ) == 0
                    || WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0) == 0
                    || WinHttpReceiveResponse(req.0, null_mut()) == 0
                {
                    return Err("Could not reach the installer download server.".into());
                }
                let mut status = 0u32;
                let mut size = 4u32;
                if WinHttpQueryHeaders(
                    req.0,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    null(),
                    (&raw mut status).cast(),
                    &mut size,
                    null_mut(),
                ) == 0
                {
                    return Err("The download server returned an invalid status.".into());
                }
                if matches!(status, 301 | 302 | 303 | 307 | 308) {
                    let mut loc_buf = vec![0u16; 2048];
                    let mut loc_bytes = (loc_buf.len() * 2) as u32;
                    if WinHttpQueryHeaders(
                        req.0,
                        WINHTTP_QUERY_LOCATION,
                        null(),
                        loc_buf.as_mut_ptr().cast(),
                        &mut loc_bytes,
                        null_mut(),
                    ) == 0
                    {
                        return Err("Redirect location missing.".into());
                    }
                    let loc_len = (loc_bytes as usize / 2).min(loc_buf.len());
                    let next = String::from_utf16_lossy(&loc_buf[..loc_len])
                        .trim_end_matches('\0')
                        .to_owned();
                    let next_url = cur_url
                        .join(&next)
                        .map_err(|_| "Unsupported redirect URL.".to_string())?;
                    cur_url = validate_public_https(next_url.as_str())?;
                    continue;
                }
                if status != 200 {
                    return Err(format!("Download server returned HTTP {status}."));
                }
                let mut content_len_buf = [0u16; 32];
                let mut content_len_bytes = (content_len_buf.len() * 2) as u32;
                let total = if WinHttpQueryHeaders(
                    req.0,
                    WINHTTP_QUERY_CONTENT_LENGTH,
                    null(),
                    content_len_buf.as_mut_ptr().cast(),
                    &mut content_len_bytes,
                    null_mut(),
                ) != 0
                {
                    let cl_len = (content_len_bytes as usize / 2).min(content_len_buf.len());
                    String::from_utf16_lossy(&content_len_buf[..cl_len])
                        .trim_end_matches('\0')
                        .trim()
                        .parse::<u64>()
                        .unwrap_or(0)
                } else {
                    0
                };
                if total > MAX_DOWNLOAD_BYTES {
                    return Err("Installer exceeds the 16 GB size limit.".into());
                }
                let mut out = File::create(&part_path)
                    .map_err(|_| "Could not create the installer file on disk.".to_string())?;
                let mut buf = vec![0u8; 65_536];
                let mut done = 0u64;
                let stream_started = Instant::now();
                let mut last_emit = Instant::now();
                let mut window_bytes = 0u64;
                let mut disk_ns = 0u128;
                if let Ok(mut guard) = jobs.lock()
                    && let Some(j) = guard.iter_mut().find(|j| j.id == job_id)
                {
                    j.stage = "downloading".into();
                    j.stage_label = "Downloading installer".into();
                    j.total = total;
                }
                let _ = window.emit("orbit-downloads-changed", true);
                loop {
                    if cancel.load(Ordering::Acquire) {
                        return Err("Download cancelled.".into());
                    }
                    let mut read = 0u32;
                    if WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read) == 0 {
                        return Err("Installer download interrupted.".into());
                    }
                    if read == 0 {
                        break;
                    }
                    done += read as u64;
                    if done > MAX_DOWNLOAD_BYTES {
                        return Err("Installer exceeds the 16 GB size limit.".into());
                    }
                    let w_start = Instant::now();
                    out.write_all(&buf[..read as usize])
                        .map_err(|_| "Could not write installer data to disk.".to_string())?;
                    disk_ns += w_start.elapsed().as_nanos();
                    window_bytes += read as u64;
                    let dt = last_emit.elapsed().as_secs_f64();
                    if dt >= 0.35 {
                        let speed = (window_bytes as f64 / dt) as u64;
                        let disk_speed = if disk_ns > 0 {
                            ((window_bytes as f64) / (disk_ns as f64 / 1e9)).round() as u64
                        } else {
                            speed
                        };
                        window_bytes = 0;
                        disk_ns = 0;
                        last_emit = Instant::now();
                        if let Ok(mut guard) = jobs.lock()
                            && let Some(j) = guard.iter_mut().find(|j| j.id == job_id)
                        {
                            j.done = done;
                            j.total = total;
                            j.bytes_per_sec = speed;
                            j.disk_bytes_per_sec = disk_speed;
                            j.peak_bytes_per_sec = j.peak_bytes_per_sec.max(speed);
                            j.active_ms = stream_started.elapsed().as_millis() as u64;
                            j.at = now_ms();
                        }
                        let _ = window.emit("orbit-downloads-changed", true);
                    }
                }
                if let Ok(mut guard) = jobs.lock()
                    && let Some(j) = guard.iter_mut().find(|j| j.id == job_id)
                {
                    j.stage = "verifying".into();
                    j.stage_label = "Finalizing installer file".into();
                    j.done = done;
                    j.total = total;
                    j.active_ms = stream_started.elapsed().as_millis() as u64;
                }
                let _ = window.emit("orbit-downloads-changed", true);
                out.flush()
                    .map_err(|_| "Could not finalize installer file on disk.".to_string())?;
                drop(out);
                let bak_path = dest.with_extension(format!(
                    "{}.bak-{}",
                    dest.extension().and_then(|e| e.to_str()).unwrap_or("tmp"),
                    std::process::id()
                ));
                let had_existing = dest.exists();
                if had_existing {
                    let _ = fs::remove_file(&bak_path);
                    fs::rename(dest, &bak_path)
                        .map_err(|_| "Could not back up existing installer file.".to_string())?;
                }
                if let Err(err) = fs::rename(&part_path, dest) {
                    if had_existing {
                        let _ = fs::rename(&bak_path, dest);
                    }
                    return Err(format!("Could not move downloaded installer into place: {err}"));
                }
                if had_existing {
                    let _ = fs::remove_file(&bak_path);
                }
                return Ok(done);
            }
        }
        Err("Too many download redirects.".into())
    })();
    if res.is_err() {
        cleanup();
    }
    res
}

#[cfg(not(windows))]
fn stream_https_installer(
    _initial_url: &str,
    _dest: &Path,
    _job_id: &str,
    _cancel: &AtomicBool,
    _jobs: &Mutex<Vec<DownloadJob>>,
    _window: &tauri::WebviewWindow,
) -> Result<u64, String> {
    Err("Installer downloads are available on Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_https_installer_urls_strictly() {
        assert!(validate_installer_url("http://example.com/setup.exe").is_err());
        assert!(validate_installer_url("https://localhost/setup.exe").is_err());
        assert!(validate_installer_url("https://127.0.0.1/setup.msi").is_err());
        assert!(validate_installer_url("https://example.com/page.html").is_err());
        let (u, name, ext) = validate_installer_url("https://cdn.example.org/files/MyGame_Setup.exe?v=1").unwrap();
        assert_eq!(ext, "exe");
        assert_eq!(name, "MyGame_Setup.exe");
        assert!(u.starts_with("https://cdn.example.org/"));
    }
}

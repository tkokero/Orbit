use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::Mutex,
    time::{Duration, Instant},
};
use windows_sys::Win32::Networking::WinHttp::*;

const UNTRUSTED: &str =
    "No trusted local Steam connection. Start Steam with its experimental connection enabled.";
const UNAVAILABLE: &str = "Steam did not respond to the local connection.";
const SMOKE: &str = "Live Steam controls are disabled in validation.";
const LIMIT: usize = 2 * 1024 * 1024;
const SNAPSHOT: &str = r#"(async()=>{
    let items=[], overview=null, move=null, gotItems=false, gotOverview=false, timer;
    const subs=[];
    let ready;
    const waiting=new Promise(resolve=>ready=resolve);
    const check=()=>{if(gotItems&&gotOverview)ready()};
    try {
        subs.push(SteamClient.Downloads.RegisterForDownloadItems((_active,rows)=>{items=rows;gotItems=true;check()}));
        subs.push(SteamClient.Downloads.RegisterForDownloadOverview(row=>{overview=row;gotOverview=true;check()}));
        subs.push(SteamClient.InstallFolder.RegisterForMoveContentProgress(row=>{move=row}));
        await Promise.race([waiting,new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error("Steam queue unavailable")),1200)})]);
        return {items,overview,move};
    } finally {
        clearTimeout(timer);
        subs.forEach(s=>s?.unregister?.());
    }
})()"#;
const FOLDERS: &str = "SteamClient.InstallFolder.GetInstallFolders()";

#[allow(dead_code)]
pub fn open_downloads(smoke: bool) -> Result<(), String> {
    crate::social::open_target("steam://open/downloads", smoke)
}

#[derive(Default)]
pub struct SteamControls {
    serial: Mutex<HashMap<&'static str, (PathBuf, Instant, Value)>>,
}

impl SteamControls {
    pub fn status(
        &self,
        root: Option<&Path>,
        apps: Value,
        include_folders: bool,
        smoke: bool,
    ) -> Value {
        let restart_available = root.is_some_and(|r| r.join("steam.exe").is_file());
        let read = || {
            let downloads = self.queue(root, smoke)?;
            let folders = if include_folders {
                let mut cache = self.serial.lock().map_err(|_| UNAVAILABLE.to_string())?;
                read_cached(&mut cache, root, "folders", FOLDERS, 5)?
            } else {
                json!([])
            };
            Ok::<_, String>(
                json!({"connected":true,"apps":apps,"folders":folders,"downloads":downloads,
                "installationControls":true,"restartAvailable":restart_available}),
            )
        };
        read().unwrap_or_else(|message| {
            json!({"connected":false,"apps":[],"folders":[],"message":message,
            "installationControls":false,"restartAvailable":restart_available})
        })
    }

    pub fn queue(&self, root: Option<&Path>, smoke: bool) -> Result<Value, String> {
        if smoke {
            return Err(SMOKE.into());
        }
        let mut cache = self.serial.lock().map_err(|_| UNAVAILABLE.to_string())?;
        read_cached(&mut cache, root, "queue", SNAPSHOT, 1)
    }

    pub fn quick_queue(&self, root: Option<&Path>, smoke: bool) -> Option<Value> {
        if smoke {
            return None;
        }
        let addr: std::net::SocketAddr = "127.0.0.1:8080".parse().ok()?;
        std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(45)).ok()?;
        self.queue(root, smoke).ok()
    }

    pub fn control(
        &self,
        root: Option<&Path>,
        input: &Value,
        apps: &Value,
        smoke: bool,
    ) -> Result<Value, String> {
        if smoke {
            return Err(SMOKE.into());
        }
        let action = input["action"].as_str().ok_or("Unknown Steam control.")?;
        let code = control_expression(action, input, apps)?;
        let root = root.ok_or("Steam could not be located.")?;
        let mut cache = self.serial.lock().map_err(|_| UNAVAILABLE.to_string())?;
        cache.clear();
        evaluate(root, &code)?;
        if !matches!(
            action,
            "pause" | "resume" | "queue" | "priority" | "unschedule" | "install"
        ) {
            return Ok(json!({"message":"Request sent to Steam."}));
        }
        let mut downloads = Value::Null;
        let mut resumed = false;
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(250));
            }
            downloads = normalize_snapshot(evaluate(root, SNAPSHOT)?);
            if action == "install"
                && !resumed
                && downloads["items"]
                    .as_array()
                    .and_then(|rows| rows.iter().find(|r| r["appid"] == input["appId"]))
                    .is_some_and(|r| truth(&r["paused"]))
                && let Ok(resume_code) = control_expression("resume", input, apps)
            {
                resumed = true;
                let _ = evaluate(root, &resume_code);
                continue;
            }
            if let Some(message) = verified_message(action, input, &downloads) {
                cache.insert(
                    "queue",
                    (root.to_owned(), Instant::now(), downloads.clone()),
                );
                return Ok(json!({"message":message,"downloads":downloads}));
            }
        }
        Err(match action {
            "pause" => "Steam has not paused this download yet. Try again.",
            "unschedule" => "Steam has not removed this download yet. Try again.",
            _ if truth(&downloads["overview"]["paused"]) => {
                "Steam still reports downloads as paused."
            }
            _ => "Steam has not queued this game yet. Check Steam for prompts and retry.",
        }
        .into())
    }
}

fn read_cached(
    cache: &mut HashMap<&'static str, (PathBuf, Instant, Value)>,
    root: Option<&Path>,
    key: &'static str,
    expression: &str,
    ttl: u64,
) -> Result<Value, String> {
    let root = root.ok_or("Steam could not be located.")?;
    if let Some((previous, time, value)) = cache.get(key) {
        if previous == root && time.elapsed() < Duration::from_secs(ttl) {
            return Ok(value.clone());
        }
    }
    let value = evaluate(root, expression)?;
    let value = if key == "queue" {
        normalize_snapshot(value)
    } else if value.is_array() {
        value
    } else {
        return Err("Steam returned an invalid library folder list.".into());
    };
    cache.insert(key, (root.to_owned(), Instant::now(), value.clone()));
    Ok(value)
}

fn validated_int(value: &Value, min: u64, max: u64) -> Result<u64, String> {
    value
        .as_u64()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| "Invalid Steam control value.".into())
}

fn control_expression(action: &str, input: &Value, apps: &Value) -> Result<String, String> {
    let app_id = || {
        let id = validated_int(&input["appId"], 1, i32::MAX as u64)?;
        if !apps
            .as_array()
            .is_some_and(|apps| apps.iter().any(|app| app["appId"].as_u64() == Some(id)))
        {
            return Err("Choose a Steam game in your library.".to_string());
        }
        Ok(id)
    };
    let call = match action {
        "pause" | "resume" | "queue" | "up" | "down" | "unschedule" => {
            let name = match action {
                "pause" => "PauseAppUpdate",
                "resume" => "ResumeAppUpdate",
                "queue" => "QueueAppUpdate",
                "up" => "MoveAppUpdateUp",
                "down" => "MoveAppUpdateDown",
                _ => "RemoveFromDownloadList",
            };
            format!(r#"SteamClient.Downloads.{name}({},"0")"#, app_id()?)
        }
        "priority" => {
            let id = app_id()?;
            let index = validated_int(&input["index"], 0, 10000)?;
            if index == 0 {
                format!(
                    r#"(async()=>{{await SteamClient.Downloads.SetQueueIndex({id},0,"0");await SteamClient.Downloads.ResumeAppUpdate({id},"0");}})()"#
                )
            } else {
                format!(r#"SteamClient.Downloads.SetQueueIndex({id},{index},"0")"#)
            }
        }
        "pauseAll" => r#"SteamClient.Downloads.EnableAllDownloads(false,"0")"#.into(),
        "resumeAll" => r#"SteamClient.Downloads.EnableAllDownloads(true,"0")"#.into(),
        "bandwidth" => {
            let limit = validated_int(&input["kbps"], 0, 100000000)?;
            format!(r#"SteamClient.Console.ExecCommand("set_download_throttle {limit}")"#)
        }
        "install" => {
            if input["confirmed"] != true {
                return Err("Confirm this Steam operation first.".into());
            }
            let id = app_id()?;
            let folder = validated_int(&input["folder"], 0, 10000)?;
            format!(r#"SteamClient.Console.ExecCommand("app_install {id} {folder}")"#)
        }
        "move" => {
            if input["confirmed"] != true {
                return Err("Confirm this Steam operation first.".into());
            }
            let id = app_id()?;
            let folder = validated_int(&input["folder"], 0, 10000)?;
            format!(r#"SteamClient.InstallFolder.MoveInstallFolderForApp({id},{folder})"#)
        }
        "cancelMove" => r#"SteamClient.InstallFolder.CancelMove()"#.into(),
        "uninstall" => {
            if input["confirmed"] != true {
                return Err("Confirm this Steam operation first.".into());
            }
            let id = app_id()?;
            format!(r#"SteamClient.Console.ExecCommand("app_uninstall {id}")"#)
        }
        "addFolder" => {
            let folder_path = input["path"]
                .as_str()
                .filter(|p| Path::new(p).is_absolute())
                .ok_or("Choose an absolute Steam library folder.")?;
            format!(
                r#"SteamClient.InstallFolder.AddInstallFolder({})"#,
                serde_json::to_string(folder_path).unwrap_or_default()
            )
        }
        _ => return Err("Unknown Steam control.".into()),
    };
    Ok(format!("(async()=>await ({call}))()"))
}

fn verified_message(action: &str, input: &Value, downloads: &Value) -> Option<&'static str> {
    let row = downloads["items"]
        .as_array()?
        .iter()
        .find(|row| row["appid"] == input["appId"]);
    match action {
        "unschedule" if row.is_none_or(|row| truth(&row["completed"])) => {
            Some("Download removed from the queue.")
        }
        "pause" if row.is_some_and(|row| truth(&row["paused"])) => Some("Download paused."),
        "pause" | "unschedule" => None,
        _ => {
            let row = row?;
            let active = truth(&row["active"]);
            let paused = truth(&row["paused"]);
            let index = row["queue_index"].as_i64()?;
            let verified = if action == "priority" {
                row["queue_index"] == input["index"] && (index != 0 || !paused)
            } else {
                !paused && (active || index >= 0)
            };
            verified.then_some(if active {
                "Download started."
            } else {
                "Game queued for download."
            })
        }
    }
}

fn truth(value: &Value) -> bool {
    value.as_bool().unwrap_or(false)
}

fn number(value: &Value) -> f64 {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|n| n.is_finite() && *n >= 0.0)
        .unwrap_or_default()
}

fn app_id(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|id| *id > 0)
}

fn local(value: &Value) -> bool {
    let id = &value["remote_client_id"];
    id.is_null() || id.as_u64() == Some(0) || id.as_str() == Some("0")
}

fn normalize_snapshot(raw: Value) -> Value {
    let empty = Value::Null;
    let overview = if let Some(rows) = raw["overview"].as_array() {
        rows.iter().find(|row| local(row)).unwrap_or(&empty)
    } else if local(&raw["overview"]) {
        &raw["overview"]
    } else {
        &empty
    };
    let current_app = app_id(&overview["update_appid"]);
    let paused_all = truth(&overview["paused"]);
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for group in raw["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| local(row))
    {
        let rows = group["item_data"]
            .as_array()
            .map(|v| v.as_slice())
            .unwrap_or_else(|| std::slice::from_ref(group));
        for row in rows {
            let Some(id) = app_id(&row["appid"]).filter(|id| seen.insert(*id)) else {
                continue;
            };
            let paused = truth(&row["paused"]) || paused_all;
            let current = Some(id) == current_app;
            let completed = truth(&row["completed"]);
            let active = !paused
                && !completed
                && (truth(&row["active"]) || (current && overview["update_state"] != "None"));
            let bytes = |key: &str, field: &str| {
                if current && !overview["progress"][2].is_null() {
                    number(&overview["progress"][2][field])
                } else if row[key].is_null() {
                    row["update_type_info"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|part| number(&part["progress"][2][field]))
                        .sum()
                } else {
                    number(&row[key])
                }
            };
            let done = bytes("downloaded_bytes", "bytes_in_progress");
            let total = bytes("total_bytes", "bytes_total");
            let moving = active && current;
            let update_state = overview["update_state"].as_str().map(str::to_owned);
            let staged_done: f64 = row["update_type_info"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|part| part["type"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("staging") || t.eq_ignore_ascii_case("patching")))
                .map(|part| number(&part["progress"][2]["bytes_in_progress"]))
                .unwrap_or(0.0);
            let staged_total: f64 = row["update_type_info"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|part| part["type"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("staging") || t.eq_ignore_ascii_case("patching")))
                .map(|part| number(&part["progress"][2]["bytes_total"]))
                .unwrap_or(0.0);
            let (stage, stage_label) = if completed {
                ("completed", "Download complete")
            } else if paused {
                ("paused", "Download paused")
            } else if !moving {
                ("queued", "Waiting in queue")
            } else {
                let low = update_state.as_deref().unwrap_or("").to_ascii_lowercase();
                if low.contains("verif") || low.contains("validat") {
                    ("verifying", "Verifying game files")
                } else if low.contains("alloc") {
                    ("allocating", "Allocating disk space")
                } else if low.contains("patch") {
                    ("patching", "Patching game files")
                } else if low.contains("unpack") || low.contains("stag") || (staged_total > 0.0 && done >= total && total > 0.0) {
                    ("installing", "Installing and unpacking files")
                } else {
                    ("downloading", "Downloading game files")
                }
            };
            items.push(json!({
                "appid":id,"active":active,"paused":paused,"completed":completed,
                "queue_index":row["queue_index"].as_i64().unwrap_or(-1),
                "downloaded_bytes":done,"total_bytes":total,
                "installedBytes":(staged_total>0.0).then_some(staged_done),
                "installTotalBytes":(staged_total>0.0).then_some(staged_total),
                "percent":(total>0.0).then(|| ((100.0*done/total).min(100.0)*100.0).round()/100.0),
                "rate":if moving { number(&overview["update_network_bytes_per_second"]) } else {0.0},
                "diskRate":if moving { number(&overview["update_disc_bytes_per_second"]) } else {0.0},
                "etaSeconds":overview["overall_estimated_time_remaining_sec"].as_f64()
                    .filter(|eta| moving && *eta>=0.0),
                "updateState":update_state,
                "stage":stage,
                "stageLabel":stage_label,
                "confirmed":true,
                "telemetrySource":"steam_cef"
            }));
        }
    }
    items.sort_by_key(|row| {
        let index = row["queue_index"].as_i64().unwrap_or(-1);
        (
            !truth(&row["active"]),
            if index >= 0 { index } else { i64::MAX },
            truth(&row["paused"]),
            row["appid"].as_u64(),
        )
    });
    json!({"items":items,"overview":{"paused":paused_all,"update_appid":current_app.unwrap_or(0),
        "rate":number(&overview["update_network_bytes_per_second"])},
        "move":if app_id(&raw["move"]["appid"]).is_some() {&raw["move"]} else {&empty}})
}

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetExtendedTcpTable(
        table: *mut c_void,
        size: *mut u32,
        sort: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(
        process: *mut c_void,
        flags: u32,
        file: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn CloseHandle(object: *mut c_void) -> i32;
}

fn listener_owners(family: u32) -> Result<HashSet<u32>, String> {
    const OWNER_PID_LISTENER: u32 = 3;
    let mut size = 0;
    // The first call obtains the buffer size, including the entry count.
    unsafe { GetExtendedTcpTable(null_mut(), &mut size, 0, family, OWNER_PID_LISTENER, 0) };
    for _ in 0..3 {
        if !(4..=LIMIT as u32).contains(&size) {
            break;
        }
        let mut table = vec![0u32; (size as usize).div_ceil(4)];
        // u32 alignment matches the table header and each DWORD entry.
        let result = unsafe {
            GetExtendedTcpTable(
                table.as_mut_ptr().cast(),
                &mut size,
                0,
                family,
                OWNER_PID_LISTENER,
                0,
            )
        };
        if result == 122 {
            continue;
        }
        if result != 0 {
            break;
        }
        let (width, port_index, pid_index) = if family == 2 { (6, 2, 5) } else { (14, 5, 13) };
        let mut owners = HashSet::new();
        let count = table[0] as usize;
        if count > (table.len() - 1) / width {
            break;
        }
        for row in table[1..][..count * width].chunks_exact(width) {
            if u16::from_be(row[port_index] as u16) != 8080 {
                continue;
            }
            let loopback = if family == 2 {
                row[1].to_ne_bytes() == [127, 0, 0, 1]
            } else {
                row[..4] == [0, 0, 0, u32::from_ne_bytes([0, 0, 0, 1])]
            };
            if !loopback || row[pid_index] == 0 {
                return Err(UNTRUSTED.into());
            }
            owners.insert(row[pid_index]);
        }
        return Ok(owners);
    }
    Err(UNTRUSTED.into())
}

fn process_path(pid: u32) -> Option<PathBuf> {
    let mut file = vec![0u16; 32768];
    let mut size = file.len() as u32;
    // Open a query-only process handle. No process control rights are requested.
    let process = unsafe { OpenProcess(0x1000, 0, pid) };
    if process.is_null() {
        return None;
    }
    let result = unsafe { QueryFullProcessImageNameW(process, 0, file.as_mut_ptr(), &mut size) };
    unsafe { CloseHandle(process) };
    (result != 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&file[..size as usize])))
}

fn verify_listeners(root: &Path, require_ipv6: bool) -> Result<(), String> {
    let root = root.canonicalize().map_err(|_| UNTRUSTED)?;
    let ipv4 = listener_owners(2)?;
    let ipv6 = listener_owners(23)?;
    if ipv4.is_empty() || (require_ipv6 && ipv6.is_empty()) {
        return Err(UNTRUSTED.into());
    }
    for owner in ipv4.union(&ipv6) {
        let file = process_path(*owner)
            .and_then(|path| path.canonicalize().ok())
            .ok_or(UNTRUSTED)?;
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let inside = file
            .components()
            .zip(root.components())
            .all(|(file, root)| {
                file.as_os_str()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&root.as_os_str().to_string_lossy())
            })
            && file.components().count() > root.components().count();
        if !(inside
            && (name.eq_ignore_ascii_case("steam.exe")
                || name.eq_ignore_ascii_case("steamwebhelper.exe")))
        {
            return Err(UNTRUSTED.into());
        }
    }
    Ok(())
}

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self, String> {
        if handle.is_null() {
            Err(UNAVAILABLE.into())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn steam_request(
    session: &Handle,
    host: &str,
    path: &str,
    upgrade: bool,
) -> Result<(Handle, Handle), String> {
    let host = wide(host);
    let path = wide(path);
    // Requests never use a proxy, redirects, cookies, or network credentials.
    unsafe {
        let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), 8080, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            wide("GET").as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            0,
        ))?;
        let disabled =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        if WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&raw const disabled).cast(),
            4,
        ) == 0
            || (upgrade
                && WinHttpSetOption(request.0, WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, null(), 0)
                    == 0)
            || WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(UNAVAILABLE.into());
        }
        let mut status = 0u32;
        let mut size = 4u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        ) == 0
            || status != if upgrade { 101 } else { 200 }
        {
            return Err(UNAVAILABLE.into());
        }
        Ok((connection, request))
    }
}

fn local_debugger_path(targets: &Value) -> Result<(&'static str, String), String> {
    let target = targets
        .as_array()
        .and_then(|rows| {
            rows.iter()
                .find(|row| row["type"] == "page" && row["title"] == "SharedJSContext")
        })
        .ok_or("Steam's shared context is unavailable.")?;
    let url = target["webSocketDebuggerUrl"]
        .as_str()
        .and_then(|url| tauri::Url::parse(url).ok())
        .ok_or(UNTRUSTED)?;
    let host = match url.host_str() {
        Some("127.0.0.1" | "localhost") => "127.0.0.1",
        Some("[::1]") => "[::1]",
        _ => return Err(UNTRUSTED.into()),
    };
    if url.scheme() != "ws"
        || url.port() != Some(8080)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(UNTRUSTED.into());
    }
    let suffix = url
        .path()
        .strip_prefix("/devtools/page/")
        .ok_or(UNTRUSTED)?;
    if suffix.is_empty()
        || suffix.len() > 128
        || !suffix
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
    {
        return Err(UNTRUSTED.into());
    }
    Ok((host, url.path().to_owned()))
}

fn evaluate(root: &Path, expression: &str) -> Result<Value, String> {
    verify_listeners(root, false)?;
    let deadline = Instant::now() + Duration::from_secs(6);
    // Only this module can supply expressions. Renderer values enter fixed templates as bounded integers.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            wide("Orbit").as_ptr(),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            0,
        ))?;
        if WinHttpSetTimeouts(session.0, 1500, 1500, 1500, 2000) == 0 {
            return Err(UNAVAILABLE.into());
        }
        let (_connection, request) = steam_request(&session, "127.0.0.1", "/json/list", false)?;
        let mut body = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            let mut read = 0;
            if WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            ) == 0
                || Instant::now() >= deadline
                || body.len() + read as usize > LIMIT
            {
                return Err(UNAVAILABLE.into());
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buffer[..read as usize]);
        }
        let targets = serde_json::from_slice(&body).map_err(|_| UNAVAILABLE)?;
        let (host, path) = local_debugger_path(&targets)?;
        verify_listeners(root, host == "[::1]")?;
        let (_connection, request) = steam_request(&session, host, &path, true)?;
        let socket = Handle::new(WinHttpWebSocketCompleteUpgrade(request.0, 0))?;
        verify_listeners(root, host == "[::1]")?;
        let mut command = serde_json::to_vec(&json!({"id":1,"method":"Runtime.evaluate","params":{
            "expression":expression,"awaitPromise":true,"returnByValue":true
        }}))
        .map_err(|_| UNAVAILABLE)?;
        if WinHttpWebSocketSend(
            socket.0,
            WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
            command.as_mut_ptr().cast(),
            command.len() as u32,
        ) != 0
        {
            return Err(UNAVAILABLE.into());
        }
        body.clear();
        while Instant::now() < deadline {
            let mut read = 0;
            let mut kind = WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE;
            if WinHttpWebSocketReceive(
                socket.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
                &mut kind,
            ) != 0
                || body.len() + read as usize > LIMIT
            {
                return Err(UNAVAILABLE.into());
            }
            if kind != WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE
                && kind != WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE
            {
                return Err(UNAVAILABLE.into());
            }
            body.extend_from_slice(&buffer[..read as usize]);
            if kind == WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE {
                let reply: Value = serde_json::from_slice(&body).map_err(|_| UNAVAILABLE)?;
                body.clear();
                if reply["id"] == 1 {
                    if !reply["error"].is_null() || !reply["result"]["exceptionDetails"].is_null() {
                        return Err(
                            "Steam rejected this request. Open Steam to check its status.".into(),
                        );
                    }
                    return Ok(reply["result"]["result"]["value"].clone());
                }
            }
        }
    }
    Err(UNAVAILABLE.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_steam_apps_and_bounded_control_values_are_accepted() {
        let apps = json!([{"appId":440}]);
        assert!(
            control_expression("priority", &json!({"appId":440,"index":0}), &apps)
                .unwrap()
                .contains("ResumeAppUpdate(440")
        );
        assert!(control_expression("pause", &json!({"appId":441}), &apps).is_err());
        assert!(control_expression("bandwidth", &json!({"kbps":"0); bad()"}), &apps).is_err());
        assert!(control_expression("uninstall", &json!({"appId":440}), &apps).is_err());
        assert!(
            control_expression("uninstall", &json!({"appId":440,"confirmed":true}), &apps)
                .unwrap()
                .contains("ExecCommand(\"app_uninstall 440\")")
        );
    }

    #[test]
    fn debugger_targets_are_fixed_to_local_steam_paths() {
        for (url, accepted) in [
            ("ws://127.0.0.1:8080/devtools/page/123", true),
            ("ws://localhost:8080/devtools/page/abc", true),
            ("ws://[::1]:8080/devtools/page/abc", true),
            ("ws://localhost:8081/devtools/page/abc", false),
            ("ws://name@localhost:8080/devtools/page/abc", false),
            ("ws://localhost:8080/admin", false),
            ("ws://example.test:8080/devtools/page/abc", false),
        ] {
            assert_eq!(
                local_debugger_path(
                    &json!([{"type":"page","title":"SharedJSContext","webSocketDebuggerUrl":url}])
                )
                .is_ok(),
                accepted
            );
        }
    }

    #[test]
    fn queue_normalization_ignores_remote_clients_and_verifies_current_progress() {
        let raw = json!({"overview":[{"remote_client_id":"8","paused":true},{"remote_client_id":"0",
            "update_appid":"440","update_state":"Downloading","progress":[null,null,{"bytes_in_progress":25,"bytes_total":100}]}],
            "items":[{"remote_client_id":8,"item_data":[{"appid":7}]},{"remote_client_id":"0","item_data":[
            {"appid":440,"queue_index":0},{"appid":441,"queue_index":1}]}]});
        let value = normalize_snapshot(raw);
        assert_eq!(value["items"].as_array().unwrap().len(), 2);
        assert_eq!(value["items"][0]["percent"], 25.0);
        assert_eq!(
            verified_message("priority", &json!({"appId":440,"index":0}), &value),
            Some("Download started.")
        );
        assert_eq!(
            verified_message("pause", &json!({"appId":440}), &value),
            None
        );
    }
}

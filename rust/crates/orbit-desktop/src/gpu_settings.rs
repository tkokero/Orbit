//! NVIDIA App MCP bridge and per-game GPU preset management.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const READ_TOOL: &str = "nvapp_client_get_applications";
const SET_TOOL: &str = "nvapp_client_set_game_optimization";
const PRESETS: &[&str] = &["Performance", "Balanced", "Recommended", "Quality", "Revert"];
const CACHE_TTL_MS: u128 = 30 * 86_400_000;
const FUTURE_SKEW_MS: u128 = 300_000;
const PLAN_TTL_MS: u128 = 120_000;
const MAX_APPS: usize = 4096;
const MAX_CACHE_BYTES: u64 = 512 * 1024;
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn program_files() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
}

pub fn normalize_name(name: &str) -> String {
    name.chars()
        .filter(|&c| c != '®' && c != '™')
        .flat_map(|c| c.to_lowercase())
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn sha256_hex(value: &Value) -> String {
    let mut hasher = Sha256::new();
    let encoded = serde_json::to_vec(value).unwrap_or_default();
    hasher.update(encoded);
    format!("{:x}", hasher.finalize())
}

fn next_token() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("gpu-{}-{n}", std::process::id())
}

#[derive(Clone)]
struct CachedApp {
    game: String,
    display_name: String,
    is_creative: bool,
}

#[derive(Clone)]
struct PendingPlan {
    game_id: String,
    app: String,
    preset: String,
    fingerprint: String,
    expires: u128,
}

struct ActiveBridge {
    child: Arc<Mutex<Child>>,
    writing: bool,
    cancelled: Arc<AtomicBool>,
}

pub struct GpuGameSettings {
    folder: PathBuf,
    smoke: bool,
    cache: Mutex<Option<(u128, Vec<CachedApp>)>>,
    plans: Mutex<HashMap<String, PendingPlan>>,
    active: Mutex<Option<ActiveBridge>>,
    apply_lock: Mutex<()>,
}

impl GpuGameSettings {
    pub fn new(folder: PathBuf, smoke: bool) -> Self {
        Self {
            folder,
            smoke,
            cache: Mutex::new(None),
            plans: Mutex::new(HashMap::new()),
            active: Mutex::new(None),
            apply_lock: Mutex::new(()),
        }
    }

    fn nvidia_app_path() -> PathBuf {
        program_files().join(r"NVIDIA Corporation\NVIDIA App\CEF\NVIDIA App.exe")
    }

    fn nvidia_mcp_path() -> PathBuf {
        program_files().join(r"NVIDIA Corporation\NVIDIA App\McpServer\NvAppMcpServer.exe")
    }

    fn amd_app_path() -> PathBuf {
        program_files().join(r"AMD\CNext\CNext\RadeonSoftware.exe")
    }

    pub fn installed(&self) -> Value {
        if self.smoke {
            return json!({"nvidia": false, "amd": false});
        }
        json!({
            "nvidia": Self::nvidia_app_path().is_file(),
            "amd": Self::amd_app_path().is_file(),
        })
    }

    pub fn cancel_read(&self) {
        if let Ok(mut guard) = self.active.lock()
            && let Some(bridge) = guard.take()
        {
            if bridge.writing {
                *guard = Some(bridge);
                return;
            }
            bridge.cancelled.store(true, Ordering::Release);
            if let Ok(mut child) = bridge.child.lock() {
                let _ = child.kill();
            }
        }
    }

    pub fn open(&self, provider: &str) -> Result<Value, String> {
        let target = match provider {
            "nvidia" => Self::nvidia_app_path(),
            "amd" => Self::amd_app_path(),
            _ => return Err("This GPU app is not installed.".into()),
        };
        if self.smoke || !target.is_file() {
            return Err("This GPU app is not installed.".into());
        }
        let target_str = target.to_str().ok_or("This GPU app is not installed.")?;
        crate::social::open_target(target_str, self.smoke)?;
        Ok(json!({ "opened": true }))
    }

    fn load_disk_cache(&self) -> Option<(u128, Vec<CachedApp>)> {
        let file = self.folder.join("nvidia-games.json");
        let meta = fs::metadata(&file).ok()?;
        if !meta.is_file() || meta.len() > MAX_CACHE_BYTES {
            return None;
        }
        let parsed: Value = serde_json::from_slice(&fs::read(&file).ok()?).ok()?;
        if parsed["version"] != 1 {
            return None;
        }
        let at = u128::try_from(parsed["at"].as_u64()?).ok()?;
        let now = now_ms();
        if at > now + FUTURE_SKEW_MS || now.saturating_sub(at) >= CACHE_TTL_MS {
            return None;
        }
        let rows = parsed["applications"].as_array()?;
        if rows.len() > MAX_APPS {
            return None;
        }
        let mut apps = Vec::with_capacity(rows.len());
        for row in rows {
            let game = row["game"].as_str()?;
            let display_name = row["displayName"].as_str()?;
            if game.is_empty() || game.len() >= 300 || display_name.len() >= 300 {
                return None;
            }
            apps.push(CachedApp {
                game: game.to_owned(),
                display_name: display_name.to_owned(),
                is_creative: row["isCreativeApp"] == true,
            });
        }
        Some((at, apps))
    }

    fn save_disk_cache(&self, at: u128, apps: &[CachedApp]) {
        let _ = fs::create_dir_all(&self.folder);
        let payload = json!({
            "version": 1,
            "at": at as u64,
            "applications": apps.iter().map(|a| json!({
                "game": a.game,
                "displayName": a.display_name,
                "isCreativeApp": a.is_creative,
            })).collect::<Vec<_>>(),
        });
        if let Ok(bytes) = serde_json::to_vec(&payload) {
            let _ = fs::write(self.folder.join("nvidia-games.json"), bytes);
        }
    }

    fn call_mcp(&self, tool_name: &str, args: Value) -> Result<Value, String> {
        if tool_name != READ_TOOL && tool_name != SET_TOOL {
            return Err("This NVIDIA operation is not supported.".into());
        }
        let bridge_path = Self::nvidia_mcp_path();
        if self.smoke || !bridge_path.is_file() {
            return Err("Install or update NVIDIA App to use its game presets.".into());
        }
        let timeout_ms: u64 = if tool_name == SET_TOOL {
            45_000
        } else if !args["game"].is_null() {
            8_000
        } else {
            40_000
        };
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);

        let mut cmd = Command::new(&bridge_path);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd
            .spawn()
            .map_err(|_| "Could not connect to NVIDIA App.".to_string())?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or("NVIDIA App connection closed.")?;
        let stdout = child
            .stdout
            .take()
            .ok_or("NVIDIA App connection closed.")?;

        let writing = tool_name == SET_TOOL;
        let cancelled = Arc::new(AtomicBool::new(false));
        let child_arc = Arc::new(Mutex::new(child));
        if let Ok(mut guard) = self.active.lock() {
            *guard = Some(ActiveBridge {
                child: child_arc.clone(),
                writing,
                cancelled: cancelled.clone(),
            });
        }

        let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut total = 0usize;
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(n) => {
                        total += n;
                        if total > MAX_RESPONSE_BYTES {
                            let _ = tx.send(Err("NVIDIA App returned too much data.".into()));
                            break;
                        }
                        if tx.send(Ok(line)).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        let send_msg = |stdin: &mut std::process::ChildStdin, msg: &Value| -> Result<(), String> {
            let mut line = serde_json::to_vec(msg).map_err(|e| e.to_string())?;
            line.push(b'\n');
            stdin
                .write_all(&line)
                .and_then(|_| stdin.flush())
                .map_err(|_| "NVIDIA App connection closed.".to_string())
        };

        let mut seq = 0u64;
        let mut request = |stdin: &mut std::process::ChildStdin, method: &str, params: Value, is_write_call: bool| -> Result<Value, String> {
            seq += 1;
            let id = seq;
            send_msg(
                stdin,
                &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
            )?;
            loop {
                if cancelled.load(Ordering::Acquire) {
                    return Err("NVIDIA App connection closed.".into());
                }
                let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                    return Err(if is_write_call {
                        "NVIDIA did not confirm this change. Check NVIDIA App before retrying.".into()
                    } else {
                        "NVIDIA App took too long to respond. Try again, or open NVIDIA App to check its local access settings.".into()
                    });
                };
                let msg = rx
                    .recv_timeout(rem.min(Duration::from_millis(250)))
                    .map_err(|e| match e {
                        std::sync::mpsc::RecvTimeoutError::Timeout => {
                            if Instant::now() >= deadline {
                                if is_write_call {
                                    "NVIDIA did not confirm this change. Check NVIDIA App before retrying.".into()
                                } else {
                                    "NVIDIA App took too long to respond. Try again, or open NVIDIA App to check its local access settings.".into()
                                }
                            } else {
                                "__retry__".into()
                            }
                        }
                        std::sync::mpsc::RecvTimeoutError::Disconnected => {
                            "NVIDIA App is unavailable. Check that its local access is enabled in NVIDIA App Settings.".into()
                        }
                    });
                match msg {
                    Err(s) if s == "__retry__" => continue,
                    Err(e) => return Err(e),
                    Ok(Err(e)) => return Err(e),
                    Ok(Ok(line)) => {
                        let Ok(parsed) = serde_json::from_str::<Value>(&line) else {
                            continue;
                        };
                        if parsed["id"].as_u64() != Some(id) {
                            continue;
                        }
                        if !parsed["error"].is_null() {
                            let m = parsed["error"]["message"]
                                .as_str()
                                .unwrap_or("NVIDIA App request failed.")
                                .chars()
                                .take(1200)
                                .collect();
                            return Err(m);
                        }
                        return Ok(parsed["result"].clone());
                    }
                }
            }
        };

        let outcome = (|| -> Result<Value, String> {
            request(
                &mut stdin,
                "initialize",
                json!({
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": { "name": "Orbit", "version": "0.4.0" }
                }),
                false,
            )?;
            send_msg(
                &mut stdin,
                &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            )?;
            let tools_res = request(&mut stdin, "tools/list", json!({}), false)?;
            let tool = tools_res["tools"]
                .as_array()
                .and_then(|arr| arr.iter().find(|t| t["name"] == tool_name))
                .ok_or("This NVIDIA App version does not expose the required game operation.")?;
            if tool_name == READ_TOOL && tool["annotations"]["readOnlyHint"] != true {
                return Err("This NVIDIA App version does not expose the required game operation.".into());
            }
            if let Some(preset) = args["preset"].as_str()
                && !tool["inputSchema"]["properties"]["preset"]["enum"]
                    .as_array()
                    .is_some_and(|arr| arr.iter().any(|v| v == preset))
            {
                return Err("NVIDIA App does not support this preset.".into());
            }
            let call_result = request(
                &mut stdin,
                "tools/call",
                json!({"name": tool_name, "arguments": args}),
                writing,
            )?;
            parse_mcp_payload(&call_result)
        })();

        drop(stdin);
        if let Ok(mut guard) = self.active.lock() {
            *guard = None;
        }
        if let Ok(mut c) = child_arc.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
        outcome
    }

    fn catalog(&self, force: bool) -> Result<Vec<CachedApp>, String> {
        let now = now_ms();
        if !force {
            if let Ok(mut guard) = self.cache.lock() {
                if let Some((at, apps)) = guard.as_ref()
                    && now.saturating_sub(*at) < CACHE_TTL_MS
                {
                    return Ok(apps.clone());
                }
                if let Some((at, apps)) = self.load_disk_cache() {
                    *guard = Some((at, apps.clone()));
                    return Ok(apps);
                }
            }
        }
        let data = self.call_mcp(READ_TOOL, json!({}))?;
        let rows = data["applications"]
            .as_array()
            .filter(|arr| arr.len() <= MAX_APPS)
            .ok_or("NVIDIA returned an unsupported game list.")?;
        let mut apps = Vec::new();
        for row in rows {
            if let (Some(game), Some(display_name)) =
                (row["game"].as_str(), row["displayName"].as_str())
                && !game.is_empty()
                && game.len() < 300
            {
                apps.push(CachedApp {
                    game: game.to_owned(),
                    display_name: display_name.chars().take(300).collect(),
                    is_creative: row["isCreativeApp"] == true,
                });
            }
        }
        let saved_at = now_ms();
        self.save_disk_cache(saved_at, &apps);
        if let Ok(mut guard) = self.cache.lock() {
            *guard = Some((saved_at, apps.clone()));
        }
        Ok(apps)
    }

    fn matches(&self, apps: &[CachedApp], game: &Value) -> Vec<CachedApp> {
        let mut names = HashSet::new();
        if let Some(title) = game["title"].as_str() {
            names.insert(normalize_name(title));
        }
        let is_ow2 = game["id"] == "steam:2357570"
            || game["versions"]
                .as_array()
                .is_some_and(|vs| vs.iter().any(|v| v["source"] == "Steam" && v["appId"] == "2357570"));
        if is_ow2 {
            names.insert("overwatch2".into());
        }
        apps.iter()
            .filter(|a| {
                !a.is_creative
                    && (names.contains(&normalize_name(&a.game))
                        || names.contains(&normalize_name(&a.display_name)))
            })
            .cloned()
            .collect()
    }

    fn read_game(&self, id: &str, preset: Option<&str>) -> Result<Value, String> {
        let mut args = json!({ "game": id });
        if let Some(p) = preset
            && p != "Revert"
        {
            args["preset"] = json!(p);
        }
        let data = self.call_mcp(READ_TOOL, args)?;
        data["applications"]
            .as_array()
            .and_then(|arr| arr.iter().find(|a| a["game"] == id))
            .cloned()
            .ok_or_else(|| {
                "NVIDIA App no longer detects this game. Check again to refresh its game list."
                    .into()
            })
    }

    fn summarize(app: &Value) -> Value {
        let ac = &app["optimizationProfiles"]["ac"];
        let supported = app["opsSupported"] == true;
        let current_state = ac["currentState"].as_str().unwrap_or("UNKNOWN");
        let unavailable = ac["unavailableReason"].as_str();
        let presets: Vec<&str> = if supported && unavailable.is_none() {
            let avail: Vec<&str> = ac["availablePresets"]
                .as_array()
                .map(|arr| arr.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            PRESETS
                .iter()
                .copied()
                .filter(|&v| v == "Revert" || avail.contains(&v))
                .collect()
        } else {
            Vec::new()
        };
        let reason = if let Some(msg) = unavailable {
            json!(msg)
        } else if !supported {
            json!("NVIDIA App does not support optimization for this game.")
        } else if ac.is_null() {
            json!("NVIDIA App did not return a power profile.")
        } else {
            Value::Null
        };
        json!({
            "game": app["game"],
            "title": app["displayName"],
            "supported": supported,
            "currentState": current_state,
            "presets": presets,
            "reason": reason,
        })
    }

    pub fn game(&self, game: &Value, refresh: bool) -> Result<Value, String> {
        if game["kind"] != "game" {
            return Err("Choose a game.".into());
        }
        let installed = self.installed();
        if installed["nvidia"] != true {
            return Ok(json!({ "installed": installed, "nvidia": Value::Null }));
        }
        let catalog = self.catalog(refresh)?;
        let matches = self.matches(&catalog, game);
        if matches.len() != 1 {
            let note = if matches.is_empty() {
                "This game is not in NVIDIA’s saved game list. Check again to refresh it."
            } else {
                "More than one NVIDIA game matches. Choose it in NVIDIA App."
            };
            return Ok(json!({ "installed": installed, "nvidia": Value::Null, "note": note }));
        }
        let app = self.read_game(&matches[0].game, None)?;
        Ok(json!({ "installed": installed, "nvidia": Self::summarize(&app) }))
    }

    pub fn preview(&self, game: &Value, preset: &str) -> Result<Value, String> {
        if game["kind"] != "game" {
            return Err("Choose a game.".into());
        }
        if !PRESETS.contains(&preset) {
            return Err("Choose an available NVIDIA preset.".into());
        }
        let game_id = game["id"].as_str().ok_or("Choose a game.")?;
        let catalog = self.catalog(false)?;
        let matches = self.matches(&catalog, game);
        if matches.len() != 1 {
            return Err("Find this game in NVIDIA App first.".into());
        }
        let app_raw = self.read_game(&matches[0].game, Some(preset))?;
        let app = Self::summarize(&app_raw);
        if let Some(reason) = app["reason"].as_str() {
            return Err(reason.to_owned());
        }
        if !app["presets"]
            .as_array()
            .is_some_and(|arr| arr.iter().any(|p| p == preset))
        {
            return Err("This NVIDIA preset is unavailable.".into());
        }

        let now = now_ms();
        let token = next_token();
        let app_name = app["game"].as_str().unwrap_or_default().to_owned();
        let display = app["title"].clone();
        let current_state = app["currentState"].clone();
        let fingerprint = sha256_hex(&app);
        {
            let mut plans = self.plans.lock().map_err(|_| "GPU settings unavailable.")?;
            plans.retain(|_, p| p.game_id != game_id && p.expires >= now);
            while plans.len() >= 8 {
                if let Some(oldest) = plans.keys().next().cloned() {
                    plans.remove(&oldest);
                } else {
                    break;
                }
            }
            plans.insert(
                token.clone(),
                PendingPlan {
                    game_id: game_id.to_owned(),
                    app: app_name,
                    preset: preset.to_owned(),
                    fingerprint,
                    expires: now + PLAN_TTL_MS,
                },
            );
        }
        let notice = if preset == "Revert" {
            "This restores NVIDIA defaults for this game, not your previous custom settings."
        } else {
            "NVIDIA applies this preset to the game. It may change resolution and display mode. View the individual recommendations in NVIDIA App."
        };
        Ok(json!({
            "token": token,
            "game": display,
            "preset": preset,
            "currentState": current_state,
            "notice": notice,
            "individualValuesAvailable": false,
        }))
    }

    pub fn apply(
        &self,
        game: &Value,
        token: &str,
        assert_closed: &dyn Fn() -> Result<(), String>,
    ) -> Result<Value, String> {
        let _lock = self
            .apply_lock
            .lock()
            .map_err(|_| "GPU settings busy.")?;
        let game_id = game["id"].as_str().ok_or("Choose a game.")?;
        let now = now_ms();
        let plan = {
            let mut plans = self.plans.lock().map_err(|_| "GPU settings unavailable.")?;
            plans.remove(token)
        };
        let Some(p) = plan else {
            return Err("This NVIDIA review expired. Review the preset again.".into());
        };
        if p.game_id != game_id || p.expires < now {
            return Err("This NVIDIA review expired. Review the preset again.".into());
        }
        assert_closed()?;
        let catalog = self.catalog(false)?;
        let matches = self.matches(&catalog, game);
        if matches.len() != 1 {
            return Err("Find this game in NVIDIA App first.".into());
        }
        let app_raw = self.read_game(&matches[0].game, Some(&p.preset))?;
        let app = Self::summarize(&app_raw);
        if app["game"].as_str() != Some(p.app.as_str())
            || sha256_hex(&app) != p.fingerprint
            || !app["reason"].is_null()
            || !app["presets"]
                .as_array()
                .is_some_and(|arr| arr.iter().any(|v| v == p.preset.as_str()))
        {
            return Err("NVIDIA settings changed. Review the preset again.".into());
        }
        assert_closed()?;
        let result = self.call_mcp(
            SET_TOOL,
            json!({"game": p.app, "preset": p.preset, "powerSource": "AC"}),
        )?;
        let message: String = result["message"]
            .as_str()
            .or_else(|| result["result"].as_str())
            .unwrap_or("NVIDIA returned a response. Check NVIDIA App for the result.")
            .chars()
            .take(1200)
            .collect();
        let confirmed = result["success"] == true || result["status"] == "success";
        Ok(json!({
            "message": message,
            "confirmed": confirmed,
            "preset": p.preset,
        }))
    }
}

fn parse_mcp_payload(result: &Value) -> Result<Value, String> {
    if result["isError"] == true {
        let structured = &result["structuredContent"];
        let detail = if structured["error"].is_null() {
            structured
        } else {
            &structured["error"]
        };
        let msg = detail["message"]
            .as_str()
            .or_else(|| {
                result["content"]
                    .as_array()
                    .and_then(|arr| arr.iter().find(|c| c["type"] == "text"))
                    .and_then(|c| c["text"].as_str())
            })
            .unwrap_or("NVIDIA App rejected the request.");
        return Err(msg.chars().take(1200).collect());
    }
    if result["structuredContent"].is_object() {
        return Ok(result["structuredContent"].clone());
    }
    if let Some(items) = result["content"].as_array() {
        for item in items {
            if item["type"] == "text"
                && let Some(txt) = item["text"].as_str()
                && let Ok(parsed) = serde_json::from_str::<Value>(txt)
            {
                return Ok(parsed);
            }
        }
        let joined: String = items
            .iter()
            .filter(|c| c["type"] == "text")
            .filter_map(|c| c["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n")
            .chars()
            .take(1200)
            .collect();
        if !joined.is_empty() {
            return Ok(json!({ "message": joined }));
        }
    }
    Ok(json!({ "message": "NVIDIA returned no confirmation. Check NVIDIA App." }))
}

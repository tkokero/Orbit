//! Isolated preview profiles. Existing Electron profiles are never writable targets.
use serde_json::{Map, Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
static SERIAL: AtomicU64 = AtomicU64::new(0);
pub const UI_VALUE_LIMIT: usize = 4 * 1024 * 1024;
pub const UI_TOTAL_LIMIT: usize = 8 * 1024 * 1024;
pub struct Profile {
    pub root: PathBuf,
    pub library: Value,
    pub ui: Value,
    pub cache: Value,
    pub history: crate::history::History,
    pub discovery: crate::discovery::DiscoveryResult,
    pub playtime: Value,
    pub announcements: crate::announcements::Announcements,
}
pub(crate) fn regular(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() {
        return Err("Profile links are not accepted.".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("Profile reparse points are not accepted.".into());
        }
    }
    Ok(())
}
pub(crate) fn read_json(
    root: &Path,
    name: &str,
    limit: u64,
    fallback: Value,
) -> Result<Value, String> {
    let p = root.join(name);
    if !p.exists() {
        return Ok(fallback);
    }
    regular(&p)?;
    let file = File::open(&p).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err(format!("{name} is not a file."));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(format!("{name} exceeds its limit. Original data was kept."));
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| format!("Could not read {name}: {e}. Original data was kept."))
}
pub fn allowed_ui_key(key: &str) -> bool {
    key.starts_with("orbit-")
        && key.len() >= 7
        && key.len() <= 76
        && !key.starts_with("orbit-dev")
        && !key.starts_with("orbit-update-preview")
        && key
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}
pub fn validate_ui(ui: &Value) -> Result<(), String> {
    if ui["schemaVersion"] != 1 || !ui["values"].is_object() {
        return Err("Unsupported interface preferences. Original data was kept.".into());
    }
    let mut total = 0;
    for (key, value) in ui["values"].as_object().unwrap() {
        if !allowed_ui_key(key) {
            return Err("Invalid interface preference key. Original data was kept.".into());
        }
        let text = value
            .as_str()
            .ok_or("Interface preferences must be strings.")?;
        // Match JavaScript UTF-16 storage limits, including non-ASCII saved choices.
        let size = text.encode_utf16().count();
        if size > UI_VALUE_LIMIT {
            return Err("An interface preference exceeds its limit.".into());
        }
        total += size;
        if total > UI_TOTAL_LIMIT {
            return Err("Saved interface settings exceed their limit.".into());
        }
        if key == "orbit-themes-v1" {
            let themes: Value = serde_json::from_str(text)
                .map_err(|_| "Invalid saved themes. Original data was kept.")?;
            if !themes.is_object() {
                return Err("Invalid saved themes. Original data was kept.".into());
            }
        }
    }
    Ok(())
}
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    f.write_all(bytes)
        .and_then(|_| f.sync_all())
        .map_err(|e| e.to_string())
}
pub(crate) fn replace_json(root: &Path, name: &str, value: &Value) -> Result<(), String> {
    let destination = root.join(name);
    let backup = root.join(format!("{name}.bak"));
    for file in [&destination, &backup] {
        if file.exists() {
            regular(file)?;
        }
    }
    let tag = format!(
        "{}-{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    );
    let tmp = root.join(format!("{name}.tmp-{tag}"));
    let bak_tmp = root.join(format!("{name}.bak.tmp-{tag}"));
    let result = (|| {
        write_new(
            &tmp,
            &serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
        )?;
        if destination.exists() {
            write_new(
                &bak_tmp,
                &fs::read(&destination).map_err(|e| e.to_string())?,
            )?;
            fs::rename(&bak_tmp, &backup).map_err(|e| e.to_string())?;
        }
        fs::rename(&tmp, &destination).map_err(|e| e.to_string())
    })();
    let _ = fs::remove_file(tmp);
    let _ = fs::remove_file(bak_tmp);
    result
}
fn path_identity(path: &Path) -> String {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
        .to_string_lossy()
        .trim_start_matches("\\\\?\\")
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}
fn live_profile_path(root: &Path, appdata: &Path) -> bool {
    let candidate = path_identity(root);
    ["Orbit", "Orbit-Dev"].iter().any(|name| {
        let live = path_identity(&appdata.join(name));
        candidate == live || candidate.starts_with(&(live + "\\"))
    })
}
pub(crate) fn protect_live_profiles(root: &Path) -> Result<(), String> {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let appdata = PathBuf::from(appdata);
        let mut live = live_profile_path(root, &appdata)
            || fs::canonicalize(&appdata).is_ok_and(|real| live_profile_path(root, &real));
        // A normal profile can itself be a junction to another drive.
        for name in ["Orbit", "Orbit-Dev"] {
            if let Ok(real) = fs::canonicalize(appdata.join(name)) {
                let candidate = path_identity(root);
                let protected = path_identity(&real);
                live |= candidate == protected || candidate.starts_with(&(protected + "\\"));
            }
        }
        if live {
            return Err("The Rust preview cannot write a normal or dev Orbit profile. Choose a separate copy.".into());
        }
    }
    Ok(())
}
impl Profile {
    pub fn open(root: &Path) -> Result<Self, String> {
        if !root.is_absolute() {
            return Err("Choose an absolute preview profile path.".into());
        }
        protect_live_profiles(root)?;
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        regular(root)?;
        let root = fs::canonicalize(root).map_err(|e| e.to_string())?;
        protect_live_profiles(&root)?;
        crate::profile_backup::recover(&root)?;
        let library = read_json(
            &root,
            "library.json",
            32 * 1024 * 1024,
            json!({"version":1,"preferences":{},"imports":[],"remembered":[],"settings":{},"collections":[]}),
        )?;
        if !library.is_object()
            || !library["preferences"].is_object()
            || !library["imports"].is_array()
        {
            return Err("Invalid library profile. Original data was kept.".into());
        }
        let ui = read_json(
            &root,
            "ui-preferences.json",
            24 * 1024 * 1024,
            json!({"schemaVersion":1,"values":{}}),
        )?;
        validate_ui(&ui)?;
        let cache = read_json(
            &root,
            "library-cache.json",
            30_000_000,
            json!({"records":[],"hero":[]}),
        )?;
        let records = cache["records"]
            .as_array()
            .ok_or("Invalid library cache.")?;
        if records.len() > 30000
            || records.iter().any(|r| {
                !r["id"].is_string() || !r["title"].is_string() || !r["source"].is_string()
            })
        {
            return Err("Invalid library cache records.".into());
        }
        let history_data = read_json(
            &root,
            "activity-history.json",
            16 * 1024 * 1024,
            json!({"version":1,"sessions":[]}),
        )?;
        let history = crate::history::History::read(&history_data, crate::history::now_millis())?;
        let playtime = read_json(
            &root,
            "playtime.json",
            8 * 1024 * 1024,
            json!({"totals":{}}),
        )?;
        let announcements = crate::announcements::Announcements::load(&root)?;
        Ok(Self {
            root,
            library,
            ui,
            cache,
            history,
            discovery: Default::default(),
            playtime,
            announcements,
        })
    }
    pub fn ui_values(&self) -> Value {
        self.ui["values"].clone()
    }
    pub fn save_ui(&mut self, key: &str, value: Option<&str>) -> Result<(), String> {
        if !allowed_ui_key(key) {
            return Err("Unknown interface preference.".into());
        }
        let mut next = self.ui.clone();
        let values = next["values"].as_object_mut().unwrap();
        if let Some(text) = value {
            values.insert(key.into(), Value::String(text.into()));
        } else {
            values.remove(key);
        }
        validate_ui(&next)?;
        replace_json(&self.root, "ui-preferences.json", &next)?;
        self.ui = next;
        Ok(())
    }
    pub fn accessibility(&self) -> Value {
        Self::validate_accessibility(&self.library["accessibility"])
            .unwrap_or_else(|_| json!({"scale":1,"contrast":false,"focus":false}))
    }
    pub fn save_connection_settings(&mut self, input: &Value) -> Result<(), String> {
        let changes = input
            .as_object()
            .filter(|changes| !changes.is_empty())
            .ok_or("Choose a connection setting.")?;
        if changes.iter().any(|(key, value)| {
            !matches!(
                key.as_str(),
                "confirmGameClose"
                    | "confirmForceClose"
                    | "lowMemoryRendering"
                    | "offlineMode"
                    | "downloadNotifications"
                    | "autoDiscover"
                    | "startMinimized"
                    | "minimizeOnPlay"
                    | "closeToTray"
                    | "autoLoadFriends"
                    | "refreshFriends"
                    | "autoUpdates"
                    | "restartForUpdates"
                    | "sessionRecaps"
                    | "launchStreaks"
                    | "recordHistory"
                    | "localPlaytime"
                    | "rememberAccounts"
                    | "autoConnectAccounts"
            ) || !value.is_boolean()
        }) {
            return Err("Unknown settings field.".into());
        }
        let mut next = self.library.clone();
        if next["settings"].is_null() {
            next["settings"] = json!({});
        }
        let settings = next["settings"]
            .as_object_mut()
            .ok_or("Saved settings are invalid. The original file was kept.")?;
        settings.extend(changes.clone());
        self.save_library(next)
    }
    pub fn validate_accessibility(input: &Value) -> Result<Value, String> {
        let invalid = || "Choose 100%, 110%, 125%, or 150% interface scaling.".to_string();
        if !input.is_object() {
            return Err(invalid());
        }
        let scale = if input["scale"].is_null() {
            1.0
        } else {
            input["scale"]
                .as_f64()
                .filter(|scale| [1.0, 1.1, 1.25, 1.5].contains(scale))
                .ok_or_else(invalid)?
        };
        Ok(
            json!({"scale":scale,"contrast":input["contrast"] == true,"focus":input["focus"] == true}),
        )
    }
    pub fn save_accessibility(&mut self, input: &Value) -> Result<Value, String> {
        let value = Self::validate_accessibility(input)?;
        let mut library = self.library.clone();
        library["accessibility"] = value.clone();
        self.save_library(library)?;
        Ok(value)
    }
    pub fn save_preferences(
        &mut self,
        id: &str,
        change: &Map<String, Value>,
    ) -> Result<(), String> {
        if id.len() != 20 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("Choose a known game.".into());
        }
        if change.keys().any(|k| {
            !["favorite", "hidden", "collections", "tags", "preferred"].contains(&k.as_str())
        }) {
            return Err("This game preference is not ported yet.".into());
        }
        for (key, value) in change {
            if key == "preferred"
                && value
                    .as_str()
                    .is_none_or(|id| id.is_empty() || id.len() >= 2048)
            {
                return Err("Choose an available game copy.".into());
            }
            if ["favorite", "hidden"].contains(&key.as_str()) && !value.is_boolean() {
                return Err("Expected a true/false preference.".into());
            }
            if ["tags", "collections"].contains(&key.as_str())
                && (!value.is_array()
                    || value.as_array().unwrap().len() > 100
                    || value
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|v| v.as_str().is_none_or(|s| s.len() > 300)))
            {
                return Err("Invalid tags or collections.".into());
            }
        }
        self.write_game_preferences(id, change)
    }
    pub fn save_gpu_preset(&mut self, id: &str, preset: &str) -> Result<(), String> {
        if !["Performance", "Balanced", "Recommended", "Quality", "Revert"].contains(&preset) {
            return Err("Choose an available NVIDIA preset.".into());
        }
        self.write_game_preferences(
            id,
            &Map::from_iter([("gpuPreset".into(), json!(preset))]),
        )
    }
    pub fn record_launch(&mut self, id: &str, timestamp: u64) -> Result<(), String> {
        if id.len() != 20 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("Choose a known game.".into());
        }
        self.write_game_preferences(
            id,
            &Map::from_iter([("lastOpened".into(), json!(timestamp))]),
        )
    }
    pub fn save_launch_profile(&mut self, id: &str, input: &Value) -> Result<Value, String> {
        let next = crate::launch::stored_profile(input)?;
        self.write_game_preferences(id, &Map::from_iter([("profile".into(), next.clone())]))?;
        Ok(next)
    }
    fn write_game_preferences(
        &mut self,
        id: &str,
        change: &Map<String, Value>,
    ) -> Result<(), String> {
        let mut next = self.library.clone();
        let prefs = next["preferences"].as_object_mut().unwrap();
        let game = prefs.entry(id).or_insert(json!({}));
        let game = game
            .as_object_mut()
            .ok_or("Invalid saved game preferences.")?;
        for (k, v) in change {
            game.insert(k.clone(), v.clone());
        }
        self.save_library(next)
    }
    pub fn save_library(&mut self, next: Value) -> Result<(), String> {
        replace_json(&self.root, "library.json", &next)?;
        self.library = next;
        Ok(())
    }
    pub fn add_manual_game(&mut self, record: Value) -> Result<(), String> {
        let mut next = self.library.clone();
        let imports = next["imports"]
            .as_array_mut()
            .ok_or_else(|| "Library imports array missing.".to_string())?;
        let id = record["id"]
            .as_str()
            .ok_or_else(|| "Game id missing.".to_string())?;
        let identity = format!("{}|{id}", record["source"].as_str().unwrap_or_default());
        if let Some(pos) = imports.iter().position(|r| r["id"] == id) {
            imports[pos] = record;
        } else {
            imports.push(record);
        }
        if let Some(prefs) = next["preferences"].as_object_mut() {
            prefs.retain(|_, pref| {
                if pref["removed"] != true { return true; }
                let Some(records) = pref["removedRecords"].as_array_mut() else { return true; };
                records.retain(|key| key.as_str() != Some(identity.as_str()));
                !records.is_empty()
            });
        }
        self.save_library(next)
    }
    pub fn remove_game(&mut self, id: &str, versions: &[Value]) -> Result<(), String> {
        let mut next = self.library.clone();
        let identities: Vec<String> = versions.iter().filter_map(|version| {
            let source = version["source"].as_str()?;
            let record = version["recordId"].as_str().or_else(|| version["id"].as_str())?;
            Some(format!("{source}|{record}"))
        }).collect();
        if identities.is_empty() {
            return Err("Choose a library entry to remove.".into());
        }
        let prefs = next["preferences"].as_object_mut().ok_or("Preferences missing.")?;
        prefs.insert(id.to_owned(), json!({"removed": true, "removedRecords": identities}));
        self.save_library(next)
    }
    pub fn set_preference(&mut self, id: &str, change: &Value) -> Result<(), String> {
        let mut next = self.library.clone();
        let prefs = next["preferences"]
            .as_object_mut()
            .ok_or_else(|| "Preferences missing.".to_string())?;
        let entry = prefs.entry(id.to_string()).or_insert_with(|| json!({}));
        let obj = entry
            .as_object_mut()
            .ok_or_else(|| "Invalid preferences entry.".to_string())?;
        if let Some(fav) = change.get("favorite").and_then(|v| v.as_bool()) {
            obj.insert("favorite".into(), json!(fav));
        }
        if let Some(hidden) = change.get("hidden").and_then(|v| v.as_bool()) {
            obj.insert("hidden".into(), json!(hidden));
        }
        if let Some(kind) = change.get("kind").and_then(|v| v.as_str()) {
            if ["game", "tool"].contains(&kind) {
                obj.insert("kind".into(), json!(kind));
            }
        }
        if let Some(preferred) = change.get("preferred").and_then(|v| v.as_str()) {
            obj.insert("preferred".into(), json!(preferred));
        }
        self.save_library(next)
    }
    pub fn personal(&self, id: &str) -> Value {
        let pref = &self.library["preferences"][id];
        json!({
            "notes": pref["notes"].as_str().unwrap_or(""),
            "aliases": pref["aliases"].as_array().cloned().unwrap_or_default()
        })
    }
    pub fn save_personal(&mut self, id: &str, input: &Value) -> Result<Value, String> {
        if id.len() != 20 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("Choose a known game.".into());
        }
        let clean = validate_personal(input)?;
        let mut map = Map::new();
        map.insert("notes".into(), clean["notes"].clone());
        map.insert("aliases".into(), clean["aliases"].clone());
        self.write_game_preferences(id, &map)?;
        Ok(clean)
    }
    pub fn save_tags(&mut self, id: &str, input: &Value) -> Result<Vec<String>, String> {
        if id.len() != 20 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("Choose a known game.".into());
        }
        let tags = validate_tags(input)?;
        let mut map = Map::new();
        map.insert("tags".into(), json!(tags));
        self.write_game_preferences(id, &map)?;
        Ok(tags)
    }
    pub fn save_preferences_direct(&mut self, next_prefs: Value) -> Result<(), String> {
        let mut next = self.library.clone();
        next["preferences"] = next_prefs;
        self.save_library(next)
    }
    pub fn privacy_summary(&self, saved_friends: bool) -> Value {
        let history_count = self.history.count();
        let notes_count = self.library["preferences"].as_object().map_or(0, |prefs| {
            prefs
                .values()
                .filter(|p| p["notes"].as_str().is_some_and(|s| !s.is_empty()))
                .count()
        });
        let local_hours = self.playtime["totals"]
            .as_object()
            .map_or(0, |totals| totals.len());
        let web_library = self.library["steamConnected"] == true;
        let remember_accounts = self.library["settings"]["rememberAccounts"] != false;
        json!({
            "history": history_count,
            "notes": notes_count,
            "localHours": local_hours,
            "savedFriends": saved_friends,
            "webLibrary": web_library,
            "rememberAccounts": remember_accounts
        })
    }
    pub fn record_completed_session(
        &mut self,
        game: &str,
        title: &str,
        pid: u32,
        start: f64,
        end: f64,
    ) -> Result<(), String> {
        if self.library["settings"]["recordHistory"] == false {
            return Ok(());
        }
        let name = "activity-history.json";
        let limit = 16 * 1024 * 1024;
        let mut data = read_json(&self.root, name, limit, json!({"version":1,"sessions":[]}))?;
        if let Some(next) =
            crate::history::History::append(&mut data, game, title, pid, start, end)?
        {
            if serde_json::to_vec_pretty(&data)
                .map_err(|error| error.to_string())?
                .len() as u64
                > limit
            {
                return Err("Activity history has reached its storage limit.".into());
            }
            replace_json(&self.root, name, &data)?;
            self.history = next;
        }
        Ok(())
    }

    pub fn checkpoint_history(
        &mut self,
        spans: &[crate::history::ObservedSpan],
        now: f64,
    ) -> Result<(), String> {
        if spans.is_empty()
            || self.library["settings"]["guestMode"] == true
            || self.library["settings"]["recordHistory"] == false
        {
            return Ok(());
        }
        let name = "activity-history.json";
        let limit = 16 * 1024 * 1024;
        let mut data = read_json(&self.root, name, limit, json!({"version":1,"sessions":[]}))?;
        if let Some(next) = crate::history::History::checkpoint(&mut data, spans, now)? {
            if serde_json::to_vec_pretty(&data)
                .map_err(|error| error.to_string())?
                .len() as u64
                > limit
            {
                return Err("Activity history has reached its storage limit.".into());
            }
            replace_json(&self.root, name, &data)?;
            self.history = next;
        }
        Ok(())
    }

    pub fn checkpoint_playtime(&mut self, totals: &[(String, f64, f64)]) -> Result<(), String> {
        if totals.is_empty()
            || self.library["settings"]["guestMode"] == true
            || self.library["settings"]["localPlaytime"] == false
        {
            return Ok(());
        }
        let mut next = self.playtime.clone();
        if !next.is_object() {
            return Err("Local playtime data is invalid.".into());
        }
        if next["totals"].is_null() {
            next["totals"] = json!({});
        }
        let saved = next["totals"]
            .as_object_mut()
            .ok_or("Local playtime data is invalid.")?;
        for (id, delta, at) in totals {
            if id.is_empty()
                || id.encode_utf16().count() > 300
                || !delta.is_finite()
                || *delta < 0.0
                || !at.is_finite()
                || *at < 0.0
            {
                return Err("An observed playtime entry is invalid.".into());
            }
            let entry = saved
                .entry(id)
                .or_insert_with(|| json!({"seconds":0,"since":at,"lastPlayed":at}));
            let seconds = entry["seconds"]
                .as_f64()
                .filter(|seconds| *seconds >= 0.0)
                .ok_or("Local playtime data is invalid.")?;
            entry["seconds"] = json!((seconds + delta).min(9_999_999_999.0));
            entry["lastPlayed"] = json!(entry["lastPlayed"].as_f64().unwrap_or_default().max(*at));
        }
        let name = "playtime.json";
        if serde_json::to_vec_pretty(&next)
            .map_err(|error| error.to_string())?
            .len()
            > 8 * 1024 * 1024
        {
            return Err("Local playtime has reached its storage limit.".into());
        }
        replace_json(&self.root, name, &next)?;
        self.playtime = next;
        Ok(())
    }

    pub fn clear_private(&mut self, kind: &str) -> Result<(), String> {
        match kind {
            "history" => {
                replace_json(
                    &self.root,
                    "activity-history.json",
                    &json!({"version":1,"sessions":[]}),
                )?;
                self.history.clear();
                Ok(())
            }
            "notes" => {
                let mut next = self.library.clone();
                if let Some(prefs) = next["preferences"].as_object_mut() {
                    for (_id, game_pref) in prefs.iter_mut() {
                        if let Some(obj) = game_pref.as_object_mut() {
                            obj.remove("notes");
                            obj.remove("aliases");
                        }
                    }
                }
                self.save_library(next)
            }
            "hours" => {
                self.playtime = json!({"totals":{}});
                replace_json(&self.root, "playtime.json", &self.playtime)
            }
            "accounts" => {
                let mut next = self.library.clone();
                if let Some(settings) = next["settings"].as_object_mut() {
                    settings.insert("autoConnectAccounts".into(), json!(false));
                    settings.insert("rememberAccounts".into(), json!(false));
                }
                next["steamId"] = json!("");
                next["steamAccountVerified"] = json!(false);
                next["steamAccountName"] = json!("");
                next["steamConnected"] = json!(false);
                self.save_library(next)
            }
            _ => Err("Choose and confirm what to clear.".into()),
        }
    }
    pub fn mark_announcement_read(
        &mut self,
        id: &str,
        current_version: &str,
        now_ms: f64,
        offline: bool,
    ) -> Result<Value, String> {
        self.announcements
            .mark_read(&self.root, id, current_version, now_ms, offline)
    }
}
pub fn validate_personal(input: &Value) -> Result<Value, String> {
    if !input.is_object() {
        return Err("Invalid game notes.".into());
    }
    let notes = input["notes"]
        .as_str()
        .ok_or("Notes must be under 16,000 characters.")?;
    if notes.chars().count() > 16_000 {
        return Err("Notes must be under 16,000 characters.".into());
    }
    let raw_aliases = input["aliases"]
        .as_array()
        .ok_or("Use up to 12 alternate names, each under 80 characters.")?;
    if raw_aliases.len() > 12 {
        return Err("Use up to 12 alternate names, each under 80 characters.".into());
    }
    let mut aliases = Vec::new();
    for a in raw_aliases {
        let s = a
            .as_str()
            .ok_or("Use up to 12 alternate names, each under 80 characters.")?;
        if s.chars().count() > 80 {
            return Err("Use up to 12 alternate names, each under 80 characters.".into());
        }
        let trimmed = s.trim();
        if !trimmed.is_empty() && !aliases.contains(&trimmed.to_string()) {
            aliases.push(trimmed.to_string());
        }
    }
    let clean_notes = notes.replace('\0', "");
    Ok(json!({
        "notes": clean_notes,
        "aliases": aliases
    }))
}
pub fn validate_tags(value: &Value) -> Result<Vec<String>, String> {
    let raw = value
        .as_array()
        .ok_or("Use up to 20 tags, each under 32 characters.")?;
    if raw.len() > 20 {
        return Err("Use up to 20 tags, each under 32 characters.".into());
    }
    let mut tags = Vec::new();
    for t in raw {
        let s = t
            .as_str()
            .ok_or("Use up to 20 tags, each under 32 characters.")?;
        if s.chars().count() > 32 {
            return Err("Use up to 20 tags, each under 32 characters.".into());
        }
        let cleaned = s.replace('\0', "");
        let trimmed = cleaned.trim();
        if !trimmed.is_empty() && !tags.contains(&trimmed.to_string()) {
            tags.push(trimmed.to_string());
        }
    }
    Ok(tags)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normal_and_dev_profiles_are_protected_including_descendants() {
        let appdata = std::env::temp_dir().join("orbit-path-fixture");
        for name in ["Orbit", "Orbit-Dev", "ORBIT"] {
            assert!(live_profile_path(&appdata.join(name), &appdata));
            assert!(live_profile_path(
                &appdata.join(name).join("child"),
                &appdata
            ));
        }
        assert!(!live_profile_path(
            &appdata.join("Orbit-Rust-Preview"),
            &appdata
        ));
        assert!(!live_profile_path(&appdata.join("Orbit-copy"), &appdata));
        assert!(live_profile_path(
            &appdata.join("elsewhere").join("..").join("Orbit"),
            &appdata
        ));
    }

    #[test]
    fn personal_notes_and_aliases_validation() {
        let valid = json!({
            "notes": "Testing note \0with null byte",
            "aliases": ["Alias 1", "  Alias 2  ", "Alias 1"]
        });
        let result = validate_personal(&valid).unwrap();
        assert_eq!(result["notes"], "Testing note with null byte");
        assert_eq!(result["aliases"], json!(["Alias 1", "Alias 2"]));

        let too_long_notes = json!({
            "notes": "x".repeat(16001),
            "aliases": []
        });
        assert!(validate_personal(&too_long_notes).is_err());

        let too_many_aliases = json!({
            "notes": "ok",
            "aliases": (0..13).map(|i| format!("alias{i}")).collect::<Vec<_>>()
        });
        assert!(validate_personal(&too_many_aliases).is_err());
    }

    #[test]
    fn tags_validation_and_limits() {
        let valid = json!(["VR", "  Multiplayer  ", "VR", "Co-op\0"]);
        let result = validate_tags(&valid).unwrap();
        assert_eq!(result, vec!["VR", "Multiplayer", "Co-op"]);

        let too_long_tag = json!(["x".repeat(33)]);
        assert!(validate_tags(&too_long_tag).is_err());

        let too_many_tags = json!((0..21).map(|i| format!("tag{i}")).collect::<Vec<_>>());
        assert!(validate_tags(&too_many_tags).is_err());
    }
}

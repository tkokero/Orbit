use orbit_core::{
    history::{History, now_millis},
    library::merge_library,
    profile::Profile,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
static SERIAL: AtomicU64 = AtomicU64::new(0);
use crate::{discovery, native::Process};
pub(crate) fn within(path: &Path, folder: &Path) -> bool {
    let clean = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_start_matches("\\\\?\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    let base = clean(folder);
    let file = clean(path);
    file == base || file.starts_with(&(base + "\\"))
}
pub struct Store {
    pub root: PathBuf,
    pub data: Value,
    pub fixture: bool,
    active: HashMap<String, String>,
    catalog: RefCell<Option<Vec<Value>>>,
}
fn defaults() -> Value {
    json!({"schemaVersion":1,"sample":false,"setupComplete":false,"records":[],"library":{"version":1,"preferences":{},"imports":[],"collections":[],"settings":{"recordHistory":true}},"ui":{"schemaVersion":1,"values":{}},"history":{"version":1,"sessions":[]},"view":{"layout":"banners","size":256,"gap":16,"selected":"","details":true,"filters":false,"theme":"graphite","reducedMotion":false}})
}
fn checked_file(p: &Path) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(p) {
        if meta.file_type().is_symlink() {
            return Err("Linked profile files are not accepted".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err("Profile reparse points are not accepted".into());
            }
        }
    }
    Ok(())
}
fn atomic(root: &Path, name: &str, value: &Value) -> Result<(), String> {
    let file = root.join(name);
    let bak = root.join(format!("{name}.bak"));
    checked_file(&file)?;
    checked_file(&bak)?;
    let tmp = root.join(format!(
        "{name}-{}-{}.tmp",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    if bytes.len() > 64 * 1024 * 1024 {
        return Err("The profile exceeds its size limit. Original data was kept".into());
    }
    let mut out = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    let result = (|| {
        out.write_all(&bytes)
            .and_then(|_| out.sync_all())
            .map_err(|e| e.to_string())?;
        drop(out);
        if file.exists() {
            fs::copy(&file, &bak).map_err(|e| e.to_string())?;
        }
        fs::rename(&tmp, &file).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
impl Store {
    pub fn open(root: &Path, fixture: bool) -> Result<Self, String> {
        let profile = Profile::open(root)?;
        let file = profile.root.join("newer-state.json");
        checked_file(&file)?;
        let mut data = if file.exists() {
            discovery::read_json(&file, 64 * 1024 * 1024)?
        } else {
            defaults()
        };
        if data["schemaVersion"] != 1
            || !data["records"].is_array()
            || !data["library"]["preferences"].is_object()
            || !data["view"].is_object()
        {
            return Err("Newer profile could not be read. Original files were kept".into());
        }
        let history_file = profile.root.join("newer-history.json");
        checked_file(&history_file)?;
        if history_file.exists() {
            let h = discovery::read_json(&history_file, 16 * 1024 * 1024)?;
            if h["catalogId"] == data["historyId"] {
                data["history"] = h["history"].clone();
            }
        }
        orbit_core::profile::validate_ui(&data["ui"])?;
        merge_library(
            data["records"].as_array().unwrap(),
            &data["library"]["preferences"],
        )?;
        History::read(&data["history"], now_millis())?;
        Ok(Self {
            root: profile.root,
            data,
            fixture,
            active: HashMap::new(),
            catalog: RefCell::new(None),
        })
    }
    pub fn save(&self) -> Result<(), String> {
        atomic(&self.root, "newer-state.json", &self.data)
    }
    pub fn save_history(&self) -> Result<(), String> {
        atomic(
            &self.root,
            "newer-history.json",
            &json!({"catalogId":self.data["historyId"],"history":self.data["history"]}),
        )
    }
    pub fn transaction(
        &mut self,
        change: impl FnOnce(&mut Value) -> Result<(), String>,
    ) -> Result<(), String> {
        let old = self.data.clone();
        if let Err(e) = change(&mut self.data) {
            self.data = old;
            return Err(e);
        }
        if old["records"] != self.data["records"]
            || old["history"] != self.data["history"]
            || old["sample"] != self.data["sample"]
        {
            self.data["historyId"] = json!(format!(
                "{}:{}",
                now_millis(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
        }
        if let Err(e) = self.save() {
            self.data = old;
            return Err(e);
        }
        if old["records"] != self.data["records"]
            || old["library"]["preferences"] != self.data["library"]["preferences"]
        {
            self.catalog.replace(None);
        }
        Ok(())
    }
    fn prepare_catalog(&self) -> Result<(), String> {
        if self.catalog.borrow().is_none() {
            let games = merge_library(
                self.data["records"].as_array().unwrap(),
                &self.data["library"]["preferences"],
            )?;
            self.catalog.replace(Some(games));
        }
        Ok(())
    }
    pub fn games(&self) -> Result<Vec<Value>, String> {
        self.prepare_catalog()?;
        let mut games = self.catalog.borrow().as_ref().unwrap().clone();
        let now = now_millis();
        let mut latest: HashMap<&str, f64> = HashMap::new();
        for row in self.data["history"]["sessions"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let (Some(id), Some(end)) = (row["gameId"].as_str(), row["endedAt"].as_f64()) {
                if end <= now {
                    let at = latest.entry(id).or_default();
                    *at = at.max(end);
                }
            }
        }
        for game in &mut games {
            if let Some(at) = latest.get(game["id"].as_str().unwrap()) {
                game["lastPlayed"] = json!(game["lastPlayed"].as_f64().unwrap_or(0.0).max(*at));
            }
        }
        Ok(games)
    }
    pub fn game(&self, id: &str) -> Result<Value, String> {
        self.prepare_catalog()?;
        self.catalog
            .borrow()
            .as_ref()
            .unwrap()
            .iter()
            .find(|g| g["id"] == id)
            .cloned()
            .ok_or_else(|| "This game is no longer in the library".into())
    }
    pub fn record(&self, id: &str) -> Result<Value, String> {
        let game = self.game(id)?;
        game["versions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == game["selected"])
            .cloned()
            .ok_or_else(|| "Choose a game copy".into())
    }
    pub fn snapshot(&self) -> Result<Value, String> {
        let mut games = self.games()?;
        for game in &mut games {
            game["running"] = json!(
                self.active
                    .keys()
                    .any(|key| key.starts_with(&(game["id"].as_str().unwrap().to_owned() + ":")))
            );
        }
        Ok(
            json!({"games":games,"themeData":self.data["ui"]["values"]["orbit-themes-v1"].as_str().and_then(|v|serde_json::from_str::<Value>(v).ok()),"view":self.data["view"],"sample":self.data["sample"],"setupComplete":self.data["setupComplete"],"collections":self.data["library"]["collections"],"recordHistory":self.data["library"]["settings"]["recordHistory"]!=false,"profile":self.root.to_string_lossy(),"backend":"Rust / Tauri","version":"Newer 0.1.0"}),
        )
    }
    pub fn history(&self, id: Option<&str>) -> Result<Value, String> {
        let history = History::read(&self.data["history"], now_millis())?;
        let mut out = history.snapshot(id, now_millis());
        out["enabled"] = json!(
            !self.fixture
                && self.data["sample"] != true
                && self.data["library"]["settings"]["recordHistory"] != false
        );
        if let Some(rows) = out["sessions"].as_array_mut() {
            for row in rows {
                row["running"] = json!(row["sourceIds"].as_array().is_some_and(|ids| {
                    ids.iter()
                        .any(|id| self.active.values().any(|active| id == active))
                }));
            }
        }
        out["showStreaks"] = json!(self.data["library"]["settings"]["launchStreaks"] != false);
        Ok(out)
    }
    pub fn favorite(&mut self, id: &str, on: bool) -> Result<(), String> {
        self.game(id)?;
        self.transaction(|d| {
            let p = d["library"]["preferences"]
                .as_object_mut()
                .unwrap()
                .entry(id.to_owned())
                .or_insert(json!({}));
            p["favorite"] = json!(on);
            Ok(())
        })
    }
    pub fn organize(
        &mut self,
        id: &str,
        collections: Vec<String>,
        hidden: bool,
    ) -> Result<(), String> {
        self.game(id)?;
        if collections.len() > 100 || collections.iter().any(|s| s.len() > 300) {
            return Err("Choose fewer collections".into());
        }
        self.transaction(|d| {
            let p = d["library"]["preferences"]
                .as_object_mut()
                .unwrap()
                .entry(id.to_owned())
                .or_insert(json!({}));
            p["collections"] = json!(collections);
            p["hidden"] = json!(hidden);
            Ok(())
        })
    }
    pub fn create_collection(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 60 {
            return Err("Use a collection name from 1 to 60 characters".into());
        }
        self.transaction(|d| {
            if !d["library"]["collections"].is_array() {
                d["library"]["collections"] = json!([])
            }
            let a = d["library"]["collections"].as_array_mut().unwrap();
            if !a.iter().any(|v| v == name) {
                a.push(json!(name))
            }
            Ok(())
        })
    }
    pub fn view(&mut self, input: &Value) -> Result<(), String> {
        let Some(fields) = input.as_object() else {
            return Err("Invalid layout choice".into());
        };
        for (key, v) in fields {
            let valid = match key.as_str() {
                "layout" => v
                    .as_str()
                    .is_some_and(|s| ["banners", "covers", "list"].contains(&s)),
                "size" => v.as_u64().is_some_and(|n| (150..=400).contains(&n)),
                "gap" => v.as_u64().is_some_and(|n| (8..=28).contains(&n)),
                "theme" => v.as_str().is_some_and(|s| {
                    ["graphite", "orbit", "light"].contains(&s)
                        || (s.starts_with("saved:")
                            && s.len() < 90
                            && s.bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"-:".contains(&c)))
                }),
                "selected" => v.as_str().is_some_and(|s| s.len() <= 100),
                "details" | "filters" | "reducedMotion" => v.is_boolean(),
                _ => false,
            };
            if !valid {
                return Err("Invalid layout choice".into());
            }
        }
        self.transaction(|d| {
            for (k, v) in fields {
                d["view"][k] = v.clone()
            }
            Ok(())
        })
    }
    pub fn tracking(&mut self, on: bool) -> Result<(), String> {
        self.transaction(|d| {
            d["library"]["settings"]["recordHistory"] = json!(on);
            Ok(())
        })?;
        if !on {
            self.active.clear()
        }
        Ok(())
    }
    pub fn import_orbit(&mut self) -> Result<usize, String> {
        if self.fixture {
            return Err("Live import is disabled in fixtures".into());
        }
        if self.data["setupComplete"] == true && self.data["sample"] != true {
            return Err("Orbit import is available during initial setup. Your current Newer library was kept".into());
        }
        let source = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .ok_or("Windows profile is unavailable")?
            .join("Orbit");
        let cache = discovery::read_json(&source.join("library-cache.json"), 30_000_000)?;
        let library = discovery::read_json(&source.join("library.json"), 32 * 1024 * 1024)?;
        let ui = discovery::read_json(&source.join("ui-preferences.json"), 24 * 1024 * 1024)?;
        let history = if source.join("activity-history.json").exists() {
            discovery::read_json(&source.join("activity-history.json"), 16 * 1024 * 1024)?
        } else {
            json!({"version":1,"sessions":[]})
        };
        self.import_snapshot(cache, library, ui, history)
    }
    pub fn import_snapshot(
        &mut self,
        cache: Value,
        library: Value,
        ui: Value,
        history: Value,
    ) -> Result<usize, String> {
        orbit_core::profile::validate_ui(&ui)?;
        let mut records = cache["records"]
            .as_array()
            .ok_or("Invalid Orbit cache")?
            .clone();
        if let Some(imports) = library["imports"].as_array() {
            records.extend(imports.iter().cloned());
        }
        let games = merge_library(&records, &library["preferences"])?;
        History::read(&history, now_millis())?;
        if !library["preferences"].is_object() || !ui["values"].is_object() {
            return Err("Invalid Orbit settings. Original files were kept".into());
        }
        self.transaction(move |d| {
            d["records"] = json!(records);
            d["library"] = library;
            if let Some(theme) = ui["values"]["orbit-themes-v1"]
                .as_str()
                .and_then(|v| serde_json::from_str::<Value>(v).ok())
            {
                if let Some(id) = theme["active"].as_str().filter(|s| {
                    s.len() < 80 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                }) {
                    d["view"]["theme"] = json!(format!("saved:{id}"));
                }
            }
            d["ui"] = ui;
            d["history"] = history;
            d["sample"] = json!(false);
            d["setupComplete"] = json!(true);
            Ok(())
        })?;
        Ok(games.len())
    }
    pub fn add_records(
        &mut self,
        records: Vec<Value>,
        replace_sample: bool,
    ) -> Result<usize, String> {
        let count = records.len();
        self.transaction(move |d| {
            if replace_sample && d["sample"] == true {
                d["records"] = json!([]);
                d["history"] = json!({"version":1,"sessions":[]});
                d["library"]["preferences"] = json!({});
            }
            let a = d["records"].as_array_mut().unwrap();
            for r in records {
                if let Some(index) = a
                    .iter()
                    .position(|v| v["id"] == r["id"] && v["source"] == r["source"])
                {
                    a[index] = r
                } else {
                    a.push(r)
                }
            }
            d["sample"] = json!(false);
            d["setupComplete"] = json!(true);
            Ok(())
        })?;
        Ok(count)
    }
    pub fn sample(&mut self) -> Result<(), String> {
        if self.data["setupComplete"] == true && self.data["sample"] != true {
            return Err("Sample mode cannot replace your library".into());
        }
        let sample: Value = serde_json::from_str(include_str!("../../../newer-sample.json"))
            .map_err(|e| e.to_string())?;
        self.transaction(move |d| {
            d["records"] = sample["records"].clone();
            d["history"] = sample["history"].clone();
            d["library"]["preferences"] = sample["preferences"].clone();
            d["library"]["collections"] = json!(["Playing", "Backlog", "Finished"]);
            d["sample"] = json!(true);
            d["setupComplete"] = json!(true);
            Ok(())
        })
    }
    pub fn observe(&mut self, processes: &[Process], now: u64) -> Result<bool, String> {
        if self.fixture
            || self.data["sample"] == true
            || self.data["library"]["settings"]["recordHistory"] == false
        {
            return Ok(false);
        }
        let games = self.games()?;
        let mut live = Vec::new();
        for p in processes {
            let (Some(path), Some(started)) = (&p.path, p.started) else {
                continue;
            };
            if started > now {
                continue;
            }
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            if ["launcher", "crash", "report", "helper", "update"]
                .iter()
                .any(|s| name.contains(s))
            {
                continue;
            }
            for g in &games {
                if let Some(copy) = g["versions"].as_array().unwrap().iter().find(|v| {
                    if let Some(exe) = v["executable"]
                        .as_str()
                        .map(PathBuf::from)
                        .filter(|p| p.is_absolute())
                    {
                        return within(path, &exe) && within(&exe, path) && v["installed"] == true;
                    }
                    let Some(folder) = v["location"].as_str().filter(|s| !s.is_empty()) else {
                        return false;
                    };
                    let folder = PathBuf::from(folder);
                    folder.is_absolute() && within(path, &folder) && v["installed"] == true
                }) {
                    let _ = copy;
                    live.push((
                        g["id"].as_str().unwrap().to_owned(),
                        g["title"].as_str().unwrap().to_owned(),
                        p.pid,
                        started,
                    ));
                    break;
                }
            }
        }
        // A game can have several child processes; count the oldest matching process once.
        live.sort_by(|a, b| a.0.cmp(&b.0).then(a.3.cmp(&b.3)).then(a.2.cmp(&b.2)));
        live.dedup_by(|a, b| a.0 == b.0);
        let before = self.data["history"].clone();
        let old_active = self.active.clone();
        let mut keys = HashSet::new();
        let mut structural = false;
        for (game, title, pid, started) in live {
            let token = format!("{game}:{pid}:{started}");
            keys.insert(token.clone());
            let rows = self.data["history"]["sessions"].as_array_mut().unwrap();
            let previous = self.active.get(&token).cloned().or_else(|| {
                rows.iter()
                    .find(|r| {
                        r["gameId"] == game
                            && r["endedAt"].as_u64().is_some_and(|end| {
                                started <= end && now.saturating_sub(end) <= 60_000
                            })
                            && self.active.values().any(|id| r["id"] == id.as_str())
                    })
                    .and_then(|r| r["id"].as_str().map(str::to_owned))
            });
            let row = previous
                .as_ref()
                .and_then(|id| rows.iter_mut().find(|r| r["id"] == id.as_str()));
            if let Some(row) = row {
                let end = row["endedAt"].as_u64().unwrap_or(now);
                if now >= end && now - end <= 60_000 {
                    self.active
                        .insert(token.clone(), row["id"].as_str().unwrap().to_owned());
                    row["endedAt"] = json!(now);
                    if let Some(spans) = row["intervals"].as_array_mut() {
                        if let Some(last) = spans.last_mut() {
                            last[1] = json!(now)
                        }
                    }
                    continue;
                }
            }
            let id = format!("{:x}", Sha256::digest(format!("{token}:{now}").as_bytes()));
            let count_new = !rows
                .iter()
                .any(|r| r["gameId"] == game && r["launchAt"] == started);
            rows.push(json!({"id":id,"gameId":game,"title":title,"startedAt":now,"endedAt":now,"launchAt":started,"origin":"newer"}));
            self.active.insert(token, id);
            structural = true;
            if count_new {
                if !self.data["history"]["playCounts"].is_array() {
                    let mut counts = Vec::new();
                    let h = History::read(&before, now as f64)?;
                    for g in &games {
                        let count = h.summary(g["id"].as_str(), now as f64)["timesPlayed"]
                            .as_u64()
                            .unwrap_or(0);
                        counts.push(json!({"gameId":g["id"],"count":count,"recent":[]}));
                    }
                    self.data["history"]["playCounts"] = json!(counts);
                }
                let counts = self.data["history"]["playCounts"].as_array_mut().unwrap();
                if let Some(c) = counts.iter_mut().find(|v| v["gameId"] == game) {
                    c["count"] = json!(
                        c["count"]
                            .as_u64()
                            .unwrap_or(0)
                            .saturating_add(1)
                            .min(9_007_199_254_740_991)
                    );
                } else {
                    counts.push(json!({"gameId":game,"count":1,"recent":[]}))
                }
            }
        }
        self.active.retain(|key, _| {
            keys.contains(key) || {
                let parts: Vec<_> = key.rsplitn(3, ':').collect();
                let started = parts.first().and_then(|v| v.parse::<u64>().ok());
                let pid = parts.get(1).and_then(|v| v.parse::<u32>().ok());
                processes.iter().any(|p| {
                    Some(p.pid) == pid
                        && p.path.is_none()
                        && (p.started.is_none() || p.started == started)
                })
            }
        });
        structural |= self.active.len() != old_active.len();
        let rows = self.data["history"]["sessions"].as_array_mut().unwrap();
        rows.retain(|r| r["endedAt"].as_u64().unwrap_or(0) >= now.saturating_sub(180 * 86_400_000));
        if rows.len() > 1000 {
            rows.drain(..rows.len() - 1000);
        }
        if before != self.data["history"] {
            if let Err(e) = self.save_history() {
                self.data["history"] = before;
                self.active = old_active;
                return Err(e);
            }
        }
        Ok(structural)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_view_never_changes_saved_choices() {
        let dir = std::env::temp_dir().join(format!("newer-state-{}", std::process::id()));
        let mut s = Store::open(&dir, true).unwrap();
        assert!(s.view(&json!({"size":1})).is_err());
        assert_eq!(s.data["view"]["size"], 256);
        let old = s.data.clone();
        assert!(s.transaction(|_| Err("no".into())).is_err());
        assert_eq!(s.data, old);
        let _ = fs::remove_dir_all(dir);
    }
    #[test]
    fn imported_unknown_choices_survive_newer_preferences() {
        let dir = std::env::temp_dir().join(format!("newer-import-{}", std::process::id()));
        let mut s = Store::open(&dir, true).unwrap();
        s.import_snapshot(
            json!({"records":[]}),
            json!({"preferences":{},"collections":["Keep"],"future":{"yes":true}}),
            json!({"schemaVersion":1,"values":{"orbit-future":"keep"}}),
            json!({"version":1,"sessions":[],"future":"kept"}),
        )
        .unwrap();
        s.view(&json!({"layout":"covers"})).unwrap();
        let loaded = Store::open(&dir, true).unwrap();
        assert_eq!(loaded.data["library"]["future"]["yes"], true);
        assert_eq!(loaded.data["ui"]["values"]["orbit-future"], "keep");
        assert_eq!(loaded.data["history"]["future"], "kept");
        let _ = fs::remove_dir_all(dir);
    }
}

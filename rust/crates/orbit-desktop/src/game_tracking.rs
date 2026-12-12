//! Match Windows processes to explicit game executables and checkpoint observed intervals.
use orbit_core::{history::ObservedSpan, profile::Profile};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::Path,
    sync::{Mutex, OnceLock},
};

const MAX_GAP: f64 = 12_000.0;
const CHECKPOINT: f64 = 30_000.0;
const MAX_ACTIVE: usize = 64;
const EPOCH_OFFSET: u64 = 11_644_473_600_000;
const LOCATION_CACHE_CAP: usize = 1024;

#[derive(Clone, Debug)]
pub struct Process {
    pub pid: u32,
    pub path: Option<String>,
    pub creation: Option<u64>,
    pub name: Option<String>,
}

#[derive(Clone)]
struct Running {
    id: String,
    title: String,
    pid: u32,
    creation: u64,
    path: String,
    since: f64,
    observed_at: Option<f64>,
    span: Option<ObservedSpan>,
    seconds: f64,
    activity: String,
}

impl Running {
    fn same(&self, other: &Self) -> bool {
        self.pid == other.pid && self.creation == other.creation && self.path == other.path
    }

    fn row(&self) -> Value {
        json!({"id":self.id,"title":self.title,"pid":self.pid,"since":self.since,
            "activity":if self.observed_at.is_some() { self.activity.as_str() } else { "unknown" },
            "seconds":self.seconds})
    }
}

#[derive(Default)]
pub struct GameTracker {
    running: BTreeMap<String, Running>,
    direct: BTreeMap<String, Running>,
    manual: BTreeMap<String, f64>,
    suppressed: HashMap<String, (u32, u64)>,
    protected_starts: HashMap<(u32, String), u64>,
    paid_through: HashMap<String, f64>,
    pending: BTreeMap<String, (f64, f64)>,
    history: Vec<ObservedSpan>,
    last_saved: f64,
    local_was_enabled: bool,
    history_was_enabled: bool,
    runtime_guest: bool,
}

pub struct Observation {
    pub sessions: Vec<Value>,
    pub updates: Vec<Value>,
    pub finished: Vec<String>,
    pub write_error: Option<String>,
}

pub struct ProcessFilter {
    names: HashSet<String>,
    pids: HashSet<u32>,
}

fn executable(path: &str) -> Option<String> {
    let mut path = path.replace('/', "\\");
    if path.starts_with(r"\\?\") {
        path.drain(..4);
    }
    let bytes = path.as_bytes();
    if bytes.len() < 7
        || !bytes[0].is_ascii_alphabetic()
        || &bytes[1..3] != b":\\"
        || path[3..].split('\\').any(|part| {
            part.is_empty()
                || part == "."
                || part == ".."
                || part
                    .chars()
                    .any(|c| c.is_control() || "<>:\"|?*".contains(c))
        })
    {
        return None;
    }
    let name = path.rsplit('\\').next()?;
    if !name.to_ascii_lowercase().ends_with(".exe") || is_crash_reporter(name) {
        return None;
    }
    Some(path.to_lowercase())
}

fn exe_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

pub(crate) fn is_roblox_player(path: &str) -> bool {
    let name = exe_name(path);
    name.eq_ignore_ascii_case("robloxplayerbeta.exe")
        || name.eq_ignore_ascii_case("robloxplayer.exe")
}

pub(crate) fn window_activity(pid: u32) -> &'static str {
    native::window_activity(pid)
}

fn is_crash_reporter(name: &str) -> bool {
    let name = exe_name(name).to_ascii_lowercase();
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    matches!(stem, "robloxcrashhandler" | "crashpad_handler")
        || stem.starts_with("unitycrashhandler")
        || stem.starts_with("crashreport")
}

fn is_helper_exe(name: &str) -> bool {
    let base = name.to_ascii_lowercase();
    let stem = base.strip_suffix(".exe").unwrap_or(&base);
    matches!(
        stem,
        "skse64_loader"
            | "minecraftlauncher"
            | "curseforge"
            | "r2modman"
            | "overwolflauncher"
            | "overwolf"
            | "prismlauncher"
            | "modrinthapp"
            | "steam"
            | "steamwebhelper"
            | "epicgameslauncher"
            | "launcher"
            | "launch"
            | "gryphlink"
            | "riotclientservices"
            | "riotclientux"
            | "ubisoftconnect"
            | "upc"
            | "battle.net"
            | "eadesktop"
            | "ealauncher"
            | "gamelauncher"
            | "install"
            | "setup"
            | "update"
            | "updater"
            | "start_protected_game"
            | "eac_launcher"
            | "easyanticheat"
            | "easyanticheat_eos"
            | "eaanticheat.gameservicelauncher"
            | "crashreportclient"
            | "dxsetup"
            | "dxwebsetup"
            | "vc_redist.x64"
            | "vc_redist.x86"
            | "vcredist_x64"
            | "vcredist_x86"
            | "dotnetfx35"
            | "ue4prereqsetup_x64"
            | "ueprereqsetup_x64"
    ) || is_crash_reporter(name)
        || stem.starts_with("unins")
        || stem.starts_with("uninstall")
        || stem.starts_with("easyanticheat")
        || stem.starts_with("vcredist")
}

fn is_generic_exe(name: &str) -> bool {
    let base = name.to_ascii_lowercase();
    let stem = base.strip_suffix(".exe").unwrap_or(&base);
    matches!(
        stem,
        "same" | "game" | "app" | "main" | "client" | "binary" | "win64" | "shipping"
    )
}

fn known_executables(title: &str) -> &'static [&'static str] {
    let norm: String = title
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| !matches!(c, '™' | '®'))
        .collect();
    match norm.trim() {
        "vrchat" => &["vrchat.exe"],
        "elden ring" => &["eldenring.exe"],
        "apex legends" => &["r5apex.exe", "r5apex_dx12.exe"],
        "minecraft for windows" => &["minecraft.windows.exe"],
        "valorant" => &["valorant-win64-shipping.exe"],
        "roblox" => &["robloxplayerbeta.exe", "robloxplayer.exe"],
        "genshin impact" => &["genshinimpact.exe"],
        "fortnite" => &["fortniteclient-win64-shipping.exe"],
        "fall guys" => &["fallguys_client_game.exe", "fallguys_client.exe"],
        "brawlhalla" => &["brawlhalla.exe"],
        "skyrim special edition" | "the elder scrolls v: skyrim special edition" => {
            &["skyrimse.exe"]
        }
        "arknights: endfield" => &["endfield.exe"],
        "rust" => &["rustclient.exe"],
        "dead by daylight" => &["deadbydaylight-win64-shipping.exe"],
        "halo infinite" => &["haloinfinite.exe"],
        "helldivers 2" => &["helldivers2.exe"],
        "beat saber" => &["beatsaber.exe"],
        "hot dogs, horseshoes & hand grenades" => &["h3vr.exe"],
        _ => &[],
    }
}

fn installed_location_exes(location: &str, known: &[&str]) -> Vec<String> {
    type CacheMap = HashMap<String, (u64, Vec<String>)>;
    static CACHE: OnceLock<Mutex<CacheMap>> = OnceLock::new();
    let dir = Path::new(location);
    let Ok(meta) = fs::metadata(dir) else {
        return Vec::new();
    };
    if !meta.is_dir() {
        return Vec::new();
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let key = format!(
        "{}|{}",
        location.to_lowercase(),
        known.join(",")
    );
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some((cached_mtime, cached)) = guard.get(&key)
        && *cached_mtime == mtime
    {
        return cached.clone();
    }
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let subdirs = [
        "",
        "Game",
        "bin",
        "x64",
        "Win64",
        "Binaries",
        r"Binaries\Win64",
        r"Binaries\Win32",
    ];
    for rel in subdirs {
        let sub = if rel.is_empty() {
            dir.to_path_buf()
        } else {
            dir.join(rel)
        };
        if let Ok(entries) = fs::read_dir(&sub) {
            for entry in entries.flatten().take(96) {
                let path = entry.path();
                if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                    && entry.file_type().is_ok_and(|t| t.is_file())
                    && let Some(raw) = path.to_str()
                    && let Some(norm) = executable(raw)
                {
                    let base = exe_name(&norm);
                    if !is_helper_exe(base) && seen.insert(norm.clone()) {
                        found.push(norm);
                    }
                }
                if found.len() >= 24 {
                    break;
                }
            }
        }
        for name in known {
            let candidate = sub.join(name);
            if candidate.is_file()
                && let Some(raw) = candidate.to_str()
                && let Some(norm) = executable(raw)
                && seen.insert(norm.clone())
            {
                found.push(norm);
            }
        }
        if found.len() >= 24 {
            break;
        }
    }
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= LOCATION_CACHE_CAP {
            guard.clear();
        }
        guard.insert(key, (mtime, found.clone()));
    }
    found
}

fn paths(game: &Value, profile: &Profile) -> HashSet<String> {
    let id = game["id"].as_str().unwrap_or_default();
    let title = game["title"].as_str().unwrap_or_default();
    let known = known_executables(title);
    let preferences = &profile.library["preferences"][id];
    let base = preferences["profile"]["executable"].as_str();
    let options = preferences["launchOptions"]["items"]
        .as_array()
        .into_iter()
        .flatten()
        .take(12)
        .filter_map(|item| item["profile"]["executable"].as_str());
    let legacy = profile.playtime["configs"][id]["executables"]
        .as_array()
        .into_iter()
        .flatten()
        .take(8)
        .filter_map(Value::as_str);
    let mut out: HashSet<String> = base
        .into_iter()
        .chain(options)
        .chain(legacy)
        .filter_map(executable)
        .collect();
    for copy in game["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|copy| copy["installed"] == true)
    {
        if let Some(norm) = copy["executable"].as_str().and_then(executable) {
            out.insert(norm);
        }
        let mut fallback_helpers = Vec::new();
        let mut added_real = false;
        for raw in copy["gameExecutables"]
            .as_array()
            .into_iter()
            .flatten()
            .take(32)
            .filter_map(Value::as_str)
        {
            if let Some(norm) = executable(raw) {
                if !is_helper_exe(exe_name(&norm)) {
                    out.insert(norm);
                    added_real = true;
                } else {
                    fallback_helpers.push(norm);
                }
            }
        }
        if let Some(loc) = copy["location"].as_str().filter(|s| !s.is_empty()) {
            for norm in installed_location_exes(loc, known) {
                out.insert(norm);
                added_real = true;
            }
        }
        if !added_real {
            out.extend(fallback_helpers);
        }
    }
    // A Roblox install also contains persistent crash, installer and Studio helpers.
    // Those are never gameplay, even if supplied by old detection settings or directory scans.
    let roblox = known.iter().any(|name| is_roblox_player(name))
        || game["versions"].as_array().into_iter().flatten().any(|copy| copy["source"] == "Roblox");
    if roblox {
        out.retain(|path| is_roblox_player(path));
    }
    out
}

fn local_enabled(profile: &Profile) -> bool {
    profile.library["settings"]["guestMode"] != true
        && profile.library["settings"]["localPlaytime"] != false
}

fn history_enabled(profile: &Profile) -> bool {
    profile.library["settings"]["guestMode"] != true
        && profile.library["settings"]["recordHistory"] != false
}

fn local_game(game: &Value) -> bool {
    game["kind"] == "game"
        && game["storePlaytimeKnown"]
            .as_bool()
            .unwrap_or(game["playtimeKnown"] == true)
            == false
}

fn short_interval(now: f64, earlier: f64) -> bool {
    now > earlier && now - earlier <= MAX_GAP
}

fn choose<'a>(
    rows: impl IntoIterator<Item = &'a Process>,
    exact: &HashMap<String, Option<(&str, &str)>>,
    now: f64,
) -> BTreeMap<String, Running> {
    let mut live = BTreeMap::<String, Running>::new();
    for process in rows {
        let (Some(path), Some(creation)) = (
            process.path.as_deref().and_then(executable),
            process.creation,
        ) else {
            continue;
        };
        let Some(Some((id, title))) = exact.get(&path).copied() else {
            continue;
        };
        let Some(launch) = (creation / 10_000).checked_sub(EPOCH_OFFSET) else {
            continue;
        };
        if launch as f64 > now {
            continue;
        }
        let row = Running {
            id: id.into(),
            title: title.into(),
            pid: process.pid,
            creation,
            path,
            since: now,
            observed_at: Some(now),
            span: None,
            seconds: 0.0,
            activity: "running".into(),
        };
        if let Some(old) = live.get(id) {
            if (old.creation, old.pid) <= (row.creation, row.pid) {
                continue;
            }
        } else if live.len() >= MAX_ACTIVE {
            continue;
        }
        live.insert(id.into(), row);
    }
    live
}

impl GameTracker {
    pub fn process_filter(&self, profile: &Profile, games: &[Value]) -> ProcessFilter {
        let names = games
            .iter()
            .filter(|game| game["kind"] == "game")
            .flat_map(|game| paths(game, profile))
            .map(|path| exe_name(&path).to_owned())
            .collect();
        let pids = self
            .running
            .values()
            .chain(self.direct.values())
            .map(|run| run.pid)
            .collect();
        ProcessFilter { names, pids }
    }

    pub fn set_guest(&mut self, guest: bool) {
        if guest && !self.runtime_guest {
            self.reset_playtime();
            self.reset_history();
        }
        self.runtime_guest = guest;
    }

    pub fn active_history_ids(&self) -> HashSet<String> {
        use sha2::{Digest, Sha256};
        self.running
            .values()
            .filter_map(|run| run.span.as_ref())
            .map(|span| {
                let identity = format!("{}:{}:{}", span.game, span.pid, span.creation);
                format!(
                    "rust-observed-{:x}",
                    Sha256::digest(format!("{identity}:{}", span.start).as_bytes())
                )
            })
            .collect()
    }

    pub fn snapshot(&self) -> Vec<Value> {
        self.running.values().map(Running::row).collect()
    }

    fn row(&self, profile: &Profile, id: &str) -> Value {
        let saved = &profile.playtime["totals"][id];
        let manual = self.manual.contains_key(id) && local_enabled(profile) && !self.runtime_guest;
        let automatically = local_enabled(profile)
            && !self.runtime_guest
            && self.running.get(id).is_some_and(|run| {
                !self
                    .suppressed
                    .get(id)
                    .is_some_and(|identity| *identity == (run.pid, run.creation))
            });
        let since = saved["since"]
            .as_f64()
            .or_else(|| self.pending.get(id).map(|(_, at)| *at));
        json!({"id":id,"state":if manual||automatically {"running"} else {"idle"},
            "mode":if manual {"manual"} else if automatically {"automatic"} else {""},
            "seconds":saved["seconds"].as_f64().unwrap_or_default()
                +self.pending.get(id).map_or(0.0,|(seconds,_)|*seconds),
            "since":since})
    }

    pub fn decorate(&self, profile: &Profile, game: &mut Value) {
        let Some(id) = game["id"].as_str().map(str::to_owned) else {
            return;
        };
        if let Some(run) = self.running.get(&id) {
            let active_at = run
                .span
                .as_ref()
                .map(|s| s.end)
                .unwrap_or(run.since);
            let prev = game["lastPlayed"].as_f64().unwrap_or_default();
            if active_at > prev {
                game["lastPlayed"] = json!(active_at);
            }
        }
        if !local_game(game) {
            return;
        }
        let mut row = self.row(profile, &id);
        row["configured"] = json!(!paths(game, profile).is_empty());
        if row["since"].is_number()
            && profile.library["settings"]["guestMode"] != true
            && !self.runtime_guest
        {
            game["playtime"] = json!(row["seconds"].as_f64().unwrap_or_default() / 60.0);
            game["playtimeKnown"] = json!(true);
            game["localPlaytime"] = json!(true);
            game["statsSource"] = json!("Orbit (local)");
        }
        game["tracking"] = row;
    }

    fn credit(&mut self, id: &str, from: f64, now: f64) {
        let start = self.paid_through.get(id).copied().unwrap_or(from).max(from);
        if now > start {
            let value = self.pending.entry(id.into()).or_insert((0.0, now));
            value.0 += (now - start) / 1000.0;
            value.1 = now;
        }
        self.paid_through.insert(id.into(), now);
    }

    pub fn start_manual(
        &mut self,
        profile: &mut Profile,
        game: &Value,
        now: f64,
    ) -> Result<(), String> {
        if !local_enabled(profile) || self.runtime_guest || !local_game(game) {
            return Err("Local playtime is unavailable for this entry.".into());
        }
        let id = game["id"].as_str().ok_or("Choose a game.")?;
        if self.manual.len() >= MAX_ACTIVE && !self.manual.contains_key(id) {
            return Err("Too many timers are running.".into());
        }
        if !self.manual.contains_key(id) {
            profile.checkpoint_playtime(&[(id.into(), 0.0, now)])?;
            self.suppressed.remove(id);
            self.manual.insert(id.into(), now);
        }
        Ok(())
    }

    pub fn stop_manual(&mut self, profile: &mut Profile, id: &str, now: f64) -> Result<(), String> {
        if let Some(start) = self.manual.remove(id)
            && local_enabled(profile)
            && !self.runtime_guest
            && short_interval(now, start)
        {
            self.credit(id, start, now);
        }
        if let Some(run) = self.running.get(id) {
            self.suppressed.insert(id.into(), (run.pid, run.creation));
        }
        self.flush(profile, now)
    }

    pub fn reset_playtime(&mut self) {
        self.manual.clear();
        self.pending.clear();
        self.paid_through.clear();
        self.suppressed.clear();
        self.local_was_enabled = false;
    }

    pub fn has_manual_timer(&self, id: Option<&str>) -> bool {
        id.map_or(!self.manual.is_empty(), |id| self.manual.contains_key(id))
    }

    pub fn reset_history(&mut self) {
        self.history.clear();
        for session in self.running.values_mut() {
            session.span = None;
        }
        self.history_was_enabled = false;
    }

    pub fn flush(&mut self, profile: &mut Profile, now: f64) -> Result<(), String> {
        if local_enabled(profile) && !self.runtime_guest {
            let totals: Vec<_> = self
                .pending
                .iter()
                .map(|(id, (seconds, at))| (id.clone(), *seconds, *at))
                .collect();
            profile.checkpoint_playtime(&totals)?;
        }
        self.pending.clear();
        if history_enabled(profile) && !self.runtime_guest {
            let mut spans = self.history.clone();
            spans.extend(self.running.values().filter_map(|run| run.span.clone()));
            profile.checkpoint_history(&spans, now)?;
        }
        self.history.clear();
        self.last_saved = now;
        Ok(())
    }

    pub fn register_direct(&mut self, id: &str, title: &str, pid: u32, path: &Path) {
        let Some(path) = path.to_str().and_then(executable) else {
            return;
        };
        let Some(process) = native::process(pid) else {
            return;
        };
        if process.path.as_deref().and_then(executable).as_deref() != Some(path.as_str()) {
            return;
        }
        let Some(creation) = process.creation else {
            return;
        };
        if self.direct.len() >= MAX_ACTIVE && !self.direct.contains_key(id) {
            return;
        }
        let now = orbit_core::history::now_millis();
        self.direct.insert(
            id.into(),
            Running {
                id: id.into(),
                title: title.into(),
                pid,
                creation,
                path,
                since: now,
                observed_at: Some(now),
                span: None,
                seconds: 0.0,
                activity: native::window_activity(pid).into(),
            },
        );
    }

    pub fn observe(
        &mut self,
        profile: &mut Profile,
        games: &[Value],
        processes: &[Process],
        now: f64,
    ) -> Result<Observation, String> {
        self.observe_with_activity(profile, games, processes, now, native::window_activity)
    }

    fn observe_with_activity(
        &mut self,
        profile: &mut Profile,
        games: &[Value],
        processes: &[Process],
        now: f64,
        window_activity: impl Fn(u32) -> &'static str,
    ) -> Result<Observation, String> {
        if !now.is_finite() || now < 0.0 {
            return Err("Game process observation time is unavailable.".into());
        }
        let mut exact = HashMap::new();
        let mut by_protected_name: HashMap<String, Option<(&str, &str, String)>> = HashMap::new();
        let mut record_local = HashSet::new();
        let mut known = HashSet::new();
        for game in games {
            let (Some(id), Some(title)) = (game["id"].as_str(), game["title"].as_str()) else {
                continue;
            };
            if game["kind"] != "game" {
                continue;
            }
            known.insert(id);
            if local_game(game) {
                record_local.insert(id);
            }
            let installed = game["versions"]
                .as_array()
                .is_some_and(|v| v.iter().any(|c| c["installed"] == true));
            for path in paths(game, profile) {
                if installed {
                    let base = exe_name(&path);
                    if !is_helper_exe(base) && !is_generic_exe(base) {
                        by_protected_name
                            .entry(base.to_owned())
                            .and_modify(|owner| {
                                if owner.as_ref().is_some_and(|(cur, _, _)| *cur != id) {
                                    *owner = None;
                                }
                            })
                            .or_insert_with(|| Some((id, title, path.clone())));
                    }
                }
                exact
                    .entry(path)
                    .and_modify(|owner: &mut Option<(&str, &str)>| {
                        if owner.is_some_and(|(current, _)| current != id) {
                            *owner = None;
                        }
                    })
                    .or_insert(Some((id, title)));
            }
        }
        // Roblox can leave its player process alive after the game window closes.
        // Keep minimized windows eligible, but exclude headless players before crediting time.
        let known_roblox: HashSet<_> = self.running.values().chain(self.direct.values())
            .filter(|run| is_roblox_player(&run.path))
            .map(|run| run.pid)
            .collect();
        let headless_roblox: HashSet<_> = processes.iter().filter(|process| {
            (process.name.as_deref().is_some_and(is_roblox_player)
                || process.path.as_deref().is_some_and(is_roblox_player)
                || known_roblox.contains(&process.pid))
                && window_activity(process.pid) == "no-window"
        }).map(|process| process.pid).collect();
        let eligible = || processes.iter().filter(|process| !headless_roblox.contains(&process.pid));
        let by_pid: HashMap<_, _> = eligible()
            .map(|process| (process.pid, process))
            .collect();
        let mut next = choose(eligible(), &exact, now);
        let mut live_protected = HashSet::new();
        for process in eligible() {
            if process.path.is_some() || process.creation.is_some() {
                continue;
            }
            let Some(name) = process.name.as_deref() else {
                continue;
            };
            let Some(Some((id, title, path))) = by_protected_name.get(name) else {
                continue;
            };
            if next.contains_key(*id) || next.len() >= MAX_ACTIVE {
                continue;
            }
            let key = (process.pid, name.to_owned());
            live_protected.insert(key.clone());
            let creation = *self
                .protected_starts
                .entry(key)
                .or_insert_with(|| (now as u64 + EPOCH_OFFSET) * 10_000);
            next.insert(
                (*id).into(),
                Running {
                    id: (*id).into(),
                    title: (*title).into(),
                    pid: process.pid,
                    creation,
                    path: path.clone(),
                    since: now,
                    observed_at: Some(now),
                    span: None,
                    seconds: 0.0,
                    activity: "running".into(),
                },
            );
        }
        self.protected_starts
            .retain(|key, _| live_protected.contains(key));
        self.direct.retain(|_, run| {
            by_pid.get(&run.pid).is_some_and(|process| {
                process
                    .creation
                    .is_none_or(|creation| creation == run.creation)
            })
        });
        for (id, run) in &self.direct {
            if let Some(process) = by_pid.get(&run.pid)
                && process.creation == Some(run.creation)
                && process.path.as_deref().and_then(executable).as_deref()
                    == Some(run.path.as_str())
                && !next.contains_key(id)
                && next.len() < MAX_ACTIVE
            {
                let mut run = run.clone();
                run.observed_at = Some(now);
                next.insert(id.clone(), run);
            }
        }

        let local = local_enabled(profile) && !self.runtime_guest;
        let history = history_enabled(profile) && !self.runtime_guest;
        if !local {
            self.reset_playtime();
        }
        if !history {
            self.reset_history();
        }
        let mut finished = Vec::new();
        let mut updated = HashSet::new();
        for (id, mut old) in std::mem::take(&mut self.running) {
            if !next.contains_key(&id)
                && by_pid.get(&old.pid).is_some_and(|process| {
                    process
                        .creation
                        .is_none_or(|creation| creation == old.creation)
                        && process
                            .path
                            .as_deref()
                            .and_then(executable)
                            .is_none_or(|path| path == old.path)
                })
            {
                let mut unavailable = old.clone();
                unavailable.observed_at = None;
                unavailable.span = None;
                next.insert(id.clone(), unavailable);
            }
            let continued = next.get_mut(&id).filter(|new| old.same(new));
            let contiguous = continued.as_ref().and_then(|new| {
                new.observed_at?;
                old.observed_at.filter(|at| short_interval(now, *at))
            });
            if let Some(run) = continued {
                run.since = old.since;
                run.seconds = old.seconds;
                if let Some(since) = contiguous {
                    run.seconds += (now - since) / 1000.0;
                    let suppressed = self.suppressed.get(&id) == Some(&(run.pid, run.creation));
                    if local
                        && self.local_was_enabled
                        && record_local.contains(id.as_str())
                        && !suppressed
                    {
                        self.credit(&id, since, now);
                        updated.insert(id.clone());
                    }
                    if history && self.history_was_enabled && known.contains(id.as_str()) {
                        let mut span = old.span.take().unwrap_or_else(|| ObservedSpan {
                            game: id.clone(),
                            title: run.title.clone(),
                            pid: run.pid,
                            creation: run.creation,
                            launch_at: ((run.creation / 10_000).saturating_sub(EPOCH_OFFSET)
                                as f64)
                                .min(since),
                            start: since,
                            end: now,
                        });
                        span.end = now;
                        run.span = Some(span);
                    }
                }
            }
            if let Some(span) = old.span {
                if history && self.history.len() < MAX_ACTIVE * 8 {
                    self.history.push(span);
                }
            }
            if !next.contains_key(&id) {
                self.suppressed.remove(&id);
                updated.insert(id.clone());
                finished.push(id);
            }
        }
        // Populate real window activity across the matched PID (or any sibling PID of the same game).
        for (id, run) in &mut next {
            if run.observed_at.is_none() {
                run.activity = "unknown".into();
                continue;
            }
            let mut act = window_activity(run.pid);
            if act == "no-window" {
                for p in eligible() {
                    if p.pid != run.pid
                        && p.path
                            .as_deref()
                            .and_then(executable)
                            .and_then(|path| exact.get(&path).copied().flatten())
                            .is_some_and(|(gid, _)| gid == id)
                    {
                        let cand = window_activity(p.pid);
                        if cand != "no-window" {
                            act = cand;
                            break;
                        }
                    }
                }
            }
            run.activity = act.into();
        }
        if local {
            for (id, start) in std::mem::take(&mut self.manual) {
                if record_local.contains(id.as_str()) {
                    if short_interval(now, start) {
                        self.credit(&id, start, now);
                    }
                    self.manual.insert(id.clone(), now);
                }
                updated.insert(id);
            }
        }
        updated.extend(
            next.keys()
                .filter(|id| record_local.contains(id.as_str()))
                .cloned(),
        );
        self.paid_through
            .retain(|id, _| self.manual.contains_key(id) || next.contains_key(id));
        self.running = next;
        self.local_was_enabled = local;
        self.history_was_enabled = history;
        let write_error = if !finished.is_empty()
            || !self.history.is_empty()
            || now < self.last_saved
            || now - self.last_saved >= CHECKPOINT
        {
            self.flush(profile, now).err()
        } else {
            None
        };
        let updates = updated
            .into_iter()
            .map(|id| self.row(profile, &id))
            .collect();
        Ok(Observation {
            sessions: self.snapshot(),
            updates,
            finished,
            write_error,
        })
    }

    pub fn observe_with_guest(
        &mut self,
        profile: &mut Profile,
        games: &[Value],
        processes: &[Process],
        now: f64,
        guest: bool,
    ) -> Result<Observation, String> {
        self.set_guest(guest);
        self.observe(profile, games, processes, now)
    }

    pub fn window_action(&self, id: &str, close: bool) -> Result<(), String> {
        let run = self
            .running
            .get(id)
            .or_else(|| self.direct.get(id))
            .ok_or("This game session is no longer running.")?;
        native::window_action(run, close)
    }
    pub fn window_ready(&self, id: &str) -> bool {
        self.running
            .get(id)
            .or_else(|| self.direct.get(id))
            .is_some_and(native::window_ready)
    }
    pub fn force_close(&self, id: &str) -> Result<(), String> {
        let run = self
            .running
            .get(id)
            .or_else(|| self.direct.get(id))
            .ok_or("This game session is no longer running.")?;
        native::force_close(run)
    }
}

pub fn report(game: &Value, profile: &Profile, processes: &[Process], now: f64) -> Value {
    let listed = paths(game, profile);
    let names: HashSet<_> = listed.iter().map(|path| exe_name(path)).collect();
    let mut names: Vec<_> = names.into_iter().collect();
    names.sort_unstable();
    let rows: Vec<_>=processes.iter().filter_map(|process| {
        if let Some(path) = process.path.as_deref().and_then(executable) {
            let name=exe_name(&path);
            if !names.contains(&name) {return None;}
            let activity=if is_roblox_player(&path) { native::window_activity(process.pid) } else { "running" };
            let matched=listed.contains(&path)&&process.creation.is_some()&&activity!="no-window";
            return Some(json!({"name":name,"pid":process.pid,"activity":activity,"matched":matched,"pathAvailable":true}));
        }
        let name = process.name.as_deref()?;
        if !names.contains(&name) || is_helper_exe(name) || is_generic_exe(name) {
            return None;
        }
        let activity=if is_roblox_player(name) { native::window_activity(process.pid) } else { "running" };
        Some(json!({"name":name,"pid":process.pid,"activity":activity,"matched":activity!="no-window","pathAvailable":false}))
    }).collect();
    let status = if listed.is_empty() {
        "Choose the game executable to enable detection."
    } else if rows.iter().any(|row| row["matched"] == true) {
        "Verified running game"
    } else {
        "No verified running game"
    };
    json!({"title":game["title"],"status":status,"note":"Detection matches full executable paths.",
        "expectedNames":names,"processes":rows,"checkedAt":now})
}

pub fn processes() -> Result<Vec<Process>, String> {
    native::processes(None)
}

pub fn processes_for(filter: &ProcessFilter) -> Result<Vec<Process>, String> {
    native::processes(Some(filter))
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{ffi::OsString, mem::size_of, os::windows::ffi::OsStringExt, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::WindowsAndMessaging::*,
    };

    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    fn inspect(pid: u32, handle: &Handle, buffer: &mut [u16]) -> Process {
        let mut length = buffer.len() as u32;
        let path =
            (unsafe { QueryFullProcessImageNameW(handle.0, 0, buffer.as_mut_ptr(), &mut length) }
                != 0)
                .then(|| {
                    OsString::from_wide(&buffer[..length as usize])
                        .into_string()
                        .ok()
                })
                .flatten();
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let creation = (unsafe {
            GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user)
        } != 0)
            .then_some(
                (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime),
            );
        let name = path.as_deref().map(|p| exe_name(p).to_lowercase());
        Process {
            pid,
            path,
            creation,
            name,
        }
    }

    fn open(pid: u32) -> Option<Handle> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        (!handle.is_null()).then(|| Handle(handle))
    }

    pub(super) fn process(pid: u32) -> Option<Process> {
        let handle = open(pid)?;
        Some(inspect(pid, &handle, &mut vec![0; 32_768]))
    }

    pub(super) fn processes(filter: Option<&ProcessFilter>) -> Result<Vec<Process>, String> {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err("Windows process list unavailable.".into());
        }
        let snapshot = Handle(snapshot);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut available = unsafe { Process32FirstW(snapshot.0, &mut entry) };
        if available == 0 {
            return Err("Windows process list unavailable.".into());
        }
        let mut rows = Vec::new();
        let mut buffer = vec![0; 32_768];
        while available != 0 {
            if rows.len() >= 32_768 {
                return Err("Windows process list exceeds its limit.".into());
            }
            let pid = entry.th32ProcessID;
            let length = entry
                .szExeFile
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(entry.szExeFile.len());
            let proc_name = String::from_utf16_lossy(&entry.szExeFile[..length]).to_lowercase();
            let eligible = filter.is_none_or(|filter| {
                filter.pids.contains(&pid) || filter.names.contains(&proc_name)
            });
            rows.push(if eligible {
                open(pid)
                    .as_ref()
                    .map(|handle| {
                        let mut process = inspect(pid, handle, &mut buffer);
                        process.name.get_or_insert_with(|| proc_name.clone());
                        process
                    })
                    .unwrap_or(Process {
                        pid,
                        path: None,
                        creation: None,
                        name: Some(proc_name),
                    })
            } else {
                Process {
                    pid,
                    path: None,
                    creation: None,
                    name: None,
                }
            });
            available = unsafe { Process32NextW(snapshot.0, &mut entry) };
        }
        if unsafe { GetLastError() } != 18 {
            return Err("Windows process list was incomplete.".into());
        }
        Ok(rows)
    }

    pub(super) fn window_action(run: &Running, close: bool) -> Result<(), String> {
        let changed = "This game process changed. Refresh running games.";
        let handle = open(run.pid).ok_or(changed)?;
        let process = inspect(run.pid, &handle, &mut vec![0; 32_768]);
        if process.creation != Some(run.creation)
            || process.path.as_deref().and_then(executable).as_deref() != Some(run.path.as_str())
        {
            return Err(changed.into());
        }
        struct Target {
            pid: u32,
            window: HWND,
        }
        unsafe extern "system" fn find(window: HWND, data: isize) -> i32 {
            let target = unsafe { &mut *(data as *mut Target) };
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(window, &mut pid);
            }
            if pid == target.pid
                && unsafe { IsWindowVisible(window) } != 0
                && unsafe { GetWindow(window, GW_OWNER) }.is_null()
            {
                target.window = window;
                return 0;
            }
            1
        }
        let mut target = Target {
            pid: run.pid,
            window: null_mut(),
        };
        unsafe {
            EnumWindows(Some(find), (&mut target as *mut Target) as isize);
        }
        if target.window.is_null() {
            return Err("The running game has no available window.".into());
        }
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(target.window, &mut pid);
        }
        if pid != run.pid {
            return Err(changed.into());
        }
        let succeeded = unsafe {
            if close {
                PostMessageW(target.window, WM_CLOSE, 0, 0)
            } else {
                ShowWindow(target.window, SW_RESTORE);
                SetForegroundWindow(target.window)
            }
        };
        if succeeded == 0 {
            return Err("Windows could not complete the game window action.".into());
        }
        Ok(())
    }
    pub(super) fn window_ready(run: &Running) -> bool {
        let Some(current) = process(run.pid) else {
            return false;
        };
        if current.creation != Some(run.creation)
            || current.path.as_deref().and_then(executable).as_deref() != Some(run.path.as_str())
        {
            return false;
        }
        struct Find {
            pid: u32,
            found: bool,
        }
        unsafe extern "system" fn visit(window: HWND, data: isize) -> i32 {
            let find = unsafe { &mut *(data as *mut Find) };
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(window, &mut pid);
            }
            if pid == find.pid
                && unsafe { IsWindowVisible(window) } != 0
                && unsafe { GetWindow(window, GW_OWNER) }.is_null()
            {
                find.found = true;
                return 0;
            }
            1
        }
        let mut find = Find {
            pid: run.pid,
            found: false,
        };
        unsafe {
            EnumWindows(Some(visit), (&mut find as *mut Find) as isize);
        };
        find.found
    }
    pub(super) fn window_activity(pid: u32) -> &'static str {
        use windows_sys::Win32::{
            Foundation::RECT,
            Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
        };
        let fg = unsafe { GetForegroundWindow() };
        if !fg.is_null() {
            let mut fg_pid = 0;
            unsafe {
                GetWindowThreadProcessId(fg, &mut fg_pid);
            }
            if fg_pid == pid && unsafe { IsWindowVisible(fg) } != 0 && unsafe { IsIconic(fg) } == 0 {
                let mut w_rect = RECT::default();
                if unsafe { GetWindowRect(fg, &mut w_rect) } != 0 {
                    let monitor = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) };
                    if !monitor.is_null() {
                        let mut info = MONITORINFO {
                            cbSize: size_of::<MONITORINFO>() as u32,
                            ..Default::default()
                        };
                        if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0
                            && w_rect.left <= info.rcMonitor.left
                            && w_rect.top <= info.rcMonitor.top
                            && w_rect.right >= info.rcMonitor.right
                            && w_rect.bottom >= info.rcMonitor.bottom
                        {
                            return "fullscreen";
                        }
                    }
                }
                return "foreground";
            }
        }
        struct Search {
            pid: u32,
            hwnd: HWND,
        }
        unsafe extern "system" fn find(window: HWND, data: isize) -> i32 {
            let search = unsafe { &mut *(data as *mut Search) };
            let mut win_pid = 0;
            unsafe {
                GetWindowThreadProcessId(window, &mut win_pid);
            }
            if win_pid == search.pid && unsafe { IsWindowVisible(window) } != 0 {
                let mut rect = RECT::default();
                let sized = unsafe { GetWindowRect(window, &mut rect) } != 0
                    && ((rect.right - rect.left > 0 && rect.bottom - rect.top > 0)
                        || unsafe { IsIconic(window) } != 0);
                if sized && unsafe { GetWindow(window, GW_OWNER) }.is_null() {
                    search.hwnd = window;
                    return 0;
                }
            }
            1
        }
        let mut search = Search {
            pid,
            hwnd: null_mut(),
        };
        unsafe {
            EnumWindows(Some(find), (&mut search as *mut Search) as isize);
        }
        if search.hwnd.is_null() {
            return "no-window";
        }
        if unsafe { IsIconic(search.hwnd) } != 0 {
            return "minimized";
        }
        "background"
    }
    pub(super) fn force_close(run: &Running) -> Result<(), String> {
        use windows_sys::Win32::System::Threading::{PROCESS_TERMINATE, TerminateProcess};
        let raw = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
                0,
                run.pid,
            )
        };
        if raw.is_null() {
            return Err("Windows could not open this game process for closing.".into());
        }
        let handle = Handle(raw);
        let process = inspect(run.pid, &handle, &mut vec![0; 32768]);
        if process.creation != Some(run.creation)
            || process.path.as_deref().and_then(executable).as_deref() != Some(run.path.as_str())
        {
            return Err("This game process changed. Refresh running games.".into());
        }
        if unsafe { TerminateProcess(handle.0, 1) } == 0 {
            return Err("Windows could not force close this game.".into());
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod native {
    use super::*;
    pub(super) fn process(_: u32) -> Option<Process> {
        None
    }
    pub(super) fn processes(_: Option<&ProcessFilter>) -> Result<Vec<Process>, String> {
        Err("Running games detection is available on Windows.".into())
    }
    pub(super) fn window_ready(_: &Running) -> bool {
        false
    }
    pub(super) fn window_activity(_: u32) -> &'static str {
        "running"
    }
    pub(super) fn window_action(_: &Running, _: bool) -> Result<(), String> {
        Err("Game window controls are available on Windows.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn roblox_player_name_is_recognized_with_either_path_separator() {
        for path in [
            r"C:\Users\Test\Roblox\RobloxPlayerBeta.exe",
            "C:/Users/Test/Roblox/RobloxPlayerBeta.exe",
            "RobloxPlayerBeta.exe",
        ] {
            assert_eq!(exe_name(path), "RobloxPlayerBeta.exe");
            assert!(is_roblox_player(path));
        }
        assert!(!is_roblox_player("C:/Roblox/RobloxCrashHandler.exe"));
        assert!(is_roblox_player("ROBLOXPLAYER.EXE"));
    }

    fn game(id: &str, path: &str) -> Value {
        json!({"id":id,"title":id,"kind":"game","storePlaytimeKnown":false,
            "versions":[{"installed":true,"executable":path}]})
    }

    fn process(pid: u32, path: &str, launch: f64) -> Process {
        Process {
            pid,
            path: Some(path.into()),
            creation: Some((launch as u64 + EPOCH_OFFSET) * 10_000),
            name: executable(path).map(|p| exe_name(&p).to_owned()),
        }
    }

    #[test]
    fn a_closed_roblox_player_does_not_turn_its_crash_handler_or_other_helpers_into_gameplay() {
        let root = std::env::temp_dir().join(format!("orbit-roblox-helper-regression-{}", std::process::id()));
        let install = root.join("version");
        fs::create_dir_all(&install).unwrap();
        let files = ["RobloxPlayerBeta.exe", "RobloxCrashHandler.exe", "RobloxPlayerInstaller.exe", "RobloxStudioBeta.exe"]
            .map(|name| {let path=install.join(name);fs::write(&path,b"Inert fixture").unwrap();path.to_string_lossy().into_owned()});
        let mut profile = Profile::open(&root.join("profile")).unwrap();
        profile.playtime["configs"]["roblox"] = json!({"executables":[files[1]]});
        let game = json!({"id":"roblox","title":"Roblox","kind":"game","storePlaytimeKnown":false,
            "versions":[{"source":"Roblox","installed":true,"location":install,"executable":files[0],"gameExecutables":[files[1],files[2],files[3]]}]});
        let expected = paths(&game,&profile);
        assert_eq!(expected, HashSet::from([executable(&files[0]).unwrap()]));
        let t0 = 1_700_000_000_000.0;
        let processes:Vec<_> = files.iter().enumerate().map(|(i,path)|process(7+i as u32,path,t0)).collect();
        let mut tracker=GameTracker::default();
        let closed=tracker.observe_with_activity(&mut profile,std::slice::from_ref(&game),&processes,t0,|_|"no-window").unwrap();
        assert!(closed.sessions.is_empty());
        let minimized=tracker.observe_with_activity(&mut profile,std::slice::from_ref(&game),&processes,t0+5_000.0,|pid|if pid==7 {"minimized"} else {"background"}).unwrap();
        assert_eq!(minimized.sessions.len(),1);
        assert_eq!(minimized.sessions[0]["pid"],7);
        assert_eq!(minimized.sessions[0]["activity"],"minimized");
        tracker.observe_with_activity(&mut profile,std::slice::from_ref(&game),&processes,t0+10_000.0,|pid|if pid==7 {"foreground"} else {"no-window"}).unwrap();
        let closed=tracker.observe_with_activity(&mut profile,&[game],&processes,t0+15_000.0,|_|"no-window").unwrap();
        assert_eq!(closed.finished,["roblox"]);
        assert!(closed.sessions.is_empty());
        assert_eq!(profile.playtime["totals"]["roblox"]["seconds"],5.0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn crash_reporters_cannot_be_reintroduced_by_explicit_paths_or_helper_fallbacks() {
        for path in [r"C:\Roblox\RobloxCrashHandler.exe",r"C:\Game\UnityCrashHandler64.exe",r"C:\Game\CrashReportClient.exe",r"C:\Game\crashpad_handler.exe"] {
            assert!(executable(path).is_none(),"{path}");
        }
        assert!(executable(r"C:\Games\Crash Bandicoot.exe").is_some());
        let root=std::env::temp_dir().join(format!("orbit-reporter-fallback-{}",std::process::id()));
        let mut profile=Profile::open(&root).unwrap();
        let path=r"C:\Old Roblox\RobloxCrashHandler.exe";
        let mut game=game("one",path);
        game["versions"][0]["gameExecutables"]=json!([path]);
        profile.library["preferences"]["one"]["profile"]=json!({"executable":path});
        assert!(paths(&game,&profile).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn detection_report_does_not_call_a_windowless_roblox_player_verified_gameplay() {
        let root=std::env::temp_dir().join(format!("orbit-roblox-report-{}",std::process::id()));
        let profile=Profile::open(&root).unwrap();
        let path=r"C:\Roblox\RobloxPlayerBeta.exe";
        let game=game("roblox",path);
        let now=1_700_000_000_000.0;
        let result=report(&game,&profile,&[process(u32::MAX,path,now)],now);
        assert_eq!(result["status"],"No verified running game");
        assert_eq!(result["processes"][0]["matched"],false);
        assert_eq!(result["processes"][0]["activity"],"no-window");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn roblox_window_close_stops_time_even_when_the_process_remains_or_becomes_opaque() {
        let root = std::env::temp_dir().join(format!("orbit-roblox-close-{}", std::process::id()));
        let mut profile = Profile::open(&root).unwrap();
        let path = r"C:\Roblox\Versions\current\RobloxPlayerBeta.exe";
        let games = [game("roblox", path)];
        let t0 = 1_700_000_000_000.0;
        for opaque in [false, true] {
            let mut tracker = GameTracker::default();
            let player = process(7, path, t0);
            let visible = tracker.observe_with_activity(&mut profile, &games, std::slice::from_ref(&player), t0, |_| "foreground").unwrap();
            assert_eq!(visible.sessions.len(), 1);
            // The direct-launch fallback is subject to the same window rule.
            tracker.direct.insert("roblox".into(), tracker.running["roblox"].clone());
            let minimized = tracker.observe_with_activity(&mut profile, &games, std::slice::from_ref(&player), t0 + 5_000.0, |_| "minimized").unwrap();
            assert_eq!(minimized.sessions[0]["activity"], "minimized");
            let seconds = profile.playtime["totals"]["roblox"]["seconds"].as_f64().unwrap_or_default()
                + tracker.pending.get("roblox").map_or(0.0, |(seconds, _)| *seconds);
            let resident = if opaque {
                Process { pid: 7, path: None, creation: None, name: None }
            } else { player };
            let closed = tracker.observe_with_activity(&mut profile, &games, std::slice::from_ref(&resident), t0 + 10_000.0, |_| "no-window").unwrap();
            assert_eq!(closed.finished, ["roblox"]);
            assert!(closed.sessions.is_empty());
            assert!(tracker.direct.is_empty());
            assert!(closed.write_error.is_none());
            assert_eq!(profile.playtime["totals"]["roblox"]["seconds"].as_f64().unwrap(), seconds);
            let still_closed = tracker.observe_with_activity(&mut profile, &games, &[resident], t0 + 15_000.0, |_| "no-window").unwrap();
            assert!(still_closed.sessions.is_empty());
            assert_eq!(profile.playtime["totals"]["roblox"]["seconds"].as_f64().unwrap(), seconds);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn detection_requires_an_exact_unique_path_and_protected_names_do_not_match() {
        let path = r"C:\Games\One\same.exe";
        let normalized = executable(path).unwrap();
        let now = 1_700_000_000_000.0;
        let exact = HashMap::from([(normalized.clone(), Some(("one", "One")))]);
        let rows = [
            process(1, r"C:\Games\Two\same.exe", now),
            process(2, path, now),
            Process {
                pid: 3,
                path: None,
                creation: None,
                name: None,
            },
            process(4, path, now - 500.0),
        ];
        let found = choose(&rows, &exact, now);
        assert_eq!(found.len(), 1);
        assert_eq!(found["one"].pid, 4);
        assert!(choose(&rows, &HashMap::from([(normalized, None)]), now).is_empty());
    }

    #[test]
    fn installed_folder_scan_and_protected_eac_processes_track_steam_sessions_and_history() {
        let root = std::env::temp_dir().join(format!("orbit-vrc-tracking-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let game_dir = root.join("VRChat");
        fs::create_dir_all(&game_dir).unwrap();
        for exe in [
            "launch.exe",
            "install.exe",
            "start_protected_game.exe",
            "UnityCrashHandler64.exe",
            "VRChat.exe",
        ] {
            fs::write(game_dir.join(exe), b"MZ").unwrap();
        }
        let mut profile = Profile::open(&root.join("profile")).unwrap();
        let launch_exe = game_dir.join("launch.exe").to_string_lossy().into_owned();
        let vrc_exe = game_dir.join("VRChat.exe").to_string_lossy().into_owned();
        let game = json!({
            "id": "steam:438100",
            "title": "VRChat",
            "kind": "game",
            "playtime": 189342,
            "playtimeKnown": true,
            "storePlaytimeKnown": true,
            "versions": [{
                "installed": true,
                "location": game_dir.to_string_lossy().into_owned(),
                "gameExecutables": [launch_exe]
            }]
        });
        let generic_game = json!({
            "id": "custom:same",
            "title": "Same Game",
            "kind": "game",
            "storePlaytimeKnown": false,
            "versions": [{
                "installed": true,
                "executable": r"C:\Games\Same\same.exe"
            }]
        });
        let games = [game.clone(), generic_game];
        let mut tracker = GameTracker::default();
        let filter = tracker.process_filter(&profile, &games);
        assert!(filter.names.contains("vrchat.exe"));
        assert!(!filter.names.contains("launch.exe"));
        assert!(!filter.names.contains("start_protected_game.exe"));
        assert!(!filter.names.contains("unitycrashhandler64.exe"));

        // Generic basename without full path must NOT match via protected fallback; EAC-protected vrchat.exe MUST match.
        let t0 = 1_795_640_000_000.0;
        let procs = [
            Process {
                pid: 201,
                path: None,
                creation: None,
                name: Some("same.exe".into()),
            },
            Process {
                pid: 202,
                path: None,
                creation: None,
                name: Some("vrchat.exe".into()),
            },
        ];
        let first = tracker.observe(&mut profile, &games, &procs, t0).unwrap();
        assert_eq!(first.sessions.len(), 1);
        assert_eq!(first.sessions[0]["id"], "steam:438100");
        assert_eq!(first.sessions[0]["pid"], 202);

        let second = tracker
            .observe(&mut profile, &games, &procs, t0 + 5_000.0)
            .unwrap();
        assert_eq!(second.sessions[0]["seconds"], 5.0);

        let finished = tracker
            .observe(&mut profile, &games, &[], t0 + 10_000.0)
            .unwrap();
        assert_eq!(finished.finished, ["steam:438100"]);
        let history: Value = serde_json::from_slice(
            &fs::read(root.join("profile").join("activity-history.json")).unwrap(),
        )
        .unwrap();
        let sessions = history["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0]["gameId"], "steam:438100");
        assert_eq!(
            sessions[0]["endedAt"].as_f64().unwrap() - sessions[0]["startedAt"].as_f64().unwrap(),
            5_000.0
        );
        // Full path still works cleanly too.
        let report_val = report(
            &game,
            &profile,
            &[process(203, &vrc_exe, t0)],
            t0 + 12_000.0,
        );
        assert_eq!(report_val["status"], "Verified running game");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn manual_and_auto_share_time_and_sleep_or_unverified_processes_create_gaps() {
        let root = std::env::temp_dir().join(format!("orbit-tracking-test-{}", std::process::id()));
        let mut profile = Profile::open(&root).unwrap();
        let path = r"C:\Games\One\game.exe";
        let game = game("one", path);
        let games = [game.clone()];
        let first = 1_700_000_000_000.0;
        let running = process(7, path, first - 500.0);
        let mut tracker = GameTracker::default();
        tracker.start_manual(&mut profile, &game, first).unwrap();
        tracker
            .observe(&mut profile, &games, std::slice::from_ref(&running), first)
            .unwrap();
        tracker
            .observe(
                &mut profile,
                &games,
                std::slice::from_ref(&running),
                first + 5_000.0,
            )
            .unwrap();
        tracker
            .stop_manual(&mut profile, "one", first + 5_000.0)
            .unwrap();
        assert_eq!(profile.playtime["totals"]["one"]["seconds"], 5.0);

        let later = first + 100_000.0;
        tracker
            .observe(&mut profile, &games, std::slice::from_ref(&running), later)
            .unwrap();
        let opaque = Process {
            pid: 7,
            path: None,
            creation: None,
            name: None,
        };
        let result = tracker
            .observe(&mut profile, &games, &[opaque], later + 5_000.0)
            .unwrap();
        assert!(result.finished.is_empty());
        assert_eq!(result.sessions[0]["activity"], "unknown");

        let reused = process(7, path, later + 7_000.0);
        tracker
            .observe(
                &mut profile,
                &games,
                std::slice::from_ref(&reused),
                later + 10_000.0,
            )
            .unwrap();
        tracker
            .observe(&mut profile, &games, &[reused], later + 15_000.0)
            .unwrap();
        let finished = tracker
            .observe(&mut profile, &games, &[], later + 20_000.0)
            .unwrap();
        assert_eq!(finished.finished, ["one"]);
        assert!(finished.write_error.is_none());
        assert_eq!(profile.playtime["totals"]["one"]["seconds"], 10.0);
        let history: Value =
            serde_json::from_slice(&fs::read(root.join("activity-history.json")).unwrap()).unwrap();
        assert_eq!(history["sessions"].as_array().unwrap().len(), 2);
        assert!(history["sessions"].as_array().unwrap().iter().all(|row| {
            row["endedAt"].as_f64().unwrap() - row["startedAt"].as_f64().unwrap() == 5_000.0
        }));
        fs::remove_dir_all(root).unwrap();
    }
}

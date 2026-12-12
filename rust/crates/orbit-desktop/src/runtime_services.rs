use crate::{Backend, clipboard_image, current_sessions, game_tracking, rust_updates, snapshot_with_discovery};
use orbit_core::history::now_millis;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant, SystemTime},
};
use tauri::{AppHandle, Emitter, Manager};

pub struct Handoff {
    pub id: String,
    pub switched: bool,
    started: Instant,
    phase: &'static str,
    seen: bool,
}
impl Handoff {
    pub fn protects_renderer(&self) -> bool {
        self.phase != "ended"
    }

    pub fn new(id: String) -> Self {
        Self {
            id,
            switched: false,
            started: Instant::now(),
            phase: "starting",
            seen: false,
        }
    }
}

#[derive(Clone)]
struct RecapBaseline {
    unlocked: Option<u64>,
    stats_source: Option<String>,
    stats_updated_at: f64,
}

#[derive(Default)]
pub struct RecapState {
    baselines: Mutex<HashMap<String, RecapBaseline>>,
    live: Mutex<HashSet<String>>,
    backups: Mutex<HashMap<String, Value>>,
}

impl RecapState {
    pub fn clear(&self) {
        if let Ok(mut b) = self.baselines.lock() {
            b.clear();
        }
        if let Ok(mut l) = self.live.lock() {
            l.clear();
        }
    }

    pub fn record_backup(&self, game_id: &str, status: Value) {
        if let Ok(mut guard) = self.backups.lock() {
            if guard.len() >= 100
                && !guard.contains_key(game_id)
                && let Some(old) = guard.keys().next().cloned()
            {
                guard.remove(&old);
            }
            guard.insert(game_id.to_owned(), status);
        }
    }

    pub fn backup_status(&self, game_id: &str, ended_at: f64, next_started_at: f64) -> Value {
        let Ok(guard) = self.backups.lock() else {
            return Value::Null;
        };
        let Some(status) = guard.get(game_id) else {
            return Value::Null;
        };
        let at = status["at"].as_f64().unwrap_or(0.0);
        if at >= ended_at - 1000.0 && at < next_started_at && at - ended_at < 300_000.0 {
            json!({
                "phase": status["phase"],
                "message": status["message"],
                "at": status["at"],
            })
        } else {
            Value::Null
        }
    }

    pub fn achievement_delta(&self, session_id: &str, game: Option<&Value>, ended_at: f64) -> Value {
        let Some(game) = game else {
            return Value::Null;
        };
        let Ok(guard) = self.baselines.lock() else {
            return Value::Null;
        };
        let Some(base) = guard.get(session_id) else {
            return Value::Null;
        };
        let (Some(b_unlocked), Some(cur_unlocked)) =
            (base.unlocked, game["achievements"]["unlocked"].as_u64())
        else {
            return Value::Null;
        };
        let stats_source = game["statsSource"].as_str().map(str::to_owned);
        let updated_at = game["statsUpdatedAt"].as_f64().unwrap_or(0.0);
        if cur_unlocked >= b_unlocked
            && stats_source == base.stats_source
            && updated_at > ended_at
            && updated_at > base.stats_updated_at
        {
            json!(cur_unlocked - b_unlocked)
        } else {
            Value::Null
        }
    }

    fn observe(&self, sessions_snap: &Value, games: &[Value], enabled: bool) -> Vec<Value> {
        if !enabled {
            self.clear();
            return Vec::new();
        }
        let rows = sessions_snap["sessions"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let by_id: HashMap<&str, &Value> = games
            .iter()
            .filter_map(|g| Some((g["id"].as_str()?, g)))
            .collect();
        let mut active = HashSet::new();
        let mut active_games = HashSet::new();
        if let Ok(mut baselines) = self.baselines.lock() {
            for row in rows {
                if row["running"] == true
                    && let (Some(sid), Some(gid)) = (row["id"].as_str(), row["gameId"].as_str())
                {
                    active.insert(sid.to_owned());
                    active_games.insert(gid.to_owned());
                    if !baselines.contains_key(sid) {
                        if baselines.len() >= 100
                            && let Some(old) = baselines.keys().next().cloned()
                        {
                            baselines.remove(&old);
                        }
                        let g = by_id.get(gid).copied();
                        baselines.insert(
                            sid.to_owned(),
                            RecapBaseline {
                                unlocked: g.and_then(|v| v["achievements"]["unlocked"].as_u64()),
                                stats_source: g
                                    .and_then(|v| v["statsSource"].as_str())
                                    .map(str::to_owned),
                                stats_updated_at: g
                                    .and_then(|v| v["statsUpdatedAt"].as_f64())
                                    .unwrap_or(0.0),
                            },
                        );
                    }
                }
            }
        }
        let mut ready = Vec::new();
        if let Ok(mut live) = self.live.lock() {
            for row in rows {
                if row["running"] != true
                    && let (Some(sid), Some(gid)) = (row["id"].as_str(), row["gameId"].as_str())
                    && live.contains(sid)
                    && !active.contains(sid)
                    && !active_games.contains(gid)
                {
                    ready.push(json!({
                        "id": sid,
                        "title": row["title"],
                        "gameId": gid,
                    }));
                }
            }
            *live = active;
        }
        ready
    }
}

fn handoff(backend: &Backend, app: &AppHandle) {
    let Ok(mut watch) = backend.handoff.lock() else {
        return;
    };
    let Some(watch) = watch.as_mut() else {
        return;
    };
    if watch.phase == "ended" {
        return;
    }
    let sessions = current_sessions(backend);
    let running = sessions.iter().any(|s| s["id"] == watch.id);
    if !running && watch.seen {
        if watch.switched
            && let Some(window) = app.get_webview_window("main")
        {
            let _ = window.show();
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
        let _ = app.emit("orbit-couch-return", &watch.id);
        watch.phase = "ended";
        return;
    }
    watch.seen |= running;
    let ready = running
        && backend
            .tracker
            .lock()
            .ok()
            .is_some_and(|tracker| tracker.window_ready(&watch.id));
    let phase = if watch.switched {
        "playing"
    } else if ready {
        "ready"
    } else if watch.started.elapsed() >= Duration::from_secs(60) {
        "timeout"
    } else {
        "waiting"
    };
    if watch.phase != phase {
        watch.phase = phase;
        let _ = app.emit("orbit-couch-handoff", json!({"id":watch.id,"phase":phase}));
    }
}

fn dir_mtime(path: Option<&std::path::Path>) -> Option<SystemTime> {
    let p = path?;
    fs::metadata(p).ok()?.modified().ok()
}

const MANIFEST_SAMPLE_INTERVAL: Duration = Duration::from_secs(5);
const MAX_WATCHED_LIBRARIES: usize = 128;
const MAX_WATCHED_ENTRIES: usize = 50_000;
const LIBRARY_CONFIG_LIMIT: u64 = 4 * 1024 * 1024;

type ManifestStamp = Option<(SystemTime, u64)>;
type ManifestState = Vec<(PathBuf, ManifestStamp)>;

fn manifest_stamp(metadata: fs::Metadata) -> ManifestStamp {
    Some((metadata.modified().ok()?, metadata.len()))
}

fn registered_steam_library_dirs(config: &Path) -> Vec<PathBuf> {
    let read = || {
        let mut bytes = Vec::new();
        fs::File::open(config).ok()?.take(LIBRARY_CONFIG_LIMIT + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > LIBRARY_CONFIG_LIMIT {
            return None;
        }
        orbit_core::discovery::parse_vdf(&bytes).ok()
    };
    let Some(config) = read() else { return Vec::new() };
    let Some(entries) = config.as_object().and_then(|config| {
        config.iter().find_map(|(key, value)| {
            key.eq_ignore_ascii_case("libraryfolders").then_some(value)
        })
    }).and_then(Value::as_object) else { return Vec::new() };

    entries.iter()
        .filter(|(key, _)| !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_digit()))
        .filter_map(|(_, value)| {
            let path = Path::new(value.as_str().or_else(|| {
                value.as_object()?.iter().find_map(|(key, value)| {
                    key.eq_ignore_ascii_case("path").then(|| value.as_str()).flatten()
                })
            })?);
            path.is_absolute().then(|| path.join("steamapps"))
        })
        .take(MAX_WATCHED_LIBRARIES - 1)
        .collect()
}

#[derive(Default)]
struct ManifestWatch {
    config_stamp: ManifestStamp,
    registered_steam_dirs: Vec<PathBuf>,
}

impl ManifestWatch {
    fn state(&mut self, steam: Option<&Path>, epic: Option<&Path>, games: &[Value]) -> ManifestState {
        use std::collections::BTreeSet;

        let mut state = Vec::new();
        let mut steam_dirs = BTreeSet::new();
        if let Some(root) = steam {
            steam_dirs.insert(root.join("steamapps"));
            let config = root.join("steamapps/libraryfolders.vdf");
            let stamp = fs::metadata(&config).ok().and_then(manifest_stamp);
            if self.config_stamp != stamp {
                self.registered_steam_dirs = registered_steam_library_dirs(&config);
                self.config_stamp = stamp;
            }
            state.push((config, stamp));
            steam_dirs.extend(self.registered_steam_dirs.iter().cloned());
        }
        let known_steam_dirs = games.iter()
            .flat_map(|game| game["versions"].as_array().into_iter().flatten())
            .filter(|version| version["source"] == "Steam")
            .filter_map(|version| Path::new(version["manifestFile"].as_str()?).parent())
            .filter(|path| path.is_absolute())
            .map(Path::to_path_buf);
        steam_dirs.extend(known_steam_dirs);

        let managed_dirs = epic.into_iter().map(|path| (path, false))
            .chain(steam_dirs.iter().take(MAX_WATCHED_LIBRARIES).map(|path| (path.as_path(), true)));
        let mut entries_left = MAX_WATCHED_ENTRIES;
        for (dir, steam) in managed_dirs {
            state.push((dir.to_owned(), fs::metadata(dir).ok().and_then(manifest_stamp)));
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.take(entries_left) {
                    entries_left -= 1;
                    let Ok(entry) = entry else { continue };
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    let relevant = if steam {
                        name.starts_with("appmanifest_") && name.ends_with(".acf")
                    } else {
                        Path::new(name.as_ref()).extension().and_then(|extension| extension.to_str())
                            .is_some_and(|extension| extension.eq_ignore_ascii_case("item"))
                    };
                    if relevant {
                        state.push((entry.path(), entry.metadata().ok().and_then(manifest_stamp)));
                    }
                }
            }
        }
        state.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        state
    }
}

#[cfg(test)]
mod manifest_watch_tests {
    use super::*;

    #[test]
    fn steam_and_epic_manifest_changes_are_detected_without_active_transfers() {
        let root = std::env::temp_dir().join(format!(
            "orbit-manifest-watch-{}-{}", std::process::id(), now_millis() as u64,
        ));
        let steam = root.join("Steam");
        let primary = steam.join("steamapps");
        let registered_library = root.join("Registered");
        let registered = registered_library.join("steamapps");
        let known = root.join("Known/steamapps");
        let epic = root.join("Epic");
        for dir in [&primary, &registered, &known, &epic] {
            fs::create_dir_all(dir).unwrap();
        }
        let config = primary.join("libraryfolders.vdf");
        fs::write(&config, format!(r#""libraryfolders" {{ "1" {{ "path" {:?} }} }}"#, registered_library.to_str().unwrap())).unwrap();
        let steam_tool = known.join("appmanifest_431960.acf");
        let epic_game = epic.join("Fixture.item");
        fs::write(&steam_tool, "Steam tool").unwrap();
        fs::write(&epic_game, "Epic game").unwrap();
        let games = vec![json!({"kind":"tool","versions":[{"source":"Steam","manifestFile":steam_tool}]})];
        let mut watch = ManifestWatch::default();
        let mut sample = || watch.state(Some(&steam), Some(&epic), &games);
        let before = sample();
        assert!(before.iter().any(|(path, _)| path == &registered));
        assert_eq!(before, sample());

        let changed = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let mark_changed = |path: &Path| {
            fs::OpenOptions::new().write(true).open(path).unwrap()
                .set_times(fs::FileTimes::new().set_modified(changed)).unwrap();
        };
        mark_changed(&steam_tool);
        let steam_edit = sample();
        assert_ne!(before, steam_edit);
        mark_changed(&epic_game);
        let epic_edit = sample();
        assert_ne!(steam_edit, epic_edit);

        let moved = registered.join("appmanifest_431960.acf");
        fs::rename(&steam_tool, &moved).unwrap();
        let moved_state = sample();
        assert_ne!(epic_edit, moved_state);
        assert!(moved_state.iter().any(|(path, _)| path == &moved));
        fs::remove_file(&epic_game).unwrap();
        let deleted = sample();
        assert_ne!(moved_state, deleted);
        fs::write(&epic_game, "Reinstalled Epic game").unwrap();
        assert_ne!(deleted, sample());
        mark_changed(&config);
        assert!(sample().iter().any(|(path, stamp)| path == &config && stamp.is_some_and(|(time, _)| time == changed)));
        fs::remove_dir_all(&root).unwrap();
    }
}

pub fn start(backend: Arc<Backend>, window: tauri::WebviewWindow) -> std::io::Result<()> {
    let app = window.app_handle().clone();

    if !backend.smoke {
        let resume_backend = Arc::clone(&backend);
        std::thread::Builder::new()
            .name("orbit-account-resume".into())
            .spawn(move || {
                std::thread::sleep(Duration::from_millis(350));
                if resume_backend.stopped.load(Ordering::Acquire) {
                    return;
                }
                let (should_resume, root) = resume_backend
                    .profile
                    .lock()
                    .ok()
                    .map(|p| {
                        let s = &p.library["settings"];
                        let ok = s["offlineMode"] != true
                            && s["rememberAccounts"] != false
                            && s["autoConnectAccounts"] != false
                            && s["autoLoadFriends"] != false;
                        (ok, p.root.clone())
                    })
                    .unwrap_or((false, resume_backend.profile_root.clone()));
                if should_resume {
                    let _ = resume_backend.discord_friends.resume(true);
                    if let Ok(mut sf) = resume_backend.steam_friends.lock() {
                        sf.resume(&root, true);
                    }
                }
            })?;

        let update_backend = Arc::clone(&backend);
        let update_app = app.clone();
        std::thread::Builder::new()
            .name("orbit-auto-updates".into())
            .spawn(move || {
                for _ in 0..40 {
                    if update_backend.stopped.load(Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
                let mut last_notified = String::new();
                while !update_backend.stopped.load(Ordering::Acquire) {
                    let (offline, auto_updates, auto_restart) = update_backend
                        .profile
                        .lock()
                        .ok()
                        .map(|p| {
                            let s = &p.library["settings"];
                            (
                                s["offlineMode"] == true,
                                s["autoUpdates"] != false,
                                s["restartForUpdates"] != false,
                            )
                        })
                        .unwrap_or((false, true, true));
                    if auto_updates && !offline {
                        let already_ready = update_backend
                            .update_state
                            .lock()
                            .ok()
                            .is_some_and(|st| st["downloaded"] == true);
                        if !already_ready {
                            let res = rust_updates::check(false);
                            if res["phase"] == "available" {
                                let ver = res["latest"].as_str().unwrap_or_default().to_owned();
                                if !ver.is_empty() && ver != last_notified {
                                    last_notified = ver;
                                    if let Ok(mut guard) = update_backend.update_state.lock() {
                                        let postponed = guard["postponedUntil"]
                                            .as_f64()
                                            .is_some_and(|u| u > now_millis());
                                        if !postponed {
                                            *guard = res.clone();
                                            let _ = update_app.emit("orbit-updates-status", res.clone());
                                        }
                                    }
                                }
                                if res["manual"] == false {
                                    let mut st = res;
                                    if rust_updates::download_and_stage(
                                        &update_backend.profile_root,
                                        &mut st,
                                        |next| {
                                            if let Ok(mut guard) = update_backend.update_state.lock() {
                                                *guard = next.clone();
                                            }
                                            let _ = update_app
                                                .emit("orbit-updates-status", next.clone());
                                        },
                                    )
                                    .is_ok()
                                    {
                                        if let Ok(mut guard) = update_backend.update_state.lock() {
                                            *guard = st.clone();
                                        }
                                        let _ = update_app.emit("orbit-updates-status", st);
                                    }
                                }
                            }
                        }

                        // Respect postpone delay, active downloads, and active recordings before auto-restarting.
                        let mut postponed_wait_secs: Option<u64> = None;
                        let should_restart = auto_restart
                            && update_backend.update_state.lock().ok().is_some_and(|st| {
                                if st["downloaded"] != true {
                                    return false;
                                }
                                let until = st["postponedUntil"].as_f64().unwrap_or(0.0);
                                let now = now_millis();
                                if until > now {
                                    let secs = ((until - now) / 1000.0).ceil().clamp(5.0, 21_600.0) as u64;
                                    postponed_wait_secs = Some(secs);
                                    false
                                } else {
                                    true
                                }
                            });
                        if should_restart {
                            let dl_busy = update_backend
                                .installations
                                .snapshot()
                                .iter()
                                .any(|j| j["phase"] == "Download");
                            let clip_snap = crate::capture_runtime::status_snapshot(&update_backend, &update_app);
                            let clip_busy = clip_snap["armed"] == true
                                || ["recording", "starting", "stopping"]
                                    .contains(&clip_snap["phase"].as_str().unwrap_or(""));
                            if dl_busy || clip_busy {
                                postponed_wait_secs = Some(60);
                            } else if let Some(mut status) = update_backend
                                .update_state
                                .lock()
                                .ok()
                                .map(|g| g.clone())
                            {
                                let playing = !current_sessions(&update_backend).is_empty();
                                status["phase"] = json!("restarting");
                                status["message"] = json!("Saving and restarting Orbit…");
                                if let Ok(mut guard) = update_backend.update_state.lock() {
                                    *guard = status.clone();
                                }
                                let _ = update_app.emit("orbit-updates-status", status.clone());
                                if rust_updates::launch_staged_installer(
                                    &update_backend.profile_root,
                                    &status,
                                    playing,
                                )
                                .is_ok()
                                {
                                    crate::stop_services(&update_backend);
                                    update_app.exit(0);
                                    return;
                                }
                            }
                        }
                        let wait_secs = postponed_wait_secs.unwrap_or(6 * 3600);
                        for _ in 0..wait_secs {
                            if update_backend.stopped.load(Ordering::Acquire) {
                                return;
                            }
                            std::thread::sleep(Duration::from_secs(1));
                        }
                        continue;
                    }
                    // Sleep ~6 hours checking every second for shutdown
                    for _ in 0..(6 * 3600) {
                        if update_backend.stopped.load(Ordering::Acquire) {
                            return;
                        }
                        std::thread::sleep(Duration::from_secs(1));
                    }
                }
            })?;
    }

    std::thread::Builder::new()
        .name("orbit-game-detection".into())
        .spawn(move || {
            let mut previous = String::new();
            let mut prev_transfers: HashMap<String, (String, String, bool)> = HashMap::new();
            let mut manifest_watch = ManifestWatch::default();
            let mut last_manifest_state = ManifestState::new();
            let mut last_manifest_sample = Instant::now() - MANIFEST_SAMPLE_INTERVAL;
            let mut last_localconfig_mtime = dir_mtime(
                backend
                    .discovery
                    .steam
                    .as_deref()
                    .and_then(crate::steam_catalog::localconfig_path)
                    .as_deref(),
            );
            let mut last_transfer_poll = Instant::now();
            let mut has_unpaused_transfer = false;
            let mut cached_games: Vec<Value> = Vec::new();
            let mut cached_filter: Option<game_tracking::ProcessFilter> = None;
            let mut cached_revision: u64 = u64::MAX;
            let mut last_games_build = Instant::now() - Duration::from_secs(60);

            while !backend.stopped.load(Ordering::Acquire) {
                let mut discover_poll = false;
                let mut notify_downloads = false;
                let mut recaps_enabled = false;
                let rev = backend.library_revision.load(Ordering::Acquire);
                let need_games = cached_filter.is_none()
                    || rev != cached_revision
                    || last_games_build.elapsed() >= Duration::from_secs(20);
                let scan = (|| -> Result<_, String> {
                    {
                        let p = backend
                            .profile
                            .lock()
                            .map_err(|_| "Profile service unavailable.")?;
                        let s = &p.library["settings"];
                        discover_poll = !backend.smoke && s["autoDiscover"] != false;
                        notify_downloads = !backend.smoke && s["downloadNotifications"] != false;
                        recaps_enabled = !backend.smoke
                            && s["recordHistory"] != false
                            && s["sessionRecaps"] != false;
                        if need_games {
                            cached_games = snapshot_with_discovery(&p, Some(&backend.discovery))?["games"]
                                .as_array()
                                .cloned()
                                .unwrap_or_default();
                            cached_revision = rev;
                            last_games_build = Instant::now();
                        }
                        let tracker = backend
                            .tracker
                            .lock()
                            .map_err(|_| "Game tracking unavailable.")?;
                        cached_filter = Some(tracker.process_filter(&p, &cached_games));
                    }
                    let processes = match cached_filter.as_ref() {
                        Some(filter) => game_tracking::processes_for(filter)?,
                        None => Vec::new(),
                    };
                    let mut p = backend
                        .profile
                        .lock()
                        .map_err(|_| "Profile service unavailable.")?;
                    let mut tracker = backend
                        .tracker
                        .lock()
                        .map_err(|_| "Game tracking unavailable.")?;
                    let now = now_millis();
                    let obs = tracker.observe_with_guest(
                        &mut p,
                        &cached_games,
                        &processes,
                        now,
                        backend.guest.load(Ordering::Acquire),
                    )?;
                    let hist_snap = if recaps_enabled
                        && (!obs.finished.is_empty() || !obs.updates.is_empty() || !obs.sessions.is_empty())
                    {
                        Some(p.history.snapshot(None, now))
                    } else {
                        None
                    };
                    Ok((obs, hist_snap))
                })();
                match scan {
                    Ok((observation, hist_snap)) => {
                        let signature = serde_json::to_string(
                            &observation
                                .sessions
                                .iter()
                                .map(|s| json!([s["id"], s["pid"], s["activity"]]))
                                .collect::<Vec<_>>(),
                        )
                        .unwrap_or_default();
                        if signature != previous {
                            previous = signature;
                            let _ = app.emit("orbit-sessions-update", current_sessions(&backend));
                            backend.presence.wake();
                            crate::refresh_tray_async(&app, &backend);
                        }
                        if !observation.updates.is_empty() {
                            let _ = app.emit("orbit-playtime-update", &observation.updates);
                        }
                        if let Some(hist) = hist_snap {
                            let ready_recaps =
                                backend
                                    .recaps
                                    .observe(&hist, &cached_games, recaps_enabled);
                            for item in ready_recaps {
                                let _ = app.emit("orbit-recaps-ready", item);
                            }
                        }
                        for id in observation.finished {
                            schedule_backup(Arc::clone(&backend), app.clone(), id);
                        }
                        if let Some(error) = observation.write_error {
                            eprintln!("Could not save game tracking: {error}");
                        }
                    }
                    Err(error) => eprintln!("Game detection was not updated: {error}"),
                }

                // Manifest signatures and active transfers trigger launcher discovery.
                if discover_poll {
                    let manifest_state = if last_manifest_sample.elapsed() >= MANIFEST_SAMPLE_INTERVAL {
                        last_manifest_sample = Instant::now();
                        Some(manifest_watch.state(
                            backend.discovery.steam.as_deref(),
                            backend.discovery.epic.as_deref(),
                            &cached_games,
                        ))
                    } else {
                        None
                    };
                    let cur_localconfig = dir_mtime(
                        backend
                            .discovery
                            .steam
                            .as_deref()
                            .and_then(crate::steam_catalog::localconfig_path)
                            .as_deref(),
                    );
                    let has_transfers = !prev_transfers.is_empty();
                    let manifest_changed = manifest_state.as_ref().is_some_and(|state| state != &last_manifest_state);
                    // A resume can update a manifest in place without changing the directory mtime.
                    let transfer_poll_due = has_transfers
                        && (has_unpaused_transfer
                            || last_transfer_poll.elapsed() >= Duration::from_secs(10));
                    let localconfig_changed = cur_localconfig != last_localconfig_mtime;
                    if localconfig_changed {
                        last_localconfig_mtime = cur_localconfig;
                        let _ = backend
                            .discovery
                            .refresh_steam_local_stats(&backend.profile);
                    }
                    if transfer_poll_due || manifest_changed || localconfig_changed
                    {
                        let polled = if transfer_poll_due || manifest_changed {
                            last_transfer_poll = Instant::now();
                            backend.discovery.poll_manifests(&backend.profile).is_ok()
                        } else {
                            true
                        };
                        if polled && let Some(state) = manifest_state {
                            last_manifest_state = state;
                        }
                        if polled
                            && let Ok(p) = backend.profile.lock()
                            && let Ok(lib) = snapshot_with_discovery(&p, Some(&backend.discovery))
                        {
                            let mut next_transfers = HashMap::new();
                            let mut next_has_unpaused_transfer = false;
                            let games = lib["games"].as_array().cloned().unwrap_or_default();
                            cached_games = games.clone();
                            last_games_build = Instant::now();
                            for g in &games {
                                if g["hidden"] == true {
                                    continue;
                                }
                                for v in g["versions"].as_array().into_iter().flatten() {
                                    let key = format!(
                                        "{}|{}",
                                        g["id"].as_str().unwrap_or_default(),
                                        v["id"].as_str().unwrap_or_default()
                                    );
                                    if !v["installationProgress"].is_null() {
                                        next_has_unpaused_transfer |= v["installationProgress"]["paused"] != true;
                                        next_transfers.insert(
                                            key,
                                            (
                                                g["title"].as_str().unwrap_or("Game").to_owned(),
                                                v["source"].as_str().unwrap_or("Steam").to_owned(),
                                                v["installed"] == true,
                                            ),
                                        );
                                    } else if let Some((title, source, _was_installed)) =
                                        prev_transfers.get(&key)
                                        && v["installed"] == true
                                    {
                                        let _ = app.emit(
                                            "orbit-download-complete",
                                            json!({
                                                "id": g["id"],
                                                "title": title,
                                                "source": source,
                                            }),
                                        );
                                        if notify_downloads {
                                            clipboard_image::show_install_notification(
                                                title,
                                                &format!("Ready to play · {source}"),
                                            );
                                        }
                                    }
                                }
                            }
                            let _ = app.emit("orbit-library-update", &lib);
                            if has_transfers || !next_transfers.is_empty() {
                                if let Ok(mut tracker) = backend.download_telemetry.lock() {
                                    let mut dl_snap = orbit_core::downloads::snapshot(
                                        lib["games"].as_array().map(Vec::as_slice).unwrap_or(&[]),
                                        &Value::Null,
                                        now_millis(),
                                    );
                                    dl_snap["native"] = json!(backend.installations.snapshot());
                                    tracker.record_and_enrich(&mut dl_snap, now_millis());
                                }
                                let _ = app.emit("orbit-downloads-changed", true);
                                let updates: Vec<Value> = lib["games"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter(|g| {
                                        !g["installationProgress"].is_null()
                                            || g["id"]
                                                .as_str()
                                                .is_some_and(|id| next_transfers.contains_key(id))
                                    })
                                    .map(|g| {
                                        json!({
                                            "id": g["id"],
                                            "installationProgress": g["installationProgress"],
                                        })
                                    })
                                    .collect();
                                if !updates.is_empty() {
                                    let _ = app.emit("orbit-installation-update", &updates);
                                }
                            }
                            prev_transfers = next_transfers;
                            has_unpaused_transfer = next_has_unpaused_transfer;
                            crate::refresh_tray_async(&app, &backend);
                        }
                    }
                }

                handoff(&backend, &app);
                for _ in 0..8 {
                    if backend.stopped.load(Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        })
        .map(|_| ())
}

fn schedule_backup(backend: Arc<Backend>, app: AppHandle, id: String) {
    let _ = std::thread::Builder::new()
        .name("orbit-save-after-exit".into())
        .spawn(move || {
            for _ in 0..80 {
                if backend.stopped.load(Ordering::Acquire) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            if backend.guest.load(Ordering::Acquire)
                || current_sessions(&backend).iter().any(|row| row["id"] == id)
            {
                return;
            }
            // Confirm the process list is still available before changing any backup.
            let verified = (|| -> Result<bool, String> {
                let p = backend
                    .profile
                    .lock()
                    .map_err(|_| "Profile service unavailable.")?;
                if p.library["settings"]["guestMode"] == true {
                    return Ok(false);
                }
                let games: Vec<_> = snapshot_with_discovery(&p, Some(&backend.discovery))?["games"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|game| game["id"] == id)
                    .cloned()
                    .collect();
                let Some(game) = games.first() else {
                    return Ok(false);
                };
                let filter = backend
                    .tracker
                    .lock()
                    .map_err(|_| "Game tracking unavailable.")?
                    .process_filter(&p, &games);
                drop(p);
                let processes = game_tracking::processes_for(&filter)?;
                let p = backend
                    .profile
                    .lock()
                    .map_err(|_| "Profile service unavailable.")?;
                let report = game_tracking::report(game, &p, &processes, now_millis());
                Ok(!report["processes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|row| row["matched"] == true))
            })();
            if verified != Ok(true) {
                return;
            }
            if let Ok(mut saves) = backend.saves.lock() {
                match saves.automatic(&id) {
                    Ok(value) if value["skipped"] != true && value["unchanged"] != true => {
                        let status = json!({"id":id,"phase":"done","message":"Save backup created.","at":now_millis()});
                        backend.recaps.record_backup(&id, status.clone());
                        let _ = app.emit("orbit-saves-status", status);
                    }
                    Err(error) => {
                        let status = json!({"id":id,"phase":"error","message":error,"at":now_millis()});
                        backend.recaps.record_backup(&id, status.clone());
                        let _ = app.emit("orbit-saves-status", status);
                    }
                    _ => {}
                }
            }
        });
}

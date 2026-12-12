#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod discovery;
mod native;
mod store;
#[cfg(test)]
mod tests;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use store::Store;
use tauri::{Emitter, Manager};
struct Backend {
    store: Arc<Mutex<Store>>,
    fixture: bool,
    stop: Arc<AtomicBool>,
}
#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Command {
    Snapshot,
    Ready,
    Sample,
    ImportOrbit,
    Scan {
        steam: bool,
        epic: bool,
    },
    AddGame,
    Favorite {
        game_id: String,
        value: bool,
    },
    Organize {
        game_id: String,
        collections: Vec<String>,
        hidden: bool,
    },
    Collection {
        name: String,
    },
    View {
        value: Value,
    },
    Tracking {
        value: bool,
    },
    Details {
        game_id: String,
    },
    History {
        game_id: Option<String>,
    },
    Asset {
        game_id: String,
        kind: String,
    },
    Play {
        game_id: String,
    },
    Folder {
        game_id: String,
    },
    Window {
        action: String,
    },
}
fn trusted(w: &tauri::WebviewWindow) -> Result<(), String> {
    let url = w.url().map_err(|e| e.to_string())?;
    if w.label() != "main"
        || !((url.scheme() == "tauri" && url.host_str() == Some("localhost"))
            || (["http", "https"].contains(&url.scheme())
                && url.host_str() == Some("tauri.localhost")))
    {
        return Err("Untrusted app caller".into());
    }
    Ok(())
}
fn asset(s: &Store, id: &str, kind: &str) -> Result<Value, String> {
    use base64::Engine;
    if !["cover", "hero"].contains(&kind) {
        return Err("Unknown artwork type".into());
    }
    let g = s.game(id)?;
    let Some(value) = g[kind].as_str() else {
        return Ok(Value::Null);
    };
    if value.starts_with("assets/") {
        return Ok(json!(value));
    }
    if value.starts_with("https://") {
        if s.data["library"]["settings"]["offline"] == true {
            return Ok(Value::Null);
        }
        let url = tauri::Url::parse(value).map_err(|_| "Invalid image address")?;
        if !url.username().is_empty() || url.password().is_some() {
            return Ok(Value::Null);
        }
        return Ok(json!(value));
    }
    let path = if value.starts_with("file:") {
        tauri::Url::parse(value)
            .ok()
            .and_then(|u| u.to_file_path().ok())
    } else {
        Some(PathBuf::from(value))
    };
    let Some(path) = path.filter(|p| p.is_absolute()) else {
        return Ok(Value::Null);
    };
    let real = std::fs::canonicalize(&path).map_err(|_| "Artwork is unavailable")?;
    let mut roots = vec![s.root.join("art")];
    if let Some(v) = std::env::var_os("APPDATA") {
        let root = PathBuf::from(v).join("Orbit");
        for folder in ["custom-artwork", "artwork", "image-cache", "images"] {
            roots.push(root.join(folder));
        }
    }
    if let Some(root) = native::steam_root() {
        roots.push(root.join("appcache/librarycache"));
    }
    if !roots
        .iter()
        .filter_map(|r| std::fs::canonicalize(r).ok())
        .any(|r| real.starts_with(r))
    {
        return Ok(Value::Null);
    }
    let ext = real
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        _ => return Ok(Value::Null),
    };
    let len = std::fs::metadata(&real).map_err(|e| e.to_string())?.len();
    if len > 4 * 1024 * 1024 {
        return Ok(Value::Null);
    }
    let bytes = std::fs::read(real).map_err(|e| e.to_string())?;
    Ok(json!(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )))
}
fn execute(
    command: Command,
    w: tauri::WebviewWindow,
    state: Arc<Mutex<Store>>,
    fixture: bool,
) -> Result<Value, String> {
    trusted(&w)?;
    if let Command::Window { action } = command {
        match action.as_str() {
            "minimize" => w.minimize(),
            "maximize" => {
                if w.is_maximized().unwrap_or(false) {
                    w.unmaximize()
                } else {
                    w.maximize()
                }
            }
            "close" => w.close(),
            "drag" => w.start_dragging(),
            _ => return Err("Unknown window action".into()),
        }
        .map_err(|e| e.to_string())?;
        return Ok(Value::Null);
    }
    if let Command::Ready = command {
        if !fixture {
            w.show().map_err(|e| e.to_string())?;
        }
        return Ok(Value::Null);
    }
    if let Command::Scan { steam, epic } = command {
        if fixture {
            return Err("Live detection is disabled in fixtures".into());
        }
        let (records, warnings) = discovery::scan(steam, epic);
        let records = records
            .into_iter()
            .filter(|r| r["source"] == "Steam" && steam || r["source"] == "Epic Games" && epic)
            .collect();
        let mut s = state.lock().map_err(|_| "Library is busy")?;
        let found = s.add_records(records, true)?;
        let mut result = s.snapshot()?;
        result["detected"] = json!(found);
        result["warnings"] = json!(warnings);
        return Ok(result);
    }
    if let Command::AddGame = command {
        if fixture {
            return Err("File selection is disabled in fixtures".into());
        }
        let Some(file) = native::choose_executable()? else {
            return Ok(Value::Null);
        };
        let title = file
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let id = format!(
            "manual:{:x}",
            sha2::Sha256::digest(file.to_string_lossy().as_bytes())
        );
        let record = json!({"id":id,"title":title,"source":"Other","origin":"manual","installed":true,"executable":file,"location":file.parent(),"launch":file});
        let mut s = state.lock().map_err(|_| "Library is busy")?;
        s.add_records(vec![record], true)?;
        return s.snapshot();
    }
    let mut s = state.lock().map_err(|_| "Library is busy")?;
    match command {
        Command::Snapshot => s.snapshot(),
        Command::Sample => {
            s.sample()?;
            s.snapshot()
        }
        Command::ImportOrbit => {
            s.import_orbit()?;
            s.snapshot()
        }
        Command::Favorite { game_id, value } => {
            s.favorite(&game_id, value)?;
            s.snapshot()
        }
        Command::Organize {
            game_id,
            collections,
            hidden,
        } => {
            s.organize(&game_id, collections, hidden)?;
            s.snapshot()
        }
        Command::Collection { name } => {
            s.create_collection(&name)?;
            s.snapshot()
        }
        Command::View { value } => {
            s.view(&value)?;
            Ok(s.data["view"].clone())
        }
        Command::Tracking { value } => {
            s.tracking(value)?;
            s.snapshot()
        }
        Command::Details { game_id } => {
            let mut game = s.game(&game_id)?;
            game["sessionStats"] = s.history(Some(&game_id))?;
            Ok(game)
        }
        Command::History { game_id } => {
            if let Some(id) = &game_id {
                if id.len() > 100 {
                    return Err("Invalid game".into());
                }
            }
            s.history(game_id.as_deref())
        }
        Command::Asset { game_id, kind } => asset(&s, &game_id, &kind),
        Command::Play { game_id } => {
            if fixture || s.data["sample"] == true {
                return Err("Sample games cannot be launched".into());
            }
            let target = native::launch_target(&s.record(&game_id)?)?;
            drop(s);
            native::open(&target)?;
            Ok(json!({"requested":true}))
        }
        Command::Folder { game_id } => {
            if fixture || s.data["sample"] == true {
                return Err("Sample games have no local folder".into());
            }
            let r = s.record(&game_id)?;
            let path = PathBuf::from(r["location"].as_str().ok_or("No game folder is known")?);
            drop(s);
            native::folder(&path)?;
            Ok(Value::Null)
        }
        _ => Err("Unavailable command".into()),
    }
}
use sha2::Digest;
#[tauri::command]
async fn newer_command(
    command: Command,
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Backend>,
) -> Result<Value, String> {
    trusted(&window)?;
    let store = state.store.clone();
    let fixture = state.fixture;
    tauri::async_runtime::spawn_blocking(move || execute(command, window, store, fixture))
        .await
        .map_err(|_| "The Rust service stopped".to_string())?
}
#[tauri::command]
fn newer_report(
    mut report: Value,
    window: tauri::WebviewWindow,
    state: tauri::State<Backend>,
) -> Result<(), String> {
    trusted(&window)?;
    if !state.fixture {
        return Err("Fixture reports are disabled".into());
    }
    report["windowVisible"] = json!(window.is_visible().map_err(|e| e.to_string())?);
    let args: Vec<_> = std::env::args().collect();
    let file = args
        .windows(2)
        .find(|a| a[0] == "--report")
        .map(|a| PathBuf::from(&a[1]))
        .ok_or("No fixture report path")?;
    std::fs::write(
        file,
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let fixture = args.iter().any(|a| a == "--smoke");
    let root = args
        .windows(2)
        .find(|a| a[0] == "--profile")
        .map(|a| PathBuf::from(&a[1]))
        .unwrap_or_else(|| {
            std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("Orbit-Newer")
        });
    let store = match Store::open(&root, fixture) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return;
        }
    };
    // A second process must never overwrite a live profile with its older snapshot.
    let profile_lock = match std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(store.root.join("session.lock"))
    {
        Ok(file) => file,
        Err(error) => {
            eprintln!("Could not lock the Newer profile: {error}");
            return;
        }
    };
    if profile_lock.try_lock().is_err() {
        eprintln!("This Newer profile is already open");
        return;
    }
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows[0].data_directory = Some(store.root.join("webview2"));
    let stop = Arc::new(AtomicBool::new(false));
    let state = Arc::new(Mutex::new(store));
    let background = state.clone();
    let cancel = stop.clone();
    tauri::Builder::default()
        .manage(Backend {
            store: state,
            fixture,
            stop,
        })
        .invoke_handler(tauri::generate_handler![newer_command, newer_report])
        .setup(move |app| {
            if !fixture {
                let app = app.handle().clone();
                std::thread::spawn(move || {
                    while !cancel.load(Ordering::Relaxed) {
                        let enabled = background
                            .lock()
                            .map(|s| {
                                s.data["setupComplete"] == true
                                    && s.data["sample"] != true
                                    && s.data["records"].as_array().is_some_and(|r| !r.is_empty())
                                    && s.data["library"]["settings"]["recordHistory"] != false
                            })
                            .unwrap_or(false);
                        if enabled {
                            if let Ok(processes) = native::processes() {
                                if let Ok(mut s) = background.lock() {
                                    match s.observe(
                                        &processes,
                                        orbit_core::history::now_millis() as u64,
                                    ) {
                                        Ok(true) => {
                                            let _ = app.emit(
                                                "newer-library-changed",
                                                json!({"changed":true}),
                                            );
                                        }
                                        Err(e) => {
                                            let _ = app.emit("newer-service-error", e);
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                        for _ in 0..40 {
                            if cancel.load(Ordering::Relaxed) {
                                return;
                            }
                            std::thread::sleep(Duration::from_millis(250));
                        }
                    }
                });
            }
            Ok(())
        })
        .on_window_event(|w, event| {
            if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                w.state::<Backend>().stop.store(true, Ordering::Relaxed);
            }
        })
        .run(context)
        .expect("Orbit Newer could not start");
}

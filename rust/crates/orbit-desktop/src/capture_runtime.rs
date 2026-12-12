//! Coordinates capture commands without holding the profile lock during encoding.
use crate::{
    Backend,
    capture_hotkeys::{Action, Hotkeys},
    clip_capture,
    clip_recorder::{GameCapture, Recorder},
};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};
use tauri::{Emitter, Manager, WebviewWindow};

#[derive(Default)]
pub(crate) struct CaptureRuntime {
    pub(crate) recorder: Recorder,
    operation: Mutex<()>,
    shortcuts: Mutex<Option<Hotkeys>>,
    startup_error: Mutex<Option<String>>,
}
fn input(
    backend: &Backend,
    window: &WebviewWindow,
) -> Result<(std::path::PathBuf, Value, bool), String> {
    let p = backend
        .profile
        .lock()
        .map_err(|_| "Profile service unavailable.")?;
    let default = window
        .path()
        .video_dir()
        .map_err(|e| e.to_string())?
        .join("Orbit Clips");
    let folder = orbit_core::clips::folder(&p, &default, backend.smoke);
    let settings = clip_capture::settings(&p.library["clips"])
        .unwrap_or_else(|_| clip_capture::settings(&Value::Null).expect("valid capture defaults"));
    Ok((
        folder,
        settings,
        p.library["settings"]["guestMode"] == true || backend.guest.load(Ordering::Acquire),
    ))
}
pub(crate) fn protects_active_work(status: &Value) -> bool {
    status["armed"] == true
        || status["saving"] == true
        || matches!(
            status["phase"].as_str(),
            Some("recording" | "starting" | "stopping")
        )
}

pub(crate) fn status_snapshot(backend: &Backend, app: &tauri::AppHandle) -> Value {
    let default_dir = app
        .path()
        .video_dir()
        .unwrap_or_else(|_| backend.profile_root.join("Videos"))
        .join("Orbit Clips");
    let Ok(p) = backend.profile.lock() else {
        return json!({"phase":"off"});
    };
    let folder = orbit_core::clips::folder(&p, &default_dir, backend.smoke);
    let settings = clip_capture::settings(&p.library["clips"])
        .unwrap_or_else(|_| clip_capture::settings(&Value::Null).expect("valid capture defaults"));
    let mut result = backend
        .capture
        .recorder
        .status(&folder, &settings, backend.smoke);
    if result["phase"] == "off"
        && let Some(error) = backend
            .capture
            .startup_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
    {
        result["phase"] = json!("error");
        result["message"] = json!(error);
    }
    result
}

pub(crate) fn tray_action(backend: &Arc<Backend>, app: &tauri::AppHandle, name: &str) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = command(backend, &window, name, &[]);
        return;
    }
    let default_dir = app
        .path()
        .video_dir()
        .unwrap_or_else(|_| backend.profile_root.join("Videos"))
        .join("Orbit Clips");
    let Ok(p) = backend.profile.lock() else {
        return;
    };
    let folder = orbit_core::clips::folder(&p, &default_dir, backend.smoke);
    let settings = clip_capture::settings(&p.library["clips"])
        .unwrap_or_else(|_| clip_capture::settings(&Value::Null).expect("valid capture defaults"));
    let guest = p.library["settings"]["guestMode"] == true || backend.guest.load(Ordering::Acquire);
    drop(p);
    if guest && name != "clips:stop" {
        return;
    }
    let _operation = backend
        .capture
        .operation
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    match name {
        "clips:save" => {
            let _ = backend
                .capture
                .recorder
                .save(&folder, &settings, backend.smoke);
        }
        "clips:stop" => {
            release_shortcuts(backend);
            let _ = backend.capture.recorder.shutdown();
        }
        _ => {}
    }
}

pub(crate) fn status(backend: &Backend, window: &WebviewWindow) -> Result<Value, String> {
    let (folder, settings, _) = input(backend, window)?;
    let mut result = backend
        .capture
        .recorder
        .status(&folder, &settings, backend.smoke);
    if result["phase"] == "off" {
        if let Some(error) = backend.capture.startup_error.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
            result["phase"] = json!("error");
            result["message"] = json!(error);
        }
    }
    Ok(result)
}
fn notify(backend: &Backend, window: &WebviewWindow) -> Result<Value, String> {
    let result = status(backend, window)?;
    let _ = window.emit("orbit-clips-status", &result);
    Ok(result)
}

fn shortcuts(
    backend: &Arc<Backend>,
    window: &WebviewWindow,
    settings: &Value,
) -> Result<(), String> {
    let mut owner = backend
        .capture
        .shortcuts
        .lock()
        .map_err(|_| "Capture shortcuts unavailable.")?;
    if owner.is_some() {
        return Ok(());
    }
    let weak = Arc::downgrade(backend);
    let view = window.clone();
    *owner = Some(Hotkeys::register(
        settings["saveHotkey"].as_str().unwrap_or("F8"),
        settings["stopHotkey"].as_str().unwrap_or("Control+Alt+F9"),
        move |action| {
            let Some(backend) = weak.upgrade() else {
                return;
            };
            let window = view.clone();
            // Global shortcut callbacks must return before their worker is joined.
            let _ = std::thread::Builder::new()
                .name("orbit-capture-shortcut".into())
                .spawn(move || {
                    let name = match action {
                        Action::Save => "clips:save",
                        Action::Stop => "clips:stop",
                    };
                    if let Err(error) = command(&backend, &window, name, &[]) {
                        if let Ok(mut result) = status(&backend, &window) {
                            result["message"] = json!(error);
                            let _ = window.emit("orbit-clips-status", result);
                        }
                    }
                });
        },
    )?);
    Ok(())
}
fn release_shortcuts(backend: &Backend) {
    backend.capture.shortcuts.lock().unwrap_or_else(|p| p.into_inner()).take();
}

pub(crate) fn command(
    backend: &Arc<Backend>,
    window: &WebviewWindow,
    name: &str,
    args: &[Value],
) -> Result<Value, String> {
    let _operation = backend
        .capture
        .operation
        .lock()
        .map_err(|_| "Capture controls unavailable.")?;
    let (folder, settings, guest) = input(backend, window)?;
    if guest && name != "clips:stop" {
        return Err("Clipping is unavailable in Guest mode.".into());
    }
    let result = match name {
        "clips:audio-sources" => {
            if backend.smoke {
                return Ok(json!({"outputs":[],"microphones":[],"apps":[]}));
            }
            return crate::capture_audio::catalog();
        }
        "clips:configure" => {
            let state = backend
                .capture
                .recorder
                .status(&folder, &settings, backend.smoke);
            let active = state["armed"] == true
                || ["recording", "starting", "stopping"]
                    .contains(&state["phase"].as_str().unwrap_or(""));
            let patch = args
                .first()
                .and_then(Value::as_object)
                .ok_or("Choose capture settings.")?;
            let mut next = settings.clone();
            next.as_object_mut().unwrap().extend(patch.clone());
            let next = clip_capture::settings(&next)?;
            if active {
                let mut without_keys = next.clone();
                without_keys["saveHotkey"] = settings["saveHotkey"].clone();
                without_keys["stopHotkey"] = settings["stopHotkey"].clone();
                if without_keys != settings {
                    return Err("Stop clipping before changing capture settings.".into());
                }
                if next["saveHotkey"] != settings["saveHotkey"]
                    || next["stopHotkey"] != settings["stopHotkey"]
                {
                    release_shortcuts(backend);
                    if let Err(error) = shortcuts(backend, window, &next) {
                        if let Err(restore) = shortcuts(backend, window, &settings) {
                            let _ = backend.capture.recorder.shutdown();
                            return Err(format!(
                                "{error} Recording stopped because its previous shortcuts could not be restored: {restore}"
                            ));
                        }
                        return Err(error);
                    }
                }
            }
            let mut p = backend
                .profile
                .lock()
                .map_err(|_| "Profile service unavailable.")?;
            let saved =
                clip_capture::configure(&mut p, &folder, args.first().unwrap_or(&Value::Null));
            drop(p);
            if let Err(error) = saved {
                if active {
                    release_shortcuts(backend);
                    if shortcuts(backend, window, &settings).is_err() {
                        let _ = backend.capture.recorder.shutdown();
                    }
                }
                return Err(error);
            }
            backend.capture.recorder.update_hotkeys(
                next["saveHotkey"].as_str().unwrap(),
                next["stopHotkey"].as_str().unwrap(),
            );
            notify(backend, window)
        }
        "clips:arm" => {
            if backend.smoke {
                return Err("Recording is disabled in test runs.".into());
            }
            shortcuts(backend, window, &settings)?;
            let result = backend.capture.recorder.arm(&folder, &settings, false);
            if result.is_err() {
                release_shortcuts(backend)
            }
            result
        }
        "clips:start" => {
            if backend.smoke {
                return Err("Recording is disabled in test runs.".into());
            }
            let source = args
                .first()
                .and_then(|v| v["sourceId"].as_str())
                .ok_or("Choose a recording source.")?;
            shortcuts(backend, window, &settings)?;
            let result = backend
                .capture
                .recorder
                .start(&folder, &settings, source, false);
            if result.is_err() {
                release_shortcuts(backend)
            }
            result
        }
        "clips:stop" => {
            let result = backend
                .capture
                .recorder
                .stop(&folder, &settings, backend.smoke);
            release_shortcuts(backend);
            result
        }
        "clips:save" => {
            drop(_operation);
            backend
                .capture
                .recorder
                .save(&folder, &settings, backend.smoke)
        }
        _ => Err("Choose a clipping action.".into()),
    }?;
    backend.capture.startup_error.lock().unwrap_or_else(|p| p.into_inner()).take();
    let _ = notify(backend, window);
    Ok(result)
}

pub(crate) fn start(backend: Arc<Backend>, window: WebviewWindow) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("orbit-capture-lifecycle".into())
        .spawn(move || {
            let mut initial = true;
            let mut previous = String::new();
            let mut previous_tray_controls = (Value::Null, false);
            while !backend.stopped.load(Ordering::Acquire) {
                if let Ok(_operation) = backend.capture.operation.try_lock() {
                    if let Ok((folder, settings, guest)) = input(&backend, &window) {
                        if initial {
                            initial = false;
                            if !guest
                                && settings["startWithOrbit"] == true
                                && settings["mode"] == "games"
                            {
                                let armed =
                                    shortcuts(&backend, &window, &settings).and_then(|()| {
                                        backend.capture.recorder.arm(
                                            &folder,
                                            &settings,
                                            backend.smoke,
                                        )
                                    });
                                if let Err(error) = armed {
                                    release_shortcuts(&backend);
                                    *backend.capture.startup_error.lock().unwrap_or_else(|p| p.into_inner()) = Some(error);
                                }
                            }
                        }
                        let active =
                            backend
                                .capture
                                .recorder
                                .status(&folder, &settings, backend.smoke);
                        let enabled = active["armed"] == true
                            || active["phase"] == "recording"
                            || active["phase"] == "starting";
                        if enabled {
                            if guest {
                                let _ = backend.capture.recorder.stop(
                                    &folder,
                                    &settings,
                                    backend.smoke,
                                );
                                release_shortcuts(&backend);
                            } else {
                                let game = if active["armed"] == true {
                                    detected(&backend, &window)
                                } else {
                                    None
                                };
                                backend.capture.recorder.tick(
                                    &folder,
                                    &settings,
                                    game.as_ref(),
                                    backend.smoke,
                                );
                            }
                        }
                        if let Ok(result) = status(&backend, &window) {
                            if result["armed"] != true
                                && !["recording", "starting", "stopping"]
                                    .contains(&result["phase"].as_str().unwrap_or(""))
                            {
                                release_shortcuts(&backend);
                            }
                            let controls = (result["phase"].clone(), result["saving"] == true);
                            if controls != previous_tray_controls {
                                previous_tray_controls = controls;
                                crate::refresh_tray_async(window.app_handle(), &backend);
                            }
                            let signature = result.to_string();
                            if signature != previous {
                                previous = signature;
                                let _ = window.emit("orbit-clips-status", result);
                            }
                        }
                    }
                }
                for _ in 0..10 {
                    if backend.stopped.load(Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        })
        .map(|_| ())
}

fn detected(backend: &Backend, window: &WebviewWindow) -> Option<GameCapture> {
    let sessions = backend.tracker.lock().ok()?.snapshot();
    let sources = clip_capture::sources(window, backend.smoke).ok()?;
    for game in sessions.iter().filter(|g| g["activity"] == "running") {
        let pid = game["pid"].as_u64()? as u32;
        // Reconfirm the tracker's executable identity before trusting a PID which
        // Windows may have recycled since the last five-second process scan.
        if !backend
            .tracker
            .lock()
            .ok()?
            .window_ready(game["id"].as_str()?)
        {
            continue;
        }
        if let Some(source) = sources.as_array()?.iter().find(|s| {
            s["id"].as_str().is_some_and(|s| {
                s.starts_with("window:") && s.rsplit(':').next() == Some(pid.to_string().as_str())
            })
        }) {
            return Some(GameCapture {
                id: game["id"].as_str()?.into(),
                title: game["title"].as_str().unwrap_or("Game").into(),
                source_id: source["id"].as_str()?.into(),
            });
        }
    }
    None
}

pub(crate) fn stop(backend: &Backend) {
    let _operation = backend.capture.operation.lock().unwrap_or_else(|p| p.into_inner());
    release_shortcuts(backend);
    if let Err(error) = backend.capture.recorder.shutdown() {
        eprintln!("Could not finish recording: {error}");
    }
    if let Err(error)=backend.capture.recorder.wait_for_saves(){eprintln!("{error}");}
}

#[cfg(test)]
mod active_work_tests {
    use super::protects_active_work;
    use serde_json::json;

    #[test]
    fn protects_recordings_replay_buffers_and_pending_saves() {
        for status in [
            json!({"phase":"waiting","armed":true}),
            json!({"phase":"off","saving":true}),
            json!({"phase":"recording"}),
            json!({"phase":"starting"}),
            json!({"phase":"stopping"}),
        ] {
            assert!(protects_active_work(&status));
        }
        assert!(!protects_active_work(&json!({"phase":"off"})));
    }
}

use orbit_core::profile::Profile;
use serde_json::{Map, Value, json};
use std::{collections::HashSet, fs, path::Path};
use tauri::WebviewWindow;

const MAX_SOURCES: usize = 80;
const INACTIVE: &str =
    "Recording is unavailable in this Orbit build. Saved recordings are available.";

fn setting_text<'a>(value: &'a Value, limit: usize) -> Option<&'a str> {
    value.as_str().filter(|value| {
        !value.is_empty()
            && value.encode_utf16().count() <= limit
            && !value.chars().any(char::is_control)
    })
}

fn hotkey(input: &Value, fallback: &str) -> Result<String, String> {
    if input.is_null() {
        return Ok(fallback.into());
    }
    crate::capture_hotkeys::normalize(setting_text(input,70).ok_or("Choose a recording shortcut.")?)
}

fn audio(input: &Value) -> Result<Map<String, Value>, String> {
    let mode = if input["audioMode"].is_null() {
        "system"
    } else {
        input["audioMode"]
            .as_str()
            .filter(|mode| ["system", "game", "apps", "devices"].contains(mode))
            .ok_or("Choose an audio capture source.")?
    };
    let volume = |key: &str| {
        input[key]
            .as_f64()
            .unwrap_or(100.0)
            .clamp(0.0, 100.0)
            .round() as u64
    };
    let mut result = Map::from_iter([
        ("audio".into(), json!(input["audio"] == true)),
        ("audioMode".into(), json!(mode)),
        ("audioVolume".into(), json!(volume("audioVolume"))),
        ("microphone".into(), json!(input["microphone"] == true)),
        ("micVolume".into(), json!(volume("micVolume"))),
        (
            "micDevice".into(),
            json!(setting_text(&input["micDevice"], 2048).unwrap_or("default")),
        ),
    ]);
    for field in ["audioApps", "audioDevices"] {
        let mut seen = HashSet::new();
        let mut values = Vec::new();
        if !input[field].is_null() {
            let error = "Choose up to four valid audio sources.";
            let sources = input[field]
                .as_array()
                .filter(|items| items.len() <= 4)
                .ok_or(error)?;
            for source in sources {
                let source = setting_text(source, 2048).ok_or(error)?;
                if seen.insert(source) {
                    values.push(source);
                }
            }
        }
        result.insert(field.into(), json!(values));
    }
    Ok(result)
}

fn collection<'a>(input: &'a Value, limit: usize, error: &str) -> Result<&'a [Value], String> {
    if input.is_null() {
        return Ok(&[]);
    }
    input
        .as_array()
        .filter(|rows| rows.len() <= limit)
        .map(Vec::as_slice)
        .ok_or_else(|| error.into())
}

pub(crate) fn settings(input: &Value) -> Result<Value, String> {
    let save = hotkey(&input["saveHotkey"], "F8")?;
    let stop = hotkey(&input["stopHotkey"], "Control+Alt+F9")?;
    if save == stop {
        return Err("Save and Stop need different shortcuts.".into());
    }
    let recording_mode = input
        .get("recordingMode")
        .filter(|mode| !mode.is_null())
        .map_or(Some("replay"), Value::as_str)
        .filter(|mode| matches!(*mode, "replay" | "session"))
        .ok_or("Choose replay clips or full sessions.")?;
    let number = |key: &str, default: u64, minimum: u64, maximum: u64| {
        input
            .get(key)
            .filter(|value| !value.is_null())
            .map_or(Some(default), Value::as_u64)
            .filter(|number| (minimum..=maximum).contains(number))
            .ok_or("Choose valid recording storage limits.")
    };
    let choice = |key: &str, default: u64, choices: &[u64]| {
        input[key]
            .as_u64()
            .filter(|value| choices.contains(value))
            .unwrap_or(default)
    };

    let mut rules = Vec::<Value>::new();
    let rules_error = "Choose valid per-game recording preferences.";
    for row in collection(&input["gameRules"], 500, rules_error)? {
        let id = setting_text(&row["id"], 2048).ok_or(rules_error)?;
        let mode = row["mode"]
            .as_str()
            .filter(|mode| matches!(*mode, "skip" | "replay" | "session"))
            .ok_or(rules_error)?;
        let next = json!({"id":id,"mode":mode});
        if let Some(existing) = rules.iter_mut().find(|rule| rule["id"] == id) {
            *existing = next;
        } else {
            rules.push(next);
        }
    }
    let mut presets = Vec::new();
    let mut seen = HashSet::new();
    let presets_error = "Use up to 12 named audio presets with distinct IDs.";
    for row in collection(&input["audioPresets"], 12, presets_error)? {
        let id = setting_text(&row["id"], 66)
            .filter(|id| {
                id.strip_prefix("saved:").is_some_and(|suffix| {
                    !suffix.is_empty()
                        && suffix
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                }) && seen.insert(*id)
            })
            .ok_or(presets_error)?;
        let name = setting_text(&row["name"], 40)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .ok_or(presets_error)?;
        let mut entry = audio(row)?;
        entry.insert("id".into(), json!(id));
        entry.insert("name".into(), json!(name));
        presets.push(entry);
    }

    let mut result = json!({
        "mode": if input["mode"] == "source" {"source"} else {"games"},
        "recordingMode":recording_mode,
        "seconds":choice("seconds",30,&[15,30,60,120]),
        "height":choice("height",720,&[720,1080,1440]),
        "fps":choice("fps",30,&[30,60]),
        "startWithOrbit":input["startWithOrbit"] == true,
        "maxSessionGB":number("maxSessionGB",20,1,100)?,
        "libraryLimitGB":number("libraryLimitGB",0,0,1000)?,
        "gameRules":rules,"audioPresets":presets,
        "saveHotkey":save,"stopHotkey":stop,
    });
    result.as_object_mut().unwrap().extend(audio(input)?);
    Ok(result)
}

pub fn status(profile: &Profile, folder: &Path) -> Value {
    let (settings, message) = match settings(&profile.library["clips"]) {
        Ok(settings) => (settings, INACTIVE),
        Err(_) => (
            settings(&Value::Null).unwrap(),
            "Saved capture settings need review. Recording is unavailable in this build.",
        ),
    };
    json!({"supported":false,"sourceDiscovery":cfg!(windows),"phase":"off","armed":false,
        "message":message,"seconds":0,"bytes":0,"folder":folder,"settings":settings,
        "saveHotkey":settings["saveHotkey"],"stopHotkey":settings["stopHotkey"]})
}

pub fn configure(profile: &mut Profile, folder: &Path, input: &Value) -> Result<Value, String> {
    let patch = input
        .as_object()
        .filter(|input| !input.is_empty())
        .ok_or("Choose capture settings.")?;
    let mut library = profile.library.clone();
    let mut existing = library["clips"].as_object().cloned().unwrap_or_default();
    let mut candidate = existing.clone();
    candidate.extend(patch.clone());
    existing.extend(
        settings(&Value::Object(candidate))?
            .as_object()
            .unwrap()
            .clone(),
    );
    library["clips"] = json!(existing);
    profile.save_library(library)?;
    Ok(status(profile, folder))
}

pub fn set_folder(profile: &mut Profile, folder: &Path) -> Result<Value, String> {
    if !folder.is_absolute() || !folder.is_dir() {
        return Err("Choose an existing recordings folder.".into());
    }
    let metadata = fs::symlink_metadata(folder).map_err(|error| error.to_string())?;
    if !ordinary_file(&metadata) {
        return Err("Choose a recordings folder without a link or reparse point.".into());
    }
    let mut library = profile.library.clone();
    library["clipsFolder"] = json!(folder);
    profile.save_library(library)?;
    Ok(status(profile, folder))
}

fn ordinary_file(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !metadata.is_symlink()
}

fn saved_usage(folder: &Path) -> Result<(u64, usize), String> {
    let metadata = match fs::symlink_metadata(folder) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok((0, 0)),
        Err(error) => return Err(error.to_string()),
    };
    if !metadata.is_dir() || !ordinary_file(&metadata) {
        return Err("Choose a recordings folder without a link or reparse point.".into());
    }
    let mut bytes = 0u64;
    let mut files = 0;
    for (index, entry) in fs::read_dir(folder)
        .map_err(|error| error.to_string())?
        .enumerate()
    {
        if index >= 20_000 {
            return Err("This folder has too many files. Choose a separate clips folder.".into());
        }
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let valid = name.strip_prefix("orbit ").is_some_and(|name| {
            let name = name.strip_suffix(".partial").unwrap_or(name);
            name.strip_suffix(".mp4")
                .is_some_and(|base| !base.is_empty())
        });
        if valid {
            let metadata = match fs::symlink_metadata(entry.path()) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            };
            if metadata.is_file() && ordinary_file(&metadata) {
                bytes = bytes
                    .checked_add(metadata.len())
                    .ok_or("Recording storage exceeds its size limit.")?;
                files += 1;
            }
        }
    }
    Ok((bytes, files))
}

#[cfg(windows)]
pub fn storage(folder: &Path) -> Result<Value, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let (bytes, files) = saved_usage(folder)?;
    let directory = folder
        .ancestors()
        .find(|path| path.is_dir())
        .ok_or("The recordings drive is unavailable.")?;
    let directory = directory
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let mut free = 0;
    // Windows fills the available bytes for the current user. No directory is created.
    if unsafe {
        GetDiskFreeSpaceExW(
            directory.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err("Could not read free space on the recordings drive.".into());
    }
    Ok(json!({"bytes":bytes,"files":files,"free":free}))
}

#[cfg(not(windows))]
pub fn storage(_: &Path) -> Result<Value, String> {
    Err("Recording drive space is available on Windows.".into())
}

#[cfg(windows)]
pub fn sources(window: &WebviewWindow, smoke: bool) -> Result<Value, String> {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{
            EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId,
            IsWindowVisible, WS_EX_TOOLWINDOW,
        },
    };

    unsafe extern "system" fn visit(handle: HWND, state: LPARAM) -> i32 {
        let rows = unsafe { &mut *(state as *mut Vec<Value>) };
        if rows.len() >= MAX_SOURCES {
            return 0;
        }
        let mut pid = 0;
        if unsafe { IsWindowVisible(handle) } == 0
            || unsafe { GetWindowLongPtrW(handle, GWL_EXSTYLE) } & WS_EX_TOOLWINDOW as isize != 0
            || unsafe { GetWindowThreadProcessId(handle, &mut pid) } == 0
            || pid == std::process::id()
        {
            return 1;
        }
        let mut title = [0u16; 201];
        let read = unsafe { GetWindowTextW(handle, title.as_mut_ptr(), title.len() as i32) };
        if read > 0 {
            let title = String::from_utf16_lossy(&title[..read as usize]);
            let title = title.trim();
            if !title.is_empty() {
                rows.push(json!({"id":format!("window:{:x}:{pid}", handle as usize),
                    "name":title,"screen":false,"preview":null}));
            }
        }
        1
    }

    if smoke {
        return Ok(json!([]));
    }
    let monitors = window
        .available_monitors()
        .map_err(|_| "Could not list displays.")?;
    let mut rows: Vec<_> = monitors
        .iter()
        .take(MAX_SOURCES)
        .enumerate()
        .map(|(index, monitor)| {
            let position = monitor.position();
            json!({"id":format!("screen:{}:{}:{}",index,position.x,position.y),
            "name":format!("Display {}",index+1),"screen":true,"preview":null})
        })
        .collect();
    let state = &mut rows as *mut Vec<Value> as LPARAM;
    // EnumWindows invokes the callback inline. It only reads window metadata, never pixels.
    unsafe { EnumWindows(Some(visit), state) };
    Ok(json!(rows))
}

#[cfg(not(windows))]
pub fn sources(_: &WebviewWindow, _: bool) -> Result<Value, String> {
    Err("Capture source discovery is available on Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_preserve_opt_in_selections_and_reject_conflicting_shortcuts() {
        let values = settings(&json!({
            "saveHotkey":"shift + ctrl + a","recordingMode":"session","audio":true,
            "audioMode":"devices","audioDevices":["selected","selected"],
            "audioPresets":[{"id":"saved:sample","name":"Example","microphone":true,"micDevice":"id"}],
            "gameRules":[{"id":"one","mode":"skip"},{"id":"one","mode":"replay"}]
        })).unwrap();
        assert_eq!(values["saveHotkey"], "Control+Shift+A");
        assert_eq!(values["audioDevices"], json!(["selected"]));
        assert_eq!(values["audioPresets"][0]["micDevice"], "id");
        assert_eq!(values["gameRules"][0]["mode"], "replay");
        assert!(settings(&json!({"saveHotkey":"F8","stopHotkey":"f8"})).is_err());
        assert!(settings(&json!({"audioDevices":["","","","",""]})).is_err());
    }

    #[test]
    fn storage_counts_completed_and_interrupted_orbit_recordings_only() {
        let root =
            std::env::temp_dir().join(format!("orbit-retained-clips-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("Orbit Example.mp4"), [0; 3]).unwrap();
        fs::write(root.join("Orbit Active.mp4.partial"), [0; 5]).unwrap();
        fs::write(root.join("Home movie.mp4"), [0; 9]).unwrap();
        assert_eq!(saved_usage(&root).unwrap(), (8, 2));
        #[cfg(windows)]
        {
            let usage = storage(&root).unwrap();
            assert_eq!(usage["bytes"], 8);
            assert!(usage["free"].is_u64());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn configuring_a_copied_profile_leaves_capture_inactive_and_keeps_other_choices() {
        let root = std::env::temp_dir().join(format!(
            "orbit-capture-settings-test-{}",
            std::process::id()
        ));
        let mut profile = Profile::open(&root).unwrap();
        let mut library = profile.library.clone();
        library["clips"] =
            json!({"rememberedOption":true,"audioMode":"devices","audioDevices":["saved"]});
        profile.save_library(library).unwrap();
        let status = configure(
            &mut profile,
            &root,
            &json!({"startWithOrbit":true,"height":1080}),
        )
        .unwrap();
        assert_eq!(status["phase"], "off");
        assert_eq!(status["armed"], false);
        assert_eq!(status["supported"], false);
        let reopened = Profile::open(&root).unwrap();
        assert_eq!(reopened.library["clips"]["height"], 1080);
        assert_eq!(reopened.library["clips"]["audioDevices"], json!(["saved"]));
        assert_eq!(reopened.library["clips"]["rememberedOption"], true);
        fs::remove_dir_all(root).unwrap();
    }
}

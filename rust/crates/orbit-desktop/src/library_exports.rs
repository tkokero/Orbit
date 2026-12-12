use orbit_core::portable_reports::{diagnostics, library_catalog, library_table};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tauri::WebviewWindow;

static REPORTS: Mutex<VecDeque<(String, String)>> = Mutex::new(VecDeque::new());
static NEXT_PREVIEW: AtomicU64 = AtomicU64::new(1);
static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

#[cfg(windows)]
pub(super) fn file_dialog(
    window: &WebviewWindow,
    title: &str,
    filename: &str,
    extension: &str,
    save: bool,
) -> Result<Option<PathBuf>, String> {
    use std::{
        ffi::{OsString, c_void},
        os::windows::ffi::OsStringExt,
        ptr,
    };

    #[repr(C)]
    struct OpenFileName {
        size: u32,
        owner: *mut c_void,
        instance: *mut c_void,
        filter: *const u16,
        custom_filter: *mut u16,
        max_custom_filter: u32,
        filter_index: u32,
        file: *mut u16,
        max_file: u32,
        file_title: *mut u16,
        max_file_title: u32,
        initial_dir: *const u16,
        title: *const u16,
        flags: u32,
        file_offset: u16,
        file_extension: u16,
        default_extension: *const u16,
        custom_data: isize,
        hook: *mut c_void,
        template: *const u16,
        reserved: *mut c_void,
        reserved_flags: u32,
        extended_flags: u32,
    }

    #[link(name = "comdlg32")]
    unsafe extern "system" {
        fn GetSaveFileNameW(options: *mut c_void) -> i32;
        fn GetOpenFileNameW(options: *mut c_void) -> i32;
        fn CommDlgExtendedError() -> u32;
    }

    const OVERWRITE_PROMPT: u32 = 0x00000002;
    const NO_CHANGE_DIR: u32 = 0x00000008;
    const PATH_MUST_EXIST: u32 = 0x00000800;
    const FILE_MUST_EXIST: u32 = 0x00001000;
    const EXPLORER: u32 = 0x00080000;

    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let title = wide(title);
    let filter = wide(&format!(
        "{} (*.{extension})\0*.{extension}\0",
        extension.to_uppercase()
    ));
    let extension = wide(extension);
    let initial = wide(filename);
    let mut file = vec![0u16; 32_768];
    file[..initial.len()].copy_from_slice(&initial);
    let owner = window
        .hwnd()
        .map_err(|_| "Orbit could not open the file picker.")?;
    let mut options = OpenFileName {
        size: std::mem::size_of::<OpenFileName>() as u32,
        owner: owner.0.cast(),
        instance: ptr::null_mut(),
        filter: filter.as_ptr(),
        custom_filter: ptr::null_mut(),
        max_custom_filter: 0,
        filter_index: 1,
        file: file.as_mut_ptr(),
        max_file: file.len() as u32,
        file_title: ptr::null_mut(),
        max_file_title: 0,
        initial_dir: ptr::null(),
        title: title.as_ptr(),
        flags: NO_CHANGE_DIR
            | PATH_MUST_EXIST
            | EXPLORER
            | if save {
                OVERWRITE_PROMPT
            } else {
                FILE_MUST_EXIST
            },
        file_offset: 0,
        file_extension: 0,
        default_extension: extension.as_ptr(),
        custom_data: 0,
        hook: ptr::null_mut(),
        template: ptr::null(),
        reserved: ptr::null_mut(),
        reserved_flags: 0,
        extended_flags: 0,
    };
    // All buffers and the owner window stay alive until the modal dialog closes.
    let selected = unsafe {
        if save {
            GetSaveFileNameW((&mut options as *mut OpenFileName).cast())
        } else {
            GetOpenFileNameW((&mut options as *mut OpenFileName).cast())
        }
    };
    if selected != 0 {
        let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
        return Ok(Some(PathBuf::from(OsString::from_wide(&file[..end]))));
    }
    match unsafe { CommDlgExtendedError() } {
        0 => Ok(None),
        error => Err(format!("Orbit could not open the file picker ({error}).")),
    }
}

#[cfg(not(windows))]
pub(super) fn file_dialog(
    _window: &WebviewWindow,
    _title: &str,
    _filename: &str,
    _extension: &str,
    _save: bool,
) -> Result<Option<PathBuf>, String> {
    Err("The Orbit desktop file picker is available on Windows.".into())
}

pub fn choose_profile_backup(
    window: &WebviewWindow,
    save: bool,
) -> Result<Option<PathBuf>, String> {
    let (title, filename) = if save {
        ("Back up Orbit", "Orbit-Backup.json")
    } else {
        ("Restore Orbit backup", "")
    };
    file_dialog(window, title, filename, "json", save)
}

fn write_export(path: &Path, contents: &str) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let temporary = parent.join(format!(".orbit-export-{}-{serial}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let written = file
        .write_all(contents.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    let saved = written.and_then(|_| fs::rename(&temporary, path));
    if saved.is_err() {
        let _ = fs::remove_file(temporary);
    }
    saved
}
fn save(
    window: &WebviewWindow,
    title: &str,
    filename: &str,
    extension: &str,
    contents: &str,
) -> Result<bool, String> {
    let Some(path) = file_dialog(window, title, filename, extension, true)? else {
        return Ok(false);
    };
    write_export(&path, contents).map_err(|error| format!("Could not save the export. {error}"))?;
    Ok(true)
}

pub fn export_library(window: &WebviewWindow, games: &Value) -> Result<Value, String> {
    let contents =
        serde_json::to_string_pretty(&library_catalog(games)).map_err(|error| error.to_string())?;
    if save(
        window,
        "Export game catalog",
        "orbit-library.json",
        "json",
        &contents,
    )? {
        Ok(json!("Library exported."))
    } else {
        Ok(Value::Null)
    }
}

pub fn export_table(
    window: &WebviewWindow,
    games: &Value,
    include_hidden: bool,
) -> Result<Value, String> {
    let contents = library_table(games, include_hidden);
    save(
        window,
        "Export library table",
        "Orbit-Library.csv",
        "csv",
        &contents,
    )
    .map(Value::Bool)
}

pub fn preview_report(
    games: &Value,
    preferences: &Value,
    settings: &Value,
    include_titles: bool,
) -> Result<Value, String> {
    let report = diagnostics(
        games,
        preferences,
        settings,
        include_titles,
        env!("CARGO_PKG_VERSION"),
    );
    let contents = serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?;
    let token = NEXT_PREVIEW.fetch_add(1, Ordering::Relaxed).to_string();
    let mut reports = REPORTS
        .lock()
        .map_err(|_| "Troubleshooting report service unavailable.")?;
    if reports.len() >= 4 {
        reports.pop_front();
    }
    reports.push_back((token.clone(), contents));
    Ok(json!({"token": token, "report": report}))
}

pub fn export_report(window: &WebviewWindow, token: &Value) -> Result<Value, String> {
    let contents = REPORTS
        .lock()
        .map_err(|_| "Troubleshooting report service unavailable.")?
        .iter()
        .find(|(staged_token, _)| Some(staged_token.as_str()) == token.as_str())
        .map(|(_, contents)| contents.clone())
        .ok_or("Preview the report again before saving.")?;
    save(
        window,
        "Save troubleshooting report",
        "Orbit-Diagnostics.json",
        "json",
        &contents,
    )
    .map(Value::Bool)
}

fn portable_theme(input: &Value) -> Result<Value, String> {
    fn color(value: &Value) -> Result<String, String> {
        value
            .as_str()
            .filter(|value| {
                value.len() == 7
                    && value.starts_with('#')
                    && value[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
            })
            .map(str::to_ascii_lowercase)
            .ok_or_else(|| "Theme colors must use six-digit hex values.".into())
    }

    let name = input["name"]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.encode_utf16().count() <= 60)
        .ok_or("Enter a theme name of up to 60 characters.")?;
    if input["schemaVersion"] != 1 {
        return Err("Choose an Orbit theme using schema version 1.".into());
    }
    let mut colors = serde_json::Map::new();
    for key in [
        "background",
        "surface",
        "text",
        "muted",
        "accent",
        "positive",
        "warm",
        "secondary",
    ] {
        colors.insert(key.to_owned(), json!(color(&input["colors"][key])?));
    }
    let mut result = json!({"schemaVersion":1,"name":name,"colors":colors});
    let image = &input["image"];
    if !image.is_null() {
        let data = image["data"]
            .as_str()
            .filter(|value| value.len() <= 1_050_000)
            .and_then(|value| value.strip_prefix("data:image/webp;base64,UklGR"))
            .filter(|body| {
                let content = body.trim_end_matches('=');
                body.len() - content.len() <= 2
                    && content
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
            })
            .ok_or("Choose a supported WebP theme image.")?;
        let mode = image["mode"]
            .as_str()
            .filter(|value| matches!(*value, "auto" | "manual"))
            .ok_or("Choose a supported theme image mode.")?;
        result["image"] = json!({
            "data":format!("data:image/webp;base64,UklGR{data}"),"mode":mode,
            "accent":color(&image["accent"])?,"opacity":image["opacity"].as_f64().unwrap_or(30.0).round().clamp(0.0,70.0)
        });
    }
    Ok(result)
}

pub fn export_theme(window: &WebviewWindow, input: &Value, smoke: bool) -> Result<Value, String> {
    let contents =
        serde_json::to_string_pretty(&portable_theme(input)?).map_err(|error| error.to_string())?;
    if smoke {
        return Ok(Value::Null);
    }
    let saved = save(
        window,
        "Export Orbit theme",
        "orbit-theme.json",
        "json",
        &contents,
    )?;
    Ok(if saved { json!(true) } else { Value::Null })
}

#[cfg(test)]
mod theme_export_tests {
    use super::*;

    #[test]
    fn writes_only_the_portable_theme_fields() {
        let colors = json!({"background":"#ABCDEF","surface":"#123456","text":"#123456","muted":"#123456",
            "accent":"#123456","positive":"#123456","warm":"#123456","secondary":"#123456"});
        let input =
            json!({"schemaVersion":1,"name":"  Example  ","colors":colors,"extra":"ignored"});
        let theme = portable_theme(&input).unwrap();
        let path =
            std::env::temp_dir().join(format!("orbit-theme-export-{}.json", std::process::id()));
        write_export(&path, &serde_json::to_string_pretty(&theme).unwrap()).unwrap();
        let file: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(file["name"], "Example");
        assert_eq!(file["colors"]["background"], "#abcdef");
        assert!(file.get("extra").is_none());
        assert!(portable_theme(&json!({"schemaVersion":1,"name":"Example","colors":{}})).is_err());
    }
}

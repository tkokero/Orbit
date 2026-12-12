//! Safe, non-destructive migration from an existing Orbit Electron profile (%APPDATA%\Orbit)
//! into an isolated Orbit Rust 0.4.0 profile (%LOCALAPPDATA%\Orbit-Rust-0.4.0).

use crate::{
    history::{History, now_millis},
    profile::{
        UI_VALUE_LIMIT, allowed_ui_key, protect_live_profiles, read_json, regular, replace_json,
        validate_ui,
    },
};
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub const MIGRATION_RECEIPT: &str = "electron-migration.json";
const ARCHIVAL_UI_FILE: &str = "electron-archival-ui-preferences.json";
const MAX_ASSET_FILES: usize = 20_000;
const ASSET_DIRS: &[&str] = &[
    "custom-artwork",
    "artwork",
    "imported-artwork",
    "release-artwork",
    "roblox-artwork",
    "store-artwork",
    "shortcut-icons",
    "theme-icons",
    "startup-videos",
    "game-optimization",
    "gpu-settings",
    "save-backups",
    "friend-avatars",
    "clips-buffer",
    "Recorder",
];
const OPTIONAL_FILES: &[(&str, u64)] = &[
    ("library-cache.json", 30_000_000),
    ("orbit-announcements.json", 4 * 1024 * 1024),
    ("upcoming-calendar.json", 16 * 1024 * 1024),
    ("upcoming-calendar.json.platforms", 4 * 1024 * 1024),
    ("upcoming-calendar.json.highlights", 4 * 1024 * 1024),
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationReport {
    pub migrated: bool,
    pub already_done: bool,
    pub source_missing: bool,
    pub fresh_import: bool,
    pub copied_assets: usize,
    pub merged_games: usize,
    pub merged_themes: usize,
    pub archived_ui_keys: Vec<String>,
    pub steam_friends_status: String,
    pub steam_friends_hint: String,
    pub steam_friends_reauth: bool,
    pub steam_account_reauth: bool,
    pub discord_dpapi_copied: bool,
}

pub fn default_electron_source() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("Orbit"))
}

pub fn default_legacy_rust_profile() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Orbit-Rust-0.4.0"))
}

/// Promotes files from the prior preview profile (%LOCALAPPDATA%\Orbit-Rust-0.4.0)
/// into the standard %LOCALAPPDATA%\Orbit folder on first launch, non-destructively.
pub fn promote_legacy_rust_profile(legacy: &Path, dest: &Path) -> Result<bool, String> {
    if !dest.is_absolute() {
        return Err("Choose an absolute destination profile path.".into());
    }
    protect_live_profiles(dest)?;
    if dest.join("library.json").is_file() || !legacy.join("library.json").is_file() {
        return Ok(false);
    }
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut copied = 0usize;
    if let Ok(entries) = fs::read_dir(legacy) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let lossy = name.to_string_lossy();
            if lossy == "diagnostics" || lossy == "updates" {
                continue;
            }
            let src_path = entry.path();
            let dst_path = dest.join(&name);
            let Ok(meta) = fs::symlink_metadata(&src_path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                let _ = copy_missing_dir_files(&src_path, &dst_path, &mut copied);
            } else if meta.is_file() && !dst_path.exists() {
                let _ = fs::copy(&src_path, &dst_path);
            }
        }
    }
    Ok(true)
}

pub fn has_electron_profile(source: &Path) -> bool {
    if !source.is_dir() {
        return false;
    }
    [
        "library.json",
        "ui-preferences.json",
        "playtime.json",
        "activity-history.json",
        "library-cache.json",
        "social-credentials.json",
        "discord-friends.dpapi",
    ]
    .iter()
    .any(|name| source.join(name).is_file())
}

pub fn read_migration_receipt(dest: &Path) -> Option<Value> {
    read_json(dest, MIGRATION_RECEIPT, 512 * 1024, Value::Null)
        .ok()
        .filter(|v| v.is_object() && v["version"] == 1)
}

pub fn read_reauth_state(dest: &Path) -> Value {
    read_migration_receipt(dest)
        .and_then(|v| v.get("reauth").cloned())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| json!({}))
}

pub fn clear_reauth_field(dest: &Path, field: &str) -> Result<(), String> {
    let Some(mut receipt) = read_migration_receipt(dest) else {
        return Ok(());
    };
    let Some(reauth) = receipt.get_mut("reauth").and_then(Value::as_object_mut) else {
        return Ok(());
    };
    if let Some(entry) = reauth.get_mut(field).and_then(Value::as_object_mut) {
        entry.insert("required".into(), json!(false));
        entry.insert("resolvedAt".into(), json!(now_millis()));
        replace_json(dest, MIGRATION_RECEIPT, &receipt)?;
    }
    Ok(())
}

fn ensure_object<'a>(value: &'a mut Value, field: &str) -> &'a mut Map<String, Value> {
    if !value[field].is_object() {
        value[field] = json!({});
    }
    value[field].as_object_mut().unwrap()
}

fn read_source_json_with_bak(
    source: &Path,
    name: &str,
    limit: u64,
    fallback: Value,
) -> Result<Value, String> {
    if source.join(name).exists() {
        match read_json(source, name, limit, fallback.clone()) {
            Ok(v) => return Ok(v),
            Err(primary_err) => {
                let bak = format!("{name}.bak");
                if source.join(&bak).exists() {
                    if let Ok(v) = read_json(source, &bak, limit, fallback.clone()) {
                        return Ok(v);
                    }
                }
                return Err(primary_err);
            }
        }
    }
    let bak = format!("{name}.bak");
    if source.join(&bak).exists() {
        return read_json(source, &bak, limit, fallback);
    }
    Ok(fallback)
}

fn apply_desktop_startup_026(lib: &mut Value) {
    let already_done = lib
        .get("migrations")
        .and_then(|m| m.get("desktopStartup026"))
        .and_then(Value::as_bool)
        == Some(true);
    if already_done {
        return;
    }
    ensure_object(lib, "settings").insert("startMinimized".into(), json!(false));
    ensure_object(lib, "migrations").insert("desktopStartup026".into(), json!(true));
}

fn backup_existing_rust_files(dest: &Path) -> Result<(), String> {
    let files = [
        "library.json",
        "ui-preferences.json",
        "playtime.json",
        "activity-history.json",
        "library-cache.json",
    ];
    let existing: Vec<&str> = files
        .into_iter()
        .filter(|name| dest.join(name).is_file())
        .collect();
    if existing.is_empty() {
        return Ok(());
    }
    let backup_dir = dest.join("pre-electron-migration-backup");
    fs::create_dir_all(&backup_dir).map_err(|e| e.to_string())?;
    for name in existing {
        let target = backup_dir.join(name);
        if !target.exists() {
            fs::copy(dest.join(name), target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn merge_library_docs(
    source: &Path,
    dest: &Path,
    fresh: bool,
) -> Result<(Value, usize, String, bool), String> {
    let default_lib = || json!({"version":1,"preferences":{},"imports":[],"remembered":[],"settings":{},"collections":[]});
    let mut src_lib = read_source_json_with_bak(source, "library.json", 32 * 1024 * 1024, default_lib())?;
    if !src_lib.is_object() {
        src_lib = default_lib();
    }
    ensure_object(&mut src_lib, "preferences");
    ensure_object(&mut src_lib, "settings");
    if !src_lib["imports"].is_array() {
        src_lib["imports"] = json!([]);
    }
    if !src_lib["collections"].is_array() {
        src_lib["collections"] = json!([]);
    }
    if !src_lib["remembered"].is_array() {
        src_lib["remembered"] = json!([]);
    }

    if let Ok(rendering) = read_json(source, "rendering.json", 256 * 1024, Value::Null) {
        if let Some(low_mem) = rendering.get("lowMemoryRendering").and_then(Value::as_bool) {
            ensure_object(&mut src_lib, "settings")
                .entry("lowMemoryRendering")
                .or_insert_with(|| json!(low_mem));
        }
    }

    let steam_hint = src_lib["steamId"]
        .as_str()
        .filter(|id| id.len() == 17 && id.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or_default()
        .to_owned();
    let src_steam_connected = src_lib["steamConnected"] == true;

    let mut out = if fresh {
        src_lib
    } else {
        let mut dst = read_json(dest, "library.json", 32 * 1024 * 1024, default_lib())?;
        if !dst.is_object() {
            dst = default_lib();
        }
        ensure_object(&mut dst, "preferences");
        ensure_object(&mut dst, "settings");
        if !dst["imports"].is_array() {
            dst["imports"] = json!([]);
        }
        if !dst["collections"].is_array() {
            dst["collections"] = json!([]);
        }
        if !dst["remembered"].is_array() {
            dst["remembered"] = json!([]);
        }

        // Preserve existing Rust settings; only fill missing keys from Electron.
        if let (Some(dst_settings), Some(src_settings)) = (
            dst["settings"].as_object_mut(),
            src_lib["settings"].as_object(),
        ) {
            for (k, v) in src_settings {
                dst_settings.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        if let (Some(dst_migs), Some(src_migs)) = (
            ensure_object(&mut dst, "migrations").into(),
            src_lib.get("migrations").and_then(Value::as_object),
        ) {
            for (k, v) in src_migs {
                dst_migs.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        // Merge per-game preferences without overwriting existing Rust choices.
        if let (Some(dst_prefs), Some(src_prefs)) = (
            dst["preferences"].as_object_mut(),
            src_lib["preferences"].as_object(),
        ) {
            for (game_id, src_val) in src_prefs {
                match dst_prefs.get_mut(game_id) {
                    None => {
                        dst_prefs.insert(game_id.clone(), src_val.clone());
                    }
                    Some(Value::Object(dst_obj)) => {
                        if let Some(src_obj) = src_val.as_object() {
                            for (field, fv) in src_obj {
                                dst_obj.entry(field.clone()).or_insert_with(|| fv.clone());
                            }
                        }
                    }
                    Some(_) => {}
                }
            }
        }
        // Merge collections by id.
        let mut seen_cols: HashSet<String> = dst["collections"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["id"].as_str().map(str::to_owned))
            .collect();
        if let (Some(dst_cols), Some(src_cols)) = (
            dst["collections"].as_array_mut(),
            src_lib["collections"].as_array(),
        ) {
            for col in src_cols {
                let Some(id) = col["id"].as_str() else {
                    continue;
                };
                if seen_cols.insert(id.to_owned()) {
                    dst_cols.push(col.clone());
                }
            }
        }
        // Merge imports by (id, origin).
        let mut seen_imports: HashSet<(String, String)> = dst["imports"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| {
                (
                    r["id"].as_str().unwrap_or_default().to_owned(),
                    r["origin"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        if let (Some(dst_imports), Some(src_imports)) =
            (dst["imports"].as_array_mut(), src_lib["imports"].as_array())
        {
            for item in src_imports {
                let key = (
                    item["id"].as_str().unwrap_or_default().to_owned(),
                    item["origin"].as_str().unwrap_or_default().to_owned(),
                );
                if !key.0.is_empty() && seen_imports.insert(key) {
                    dst_imports.push(item.clone());
                }
            }
        }
        // Backfill optional metadata only if missing/empty in Rust.
        for field in [
            "steamId",
            "steamAccountName",
            "setup",
            "wishlist",
            "friendLinks",
            "smartCollections",
        ] {
            let empty = dst.get(field).is_none_or(|v| {
                v.is_null()
                    || v.as_str().is_some_and(str::is_empty)
                    || v.as_array().is_some_and(Vec::is_empty)
                    || v.as_object().is_some_and(Map::is_empty)
            });
            if empty && let Some(v) = src_lib.get(field) && !v.is_null() {
                dst[field] = v.clone();
            }
        }
        dst
    };

    migrate_custom_font(source, &mut out);
    if fresh || out["settings"].get("startMinimized").is_none() {
        apply_desktop_startup_026(&mut out);
    } else {
        ensure_object(&mut out, "migrations").insert("desktopStartup026".into(), json!(true));
    }
    let merged_games = out["imports"].as_array().map_or(0, Vec::len);
    Ok((out, merged_games, steam_hint, src_steam_connected))
}

fn migrate_custom_font(source: &Path, library: &mut Value) {
    use base64::Engine;
    if library.get("customFont").is_some_and(Value::is_object) {
        return;
    }
    let Ok(font_doc) = read_json(source, "custom-font.json", 4 * 1024 * 1024, Value::Null) else {
        return;
    };
    let Some(name) = font_doc["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 300)
    else {
        return;
    };
    let Some(data) = font_doc["data"].as_str().filter(|s| s.len() <= 2_800_000) else {
        return;
    };
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else {
        return;
    };
    if bytes.len() < 12 || bytes.len() > 2 * 1024 * 1024 {
        return;
    }
    let sig = &bytes[..4];
    if ![
        b"OTTO".as_slice(),
        b"wOFF".as_slice(),
        b"wOF2".as_slice(),
        &[0u8, 1u8, 0u8, 0u8],
    ]
    .contains(&sig)
    {
        return;
    }
    library["customFont"] = json!({"name": name, "data": data});
}

fn fit_themes_value(
    existing_raw: Option<&str>,
    incoming_raw: &str,
    active_hint: Option<&str>,
) -> Result<(String, Option<String>, usize), String> {
    let parse_obj = |raw: &str| -> Option<(Option<String>, Vec<Value>)> {
        let val = serde_json::from_str::<Value>(raw).ok()?;
        let obj = val.as_object()?;
        let active = obj
            .get("active")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let custom = obj
            .get("custom")
            .or_else(|| obj.get("themes"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Some((active, custom))
    };

    let existing = existing_raw.and_then(parse_obj);
    let incoming = parse_obj(incoming_raw);
    let (existing_active, mut merged) = existing.unwrap_or((None, Vec::new()));
    let (incoming_active, incoming_list) = incoming.unwrap_or((None, Vec::new()));
    let chosen_active = existing_active
        .or(incoming_active)
        .or_else(|| active_hint.map(str::to_owned))
        .unwrap_or_else(|| "orbit".to_owned());

    let mut seen: HashSet<String> = merged
        .iter()
        .filter_map(|t| t["id"].as_str().map(str::to_owned))
        .collect();
    let mut added = 0usize;
    let mut archival = Vec::new();

    // Put active theme first if it is among incoming custom themes so active choices never get evicted.
    let mut ordered_incoming: Vec<Value> = Vec::with_capacity(incoming_list.len());
    for item in &incoming_list {
        if item["id"].as_str() == Some(chosen_active.as_str()) {
            ordered_incoming.push(item.clone());
        }
    }
    for item in incoming_list {
        if item["id"].as_str() != Some(chosen_active.as_str()) {
            ordered_incoming.push(item);
        }
    }

    for item in ordered_incoming {
        let Some(id) = item["id"].as_str() else {
            continue;
        };
        if !seen.insert(id.to_owned()) {
            continue;
        }
        merged.push(item.clone());
        let encoded = serde_json::to_string(&json!({
            "active": chosen_active,
            "custom": merged
        }))
        .map_err(|e| e.to_string())?;
        if encoded.encode_utf16().count() <= UI_VALUE_LIMIT {
            added += 1;
        } else {
            merged.pop();
            archival.push(item);
        }
    }

    let final_encoded = serde_json::to_string(&json!({
        "active": chosen_active,
        "custom": merged
    }))
    .map_err(|e| e.to_string())?;
    let archival_encoded = if archival.is_empty() {
        None
    } else {
        Some(
            serde_json::to_string(&json!({
                "active": chosen_active,
                "custom": archival
            }))
            .map_err(|e| e.to_string())?,
        )
    };
    Ok((final_encoded, archival_encoded, added))
}

fn merge_ui_preferences(
    source: &Path,
    dest: &Path,
    fresh: bool,
) -> Result<(Value, Option<Value>, usize, Vec<String>), String> {
    let default_ui = || json!({"schemaVersion":1,"values":{}});
    let src_ui = read_source_json_with_bak(source, "ui-preferences.json", 24 * 1024 * 1024, default_ui())?;
    let mut dst_ui = if fresh {
        default_ui()
    } else {
        read_json(dest, "ui-preferences.json", 24 * 1024 * 1024, default_ui())?
    };
    if !dst_ui.is_object() || !dst_ui["values"].is_object() {
        dst_ui = default_ui();
    }

    let mut archival = Map::new();
    let mut archived_keys = Vec::new();
    let mut merged_themes = 0usize;

    let active_theme_id = dst_ui["values"]["orbit-interface-v1"]
        .as_str()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| v["theme"].as_str().map(str::to_owned))
        .or_else(|| {
            src_ui["values"]["orbit-interface-v1"]
                .as_str()
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .and_then(|v| v["theme"].as_str().map(str::to_owned))
        });

    if let Some(src_values) = src_ui.get("values").and_then(Value::as_object) {
        let dst_values = dst_ui["values"].as_object_mut().unwrap();
        for (key, val) in src_values {
            if !allowed_ui_key(key) {
                continue;
            }
            let Some(text) = val.as_str() else {
                continue;
            };
            if key == "orbit-themes-v1" {
                let existing = dst_values.get(key).and_then(Value::as_str);
                let (fitted, extra, count) =
                    fit_themes_value(existing, text, active_theme_id.as_deref())?;
                if fitted.len() <= UI_VALUE_LIMIT && (existing.is_none() || count > 0) {
                    dst_values.insert(key.clone(), Value::String(fitted));
                    merged_themes = count;
                }
                if let Some(arch) = extra {
                    archival.insert(key.clone(), Value::String(arch));
                    archived_keys.push(key.clone());
                }
                continue;
            }
            if dst_values.contains_key(key) {
                // Honor existing Rust choices without replacing saved settings/themes/layouts.
                continue;
            }
            if text.len() > UI_VALUE_LIMIT {
                archival.insert(key.clone(), Value::String(text.to_owned()));
                archived_keys.push(key.clone());
                continue;
            }
            dst_values.insert(key.clone(), Value::String(text.to_owned()));
        }
    }

    validate_ui(&dst_ui)?;
    let archival_doc = (!archival.is_empty()).then(|| json!({"schemaVersion":1,"values":archival}));
    Ok((dst_ui, archival_doc, merged_themes, archived_keys))
}

fn merge_playtime(source: &Path, dest: &Path, fresh: bool) -> Result<Value, String> {
    let fallback = || json!({"totals":{}});
    let src = read_source_json_with_bak(source, "playtime.json", 8 * 1024 * 1024, fallback())?;
    if fresh {
        return Ok(if src["totals"].is_object() { src } else { fallback() });
    }
    let mut dst = read_json(dest, "playtime.json", 8 * 1024 * 1024, fallback())?;
    let totals = ensure_object(&mut dst, "totals");
    if let Some(src_totals) = src.get("totals").and_then(Value::as_object) {
        for (game_id, v) in src_totals {
            let src_mins = v.as_f64().unwrap_or(0.0);
            let dst_mins = totals.get(game_id).and_then(Value::as_f64).unwrap_or(0.0);
            if src_mins > dst_mins {
                totals.insert(game_id.clone(), v.clone());
            }
        }
    }
    Ok(dst)
}

fn merge_history(source: &Path, dest: &Path, fresh: bool) -> Result<Value, String> {
    let fallback = || json!({"version":1,"sessions":[]});
    let now = now_millis();
    let src = read_source_json_with_bak(source, "activity-history.json", 16 * 1024 * 1024, fallback())?;
    History::read(&src, now)?;
    if fresh {
        return Ok(src);
    }
    let mut dst = read_json(dest, "activity-history.json", 16 * 1024 * 1024, fallback())?;
    History::read(&dst, now)?;

    let mut merged: Vec<Value> = dst
        .get("sessions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut seen: HashSet<String> = merged
        .iter()
        .filter_map(|row| row["id"].as_str().map(str::to_owned))
        .collect();
    for row in src.get("sessions").and_then(Value::as_array).into_iter().flatten() {
        if let Some(id) = row["id"].as_str()
            && seen.insert(id.to_owned())
        {
            merged.push(row.clone());
        }
    }
    if merged.len() > 1000 {
        merged.sort_by(|a, b| {
            b["startedAt"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&a["startedAt"].as_f64().unwrap_or(0.0))
        });
        merged.truncate(1000);
    }
    dst["version"] = json!(1);
    dst["sessions"] = json!(merged);

    if let Some(src_counts) = src.get("playCounts").and_then(Value::as_array) {
        if !dst["playCounts"].is_array() {
            dst["playCounts"] = json!([]);
        }
        let dst_counts = dst["playCounts"].as_array_mut().unwrap();
        let mut have: HashSet<String> = dst_counts
            .iter()
            .filter_map(|c| c["gameId"].as_str().map(str::to_owned))
            .collect();
        for c in src_counts {
            if let Some(gid) = c["gameId"].as_str()
                && have.insert(gid.to_owned())
            {
                dst_counts.push(c.clone());
            }
        }
    }

    History::read(&dst, now)?;
    Ok(dst)
}

fn copy_missing_dir_files(
    src_dir: &Path,
    dst_dir: &Path,
    copied: &mut usize,
) -> Result<(), String> {
    if !src_dir.is_dir() || *copied >= MAX_ASSET_FILES {
        return Ok(());
    }
    if fs::symlink_metadata(src_dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return Ok(());
    }
    fs::create_dir_all(dst_dir).map_err(|e| e.to_string())?;
    let entries = fs::read_dir(src_dir).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        if *copied >= MAX_ASSET_FILES {
            break;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let target = dst_dir.join(entry.file_name());
        if meta.is_dir() {
            copy_missing_dir_files(&path, &target, copied)?;
        } else if meta.is_file() && !target.exists() {
            if fs::copy(&path, &target).is_ok() {
                *copied += 1;
            }
        }
    }
    Ok(())
}

fn migrate_credentials(
    source: &Path,
    dest: &Path,
    steam_hint: &mut String,
    src_steam_connected: bool,
    handoff_steam_friends: &dyn Fn(&str, &str, &Path) -> Result<bool, String>,
) -> Result<(String, bool, bool, bool), String> {
    let mut discord_copied = false;
    let src_discord = source.join("discord-friends.dpapi");
    let dst_discord = dest.join("discord-friends.dpapi");
    if src_discord.is_file()
        && !dst_discord.exists()
        && regular(&src_discord).is_ok()
        && fs::metadata(&src_discord).is_ok_and(|m| m.len() > 0 && m.len() <= 32_768)
    {
        fs::copy(&src_discord, &dst_discord).map_err(|e| e.to_string())?;
        discord_copied = true;
    }

    let mut friends_status = "none".to_owned();
    let mut friends_reauth = false;
    let dst_friends_vault = dest.join("steam-friends-credentials.dpapi");
    let cred_path = source.join("social-credentials.json");
    if cred_path.is_file() {
        if let Ok(creds) = read_json(source, "social-credentials.json", 64 * 1024, Value::Null) {
            if let Some(id) = creds["steamId"]
                .as_str()
                .filter(|id| id.len() == 17 && id.bytes().all(|b| b.is_ascii_digit()))
            {
                *steam_hint = id.to_owned();
            }
            if dst_friends_vault.is_file() {
                friends_status = "existing_rust_vault".to_owned();
            } else if let (Some(id), Some(enc)) =
                (creds["steamId"].as_str(), creds["encryptedKey"].as_str())
            {
                match handoff_steam_friends(id, enc, dest) {
                    Ok(true) => friends_status = "transferred".to_owned(),
                    Ok(false) | Err(_) => {
                        friends_status = "reauth_required".to_owned();
                        friends_reauth = true;
                    }
                }
            }
        }
    }

    let steam_account_reauth = src_steam_connected
        && !dest.join("steam-library-credentials.dpapi").is_file()
        && !dest.join("steam-account-webview2").is_dir();

    Ok((
        friends_status,
        friends_reauth,
        steam_account_reauth,
        discord_copied,
    ))
}

/// Migrates data from `source` (%APPDATA%\Orbit) into `dest` (%LOCALAPPDATA%\Orbit-Rust-0.4.0).
/// Strictly read-only on `source` and atomic/non-clobbering on `dest`.
pub fn migrate_electron_profile(
    source: &Path,
    dest: &Path,
    handoff_steam_friends: &dyn Fn(&str, &str, &Path) -> Result<bool, String>,
) -> Result<MigrationReport, String> {
    if !dest.is_absolute() {
        return Err("Choose an absolute destination profile path.".into());
    }
    protect_live_profiles(dest)?;
    if read_migration_receipt(dest).is_some() {
        return Ok(MigrationReport {
            already_done: true,
            ..Default::default()
        });
    }
    if !has_electron_profile(source) {
        return Ok(MigrationReport {
            source_missing: true,
            ..Default::default()
        });
    }

    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let dest_canon = fs::canonicalize(dest).map_err(|e| e.to_string())?;
    protect_live_profiles(&dest_canon)?;

    let fresh = !dest_canon.join("library.json").exists();
    if !fresh {
        backup_existing_rust_files(&dest_canon)?;
    }

    let (library, merged_games, mut steam_hint, src_steam_connected) =
        merge_library_docs(source, &dest_canon, fresh)?;
    let (ui, archival_ui, merged_themes, archived_ui_keys) =
        merge_ui_preferences(source, &dest_canon, fresh)?;
    let playtime = merge_playtime(source, &dest_canon, fresh)?;
    let history = merge_history(source, &dest_canon, fresh)?;

    replace_json(&dest_canon, "library.json", &library)?;
    replace_json(&dest_canon, "ui-preferences.json", &ui)?;
    if let Some(archival) = archival_ui {
        replace_json(&dest_canon, ARCHIVAL_UI_FILE, &archival)?;
    }
    replace_json(&dest_canon, "playtime.json", &playtime)?;
    replace_json(&dest_canon, "activity-history.json", &history)?;

    for (name, limit) in OPTIONAL_FILES {
        let src_file = source.join(name);
        let dst_file = dest_canon.join(name);
        if src_file.is_file() && !dst_file.exists() {
            if let Ok(value) = read_json(source, name, *limit, Value::Null)
                && !value.is_null()
            {
                let _ = replace_json(&dest_canon, name, &value);
            }
        }
    }

    let mut copied_assets = 0usize;
    for dir in ASSET_DIRS {
        let _ = copy_missing_dir_files(&source.join(dir), &dest_canon.join(dir), &mut copied_assets);
    }

    let (friends_status, friends_reauth, account_reauth, discord_dpapi_copied) =
        migrate_credentials(
            source,
            &dest_canon,
            &mut steam_hint,
            src_steam_connected,
            handoff_steam_friends,
        )?;

    let mut reauth = json!({});
    if friends_reauth {
        reauth["steamFriends"] = json!({
            "required": true,
            "steamId": steam_hint,
            "reason": "Your remembered Steam friends API key from Orbit Electron is encrypted with Electron’s browser vault and could not be transferred automatically. Enter your Steam Web API key once to reconnect."
        });
    }
    if account_reauth {
        reauth["steamAccount"] = json!({
            "required": true,
            "steamId": steam_hint,
            "reason": "Sign in to Steam once inside Orbit 0.4.0 to refresh web-only owned games. Your previously imported games and playtime are preserved."
        });
    }

    let receipt = json!({
        "version": 1,
        "migratedAt": now_millis(),
        "source": source.to_string_lossy(),
        "freshImport": fresh,
        "mergedGames": merged_games,
        "mergedThemes": merged_themes,
        "archivedUiKeys": archived_ui_keys,
        "copiedAssets": copied_assets,
        "discordDpapiCopied": discord_dpapi_copied,
        "steamFriends": {
            "status": friends_status,
            "steamIdHint": steam_hint
        },
        "reauth": reauth
    });
    replace_json(&dest_canon, MIGRATION_RECEIPT, &receipt)?;

    Ok(MigrationReport {
        migrated: true,
        already_done: false,
        source_missing: false,
        fresh_import: fresh,
        copied_assets,
        merged_games,
        merged_themes,
        archived_ui_keys,
        steam_friends_status: friends_status,
        steam_friends_hint: steam_hint,
        steam_friends_reauth: friends_reauth,
        steam_account_reauth: account_reauth,
        discord_dpapi_copied,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Profile;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            static SERIAL: AtomicUsize = AtomicUsize::new(0);
            let p = std::env::temp_dir().join(format!(
                "orbit-migration-{label}-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn fresh_electron_profile_migrates_safely_and_keeps_source_immutable() {
        let src = TempDir::new("src");
        let dst = TempDir::new("dst").0.join("rust-profile");
        let custom_art = src.0.join("custom-artwork");
        fs::create_dir_all(&custom_art).unwrap();
        fs::write(custom_art.join("cover.png"), b"png-bytes").unwrap();
        let gpu_dir = src.0.join("gpu-settings");
        fs::create_dir_all(&gpu_dir).unwrap();
        fs::write(gpu_dir.join("g1.json"), b"{}").unwrap();
        use base64::Engine;
        let font_bytes = b"wOFF\x00\x01\x00\x00testfontbytes";
        fs::write(
            src.0.join("custom-font.json"),
            serde_json::to_vec(&json!({
                "name": "CustomRounded.woff",
                "data": base64::engine::general_purpose::STANDARD.encode(font_bytes)
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(src.0.join("discord-friends.dpapi"), b"dpapi-blob").unwrap();
        fs::write(
            src.0.join("social-credentials.json"),
            serde_json::to_vec(&json!({
                "version": 1,
                "steamId": "76561198000000123",
                "encryptedKey": "djEwYWJjZGVmZ2hpamtsbW5vcA=="
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            src.0.join("library.json"),
            serde_json::to_vec(&json!({
                "version": 1,
                "steamId": "76561198000000123",
                "steamConnected": true,
                "preferences": {"g1": {"favorite": true, "crop": "cover"}},
                "imports": [{"id": "steam:420", "title": "Portal 2", "source": "Steam", "origin": "steam-account"}],
                "remembered": [],
                "settings": {"startMinimized": true, "closeToTray": true},
                "collections": [{"id": "col-1", "name": "Favorites", "pinned": true}]
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            src.0.join("ui-preferences.json"),
            serde_json::to_vec(&json!({
                "schemaVersion": 1,
                "values": {
                    "orbit-themes-v1": serde_json::to_string(&json!({
                        "active": "custom-1",
                        "custom": [{"id": "custom-1", "name": "Nebula Gold"}]
                    })).unwrap(),
                    "orbit-desktop-library-v1": "{\"layout\":\"banners\"}",
                    "orbit-huge-oversized": "x".repeat(UI_VALUE_LIMIT + 10)
                }
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            src.0.join("playtime.json"),
            serde_json::to_vec(&json!({"totals": {"g1": 125}})).unwrap(),
        )
        .unwrap();
        fs::write(
            src.0.join("activity-history.json"),
            serde_json::to_vec(&json!({
                "version": 1,
                "sessions": [{
                    "id": "s1",
                    "gameId": "g1",
                    "title": "Portal 2",
                    "startedAt": 1_700_000_000_000.0,
                    "endedAt": 1_700_000_600_000.0
                }]
            }))
            .unwrap(),
        )
        .unwrap();

        let before_social = fs::read(src.0.join("social-credentials.json")).unwrap();
        let report = migrate_electron_profile(&src.0, &dst, &|_id, _enc, _dest| Ok(false)).unwrap();
        assert!(report.migrated);
        assert!(report.fresh_import);
        assert!(report.discord_dpapi_copied);
        assert!(report.steam_friends_reauth);
        assert!(report.steam_account_reauth);
        assert_eq!(report.steam_friends_hint, "76561198000000123");
        assert_eq!(report.archived_ui_keys, vec!["orbit-huge-oversized".to_string()]);
        assert_eq!(report.copied_assets, 2);
        assert_eq!(fs::read(src.0.join("social-credentials.json")).unwrap(), before_social);

        let profile = Profile::open(&dst).unwrap();
        assert_eq!(profile.library["settings"]["startMinimized"], false);
        assert_eq!(profile.library["migrations"]["desktopStartup026"], true);
        assert_eq!(profile.library["customFont"]["name"], "CustomRounded.woff");
        assert!(dst.join("gpu-settings/g1.json").is_file());
        assert_eq!(profile.library["collections"][0]["pinned"], true);
        assert_eq!(profile.playtime["totals"]["g1"], 125);
        assert!(dst.join("custom-artwork/cover.png").is_file());
        assert!(dst.join("electron-archival-ui-preferences.json").is_file());

        // Second run is a no-op because migration receipt is recorded.
        let second = migrate_electron_profile(&src.0, &dst, &|_id, _enc, _dest| Ok(false)).unwrap();
        assert!(second.already_done);
        assert!(!second.migrated);
        let _ = fs::remove_dir_all(&dst);
    }

    #[test]
    fn existing_rust_choices_win_while_backfilling_missing_themes_and_assets() {
        let src = TempDir::new("src2");
        let dst = TempDir::new("dst2");

        fs::write(
            dst.0.join("library.json"),
            serde_json::to_vec(&json!({
                "version": 1,
                "preferences": {"g1": {"favorite": false}},
                "imports": [],
                "remembered": [],
                "settings": {"startMinimized": true},
                "migrations": {"desktopStartup026": true},
                "collections": [{"id": "rust-col", "name": "Keep Me"}]
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            dst.0.join("ui-preferences.json"),
            serde_json::to_vec(&json!({
                "schemaVersion": 1,
                "values": {
                    "orbit-themes-v1": serde_json::to_string(&json!({
                        "active": "rust-theme",
                        "custom": [{"id": "rust-theme", "name": "Rust Choice"}]
                    })).unwrap(),
                    "orbit-desktop-library-v1": "{\"layout\":\"grid\"}"
                }
            }))
            .unwrap(),
        )
        .unwrap();

        fs::write(
            src.0.join("library.json"),
            serde_json::to_vec(&json!({
                "version": 1,
                "preferences": {"g1": {"favorite": true, "crop": "banner"}, "g2": {"hidden": true}},
                "imports": [],
                "remembered": [],
                "settings": {"startMinimized": false, "closeToTray": true},
                "collections": [{"id": "rust-col", "name": "Old Name"}, {"id": "el-col", "name": "Old Col"}]
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(
            src.0.join("ui-preferences.json"),
            serde_json::to_vec(&json!({
                "schemaVersion": 1,
                "values": {
                    "orbit-themes-v1": serde_json::to_string(&json!({
                        "active": "el-theme",
                        "custom": [
                            {"id": "rust-theme", "name": "Old Override"},
                            {"id": "el-theme", "name": "Electron Custom"}
                        ]
                    })).unwrap(),
                    "orbit-desktop-library-v1": "{\"layout\":\"banners\"}",
                    "orbit-popup-size-v1": "{\"width\":720}"
                }
            }))
            .unwrap(),
        )
        .unwrap();

        fs::write(
            src.0.join("social-credentials.json"),
            serde_json::to_vec(&json!({
                "version": 1,
                "steamId": "76561198000000999",
                "encryptedKey": "AQAAANCMnd8BFdERjHoAwE="
            }))
            .unwrap(),
        )
        .unwrap();

        let report = migrate_electron_profile(&src.0, &dst.0, &|_id, _enc, _dest| Ok(true)).unwrap();
        assert!(report.migrated);
        assert!(!report.fresh_import);
        assert_eq!(report.merged_themes, 1);
        assert_eq!(report.steam_friends_status, "transferred");
        assert!(!report.steam_friends_reauth);

        let profile = Profile::open(&dst.0).unwrap();
        assert_eq!(profile.library["settings"]["startMinimized"], true);
        assert_eq!(profile.library["settings"]["closeToTray"], true);
        assert_eq!(profile.library["preferences"]["g1"]["favorite"], false);
        assert_eq!(profile.library["preferences"]["g1"]["crop"], "banner");
        assert_eq!(profile.library["preferences"]["g2"]["hidden"], true);
        assert_eq!(profile.library["collections"][0]["name"], "Keep Me");
        assert_eq!(profile.library["collections"][1]["id"], "el-col");
        assert_eq!(
            profile.ui_values()["orbit-desktop-library-v1"],
            "{\"layout\":\"grid\"}"
        );
        assert_eq!(
            profile.ui_values()["orbit-popup-size-v1"],
            "{\"width\":720}"
        );
        let themes: Value =
            serde_json::from_str(profile.ui_values()["orbit-themes-v1"].as_str().unwrap()).unwrap();
        assert_eq!(themes["active"], "rust-theme");
        assert_eq!(themes["custom"][0]["name"], "Rust Choice");
        assert_eq!(themes["custom"][1]["id"], "el-theme");
        assert!(dst.0.join("pre-electron-migration-backup/library.json").is_file());

        // Non-fresh Rust startMinimized choice stays preserved even if desktopStartup026 flag wasn't written yet
        let dst_no_flag = TempDir::new("dst-no-flag");
        fs::write(
            dst_no_flag.0.join("library.json"),
            serde_json::to_vec(&json!({
                "version": 1,
                "preferences": {},
                "imports": [],
                "remembered": [],
                "settings": {"startMinimized": true},
                "collections": []
            }))
            .unwrap(),
        )
        .unwrap();
        migrate_electron_profile(&src.0, &dst_no_flag.0, &|_id, _enc, _dest| Ok(false)).unwrap();
        let reopened = Profile::open(&dst_no_flag.0).unwrap();
        assert_eq!(reopened.library["settings"]["startMinimized"], true);
        assert_eq!(reopened.library["migrations"]["desktopStartup026"], true);
    }
}

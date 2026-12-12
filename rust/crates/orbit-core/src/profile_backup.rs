use crate::{
    history::now_millis,
    launch::stored_profile,
    profile::{Profile, read_json, regular, validate_ui},
};
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use url::Url;

const BACKUP_LIMIT: u64 = 20_000_000;
const JOURNAL: &str = ".profile-restore.json";
const FILES: [(&str, u64); 3] = [
    ("library.json", 32 * 1024 * 1024),
    ("ui-preferences.json", 24 * 1024 * 1024),
    ("playtime.json", 8 * 1024 * 1024),
];
const JOURNAL_LIMIT: u64 = 65 * 1024 * 1024;
static SERIAL: AtomicU64 = AtomicU64::new(0);

const PORTABLE_UI_KEYS: &[&str] = &[
    "orbit-motion",
    "orbit-remember-view",
    "orbit-view",
    "orbit-couch",
    "orbit-library-filters",
    "orbit-controller-input-v1",
    "orbit-controller-sound-v1",
    "orbit-controller-startup-v1",
    "orbit-controller-secrets-v1",
    "orbit-couch-home-v1",
    "orbit-startup-volume",
    "orbit-startup-sound",
    "orbit-startup-style",
    "orbit-secret-startups",
    "orbit-super-dark",
    "orbit-sidebar-width",
    "orbit-desktop-library-v1",
    "orbit-app-icon-v1",
    "orbit-popup-size-v1",
    "orbit-popup-positions-v1",
    "orbit-desktop-shortcuts-v1",
    "orbit-vr-sidebar-v1",
    "orbit-vr-layouts-v1",
    "orbit-vr-watch-v1",
    "orbit-themes-v1",
    "orbit-interface-v1",
    "orbit-library-views-v1",
    "orbit-desktop-menus-v1",
    "orbit-desktop-customization-v1",
    "orbit-desktop-banner",
    "orbit-friend-links-v1",
];

pub struct ProfileBackup {
    root: Option<PathBuf>,
    data: Value,
}

fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.encode_utf16().count() < 2048
        && !matches!(id, "__proto__" | "constructor" | "prototype")
        && !id.contains('\0')
}

fn selected_fields(input: &Value, fields: &[&str]) -> Value {
    Value::Object(
        fields
            .iter()
            .filter_map(|&key| input.get(key).map(|value| (key.to_owned(), value.clone())))
            .collect(),
    )
}

fn bounded_array<'a>(value: &'a Value, limit: usize, error: &str) -> Result<&'a [Value], String> {
    if value.is_null() {
        return Ok(&[]);
    }
    value
        .as_array()
        .filter(|rows| rows.len() <= limit)
        .map(Vec::as_slice)
        .ok_or_else(|| error.to_owned())
}

fn name_list(value: &Value, max_count: usize, max_length: usize) -> Value {
    let mut seen = HashSet::new();
    json!(
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty() && name.encode_utf16().count() <= max_length)
            .filter(|name| seen.insert(*name))
            .take(max_count)
            .collect::<Vec<_>>()
    )
}

fn store_link(input: &Value) -> Result<Value, String> {
    let value = input
        .as_str()
        .filter(|link| link.encode_utf16().count() <= 2048)
        .ok_or("An Orbit backup contains an invalid store link.")?;
    let url = Url::parse(value).map_err(|_| "An Orbit backup contains an invalid store link.")?;
    if !url.username().is_empty()
        || url.password().is_some()
        || !matches!(
            url.scheme(),
            "steam"
                | "com.epicgames.launcher"
                | "goggalaxy"
                | "uplay"
                | "origin2"
                | "battlenet"
                | "https"
        )
        || (url.scheme() == "steam"
            && !matches!(
                url.host_str(),
                Some("rungameid" | "install" | "nav" | "store")
            ))
    {
        return Err("An Orbit backup contains an unsupported store link.".into());
    }
    Ok(input.clone())
}

fn imports(input: &Value) -> Result<Value, String> {
    let rows = input
        .as_array()
        .filter(|rows| rows.len() <= 20_000)
        .ok_or("Invalid custom library.")?;
    let mut ids = HashSet::new();
    let mut result = Vec::new();
    for row in rows {
        let id = row["id"]
            .as_str()
            .filter(|id| safe_id(id) && ids.insert(*id))
            .ok_or("Invalid or repeated custom entry ID.")?;
        let title = row["title"]
            .as_str()
            .filter(|title| !title.trim().is_empty() && title.encode_utf16().count() <= 300)
            .ok_or("Invalid custom entry title.")?;
        let source = row["source"]
            .as_str()
            .filter(|source| {
                matches!(
                    *source,
                    "Steam"
                        | "Epic Games"
                        | "GOG"
                        | "Ubisoft Connect"
                        | "EA"
                        | "Battle.net"
                        | "Xbox"
                        | "GRYPHLINK"
                        | "Riot Games"
                        | "HoYoPlay"
                        | "Roblox"
                        | "Minecraft"
                        | "Standalone"
                        | "Other"
                )
            })
            .unwrap_or("Other");
        let mut record = json!({
            "id":id,"title":title,"source":source,"installed":false,
            "origin": if row["origin"] == "manual" {"manual"} else {"import"}
        });
        for key in ["appId", "kind"] {
            if let Some(value) = row[key].as_str() {
                record[key] = json!(value.chars().take(200).collect::<String>());
            }
        }
        for key in ["launch", "installUrl"] {
            if !row[key].is_null() && row[key] != "" {
                record[key] = store_link(&row[key])?;
            }
        }
        if !row["executable"].is_null() && row["executable"] != "" {
            record["executable"] =
                stored_profile(&json!({"executable":row["executable"]}))?["executable"].clone();
            if let Some((directory, _)) = record["executable"]
                .as_str()
                .unwrap()
                .rsplit_once(['/', '\\'])
            {
                record["location"] = json!(if directory.ends_with(':') {
                    format!("{directory}\\")
                } else {
                    directory.to_owned()
                });
            }
        }
        result.push(record);
    }
    Ok(json!(result))
}

fn launch_options(input: &Value) -> Result<Value, String> {
    let invalid = "Invalid saved launch option.";
    if input["version"] != 1 || !input["items"].is_array() {
        return Err(invalid.into());
    }
    let mut ids = HashSet::from(["default"]);
    let mut names = HashSet::from(["default".to_owned()]);
    let mut items = Vec::new();
    for row in bounded_array(&input["items"], 12, invalid)? {
        let id = row["id"]
            .as_str()
            .filter(|id| {
                safe_id(id)
                    && id.len() <= 80
                    && id.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                    && ids.insert(*id)
            })
            .ok_or(invalid)?;
        let name = row["name"]
            .as_str()
            .map(str::trim)
            .filter(|name| {
                !name.is_empty()
                    && name.encode_utf16().count() <= 48
                    && !name.chars().any(char::is_control)
                    && names.insert(name.to_lowercase())
            })
            .ok_or(invalid)?;
        items.push(json!({"id":id,"name":name,"profile":stored_profile(&row["profile"])?}));
    }
    let selected = input["selected"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("default");
    if !ids.contains(selected) {
        return Err(invalid.into());
    }
    Ok(json!({"version":1,"selected":selected,"items":items}))
}

fn preferences(input: &Value) -> Result<Value, String> {
    let rows = input
        .as_object()
        .filter(|rows| rows.len() <= 20_000)
        .ok_or("Invalid preferences.")?;
    let mut output = Map::new();
    for (id, row) in rows
        .iter()
        .filter(|(id, row)| safe_id(id) && row.is_object())
    {
        let mut entry = Map::new();
        for key in ["favorite", "hidden", "removed"] {
            if row[key].is_boolean() {
                entry.insert(key.into(), row[key].clone());
            }
        }
        if row["removed"] == true && row["removedRecords"].is_array() {
            entry.insert(
                "removedRecords".into(),
                name_list(&row["removedRecords"], 256, 2047),
            );
        }
        if matches!(row["kind"].as_str(), Some("game" | "tool")) {
            entry.insert("kind".into(), row["kind"].clone());
        }
        if row["preferred"].as_str().is_some_and(safe_id) {
            entry.insert("preferred".into(), row["preferred"].clone());
        }
        if row["lastOpened"].as_f64().is_some_and(|date| date >= 0.0) {
            entry.insert("lastOpened".into(), row["lastOpened"].clone());
        }
        if row["collections"].is_array() {
            entry.insert("collections".into(), name_list(&row["collections"], 30, 40));
        }
        if !row["tags"].is_null() {
            entry.insert(
                "tags".into(),
                json!(crate::profile::validate_tags(&row["tags"])?),
            );
        }
        if row["metadata"].is_object() {
            let metadata = &row["metadata"];
            entry.insert(
                "metadata".into(),
                json!({
                    "genres": name_list(&metadata["genres"],20,80),
                    "controller": (metadata["controller"] == true).then_some(true),
                    "multiplayer": (metadata["multiplayer"] == true).then_some(true),
                    "checkedAt": metadata["checkedAt"].as_f64().unwrap_or_default(),
                    "source":"Steam Store"
                }),
            );
        }
        if !row["profile"].is_null() {
            entry.insert("profile".into(), stored_profile(&row["profile"])?);
        }
        if !row["launchOptions"].is_null() {
            entry.insert(
                "launchOptions".into(),
                launch_options(&row["launchOptions"])?,
            );
        }
        if row.get("notes").is_some() || row.get("aliases").is_some() {
            let personal = crate::profile::validate_personal(&json!({
                "notes":row.get("notes").cloned().unwrap_or(json!("")),
                "aliases":row.get("aliases").cloned().unwrap_or(json!([]))
            }))?;
            entry.extend(personal.as_object().unwrap().clone());
        }
        output.insert(id.clone(), Value::Object(entry));
    }
    Ok(Value::Object(output))
}

fn playtime(input: &Value) -> Value {
    let mut totals = Map::new();
    let mut configs = Map::new();
    for (id, total) in input["totals"].as_object().into_iter().flatten() {
        if safe_id(id)
            && total["seconds"]
                .as_f64()
                .is_some_and(|seconds| (0.0..1e10).contains(&seconds))
        {
            totals.insert(
                id.clone(),
                json!({
                    "seconds":total["seconds"],
                    "since": total["since"].as_f64().unwrap_or_else(now_millis),
                    "lastPlayed": total["lastPlayed"].as_f64().unwrap_or_default()
                }),
            );
        }
    }
    for (id, config) in input["configs"].as_object().into_iter().flatten() {
        if safe_id(id)
            && let Some(paths) = config["executables"].as_array()
        {
            let executables: Vec<_> = paths
                .iter()
                .filter(|path| {
                    path.as_str().is_some_and(|path| {
                        !path.is_empty() && stored_profile(&json!({"executable":path})).is_ok()
                    })
                })
                .take(8)
                .collect();
            configs.insert(id.clone(), json!({"executables":executables}));
        }
    }
    json!({"totals":totals,"configs":configs})
}

fn normalize(input: &Value) -> Result<Value, String> {
    if input["format"] != "orbit-backup" || input["version"] != 1 {
        return Err("This is not a supported Orbit backup.".into());
    }
    let settings: Map<_, _> = input["settings"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, value)| safe_id(key) && value.is_boolean())
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let ui = selected_fields(&input["ui"], PORTABLE_UI_KEYS);
    validate_ui(&json!({"schemaVersion":1,"values":ui}))?;
    let mut wishlist = Vec::new();
    let mut wish_ids = HashSet::new();
    for entry in bounded_array(&input["wishlist"], 100, "Invalid wishlist.")? {
        let item = crate::wishlist::entry(entry)?;
        if wish_ids.insert(item["id"].as_str().unwrap().to_owned()) {
            wishlist.push(item);
        }
    }
    let mut smart = Vec::new();
    let mut smart_ids = HashSet::new();
    for entry in bounded_array(&input["smartCollections"], 20, "Invalid smart collections.")? {
        let id = entry["id"]
            .as_str()
            .filter(|id| {
                id.strip_prefix("custom-").is_some_and(|suffix| {
                    suffix.len() == 36
                        && suffix.bytes().all(|byte| {
                            byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte) || byte == b'-'
                        })
                }) && smart_ids.insert(*id)
            })
            .ok_or("Invalid smart collection identifier.")?;
        smart.push(crate::collections::smart_definition(id, entry)?);
    }
    let styles: Map<_, _> = input["collectionStyles"]
        .as_object()
        .into_iter()
        .flatten()
        .take(100)
        .filter(|(key, _)| {
            key.len() <= 512 && (key.starts_with("manual:") || key.starts_with("smart:"))
        })
        .filter_map(|(key, style)| {
            crate::collections::validate_style(style)
                .ok()
                .map(|style| (key.clone(), style))
        })
        .collect();
    let now = now_millis();
    let dates: Map<_, _> = input["addedAt"]
        .as_object()
        .into_iter()
        .flatten()
        .take(30_000)
        .filter(|(id, value)| {
            id.len() == 20
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                && value
                    .as_f64()
                    .is_some_and(|date| (0.0..=now + 60_000.0).contains(&date))
        })
        .map(|(id, value)| (id.clone(), value.clone()))
        .collect();
    let empty = json!({});
    Ok(json!({
        "format":"orbit-backup", "version":1,
        "savedAt":input["savedAt"].as_f64().filter(|date| (1.0..=8_640_000_000_000_000.0).contains(date)).unwrap_or_else(now_millis),
        "settings":settings,
        "accessibility":Profile::validate_accessibility(input.get("accessibility").filter(|v| !v.is_null()).unwrap_or(&empty))?,
        "preferences":preferences(input.get("preferences").filter(|v| !v.is_null()).unwrap_or(&empty))?,
        "imports":imports(&input["imports"])?,
        "collections":name_list(&input["collections"],50,40),
        "collectionStyles":styles,
        "wishlist":wishlist,
        "smartCollections":smart,
        "addedAt":dates,
        "addedTrackingInitialized":input["addedTrackingInitialized"] == true,
        "roblox":crate::roblox::saved_experiences(&input["roblox"]),
        "playtime":playtime(&input["playtime"]),
        "ui":ui
    }))
}

const LIBRARY_KEYS: &[&str] = &[
    "settings",
    "accessibility",
    "preferences",
    "imports",
    "collections",
    "collectionStyles",
    "wishlist",
    "smartCollections",
    "addedAt",
    "addedTrackingInitialized",
    "roblox",
];

impl ProfileBackup {
    pub fn capture(profile: &Profile, input: &Value) -> Result<Self, String> {
        let mut data = selected_fields(&profile.library, LIBRARY_KEYS);
        let mut ui = profile.ui_values();
        if let Some(values) = input.as_object() {
            ui.as_object_mut().unwrap().extend(values.clone());
        }
        data["format"] = json!("orbit-backup");
        data["version"] = json!(1);
        data["savedAt"] = json!(now_millis());
        data["playtime"] = profile.playtime.clone();
        data["ui"] = ui;
        Ok(Self {
            root: Some(profile.root.clone()),
            data: normalize(&data)?,
        })
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        regular(path)?;
        let file = File::open(path).map_err(|error| error.to_string())?;
        if !file
            .metadata()
            .map_err(|error| error.to_string())?
            .is_file()
        {
            return Err("Choose an Orbit backup file.".into());
        }
        let mut bytes = Vec::new();
        file.take(BACKUP_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > BACKUP_LIMIT {
            return Err("Backup must be under 20 MB.".into());
        }
        let value = serde_json::from_slice(&bytes)
            .map_err(|_| "The Orbit backup contains invalid JSON.")?;
        Ok(Self {
            root: None,
            data: normalize(&value)?,
        })
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        bounded_json(&self.data, BACKUP_LIMIT, "Backup must be under 20 MB.")
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        let parent = path
            .parent()
            .ok_or("Choose a folder for the Orbit backup.")?;
        let parent = fs::canonicalize(parent).map_err(|error| error.to_string())?;
        crate::profile::protect_live_profiles(&parent)?;
        if self
            .root
            .as_ref()
            .is_some_and(|root| parent.starts_with(root))
        {
            return Err("Choose a location outside the active Orbit profile.".into());
        }
        atomic_write(
            &parent.join(path.file_name().ok_or("Choose a backup filename.")?),
            &self.bytes()?,
        )
    }

    pub fn summary(&self) -> Value {
        let hours: f64 = self.data["playtime"]["totals"]
            .as_object()
            .unwrap()
            .values()
            .filter_map(|total| total["seconds"].as_f64())
            .sum::<f64>()
            / 3600.0;
        json!({
            "savedAt":self.data["savedAt"],
            "games":self.data["imports"].as_array().unwrap().len(),
            "preferences":self.data["preferences"].as_object().unwrap().len(),
            "collections":self.data["collections"].as_array().unwrap().len(),
            "hours":hours
        })
    }

    pub fn restore(&self, profile: &mut Profile, input: &Value) -> Result<Value, String> {
        let journal = profile.root.join(JOURNAL);
        if fs::symlink_metadata(&journal).is_ok() {
            return Err(
                "A previous restore needs recovery. Restart Orbit before trying again.".into(),
            );
        }

        let mut library = profile.library.clone();
        for &key in LIBRARY_KEYS {
            library[key] = self.data[key].clone();
        }
        for entry in library["imports"].as_array_mut().unwrap() {
            let installed = entry["executable"]
                .as_str()
                .is_some_and(|file| Path::new(file).is_file());
            entry["installed"] = json!(installed);
        }
        library["wishlistPrices"] = json!({});
        let mut ui = profile.ui_values();
        let values = ui.as_object_mut().unwrap();
        for &key in PORTABLE_UI_KEYS {
            values.remove(key);
        }
        values.extend(self.data["ui"].as_object().unwrap().clone());
        let ui = json!({"schemaVersion":1,"values":ui});
        let playtime = self.data["playtime"].clone();
        validate_ui(&ui)?;

        let next = [&library, &ui, &playtime];
        for ((filename, limit), value) in FILES.into_iter().zip(next) {
            bounded_json(
                value,
                limit,
                &format!("{filename} exceeds its profile storage limit."),
            )?;
        }
        let current = Self::capture(profile, input)?;
        let recovery = unique_name("before-restore", "json");
        atomic_write(&profile.root.join(recovery), &current.bytes()?)?;

        let mut originals = Vec::new();
        for (name, limit) in FILES {
            originals.push(read_json(&profile.root, name, limit, Value::Null)?);
        }
        let journal_bytes = bounded_json(
            &json!(originals),
            JOURNAL_LIMIT,
            "Restore recovery data exceeds its limit.",
        )?;
        atomic_write(&journal, &journal_bytes)?;
        let commit = (|| {
            for ((name, _), value) in FILES.into_iter().zip(next) {
                let bytes = serde_json::to_vec(value).map_err(|error| error.to_string())?;
                atomic_write(&profile.root.join(name), &bytes)?;
            }
            fs::remove_file(&journal).map_err(|error| error.to_string())
        })();
        if let Err(error) = commit {
            return match recover(&profile.root) {
                Ok(()) => Err(format!(
                    "Could not restore the backup. Previous Orbit data was recovered. {error}"
                )),
                Err(recovery) => Err(format!(
                    "Could not restore the backup. Restart Orbit to retry recovery. {recovery}"
                )),
            };
        }
        profile.library = library;
        profile.ui = ui;
        profile.playtime = playtime;
        Ok(self.data["ui"].clone())
    }
}

fn unique_name(stem: &str, extension: &str) -> String {
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    format!(
        "{stem}-{}-{}-{serial}.{extension}",
        now_millis() as u64,
        std::process::id()
    )
}

fn bounded_json(value: &Value, limit: u64, message: &str) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec(value).map_err(|error| error.to_string())?;
    if bytes.len() as u64 > limit {
        Err(message.into())
    } else {
        Ok(bytes)
    }
}

fn atomic_write(destination: &Path, bytes: &[u8]) -> Result<(), String> {
    match fs::symlink_metadata(destination) {
        Ok(meta) => {
            regular(destination)?;
            if !meta.is_file() {
                return Err("Choose a regular Orbit data file.".into());
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    let temporary = destination.with_file_name(unique_name(".orbit-backup", "tmp"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| error.to_string())?;
    let written = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = written.and_then(|_| fs::rename(&temporary, destination));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|error| error.to_string())
}

pub(crate) fn recover(root: &Path) -> Result<(), String> {
    let path = root.join(JOURNAL);
    match fs::symlink_metadata(&path) {
        Ok(_) => regular(&path)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    }
    let value = read_json(root, JOURNAL, JOURNAL_LIMIT, Value::Null)?;
    let originals = value
        .as_array()
        .filter(|values| values.len() == FILES.len())
        .ok_or("Incomplete Orbit backup recovery data.")?;
    for ((name, _), value) in FILES.into_iter().zip(originals) {
        let destination = root.join(name);
        if value.is_null() {
            match fs::symlink_metadata(&destination) {
                Ok(_) => {
                    regular(&destination)?;
                    fs::remove_file(destination).map_err(|error| error.to_string())?;
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
        } else {
            let bytes = serde_json::to_vec(value).map_err(|error| error.to_string())?;
            atomic_write(&destination, &bytes)?;
        }
    }
    fs::remove_file(path).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(unique_name("orbit-profile-backup-test", "dir"));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn regular_orbit_backup_restores_through_the_profile_loader() {
        let fixture = Fixture::new();
        let mut profile = Profile::open(&fixture.0).unwrap();
        profile.save_ui("orbit-motion", Some("before")).unwrap();
        profile.save_ui("orbit-local-only", Some("keep")).unwrap();
        let mut library = profile.library.clone();
        library["remembered"] = json!([{"kept":"only on this machine"}]);
        profile.save_library(library).unwrap();

        let file = fixture.0.join("regular-orbit-backup.json");
        fs::write(
            &file,
            serde_json::to_vec(&json!({
                "format":"orbit-backup","version":1,"savedAt":1,
                "settings":{"offlineMode":true},
                "preferences":{"my-game":{"favorite":true,"notes":"My note"}},
                "imports":[{"id":"my-game","title":"Test game","source":"Other",
                            "launch":"https://example.test/game"}],
                "collections":["Favorites"],
                "playtime":{"totals":{"my-game":{"seconds":5400,"since":1}}},
                "ui":{"orbit-themes-v1":"{\"active\":\"orbit\",\"custom\":[]}"}
            }))
            .unwrap(),
        )
        .unwrap();
        let backup = ProfileBackup::read(&file).unwrap();
        assert_eq!(backup.summary()["hours"], 1.5);
        assert_eq!(backup.summary()["games"], 1);
        backup.restore(&mut profile, &json!({})).unwrap();

        let reopened = Profile::open(&fixture.0).unwrap();
        assert_eq!(
            reopened.library["preferences"]["my-game"]["notes"],
            "My note"
        );
        assert_eq!(
            reopened.library["remembered"][0]["kept"],
            "only on this machine"
        );
        assert_eq!(reopened.playtime["totals"]["my-game"]["seconds"], 5400);
        assert_eq!(reopened.ui_values()["orbit-local-only"], "keep");
        assert!(reopened.ui_values()["orbit-motion"].is_null());
        assert!(reopened.ui_values()["orbit-themes-v1"].is_string());
        assert!(!fixture.0.join(JOURNAL).exists());

        let recovery = fs::read_dir(&fixture.0)
            .unwrap()
            .flatten()
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("before-restore-")
            })
            .unwrap();
        let recovery = ProfileBackup::read(&recovery.path()).unwrap();
        assert_eq!(recovery.data["ui"]["orbit-motion"], "before");
        assert!(recovery.data["remembered"].is_null());
    }

    #[test]
    fn opening_a_profile_rolls_back_an_interrupted_restore() {
        let fixture = Fixture::new();
        let mut profile = Profile::open(&fixture.0).unwrap();
        profile.save_ui("orbit-motion", Some("before")).unwrap();
        let old_ui = profile.ui.clone();
        let journal = json!([null, old_ui, null]);
        atomic_write(
            &fixture.0.join(JOURNAL),
            &serde_json::to_vec(&journal).unwrap(),
        )
        .unwrap();
        profile
            .save_ui("orbit-motion", Some("interrupted"))
            .unwrap();
        fs::write(fixture.0.join("playtime.json"), "{}").unwrap();

        let reopened = Profile::open(&fixture.0).unwrap();
        assert_eq!(reopened.ui, old_ui);
        assert!(!fixture.0.join("playtime.json").exists());
        assert!(!fixture.0.join(JOURNAL).exists());
    }
}

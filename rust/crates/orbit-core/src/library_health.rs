//! Local checks and reversible hiding for missing or duplicate library entries.
use crate::{history::now_millis, launch::selected_profile, profile::Profile};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::ErrorKind,
    path::Path,
};

#[derive(Clone, Copy, Eq, PartialEq)]
enum Presence {
    Present,
    Missing,
    Unchecked,
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum TargetKind {
    File,
    Folder,
}

fn text<'a>(row: &'a Value, key: &str) -> Option<&'a str> {
    row[key].as_str().filter(|value| !value.is_empty())
}

fn local_path(value: &str) -> bool {
    let path = Path::new(value);
    if value.chars().any(char::is_control) || !path.is_absolute() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        return matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)));
    }
    #[cfg(not(windows))]
    true
}

fn probe(path: &str, target: TargetKind) -> Presence {
    if !local_path(path) {
        return Presence::Unchecked;
    }
    match fs::metadata(path) {
        Ok(meta)
            if match target {
                TargetKind::File => meta.is_file(),
                TargetKind::Folder => meta.is_dir(),
            } =>
        {
            Presence::Present
        }
        Ok(_) => Presence::Missing,
        Err(error) if error.kind() == ErrorKind::NotFound => Presence::Missing,
        // A disconnected removable drive is a missing location, not a permission error.
        #[cfg(windows)]
        Err(error) if matches!(error.raw_os_error(), Some(15 | 21)) => Presence::Missing,
        Err(_) => Presence::Unchecked,
    }
}

fn windows_key(value: &str) -> String {
    value.replace('/', "\\").to_ascii_lowercase()
}

fn target(version: &Value) -> Option<(&str, TargetKind)> {
    text(version, "executable")
        .or_else(|| text(version, "shortcut"))
        .map(|file| (file, TargetKind::File))
        .or_else(|| text(version, "location").map(|folder| (folder, TargetKind::Folder)))
}

fn versions(game: &Value) -> &[Value] {
    game["versions"].as_array().map_or(&[], Vec::as_slice)
}

fn known_copy(version: &Value) -> bool {
    version["installed"] == true || version["origin"] == "manual"
}

fn can_launch(version: &Value) -> bool {
    text(version, "launch").is_some()
        || text(version, "windowsAppId").is_some()
        || direct_launch(version)
}

fn direct_launch(version: &Value) -> bool {
    !version["directLaunch"].is_null()
        && version["directLaunch"] != false
        && version["directLaunch"] != ""
}

fn candidate(game: &Value, saved: &Value) -> bool {
    game["hidden"] != true
        && text(game, "id").is_some()
        && text(game, "robloxPlaceId").is_none()
        && (game["installed"] == true
            || versions(game).iter().any(known_copy)
            || text(saved, "executable").is_some())
}

fn issue(game: &Value, reason: &str, detail: &str, action: &str) -> Value {
    json!({"id":game["id"],"title":game["title"],"reason":reason,
        "detail":detail,"action":action,"label": if action == "profile" {"Launch settings"} else {"Locate executable"}})
}

struct Inspection {
    checked: usize,
    cleanup: Vec<Value>,
    health: Vec<Value>,
}

fn inspect(
    games: &[Value],
    preferences: &Value,
    mut probe_path: impl FnMut(&str, TargetKind) -> Presence,
) -> Inspection {
    let mut result = Inspection {
        checked: 0,
        cleanup: Vec::new(),
        health: Vec::new(),
    };
    let mut cache = HashMap::new();
    let mut presence = |path: &str, kind: TargetKind| {
        *cache
            .entry((windows_key(path), kind))
            .or_insert_with(|| probe_path(path, kind))
    };
    for game in games {
        let Some(id) = text(game, "id") else { continue };
        let preferences = &preferences[id];
        let selected = selected_profile(preferences);
        let saved = selected
            .as_ref()
            .copied()
            .unwrap_or(&preferences["profile"]);
        if !candidate(game, saved) {
            continue;
        }
        result.checked += 1;
        let copies = versions(game);
        let checks: Vec<_> = copies
            .iter()
            .map(|copy| target(copy).map(|(path, kind)| (path, presence(path, kind))))
            .collect();
        let preferred =
            text(saved, "executable").map(|path| (path, presence(path, TargetKind::File)));
        let has_viable_copy = preferred.is_some_and(|(_, state)| state != Presence::Missing)
            || copies.iter().zip(&checks).any(|(copy, check)| {
                known_copy(copy)
                    && match check {
                        Some((_, state)) => *state != Presence::Missing,
                        None => can_launch(copy),
                    }
            });
        let mut seen = HashSet::new();
        for (copy, check) in copies.iter().zip(checks) {
            if let Some((path, state)) = check.filter(|_| known_copy(copy)) {
                if state == Presence::Missing {
                    let (action, label) = if has_viable_copy {
                        ("review", "Review copies")
                    } else {
                        ("hide", "Hide entry")
                    };
                    let row = json!({"id":id,"versionId":copy["id"],"title":game["title"],
                        "reason":"Missing file or disconnected drive","path":path,"action":action,"label":label});
                    result.cleanup.push(row.clone());
                    let mut row = row;
                    if !has_viable_copy {
                        row["action"] = json!("locate");
                        row["label"] = json!("Locate executable");
                    }
                    result.health.push(row);
                } else if state == Presence::Unchecked {
                    let mut row = issue(
                        game,
                        "Could not check a launch location",
                        "Check drive access, then try again.",
                        "review",
                    );
                    row["path"] = json!(path);
                    row["label"] = json!("Review copies");
                    result.health.push(row);
                }
            }
            let file = text(copy, "executable").or_else(|| text(copy, "shortcut"));
            let key = file
                .map(windows_key)
                .or_else(|| text(copy, "launch").map(str::to_owned));
            if key.is_some_and(|key| !seen.insert(key)) {
                let row = json!({"id":id,"versionId":copy["id"],"title":game["title"],
                    "reason":"Duplicate launch target","path":file.or_else(|| text(copy,"launch")),
                    "action":"review","label":"Review copies"});
                result.cleanup.push(row.clone());
                result.health.push(row);
            }
        }

        if selected.is_err() {
            result.health.push(issue(
                game,
                "Saved launch option is unavailable",
                "Choose Default or select another launch option.",
                "profile",
            ));
        }
        if let Some((path, state)) = preferred.filter(|(_, state)| *state != Presence::Present) {
            if !result
                .health
                .iter()
                .rev()
                .take_while(|row| row["id"] == id)
                .any(|row| {
                    text(row, "path")
                        .is_some_and(|previous| windows_key(previous) == windows_key(path))
                })
            {
                let reason = if state == Presence::Missing {
                    "Preferred executable is missing"
                } else {
                    "Could not check the preferred executable"
                };
                let mut row = issue(
                    game,
                    reason,
                    "Choose an executable or check drive access.",
                    "profile",
                );
                row["path"] = json!(path);
                result.health.push(row);
            }
        }
        let Some(copy) = copies.first() else { continue };
        let args = saved["args"]
            .as_array()
            .is_some_and(|args| !args.is_empty());
        let steam_args = copy["source"] == "Steam"
            && copy["installed"] == true
            && text(copy, "launch")
                .and_then(|url| url.strip_prefix("steam://rungameid/"))
                .is_some_and(|app| {
                    !app.is_empty() && app.bytes().all(|byte| byte.is_ascii_digit())
                });
        if args
            && preferred.is_none()
            && text(copy, "executable").is_none()
            && !direct_launch(copy)
            && !steam_args
        {
            result.health.push(issue(
                game,
                "Arguments require a direct launch",
                "Choose a preferred executable or clear the custom arguments.",
                "profile",
            ));
        }
        if preferred.is_none()
            && !can_launch(copy)
            && text(copy, "executable").is_none()
            && text(copy, "shortcut").is_none()
        {
            result.health.push(issue(
                game,
                "No launch target configured",
                "Choose the game executable to repair this entry.",
                "locate",
            ));
        }
    }
    result.health.sort_by(|a, b| {
        text(a, "title")
            .cmp(&text(b, "title"))
            .then_with(|| text(a, "reason").cmp(&text(b, "reason")))
    });
    result
}

pub fn health(games: &[Value], preferences: &Value) -> Value {
    let report = inspect(games, preferences, probe);
    let affected = report
        .health
        .iter()
        .filter_map(|row| text(row, "id"))
        .collect::<HashSet<_>>()
        .len();
    json!({"checkedAt":now_millis(),"checked":report.checked,
        "healthy":report.checked.saturating_sub(affected),"affected":affected,"issues":report.health,
        "note":"Checks local launch files and duplicate targets. Store sign-in and game-specific errors still need the original client."})
}

pub fn cleanup_preview(games: &[Value], preferences: &Value) -> Value {
    json!(inspect(games, preferences, probe).cleanup)
}

pub fn apply_cleanup(
    profile: &mut Profile,
    games: &[Value],
    preview: &Value,
    ids: &Value,
) -> Result<(), String> {
    let selection = ids
        .as_array()
        .filter(|ids| !ids.is_empty() && ids.len() <= games.len())
        .ok_or("Choose entries to hide.")?;
    let hideable = |rows: &Value| -> HashSet<String> {
        rows.as_array()
            .into_iter()
            .flatten()
            .filter(|row| row["action"] == "hide")
            .filter_map(|row| text(row, "id").map(str::to_owned))
            .collect()
    };
    let staged = hideable(preview);
    let mut chosen = HashSet::new();
    if selection.iter().any(|id| {
        id.as_str()
            .is_none_or(|id| !staged.contains(id) || !chosen.insert(id))
    }) {
        return Err("Run a cleanup preview before choosing entries to hide.".into());
    }
    let current = hideable(&cleanup_preview(games, &profile.library["preferences"]));
    if chosen.iter().any(|id| !current.contains(*id)) {
        return Err("Some entries changed. Review library cleanup again.".into());
    }

    let mut preferences = profile.library["preferences"].clone();
    let preferences_map = preferences
        .as_object_mut()
        .ok_or("Saved preferences are unavailable.")?;
    for id in chosen {
        preferences_map
            .entry(id)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or("A saved game preference is invalid.")?
            .insert("hidden".into(), Value::Bool(true));
    }
    profile.save_preferences_direct(preferences)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_working_or_unchecked_copy_keeps_the_group_out_of_hide_candidates() {
        let games = [
            json!({"id":"one","title":"One","installed":true,"versions":[
                {"id":"a","installed":true,"executable":"C:\\Gone.exe"},
                {"id":"b","installed":true,"executable":"c:/gone.exe"},
                {"id":"c","installed":true,"executable":"C:\\Works.exe"}]}),
            json!({"id":"two","title":"Two","installed":true,"versions":[
                {"id":"d","installed":true,"executable":"C:\\Denied.exe"},
                {"id":"e","installed":true,"executable":"C:\\Other.exe"}]}),
            json!({"id":"three","title":"Three","installed":true,"hidden":true,"versions":[
                {"id":"f","installed":true,"executable":"C:\\Hidden.exe"}]}),
        ];
        let mut calls = 0;
        let result = inspect(&games, &json!({}), |path, _| {
            calls += 1;
            match path {
                "C:\\Works.exe" => Presence::Present,
                "C:\\Denied.exe" => Presence::Unchecked,
                _ => Presence::Missing,
            }
        });
        assert_eq!(calls, 4);
        assert_eq!(result.checked, 2);
        assert_eq!(result.cleanup.len(), 4);
        assert!(result.cleanup.iter().all(|row| row["action"] == "review"));
        assert!(
            result
                .health
                .iter()
                .any(|row| row["reason"] == "Duplicate launch target")
        );
    }

    #[test]
    fn hiding_is_rechecked_and_keeps_library_records_and_other_preferences() {
        let folder =
            std::env::temp_dir().join(format!("orbit-health-test-{}", now_millis() as u64));
        let mut profile = Profile::open(&folder).unwrap();
        let executable = folder.join("fixture.exe");
        let games = [
            json!({"id":"selected","title":"Game","installed":true,"versions":[
                {"id":"manual","origin":"manual","executable":executable}
            ]}),
        ];
        let mut library = profile.library.clone();
        library["imports"] = json!([{"id":"manual","title":"Game"}]);
        library["preferences"]["selected"] = json!({"notes":"preserve","favorite":true});
        profile.save_library(library).unwrap();
        let preview = cleanup_preview(&games, &profile.library["preferences"]);
        assert_eq!(preview[0]["action"], "hide");
        assert!(apply_cleanup(&mut profile, &games, &preview, &json!(["different"])).is_err());

        fs::write(&executable, []).unwrap();
        assert!(apply_cleanup(&mut profile, &games, &preview, &json!(["selected"])).is_err());
        assert!(profile.library["preferences"]["selected"]["hidden"].is_null());
        assert!(executable.is_file());

        fs::remove_file(&executable).unwrap();
        apply_cleanup(&mut profile, &games, &preview, &json!(["selected"])).unwrap();
        let reopened = Profile::open(&folder).unwrap();
        assert_eq!(
            reopened.library["preferences"]["selected"],
            json!({"notes":"preserve","favorite":true,"hidden":true})
        );
        assert_eq!(reopened.library["imports"][0]["id"], "manual");
        fs::remove_dir_all(folder).unwrap();
    }
}

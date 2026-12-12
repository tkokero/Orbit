//! Read-only view of known installation folders and their reported sizes.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, path::Path};

fn drive(location: &str) -> Option<String> {
    let bytes = location.as_bytes();
    (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\')
        .then(|| location[..2].to_ascii_uppercase())
}

fn normalized_location(location: &str) -> Option<String> {
    if location.encode_utf16().count() > 4096 || location.chars().any(char::is_control) {
        return None;
    }
    let mut path = location.replace('/', "\\");
    // A Windows scan can return verbatim disk paths. Drop the extended prefix
    // only for drive-letter and UNC forms that have an ordinary Windows path.
    if path.starts_with(r"\\?\UNC\") {
        path.replace_range(..8, r"\\");
    } else if let Some(tail) = path.strip_prefix(r"\\?\") {
        drive(tail)?;
        path.drain(..4);
    } else if path.starts_with(r"\\.\") {
        return None;
    }

    let trailing = path.ends_with('\\');
    let (mut root, rest) = if drive(&path).is_some() {
        (path[..3].to_owned(), &path[3..])
    } else if let Some(network) = path
        .strip_prefix(r"\\")
        .filter(|rest| !rest.starts_with('\\'))
    {
        let server_end = network.find('\\')?;
        let server = &network[..server_end];
        let share_and_rest = network[server_end..].trim_start_matches('\\');
        let (share, tail) = share_and_rest
            .split_once('\\')
            .unwrap_or((share_and_rest, ""));
        if [server, share]
            .into_iter()
            .any(|part| part.is_empty() || matches!(part, "." | "..") || part.contains(['?', ':']))
        {
            return None;
        }
        (format!(r"\\{server}\{share}\"), tail)
    } else if path.starts_with('\\') {
        ("\\".into(), path.trim_start_matches('\\'))
    } else {
        return None;
    };
    let mut parts = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ if part.contains([':', '*', '?', '<', '>', '|', '"']) => return None,
            _ => parts.push(part),
        }
    }
    root.push_str(&parts.join("\\"));
    if trailing && !root.ends_with('\\') {
        root.push('\\');
    }
    Some(root)
}

fn folder_of(executable: &str) -> Option<&str> {
    let split = executable.rfind(['/', '\\'])?;
    if split == 2 && executable.as_bytes().get(1) == Some(&b':') {
        return executable.get(..=split);
    }
    executable.get(..split)
}

fn reported_bytes(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        .filter(|size| size.is_finite() && *size > 0.0)
}

fn management(sources: &[&str]) -> Value {
    if sources.contains(&"Steam") {
        json!({"url":"steam://open/main","label":"Manage in Steam",
            "note":"Use Steam Settings → Storage to move or uninstall the game."})
    } else if sources.contains(&"Epic Games") {
        json!({"url":"com.epicgames.launcher://library","label":"Manage in Epic Games",
            "note":"Open the game’s menu in Epic Games to manage its installation."})
    } else {
        json!({"url":"ms-settings:appsfeatures","label":"Installed apps",
            "note":"Manage registered installations in Windows or the game’s original client."})
    }
}

struct Installation<'a> {
    location: String,
    game_ids: Vec<&'a str>,
    titles: Vec<&'a str>,
    kind: &'a str,
    sources: Vec<&'a str>,
    reported: Option<f64>,
}

/// Pass a known drive-capacity snapshot, or None when capacity is unavailable.
/// Availability is checked once per deduplicated drive-letter folder. UNC and
/// ambiguous drive-rooted entries remain listed, without initiating network I/O.
pub fn snapshot(
    games: &[Value],
    preferences: &Value,
    drives: Option<&[Value]>,
    checked_at: f64,
    mut available: impl FnMut(&Path) -> bool,
) -> Value {
    let mut rows: Vec<Installation<'_>> = Vec::new();
    let mut keys = HashMap::<String, usize>::new();
    for game in games {
        let roblox = &game["robloxPlaceId"];
        if game["hidden"] == true
            || roblox.as_str().is_some_and(|id| !id.is_empty())
            || roblox.as_u64().is_some_and(|id| id != 0)
        {
            continue;
        }
        let (Some(id), Some(title)) = (game["id"].as_str(), game["title"].as_str()) else {
            continue;
        };
        let versions = game["versions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|version| {
                if version["installed"] != true {
                    return None;
                }
                Some((
                    version["location"].as_str()?,
                    version["source"].as_str()?,
                    reported_bytes(&version["sizeBytes"]),
                ))
            });
        let custom = preferences[id]["profile"]["executable"]
            .as_str()
            .and_then(folder_of)
            .map(|folder| (folder, "Custom executable", None));
        for (location, source, reported) in versions.chain(custom) {
            let Some(location) = normalized_location(location) else {
                continue;
            };
            let key = location.to_lowercase();
            if let Some(index) = keys.get(&key) {
                let row = &mut rows[*index];
                if !row.game_ids.contains(&id) {
                    row.game_ids.push(id);
                    row.titles.push(title);
                }
                if !row.sources.contains(&source) {
                    row.sources.push(source);
                }
                if let Some(size) = reported {
                    row.reported = Some(row.reported.unwrap_or(0.0).max(size));
                }
            } else {
                keys.insert(key, rows.len());
                rows.push(Installation {
                    location,
                    game_ids: vec![id],
                    titles: vec![title],
                    kind: game["kind"].as_str().unwrap_or("game"),
                    sources: vec![source],
                    reported,
                });
            }
        }
    }
    let installations: Vec<_> = rows.into_iter().map(|row| {
        let full_key = format!("{:x}", Sha256::digest(row.location.to_lowercase().as_bytes()));
        let drive = drive(&row.location);
        let folder_available = drive.is_some() && available(Path::new(&row.location));
        json!({
            "id":&full_key[..24], "gameIds":row.game_ids, "titles":row.titles, "kind":row.kind,
            "location":row.location, "drive":drive.as_deref().unwrap_or("Other"),
            "sources":row.sources, "reportedBytes":row.reported, "available":folder_available,
            "bytes":row.reported, "sizeSource":if row.reported.is_some() { "reported" } else { "unknown" },
            "measurement":null, "management":management(&row.sources)
        })
    }).collect();
    json!({"drives":drives.unwrap_or_default(),"driveInfoUnavailable":drives.is_none(),
        "installations":installations,"checkedAt":checked_at})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_windows_folders_keep_titles_sources_and_maximum_reported_size() {
        let games = [
            json!({"id":"portal","title":"Portal","kind":"game","versions":[
                {"installed":true,"location":"C:/Games/Temp/../Portal","source":"Epic Games","sizeBytes":25},
                {"installed":true,"location":r"c:\games\portal","source":"Steam","sizeBytes":80}
            ]}),
            json!({"id":"tool","title":"Portal Tool","kind":"tool","versions":[
                {"installed":true,"location":r"C:\Games\PORTAL","source":"Steam","sizeBytes":"50"}
            ]}),
            json!({"id":"private","title":"Private","hidden":true,"versions":[
                {"installed":true,"location":r"C:\Private","source":"Steam"}
            ]}),
        ];
        let preferences =
            json!({"portal":{"profile":{"executable":r"C:\Games\Portal\portal.exe"}}});
        let drives = [json!({"id":"C:","name":"Games","total":2_000,"free":1_000})];
        let mut checked = Vec::new();
        let result = snapshot(&games, &preferences, Some(&drives), 42.0, |p| {
            checked.push(p.to_owned());
            true
        });
        assert_eq!(checked, [Path::new(r"C:\Games\Portal").to_owned()]);
        assert_eq!(result["drives"], json!(drives));
        assert_eq!(result["driveInfoUnavailable"], false);
        assert_eq!(result["checkedAt"].as_f64(), Some(42.0));
        assert_eq!(result["installations"].as_array().unwrap().len(), 1);
        let row = &result["installations"][0];
        assert_eq!(row["gameIds"], json!(["portal", "tool"]));
        assert_eq!(row["titles"], json!(["Portal", "Portal Tool"]));
        assert_eq!(
            row["sources"],
            json!(["Epic Games", "Steam", "Custom executable"])
        );
        assert_eq!(row["id"], "1ef0b57eaf991d1a647d66e0");
        assert_eq!(row["drive"], "C:");
        assert_eq!(row["bytes"].as_f64(), Some(80.0));
        assert_eq!(row["sizeSource"], "reported");
        assert_eq!(row["management"]["label"], "Manage in Steam");
        assert_eq!(row["available"], true);
    }

    #[test]
    fn unknown_and_external_rows_stay_visible_without_measuring_or_opening_them() {
        let games = [
            json!({"id":"local","title":"Local","kind":"tool","versions":[
                {"installed":false,"location":r"C:\Uninstalled","source":"Steam","sizeBytes":20},
                {"installed":true,"location":r"\\Server\Share\Game","source":"Other","sizeBytes":0},
                {"installed":true,"location":"relative/invalid","source":"Other","sizeBytes":20}
            ]}),
            json!({"id":"experience","title":"Experience","robloxPlaceId":"321","versions":[
                {"installed":true,"location":r"D:\Roblox","source":"Roblox"}
            ]}),
        ];
        let prefs = json!({"local":{"profile":{"executable":r"E:\Tools\Run.exe"}}});
        let mut checked = Vec::new();
        let result = snapshot(&games, &prefs, None, 0.0, |p| {
            checked.push(p.to_owned());
            false
        });
        assert_eq!(checked, [Path::new(r"E:\Tools").to_owned()]);
        assert_eq!(result["driveInfoUnavailable"], true);
        assert_eq!(result["drives"], json!([]));
        let rows = result["installations"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["location"], r"\\Server\Share\Game");
        assert_eq!(rows[0]["drive"], "Other");
        assert_eq!(rows[0]["available"], false);
        assert_eq!(rows[0]["bytes"], Value::Null);
        assert_eq!(rows[0]["measurement"], Value::Null);
        assert_eq!(rows[1]["sizeSource"], "unknown");
        assert_eq!(rows[1]["management"]["url"], "ms-settings:appsfeatures");
    }

    #[test]
    fn normalizes_verbatim_disk_paths_but_ignores_device_names() {
        assert_eq!(
            normalized_location(r"\\?\C:\Games\Foobar\"),
            Some(r"C:\Games\Foobar\".into())
        );
        assert_eq!(
            normalized_location(r"\\?\UNC\Server\Share\Game"),
            Some(r"\\Server\Share\Game".into())
        );
        assert_eq!(normalized_location("c:relative"), None);
        assert_eq!(normalized_location(r"\\.\PIPE\Example"), None);
        assert_eq!(normalized_location(r"\\?\GLOBALROOT\Device\Example"), None);
    }
}

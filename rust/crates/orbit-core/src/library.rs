//! Cached-library port. No discovery, executable launch or account access occurs here.
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    sync::LazyLock,
};
use unicode_normalization::UnicodeNormalization;
static WORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]+").unwrap());
static TOOLS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(r2modman|CurseForge|Prism Launcher|Modrinth App|SteamVR|Blender|DisplayFusion|Wallpaper Engine|Soundpad(?: Demo)?|Driver4VR|OVR (?:Toolkit|Advanced Settings)|OyasumiVR|Standable(?::.*)?|Space Calibrator|OpenVR.*|fpsVR|XSOverlay|TurnSignal|Desktop\+|LIV)$").unwrap()
});
const STORES: &[&str] = &[
    "Steam",
    "Epic Games",
    "GOG",
    "Ubisoft Connect",
    "EA",
    "Battle.net",
    "Xbox",
    "GRYPHLINK",
    "Riot Games",
    "HoYoPlay",
    "Roblox",
    "Minecraft",
    "Standalone",
    "Other",
];
fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn yes(v: &Value, k: &str) -> bool {
    v[k].as_bool().unwrap_or(false)
}
fn num(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(0.0)
}
fn truth(v: &Value) -> bool {
    !v.is_null() && v != false && v != "" && v != 0
}
fn hash(s: &str, n: usize) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))[..n].into()
}
pub fn normalize_title(s: &str) -> String {
    let clean: String = s.chars().filter(|c| !['™', '®', '©'].contains(c)).collect();
    let lower = clean
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .replace('&', " and ");
    WORDS.replace_all(&lower, " ").trim().to_string()
}
fn allowed(v: &Value) -> bool {
    let origin = text(v, "origin");
    if origin == "local-history" && !yes(v, "ownershipVerified") {
        return false;
    }
    let title = text(v, "title").to_lowercase();
    let minecraft = text(v, "source") == "Minecraft"
        || [
            "minecraft",
            "minecraft launcher",
            "minecraft: java edition",
            "minecraft java edition",
            "minecraft for windows",
        ]
        .contains(&title.as_str());
    if minecraft && !["manual", "import"].contains(&origin) && !yes(v, "ownershipVerified") {
        return false;
    }
    !(origin == "local-catalog" && !yes(v, "installed") && !yes(v, "ownershipVerified"))
}
fn evidence(v: &Value) -> Value {
    let (state, label) = if text(v, "origin") == "steam-account" || yes(v, "ownershipVerified") {
        ("account", "Account library")
    } else if ["manual", "import", "roblox-experience"].contains(&text(v, "origin")) {
        ("added", "Added by you")
    } else if text(v, "origin") == "offline-entitlement" {
        ("cached", "Cached account entitlement")
    } else if yes(v, "installed")
        && (truth(&v["executable"])
            || truth(&v["launch"])
            || truth(&v["windowsAppId"])
            || !yes(v, "launcherAvailable"))
    {
        ("installed", "Installed copy")
    } else if text(v, "origin") == "local-history" {
        ("history", "Previously played · ownership unverified")
    } else {
        ("unverified", "Ownership unverified")
    };
    json!({"state":state,"label":label})
}
fn route(v: &Value) -> Value {
    let (mode, label) = if truth(&v["windowsAppId"])
        || truth(&v["directLaunch"])
        || yes(v, "installed") && (truth(&v["launch"]) || truth(&v["executable"]))
    {
        ("game", "Game-specific launch")
    } else if truth(&v["shortcut"]) && yes(v, "launcherAvailable") {
        if yes(v, "shortcutGameTarget") {
            ("game", "Original game shortcut")
        } else {
            ("client", "Launcher shortcut · may need game selection")
        }
    } else if yes(v, "installed") {
        ("missing", "Choose an executable once")
    } else {
        ("install", "Install through the original store")
    };
    json!({"mode":mode,"label":label})
}
fn rank(v: &Value) -> i32 {
    match text(&route(v), "mode") {
        "game" => {
            if yes(v, "installed") {
                4
            } else {
                3
            }
        }
        "client" => 2,
        _ => {
            if yes(v, "installed") {
                1
            } else {
                0
            }
        }
    }
}
fn classify(v: &Value) -> &str {
    if ["game", "tool"].contains(&text(v, "kind")) {
        return text(v, "kind");
    }
    if ["application", "tool", "software"].contains(&text(v, "appType").to_lowercase().as_str())
        || TOOLS.is_match(text(v, "title").trim())
    {
        "tool"
    } else {
        "game"
    }
}
fn path_key(s: &str) -> String {
    let clean = s.replace('/', "\\").to_lowercase();
    let trailing = clean.ends_with('\\');
    let mut rest = clean.as_str();
    let mut prefix = String::new();
    let mut rooted = false;
    if clean.starts_with("\\\\") && !clean[2..].starts_with('\\') {
        let roots: Vec<_> = clean.split('\\').filter(|p| !p.is_empty()).collect();
        if roots.len() >= 2 {
            prefix = format!("\\\\{}\\{}\\", roots[0], roots[1]);
            let share_start = 2 + roots[0].len();
            let start = share_start + clean[share_start..].find(roots[1]).unwrap() + roots[1].len();
            rest = &clean[start..];
            rooted = true;
        }
    } else if clean.as_bytes().get(1) == Some(&b':') {
        prefix = clean[..2].into();
        rest = &clean[2..];
        if rest.starts_with('\\') {
            prefix.push('\\');
            rooted = true;
        }
    } else if clean.starts_with('\\') {
        prefix.push('\\');
        rooted = true;
    }
    let mut parts = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else if !rooted {
                    parts.push(part);
                }
            }
            _ => parts.push(part),
        }
    }
    let mut result = prefix + &parts.join("\\");
    if result.is_empty() {
        result.push('.');
    }
    if trailing && !result.ends_with('\\') {
        result.push('\\');
    }
    result
}
fn merge_fields(a: &Value, b: &Value) -> Value {
    let mut out = a.clone();
    if let Some(map) = b.as_object() {
        for (k, v) in map {
            out[k] = v.clone();
        }
    }
    out
}
fn steam_app_key(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str().filter(|s| !s.is_empty()) {
        Some(s.to_owned())
    } else {
        v.as_u64().filter(|&n| n > 0).map(|n| n.to_string())
    }
}
fn is_steam_placeholder(title: &str, app_id: &str) -> bool {
    let trimmed = title.trim();
    trimmed.eq_ignore_ascii_case(&format!("appid_{app_id}"))
        || trimmed.eq_ignore_ascii_case(&format!("Steam app {app_id}"))
}
fn steam_title_priority(r: &Value, app_id: &str) -> (bool, bool, bool, bool) {
    let title = text(r, "title");
    let non_placeholder = !is_steam_placeholder(title, app_id);
    let not_dir_fallback = !truth(&r["legacyTitle"]);
    let authoritative = matches!(text(r, "origin"), "steam-account" | "local-history")
        || yes(r, "titleVerified");
    (non_placeholder, not_dir_fallback, authoritative, yes(r, "installed"))
}
// Steam console downloads unpack into a content depot without installing the game.
fn steam_content_depot(record: &Value) -> bool {
    if text(record, "source") != "Steam" {
        return false;
    }
    ["location", "executable"].into_iter().any(|field| {
        let path = path_key(text(record, field));
        let parts: Vec<_> = path.split('\\').collect();
        parts.windows(4).any(|parts| {
            let numbered = |value: &str, prefix: &str| {
                value.strip_prefix(prefix).is_some_and(|id| {
                    !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit())
                })
            };
            parts[0] == "steamapps"
                && parts[1] == "content"
                && numbered(parts[2], "app_")
                && numbered(parts[3], "depot_")
        })
    })
}
pub fn merge_library(records: &[Value], preferences: &Value) -> Result<Vec<Value>, String> {
    if records.len() > 30000
        || records.iter().any(|r| {
            !r.is_object()
                || !r["id"].is_string()
                || !r["title"].is_string()
                || !r["source"].is_string()
        })
    {
        return Err("Invalid cached library records.".into());
    }
    let removed: HashSet<&str> = preferences.as_object().into_iter().flat_map(|prefs| prefs.values())
        .filter(|pref| pref["removed"] == true)
        .flat_map(|pref| pref["removedRecords"].as_array().into_iter().flatten())
        .filter_map(Value::as_str).collect();
    let visible_records: Vec<_> = records.iter().filter(|record| {
        !steam_content_depot(record) && !removed.contains(format!("{}|{}", text(record, "source"), text(record, "id")).as_str())
    }).cloned().collect();
    let records = visible_records.as_slice();
    let supported: HashSet<_> = records
        .iter()
        .filter(|r| allowed(r))
        .map(|r| format!("{}|{}", text(r, "source"), text(r, "id")))
        .collect();
    let mut steam_titles = BTreeMap::new();
    let mut sorted = records.to_vec();
    sorted.sort_by_cached_key(|r| {
        let app_id = steam_app_key(&r["appId"]).unwrap_or_default();
        steam_title_priority(r, &app_id)
    });
    for r in &sorted {
        if allowed(r) && text(r, "source") == "Steam"
            && let Some(app_id) = steam_app_key(&r["appId"])
            && !text(r, "title").is_empty()
        {
            steam_titles.insert(app_id, r["title"].clone());
        }
    }
    let allowed_titles: HashSet<String> = records
        .iter()
        .filter(|r| allowed(r))
        .map(|r| normalize_title(text(r, "title")))
        .filter(|t| !t.is_empty())
        .collect();
    let mut groups: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for original in records {
        let local_catalog_match = text(original, "origin") == "local-catalog"
            && allowed_titles.contains(&normalize_title(text(original, "title")));
        if !allowed(original)
            && !local_catalog_match
            && !(text(original, "origin") == "local-history"
                && supported.contains(&format!(
                    "{}|{}",
                    text(original, "source"),
                    text(original, "id")
                )))
        {
            continue;
        }
        let mut record = original.clone();
        let reference = if truth(&record["equivalentSteamId"]) {
            steam_app_key(&record["equivalentSteamId"])
        } else if text(&record, "source") == "Steam" {
            steam_app_key(&record["appId"])
        } else {
            None
        };
        if let Some(ref_id) = reference.as_deref()
            && let Some(title) = steam_titles.get(ref_id)
        {
            if is_steam_placeholder(text(&record, "title"), ref_id)
                && record["legacyTitle"].is_null()
                && !is_steam_placeholder(title.as_str().unwrap_or(""), ref_id)
            {
                record["legacyTitle"] = record["title"].clone();
            }
            record["title"] = title.clone();
        }
        if text(&record, "title").is_empty() || text(&record, "id").is_empty() {
            continue;
        }
        let place = text(&record, "robloxPlaceId");
        let key = if text(&record, "source") == "Roblox"
            && !place.is_empty()
            && place.len() <= 20
            && place.bytes().all(|c| c.is_ascii_digit())
        {
            format!("roblox:experience:{place}")
        } else {
            normalize_title(text(&record, "title"))
        };
        if key.is_empty() {
            continue;
        }
        let versions = groups.entry(key).or_default();
        if let Some(existing) = versions.iter().find(|v| v["id"] == record["id"]) {
            if yes(existing, "installed")
                && yes(&record, "installed")
                && truth(&existing["location"])
                && truth(&record["location"])
                && path_key(text(existing, "location")) != path_key(text(&record, "location"))
            {
                record["recordId"] = record["id"].clone();
                record["id"] = json!(format!(
                    "{}@{}",
                    text(&record, "id"),
                    hash(&path_key(text(&record, "location")), 10)
                ));
            }
        }
        let same = versions.iter().position(|v| v["id"] == record["id"]);
        if let Some(i) = same {
            let prev = &versions[i];
            let winner = if yes(&record, "installed") && !yes(prev, "installed")
                || text(prev, "origin") == "local-history"
                    && text(&record, "origin") != "local-history"
            {
                &record
            } else {
                prev
            };
            let stats = if num(&record, "statsUpdatedAt") > num(prev, "statsUpdatedAt") {
                &record
            } else if num(&record, "statsUpdatedAt") < num(prev, "statsUpdatedAt") {
                prev
            } else if record["achievements"]["items"]
                .as_array()
                .map_or(0, Vec::len)
                > prev["achievements"]["items"].as_array().map_or(0, Vec::len)
            {
                &record
            } else {
                prev
            };
            let mut v = merge_fields(&merge_fields(&record, prev), winner);
            if text(winner, "source") == "Steam"
                && yes(winner, "installed")
                && v["installationProgress"].is_null()
                && let Some(app_id) = steam_app_key(&winner["appId"])
                && let Some(transfer) = [prev, &record].into_iter().find(|copy| {
                    text(copy, "source") == "Steam"
                        && text(copy, "origin") == "scan"
                        && !yes(copy, "installed")
                        && steam_app_key(&copy["appId"]).as_ref() == Some(&app_id)
                        && copy["installationProgress"]["phase"].as_str().is_some_and(|phase| !phase.is_empty())
                        && copy["installationProgress"]["confirmed"] == true
                })
            {
                v["installationProgress"] = transfer["installationProgress"].clone();
            }
            v["ownershipVerified"] = json!(
                yes(prev, "ownershipVerified")
                    || yes(&record, "ownershipVerified")
                    || text(prev, "origin") == "steam-account"
                    || text(&record, "origin") == "steam-account"
            );
            v["cover"] = [winner, prev, &record]
                .iter()
                .map(|r| &r["cover"])
                .find(|v| truth(v))
                .cloned()
                .unwrap_or(Value::Null);
            for k in ["playtime", "lastPlayed"] {
                v[k] = json!(num(prev, k).max(num(&record, k)));
            }
            v["playtimeKnown"] = json!(yes(prev, "playtimeKnown") || yes(&record, "playtimeKnown"));
            v["achievements"] = [stats, prev, &record]
                .iter()
                .map(|r| &r["achievements"])
                .find(|v| truth(v))
                .cloned()
                .unwrap_or(Value::Null);
            versions[i] = v;
        } else {
            record["ownershipVerified"] = json!(
                yes(&record, "ownershipVerified") || text(&record, "origin") == "steam-account"
            );
            versions.push(record);
        }
    }
    let mut games = Vec::new();
    for (key, mut versions) in groups {
        let current_id = hash(&key, 20);
        let id = versions
            .iter()
            .filter_map(|version| version["legacyTitle"].as_str())
            .map(|title| hash(&normalize_title(title), 20))
            .find(|legacy_id| {
                !preferences[&current_id].is_object()
                    && (versions.len() == 1 || preferences[legacy_id].is_object())
            })
            .unwrap_or(current_id);
        let pref = &preferences[&id];
        versions.sort_by(|a, b| {
            let score = |v: &Value| {
                let store = STORES
                    .iter()
                    .position(|s| *s == text(v, "source"))
                    .map_or(-1, |i| i as i32);
                (
                    v["id"] == pref["preferred"],
                    rank(v),
                    text(v, "source") == "Steam",
                    -store,
                )
            };
            score(b).cmp(&score(a))
        });
        let chosen = &versions[0];
        let stats = versions
            .iter()
            .find(|v| yes(v, "playtimeKnown") || truth(&v["achievements"]));
        let mut sources = Vec::new();
        for v in &versions {
            if !sources.contains(&v["source"]) {
                sources.push(v["source"].clone());
            }
        }
        let first = |k: &str| {
            versions
                .iter()
                .map(|v| &v[k])
                .find(|v| truth(v))
                .cloned()
                .unwrap_or(Value::Null)
        };
        let max = |k: &str| versions.iter().map(|v| num(v, k)).fold(0.0, f64::max);
        let installed_size = versions
            .iter()
            .filter(|v| yes(v, "installed"))
            .map(|v| num(v, "sizeBytes"))
            .fold(0.0, f64::max);
        let news_supported = versions
            .iter()
            .any(|v| text(v, "source") == "Steam" || truth(&v["equivalentSteamId"]));
        let mut g = json!({"id":id,"ownership":evidence(versions.iter().find(|v|evidence(v)["state"]=="account").unwrap_or(chosen)),"launchRoute":route(chosen),"selectedInstalled":yes(chosen,"installed"),"collections":pref["collections"].as_array().cloned().unwrap_or_default(),"aliases":pref["aliases"].as_array().cloned().unwrap_or_default(),"tags":pref["tags"].as_array().cloned().unwrap_or_default(),"notes":pref["notes"].as_str().unwrap_or(""),"metadata":pref["metadata"].clone(),"robloxPlaceId":chosen["robloxPlaceId"],"title":chosen["title"],"kind":pref["kind"].as_str().unwrap_or(if versions.iter().any(|v|classify(v)=="tool"){"tool"}else{"game"}),"installed":versions.iter().any(|v|yes(v,"installed")),"launcherAvailable":yes(chosen,"launcherAvailable"),"directLaunchAvailable":yes(chosen,"directLaunchAvailable"),"installationProgress":first("installationProgress"),"selected":chosen["id"],"sources":sources,"cover":first("cover"),"hero":first("hero"),"favorite":yes(pref,"favorite"),"hidden":yes(pref,"hidden"),"lastPlayed":max("lastPlayed"),"lastOpened":if truth(&pref["lastOpened"]) {num(pref,"lastOpened")} else {num(pref,"lastPlayed")},"playtime":max("playtime"),"playtimeKnown":stats.is_some_and(|v|yes(v,"playtimeKnown")),"playtimeRecent":stats.map(|v|&v["playtimeRecent"]),"statsSource":stats.map(|v|&v["source"]),"achievements":stats.map(|v|&v["achievements"]),"statsUpdatedAt":stats.map(|v|&v["statsUpdatedAt"]),"sizeBytes":installed_size,"description":first("description"),"newsSupported":news_supported});
        g["versions"] = json!(versions);
        games.push(g);
    }
    games.sort_by(|a, b| {
        text(a, "title")
            .to_lowercase()
            .cmp(&text(b, "title").to_lowercase())
    });
    Ok(games)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloaded_depot_cannot_override_the_installed_steam_copy() {
        let depot = json!({"id":"steam:depot","source":"Steam","appId":322170,
            "title":"Geometry Dash","installed":true,
            "location":"C:/Steam/steamapps/content/app_322170/depot_322171"});
        let installed = json!({"id":"steam:322170","source":"Steam","appId":322170,
            "title":"Geometry Dash","installed":true,
            "location":"D:/SteamLibrary/steamapps/common/Geometry Dash"});
        let original = merge_library(std::slice::from_ref(&installed), &json!({})).unwrap();
        let id = original[0]["id"].as_str().unwrap();
        let prefs = json!({(id):{"preferred":"steam:depot"}});
        let games = merge_library(&[depot.clone(), installed], &prefs).unwrap();
        assert_eq!(games[0]["versions"].as_array().unwrap().len(), 1);
        assert_eq!(games[0]["selected"], "steam:322170");
        assert!(merge_library(&[depot], &prefs).unwrap().is_empty());
    }

    #[test]
    fn removed_steam_record_stays_absent_after_rediscovery() {
        let records = [json!({"id":"steam:123","source":"Steam","title":"New title","appId":123,"installed":true})];
        assert_eq!(merge_library(&records, &json!({})).unwrap().len(), 1);
        let preferences = json!({"old-title":{"removed":true,"removedRecords":["Steam|steam:123"]}});
        assert!(merge_library(&records, &preferences).unwrap().is_empty());
    }

    #[test]
    fn real_steam_titles_override_installed_placeholder_and_installdir_fallbacks() {
        let records = vec![
            json!({
                "id": "steam:450540",
                "appId": "450540",
                "title": "appid_450540",
                "source": "Steam",
                "origin": "scan",
                "installed": true
            }),
            json!({
                "id": "steam:450540",
                "appId": "450540",
                "title": "Hot Dogs, Horseshoes & Hand Grenades",
                "source": "Steam",
                "origin": "steam-account",
                "installed": false
            }),
        ];
        let games = merge_library(&records, &json!({})).unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0]["title"], "Hot Dogs, Horseshoes & Hand Grenades");
        assert_eq!(games[0]["installed"], true);
        assert_eq!(games[0]["newsSupported"], true);

        let fallback_records = vec![
            json!({
                "id": "steam:450540",
                "appId": "450540",
                "title": "H3VR",
                "legacyTitle": "appid_450540",
                "source": "Steam",
                "origin": "scan",
                "installed": true
            }),
            json!({
                "id": "steam:450540",
                "appId": "450540",
                "title": "Hot Dogs, Horseshoes & Hand Grenades",
                "source": "Steam",
                "origin": "steam-account",
                "installed": false
            }),
        ];
        let games2 = merge_library(&fallback_records, &json!({})).unwrap();
        assert_eq!(games2.len(), 1);
        assert_eq!(games2[0]["title"], "Hot Dogs, Horseshoes & Hand Grenades");
    }
}

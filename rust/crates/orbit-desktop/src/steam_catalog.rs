//! Reads Steam appinfo (both sharded v42 and monolithic v39-41) and local Steam history/achievements.
use orbit_core::discovery::{field, parse_vdf};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

const MAX_APPINFO_FILE: u64 = 64 * 1024 * 1024;
const MAX_APPS: usize = 20_000;
const MAX_VDF_FILE: u64 = 32 * 1024 * 1024;
const MAX_CACHE_JSON: u64 = 4 * 1024 * 1024;
const STEAM_ID64_BASE: u64 = 76_561_197_960_265_728;

#[derive(Clone, Debug, Default)]
pub struct SteamAppMeta {
    pub name: String,
    pub app_type: String,
    pub launch_executables: Vec<String>,
}

fn safe_read(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn read_u32(buf: &[u8], off: usize) -> Option<u32> {
    buf.get(off..off + 4)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_le_bytes)
}

fn read_u64(buf: &[u8], off: usize) -> Option<u64> {
    buf.get(off..off + 8)
        .and_then(|s| s.try_into().ok())
        .map(u64::from_le_bytes)
}

fn read_cstr(buf: &[u8], start: usize, end: usize) -> Option<(String, usize)> {
    let slice = buf.get(start..end)?;
    let rel = slice.iter().position(|&b| b == 0)?;
    let text = String::from_utf8_lossy(&slice[..rel]).into_owned();
    Some((text, start + rel + 1))
}

#[derive(Default)]
struct Node {
    strings: HashMap<String, String>,
    subnodes: HashMap<String, Node>,
}

fn parse_bin_node(
    buf: &[u8],
    mut pos: usize,
    end: usize,
    strings: Option<&[String]>,
    depth: usize,
) -> Option<(Node, usize)> {
    if depth > 48 {
        return None;
    }
    let mut node = Node::default();
    while pos < end {
        let ty = buf[pos];
        pos += 1;
        if ty == 8 || ty == 11 {
            return Some((node, pos));
        }
        let key = if let Some(table) = strings {
            let idx = read_u32(buf, pos)? as usize;
            pos += 4;
            table.get(idx)?.clone()
        } else {
            let (k, next) = read_cstr(buf, pos, end)?;
            pos = next;
            k
        };
        let key_lower = key.to_ascii_lowercase();
        match ty {
            0 => {
                let (sub, next) = parse_bin_node(buf, pos, end, strings, depth + 1)?;
                pos = next;
                node.subnodes.insert(key_lower, sub);
            }
            1 => {
                let (val, next) = read_cstr(buf, pos, end)?;
                pos = next;
                node.strings.insert(key_lower, val);
            }
            2 | 3 | 4 | 6 => {
                let val = read_u32(buf, pos)?;
                pos += 4;
                node.strings.insert(key_lower, val.to_string());
            }
            7 | 10 => {
                let val = read_u64(buf, pos)?;
                pos += 8;
                node.strings.insert(key_lower, val.to_string());
            }
            5 => {
                let mut cur = pos;
                while cur + 1 < end && (buf[cur] != 0 || buf[cur + 1] != 0) {
                    cur += 2;
                }
                if cur + 1 >= end {
                    return None;
                }
                pos = cur + 2;
            }
            _ => return None,
        }
    }
    None
}

fn extract_meta(root: &Node) -> Option<SteamAppMeta> {
    let app = root.subnodes.get("appinfo").unwrap_or(root);
    let common = app.subnodes.get("common")?;
    let name = common
        .strings
        .get("name")
        .or_else(|| {
            common
                .subnodes
                .get("name_localized")
                .and_then(|loc| loc.strings.get("english"))
        })
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())?;
    let app_type = common.strings.get("type").cloned().unwrap_or_default();
    let mut launch_executables = Vec::new();
    if let Some(launch) = app.subnodes.get("config").and_then(|c| c.subnodes.get("launch")) {
        for row in launch.subnodes.values().take(24) {
            if let Some(oslist) = row
                .subnodes
                .get("config")
                .and_then(|c| c.strings.get("oslist"))
                && !oslist.split(',').any(|os| os.trim().eq_ignore_ascii_case("windows"))
            {
                continue;
            }
            if let Some(exe) = row.strings.get("executable").map(|s| s.trim()).filter(|s| !s.is_empty()) {
                launch_executables.push(exe.to_owned());
            }
        }
    }
    Some(SteamAppMeta {
        name,
        app_type,
        launch_executables,
    })
}

fn parse_sharded_v42_file(buf: &[u8], out: &mut HashMap<String, SteamAppMeta>) {
    if buf.len() < 44 || read_u32(buf, 0) != Some(0x0756442a) {
        return;
    }
    let Some(count) = read_u32(buf, 16).map(|n| n as usize) else {
        return;
    };
    let Some(str_off) = read_u32(buf, 20).map(|n| n as usize) else {
        return;
    };
    let Some(str_count) = read_u32(buf, 24).map(|n| n as usize) else {
        return;
    };
    let Some(str_size) = read_u32(buf, 28).map(|n| n as usize) else {
        return;
    };
    if str_count > 500_000 {
        return;
    }
    let Some(str_base) = str_off.checked_add(44) else {
        return;
    };
    let str_end = str_base.saturating_add(str_size).min(buf.len());
    let mut strings = Vec::with_capacity(str_count.min(16_384));
    let mut cur = str_base;
    for _ in 0..str_count {
        let Some((s, next)) = read_cstr(buf, cur, str_end) else {
            break;
        };
        strings.push(s);
        cur = next;
    }
    let Some(data_start) = str_base.checked_add(str_size).and_then(|v| v.checked_add(26)) else {
        return;
    };
    for i in 0..count {
        if out.len() >= MAX_APPS {
            break;
        }
        let off = 44 + i * 80;
        let (Some(app_id), Some(rel_off), Some(len)) = (
            read_u32(buf, off),
            read_u32(buf, off + 4).map(|n| n as usize),
            read_u32(buf, off + 8).map(|n| n as usize),
        ) else {
            break;
        };
        if app_id == 0 {
            continue;
        }
        let Some(start) = data_start.checked_add(rel_off) else {
            continue;
        };
        let end = start.saturating_add(len).min(buf.len());
        if let Some((node, _)) = parse_bin_node(buf, start, end, Some(&strings), 0)
            && let Some(meta) = extract_meta(&node)
        {
            out.insert(app_id.to_string(), meta);
        }
    }
}

fn parse_monolithic_appinfo(buf: &[u8], out: &mut HashMap<String, SteamAppMeta>) {
    let Some(magic) = read_u32(buf, 0) else {
        return;
    };
    let version = magic & 255;
    if (magic >> 8) != 0x075644 || !(39..=41).contains(&version) || buf.len() < 8 {
        return;
    }
    let mut pos = 8usize;
    let mut owned_strings: Option<Vec<String>> = None;
    if version >= 41 {
        let Some(table_off) = read_u64(buf, pos).map(|v| v as usize) else {
            return;
        };
        pos += 8;
        let Some(count) = read_u32(buf, table_off).map(|n| n as usize) else {
            return;
        };
        if count > 1_000_000 {
            return;
        }
        let mut strings = Vec::with_capacity(count.min(32_768));
        let mut s_pos = table_off + 4;
        for _ in 0..count {
            let Some((s, next)) = read_cstr(buf, s_pos, buf.len()) else {
                return;
            };
            strings.push(s);
            s_pos = next;
        }
        owned_strings = Some(strings);
    }
    let header_skip = if version >= 40 { 60 } else { 40 };
    while pos + 4 <= buf.len() && out.len() < MAX_APPS {
        let Some(app_id) = read_u32(buf, pos) else {
            break;
        };
        pos += 4;
        if app_id == 0 {
            break;
        }
        let Some(size) = read_u32(buf, pos).map(|n| n as usize) else {
            break;
        };
        pos += 4;
        let end = pos.saturating_add(size);
        if end > buf.len() || size < header_skip {
            break;
        }
        let body_start = pos + header_skip;
        if let Some((node, _)) = parse_bin_node(buf, body_start, end, owned_strings.as_deref(), 0)
            && let Some(meta) = extract_meta(&node)
        {
            out.insert(app_id.to_string(), meta);
        }
        pos = end;
    }
}

pub fn read_appinfo(steam_root: &Path) -> HashMap<String, SteamAppMeta> {
    let mut apps = HashMap::new();
    let sharded_dir = steam_root.join("appcache/appinfo");
    if let Ok(entries) = fs::read_dir(&sharded_dir) {
        for entry in entries.flatten() {
            if apps.len() >= MAX_APPS {
                break;
            }
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("vdf") {
                continue;
            }
            if let Some(bytes) = safe_read(&path, MAX_APPINFO_FILE) {
                parse_sharded_v42_file(&bytes, &mut apps);
            }
        }
    }
    if apps.is_empty()
        && let Some(bytes) = safe_read(&steam_root.join("appcache/appinfo.vdf"), MAX_APPINFO_FILE)
    {
        parse_monolithic_appinfo(&bytes, &mut apps);
    }
    apps
}

fn latest_steam_user(steam_root: &Path) -> Option<(String, String)> {
    let bytes = safe_read(&steam_root.join("config/loginusers.vdf"), MAX_VDF_FILE)?;
    let parsed = parse_vdf(&bytes).ok()?;
    let users = field(&parsed, "users").as_object()?;
    let (id64, _) = users
        .iter()
        .filter(|(id, _)| id.len() == 17 && id.bytes().all(|b| b.is_ascii_digit()))
        .max_by_key(|(_, row)| {
            let ts = field(row, "Timestamp")
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let recent = field(row, "MostRecent")
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            (recent, ts)
        })?;
    let account_num = id64.parse::<u64>().ok()?.checked_sub(STEAM_ID64_BASE)?;
    Some((id64.clone(), account_num.to_string()))
}

pub fn steam_id_hint(steam_root: &Path) -> Option<String> {
    latest_steam_user(steam_root).map(|(id64, _)| id64)
}

pub(crate) fn normalize_achievement_image_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if let Some(rest) = trimmed.strip_prefix("https://steamloopback.host/clientassets/achievements/") {
        if rest.is_empty()
            || rest.len() > 180
            || rest.contains("..")
            || !rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-'))
        {
            return None;
        }
        return Some(format!(
            "https://shared.fastly.steamstatic.com/community_assets/images/apps/{rest}"
        ));
    }
    if trimmed.starts_with("https://") && !trimmed.starts_with("https://steamloopback.host/") {
        Some(trimmed.to_owned())
    } else {
        None
    }
}

fn parse_achievements(rows: &[Value]) -> (Value, Value) {
    let mut ach_data = Value::Null;
    let mut desc = Value::Null;
    for row in rows {
        let Some(pair) = row.as_array().filter(|pair| pair.len() == 2) else {
            continue;
        };
        match pair[0].as_str() {
            Some("achievements") => ach_data = pair[1]["data"].clone(),
            Some("descriptions") => {
                if let Some(snippet) = pair[1]["data"]["strSnippet"].as_str()
                    && !snippet.trim().is_empty()
                {
                    desc = json!(snippet);
                }
            }
            _ => {}
        }
    }
    let Some(total) = ach_data["nTotal"].as_u64() else {
        return (Value::Null, desc);
    };
    let Some(unlocked) = ach_data["nAchieved"].as_u64() else {
        return (Value::Null, desc);
    };
    let mut items_map: HashMap<String, Value> = HashMap::new();
    for key in ["vecHighlight", "vecUnachieved", "vecAchievedHidden"] {
        for a in ach_data[key].as_array().into_iter().flatten() {
            let Some(id) = a["strID"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            let achieved = a["bAchieved"] == true;
            if items_map
                .get(id)
                .is_some_and(|prev| prev["unlocked"] == true && !achieved)
            {
                continue;
            }
            let hidden = a["bHidden"] == true;
            let name = a["strName"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    if hidden {
                        "Hidden achievement".into()
                    } else {
                        id.to_owned()
                    }
                });
            let unlocked_at = a["rtUnlocked"].as_f64().unwrap_or(0.0) * 1000.0;
            let image = a["strImage"]
                .as_str()
                .and_then(normalize_achievement_image_url);
            items_map.insert(
                id.to_owned(),
                json!({
                    "id": id,
                    "name": name,
                    "description": a["strDescription"].as_str().unwrap_or(""),
                    "unlocked": achieved,
                    "unlockedAt": unlocked_at,
                    "image": image,
                    "rarity": a["flAchieved"].as_f64(),
                    "current": a["flCurrentProgress"].as_f64(),
                    "maximum": a["flMaxProgress"].as_f64(),
                }),
            );
        }
    }
    let mut items: Vec<Value> = items_map.into_values().collect();
    items.sort_by(|a, b| {
        (b["unlocked"] == true)
            .cmp(&(a["unlocked"] == true))
            .then_with(|| {
                b["unlockedAt"]
                    .as_f64()
                    .unwrap_or(0.0)
                    .total_cmp(&a["unlockedAt"].as_f64().unwrap_or(0.0))
            })
    });
    let partial = items.len() < total as usize;
    (
        json!({
            "total": total,
            "unlocked": unlocked,
            "items": items,
            "partial": partial
        }),
        desc,
    )
}

pub fn cached_achievements(steam_root: &Path, app_id: &str) -> Option<Value> {
    if app_id.is_empty() || app_id.len() > 16 || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let (_, account_id) = latest_steam_user(steam_root)?;
    let file = steam_root.join(format!("userdata/{account_id}/config/librarycache/{app_id}.json"));
    let bytes = safe_read(&file, MAX_CACHE_JSON)?;
    let Value::Array(rows) = serde_json::from_slice(&bytes).ok()? else {
        return None;
    };
    let (achievements, _) = parse_achievements(&rows);
    achievements["items"].as_array().filter(|items| !items.is_empty())?;
    Some(achievements)
}

pub fn localconfig_path(steam_root: &Path) -> Option<PathBuf> {
    let (_, account_id) = latest_steam_user(steam_root)?;
    Some(steam_root.join(format!("userdata/{account_id}/config/localconfig.vdf")))
}

pub fn local_history_records(
    steam_root: &Path,
    appinfo: &HashMap<String, SteamAppMeta>,
) -> Vec<Value> {
    let Some((_, account_id)) = latest_steam_user(steam_root) else {
        return Vec::new();
    };
    let local_path = steam_root.join(format!("userdata/{account_id}/config/localconfig.vdf"));
    let Some(bytes) = safe_read(&local_path, MAX_VDF_FILE) else {
        return Vec::new();
    };
    let Ok(parsed) = parse_vdf(&bytes) else {
        return Vec::new();
    };
    let store = field(&parsed, "UserLocalConfigStore");
    let software = field(store, "Software");
    let valve = field(software, "Valve");
    let steam = field(valve, "Steam");
    let Some(apps) = field(steam, "apps").as_object() else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for (id, activity) in apps {
        if id.is_empty() || id.len() > 16 || !id.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Some(meta) = appinfo.get(id) else {
            continue;
        };
        if !matches!(
            meta.app_type.to_ascii_lowercase().as_str(),
            "game" | "application" | "demo" | "mod"
        ) {
            continue;
        }
        let playtime = field(activity, "Playtime")
            .as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let playtime_2w = field(activity, "Playtime2wks")
            .as_str()
            .or_else(|| field(activity, "Playtime2w").as_str())
            .and_then(|s| s.parse::<u64>().ok());
        let last_played = field(activity, "LastPlayed")
            .as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        if playtime == 0 && last_played == 0 {
            continue;
        }
        let mut achievements = Value::Null;
        let mut description = Value::Null;
        let mut stats_updated_at = Value::Null;
        let cache_file = steam_root.join(format!("userdata/{account_id}/config/librarycache/{id}.json"));
        if let Some(cache_bytes) = safe_read(&cache_file, MAX_CACHE_JSON)
            && let Ok(Value::Array(rows)) = serde_json::from_slice::<Value>(&cache_bytes)
        {
            let (ach, desc) = parse_achievements(&rows);
            achievements = ach;
            description = desc;
            if let Ok(Ok(modified)) = fs::metadata(&cache_file).map(|m| m.modified())
                && let Ok(dur) = modified.duration_since(std::time::UNIX_EPOCH)
            {
                stats_updated_at = json!(dur.as_secs_f64() * 1000.0);
            }
        }
        records.push(json!({
            "id": format!("steam:{id}"),
            "appId": id,
            "title": meta.name,
            "titleVerified": true,
            "appType": meta.app_type,
            "source": "Steam",
            "installed": false,
            "origin": "local-history",
            "catalogNote": "Steam local play history. Current ownership is not verified; shared, refunded, and removed games can remain here.",
            "playtime": playtime,
            "playtimeKnown": true,
            "playtimeRecent": playtime_2w,
            "statsSource": "Steam local account cache",
            "statsUpdatedAt": stats_updated_at,
            "achievements": achievements,
            "description": description,
            "lastPlayed": last_played.saturating_mul(1000),
            "launch": format!("steam://rungameid/{id}"),
            "installUrl": format!("steam://install/{id}"),
            "cover": if crate::steam_art_file(steam_root, id, "library_600x900.jpg").is_some() {
                format!("/__orbit_steam_art/{id}/library_600x900.jpg")
            } else {
                format!("https://cdn.akamai.steamstatic.com/steam/apps/{id}/library_600x900.jpg")
            },
            "hero": if crate::steam_art_file(steam_root, id, "library_hero.jpg").is_some() {
                format!("/__orbit_steam_art/{id}/library_hero.jpg")
            } else {
                format!("https://cdn.akamai.steamstatic.com/steam/apps/{id}/library_hero.jpg")
            },
        }));
    }
    records
}

fn safe_child_exe(folder: &Path, relative: &str) -> Option<String> {
    let trimmed = relative.trim().trim_matches('"');
    if trimmed.is_empty() || trimmed.contains([':', '\0']) || trimmed.starts_with('\\') {
        return None;
    }
    let path = PathBuf::from(trimmed.replace('\\', "/"));
    if path.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return None;
    }
    let full = folder.join(path);
    let real_folder = fs::canonicalize(folder).ok()?;
    let real_file = fs::canonicalize(full).ok()?;
    if !real_file.starts_with(&real_folder) || !real_file.is_file() {
        return None;
    }
    let text = real_file.to_str()?;
    #[cfg(windows)]
    if let Some(stripped) = text.strip_prefix(r"\\?\")
        && stripped.as_bytes().get(1) == Some(&b':')
    {
        return Some(stripped.to_owned());
    }
    Some(text.to_owned())
}

pub fn enrich_steam_records(
    records: &mut [Value],
    steam_root: &Path,
    appinfo: &HashMap<String, SteamAppMeta>,
) {
    let mut existing_ids: HashSet<String> = HashSet::new();
    for r in records.iter() {
        if r["source"] == "Steam"
            && let Some(id) = r["appId"].as_str()
        {
            existing_ids.insert(id.to_owned());
        }
    }
    for record in records {
        if record["source"] != "Steam" {
            continue;
        }
        let Some(id) = record["appId"].as_str().map(str::to_owned) else {
            continue;
        };
        let Some(meta) = appinfo.get(&id) else {
            continue;
        };
        let placeholder = format!("appid_{id}");
        let cur_title = record["title"].as_str().unwrap_or("");
        let is_placeholder = cur_title.is_empty()
            || cur_title.eq_ignore_ascii_case(&placeholder)
            || cur_title.eq_ignore_ascii_case(&format!("Steam app {id}"))
            || !record["legacyTitle"].is_null();
        if is_placeholder && !meta.name.eq_ignore_ascii_case(&placeholder) {
            if record["legacyTitle"].is_null() && cur_title.eq_ignore_ascii_case(&placeholder) {
                record["legacyTitle"] = record["title"].clone();
            }
            record["title"] = json!(meta.name);
            record["titleVerified"] = json!(true);
        } else if !meta.name.is_empty() && cur_title == meta.name {
            record["titleVerified"] = json!(true);
        }
        if record["appType"].is_null() && !meta.app_type.is_empty() {
            record["appType"] = json!(meta.app_type);
        }
        if record["installed"] == true
            && record["gameExecutables"].as_array().is_none_or(Vec::is_empty)
            && let Some(loc) = record["location"].as_str()
        {
            let folder = Path::new(loc);
            let exes: Vec<String> = meta
                .launch_executables
                .iter()
                .filter_map(|rel| safe_child_exe(folder, rel))
                .take(16)
                .collect();
            if !exes.is_empty() {
                record["gameExecutables"] = json!(exes);
            }
        }
        if record["cover"].is_null() && crate::steam_art_file(steam_root, &id, "library_600x900.jpg").is_some() {
            record["cover"] = json!(format!("/__orbit_steam_art/{id}/library_600x900.jpg"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enrich_upgrades_appid_placeholders_and_installdir_fallbacks() {
        let mut records = vec![
            json!({"id":"steam:450540","appId":"450540","title":"appid_450540","source":"Steam","installed":true}),
            json!({"id":"steam:1281930","appId":"1281930","title":"tModLoader","legacyTitle":"appid_1281930","source":"Steam","installed":true}),
        ];
        let mut appinfo = HashMap::new();
        appinfo.insert(
            "450540".into(),
            SteamAppMeta {
                name: "Hot Dogs, Horseshoes & Hand Grenades".into(),
                app_type: "Game".into(),
                launch_executables: vec!["h3vr.exe".into()],
            },
        );
        enrich_steam_records(&mut records, Path::new("."), &appinfo);
        assert_eq!(records[0]["title"], "Hot Dogs, Horseshoes & Hand Grenades");
        assert_eq!(records[0]["legacyTitle"], "appid_450540");
        assert_eq!(records[0]["titleVerified"], true);
        assert_eq!(records[1]["title"], "tModLoader");
    }

    #[test]
    fn normalizes_steamloopback_achievement_urls_and_rejects_unsafe_paths() {
        assert_eq!(
            normalize_achievement_image_url(
                "https://steamloopback.host/clientassets/achievements/450540/ca859db3c08cb1d5ff548c47ab2883cfce9b64ae.jpg"
            ).as_deref(),
            Some(
                "https://shared.fastly.steamstatic.com/community_assets/images/apps/450540/ca859db3c08cb1d5ff548c47ab2883cfce9b64ae.jpg"
            )
        );
        assert_eq!(
            normalize_achievement_image_url(
                "https://shared.steamstatic.com/community_assets/images/apps/1003590/e556131d.jpg"
            ).as_deref(),
            Some("https://shared.steamstatic.com/community_assets/images/apps/1003590/e556131d.jpg")
        );
        assert!(normalize_achievement_image_url("https://steamloopback.host/clientassets/achievements/../secret.jpg").is_none());
        assert!(normalize_achievement_image_url("http://shared.steamstatic.com/foo.jpg").is_none());
    }
}

//! Native Windows registry, store catalog, mod tool, and shortcut discovery (no shell spawn).
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS},
    System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD, REG_EXPAND_SZ, REG_SZ,
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
    },
};

const MAX_REG_KEYS: usize = 8_192;
const MAX_JSON_FILE: u64 = 32 * 1024 * 1024;
const MAX_PROTO_FILE: u64 = 16 * 1024 * 1024;

#[cfg(windows)]
struct RegKey(HKEY);
#[cfg(windows)]
impl Drop for RegKey {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(windows)]
fn open_reg_key(root: HKEY, subkey: &str) -> Option<RegKey> {
    let mut handle: HKEY = std::ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(root, wide(subkey).as_ptr(), 0, KEY_READ, &mut handle) };
    (status == ERROR_SUCCESS && !handle.is_null()).then_some(RegKey(handle))
}

#[cfg(windows)]
fn query_reg_string(key: HKEY, value_name: &str) -> Option<String> {
    let name_w = wide(value_name);
    let mut ty: u32 = 0;
    let mut bytes: u32 = 0;
    let status = unsafe {
        RegQueryValueExW(
            key,
            name_w.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            std::ptr::null_mut(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS || bytes == 0 || bytes > 16 * 1024 || !matches!(ty, REG_SZ | REG_EXPAND_SZ) {
        return None;
    }
    let mut buf = vec![0u16; (bytes as usize + 1) / 2];
    let mut out_bytes = (buf.len() * 2) as u32;
    let status = unsafe {
        RegQueryValueExW(
            key,
            name_w.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            buf.as_mut_ptr().cast(),
            &mut out_bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let len = (out_bytes as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..len])
        .trim_end_matches('\0')
        .trim()
        .to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(windows)]
fn query_reg_dword(key: HKEY, value_name: &str) -> Option<u32> {
    let mut ty: u32 = 0;
    let mut val: u32 = 0;
    let mut bytes: u32 = 4;
    let status = unsafe {
        RegQueryValueExW(
            key,
            wide(value_name).as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            (&raw mut val).cast(),
            &mut bytes,
        )
    };
    (status == ERROR_SUCCESS && ty == REG_DWORD).then_some(val)
}

#[cfg(windows)]
fn enum_subkeys(key: HKEY) -> Vec<String> {
    let mut names = Vec::new();
    for idx in 0..MAX_REG_KEYS {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                key,
                idx as u32,
                buf.as_mut_ptr(),
                &mut len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status == ERROR_SUCCESS {
            names.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
    }
    names
}

pub fn steam_registry_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let key = open_reg_key(HKEY_CURRENT_USER, r"Software\Valve\Steam")?;
        let val = query_reg_string(key.0, "SteamPath")?;
        let p = PathBuf::from(val);
        if p.is_absolute() && p.join("steamapps").is_dir() {
            return Some(p);
        }
    }
    None
}

/// Discover Steam library roots across all fixed local drives (without probing network/removable media).
pub fn discover_steam_libraries() -> Vec<PathBuf> {
    let mut found = Vec::new();
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
        let mut seen = HashSet::new();
        let mut push_if_library = |candidate: PathBuf| {
            if candidate.join("steamapps").is_dir() {
                let canonical = fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone());
                if seen.insert(canonical) {
                    found.push(candidate);
                }
            }
        };
        let drives = unsafe { GetLogicalDrives() };
        for letter in 0..26u32 {
            if drives & (1 << letter) == 0 {
                continue;
            }
            let drive = (b'A' + letter as u8) as char;
            let root_w = [drive as u16, b':' as u16, b'\\' as u16, 0];
            // DRIVE_FIXED == 3
            if unsafe { GetDriveTypeW(root_w.as_ptr()) } != 3 {
                continue;
            }
            let drive_root = PathBuf::from(format!("{drive}:\\"));
            for rel in [
                "SteamLibrary",
                "Steam",
                "Program Files (x86)\\Steam",
                "Program Files\\Steam",
                "Games\\SteamLibrary",
                "Games\\Steam",
            ] {
                push_if_library(drive_root.join(rel));
            }
            if let Ok(entries) = fs::read_dir(&drive_root) {
                for entry in entries.flatten().take(64) {
                    let path = entry.path();
                    let name = entry.file_name();
                    let lower = name.to_string_lossy().to_ascii_lowercase();
                    if matches!(
                        lower.as_str(),
                        "windows"
                            | "programdata"
                            | "users"
                            | "$recycle.bin"
                            | "system volume information"
                            | "recovery"
                            | "perflogs"
                            | "msocache"
                            | "config.msi"
                    ) {
                        continue;
                    }
                    if path.is_dir() {
                        push_if_library(path);
                    }
                }
            }
        }
    }
    found
}

#[derive(Clone, Debug)]
pub struct UninstallEntry {
    pub child_name: String,
    pub display_name: String,
    pub install_location: String,
    pub display_icon: String,
    pub uninstall_string: String,
    pub publisher: String,
    pub system_component: bool,
    pub estimated_size_kb: Option<u64>,
}

pub fn read_uninstall_entries() -> Vec<UninstallEntry> {
    let mut rows = Vec::new();
    #[cfg(windows)]
    {
        const ROOTS: &[(HKEY, &str)] = &[
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
            (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        ];
        for &(hive, path) in ROOTS {
            let Some(root_key) = open_reg_key(hive, path) else {
                continue;
            };
            for sub in enum_subkeys(root_key.0) {
                let Some(entry_key) = open_reg_key(root_key.0, &sub) else {
                    continue;
                };
                let system_component = query_reg_dword(entry_key.0, "SystemComponent") == Some(1);
                let display_name = query_reg_string(entry_key.0, "DisplayName").unwrap_or_default();
                let install_location =
                    query_reg_string(entry_key.0, "InstallLocation").unwrap_or_default();
                let display_icon =
                    query_reg_string(entry_key.0, "DisplayIcon").unwrap_or_default();
                let uninstall_string =
                    query_reg_string(entry_key.0, "UninstallString").unwrap_or_default();
                let publisher = query_reg_string(entry_key.0, "Publisher").unwrap_or_default();
                let estimated_size_kb =
                    query_reg_dword(entry_key.0, "EstimatedSize").map(u64::from);
                if display_name.is_empty() && install_location.is_empty() && uninstall_string.is_empty() {
                    continue;
                }
                rows.push(UninstallEntry {
                    child_name: sub,
                    display_name,
                    install_location,
                    display_icon,
                    uninstall_string,
                    publisher,
                    system_component,
                    estimated_size_kb,
                });
            }
        }
    }
    rows
}

fn clean_icon_path(raw: &str) -> Option<String> {
    let s = raw.trim();
    let without_index = s
        .rsplit_once(',')
        .filter(|(_, tail)| tail.trim().trim_start_matches('-').bytes().all(|b| b.is_ascii_digit()))
        .map(|(head, _)| head)
        .unwrap_or(s);
    let clean = without_index.trim().trim_matches('"');
    (!clean.is_empty()).then(|| clean.to_owned())
}

fn registered_game_executable(location: &str, hint: &str) -> Option<String> {
    static HELPER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)unins|setup|installer|crash|helper|update|config|^(?:skse64_loader|minecraftlauncher|curseforge|r2modman|overwolflauncher|overwolf|prismlauncher|modrinthapp|steam|epicgameslauncher|launcher|gryphlink|riotclientservices|riotclientux|ubisoftconnect|upc|battle\.net|eadesktop|ealauncher|gamelauncher|launch|easyanticheat(?:_eos)?|eaanticheat\.gameservicelauncher|start_protected_game|eac_launcher)\.exe$").unwrap()
    });
    let exe_str = clean_icon_path(hint)?;
    let exe = Path::new(&exe_str);
    let root = Path::new(location);
    if !exe.is_absolute() || !root.is_absolute() {
        return None;
    }
    if !exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        return None;
    }
    let name = exe.file_name()?.to_str()?;
    if HELPER.is_match(name) {
        return None;
    }
    let real_root = fs::canonicalize(root).ok()?;
    let real_exe = fs::canonicalize(exe).ok()?;
    if !real_exe.starts_with(&real_root) || !real_exe.is_file() {
        return None;
    }
    Some(strip_verbatim(&real_exe))
}

fn strip_verbatim(path: &Path) -> String {
    let s = path.to_string_lossy().into_owned();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s
        .strip_prefix(r"\\?\")
        .filter(|v| v.as_bytes().get(1) == Some(&b':'))
    {
        rest.to_owned()
    } else {
        s
    }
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

fn tool_name(name: &str) -> Option<&'static str> {
    let lower = name.trim().to_ascii_lowercase();
    if lower == "r2modman" || lower.starts_with("r2modman ") {
        Some("r2modman")
    } else if lower == "curseforge" || lower.starts_with("curseforge ") {
        Some("CurseForge")
    } else {
        None
    }
}

fn discover_registry_and_tools(entries: &[UninstallEntry]) -> Vec<Value> {
    static SKIP_NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:launcher|redistributable|anti.?cheat)\b|ubisoft connect|gog galaxy|battle\.net|\bEA app\b").unwrap()
    });
    static STORE_PUB: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)GOG\.com|Ubisoft|Electronic Arts|Blizzard").unwrap()
    });
    let mut records = Vec::new();
    let mut seen_reg = HashSet::new();
    for entry in entries {
        if entry.display_name.is_empty() || entry.install_location.is_empty() {
            continue;
        }
        let loc_path = Path::new(&entry.install_location);
        if !loc_path.is_dir() || SKIP_NAME.is_match(&entry.display_name) {
            continue;
        }
        let matches_store = STORE_PUB.is_match(&entry.publisher)
            || entry.child_name.starts_with("GOG")
            || entry.child_name.starts_with("Uplay Install ");
        if !matches_store {
            continue;
        }
        let source = if entry.publisher.to_ascii_lowercase().contains("gog")
            || entry.child_name.starts_with("GOG")
        {
            "GOG"
        } else if entry.publisher.to_ascii_lowercase().contains("ubisoft")
            || entry.child_name.starts_with("Uplay Install ")
        {
            "Ubisoft Connect"
        } else if entry.publisher.to_ascii_lowercase().contains("blizzard") {
            "Battle.net"
        } else {
            "EA"
        };
        let id = format!("registry:{source}:{}", entry.child_name);
        if !seen_reg.insert(id.clone()) {
            continue;
        }
        let uplay_id = entry.child_name.strip_prefix("Uplay Install ").filter(|s| {
            !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
        });
        let executable = if uplay_id.is_none() {
            registered_game_executable(&entry.install_location, &entry.display_icon)
        } else {
            None
        };
        let launch = uplay_id.map(|uid| format!("uplay://launch/{uid}/0"));
        let install_url = match source {
            "GOG" => "https://www.gog.com/account",
            "EA" => "https://www.ea.com/ea-app",
            "Battle.net" => "https://battle.net/download",
            _ => "https://ubisoftconnect.com/",
        };
        records.push(json!({
            "id": id,
            "title": entry.display_name,
            "source": source,
            "installed": true,
            "origin": "scan",
            "location": entry.install_location,
            "sizeBytes": entry.estimated_size_kb.unwrap_or(0).saturating_mul(1024),
            "executable": executable,
            "launch": launch,
            "installUrl": install_url,
        }));
    }

    // Mod tools (r2modman, CurseForge) + built-in catalog tool entries
    let tool_pages = [
        ("r2modman", "https://github.com/ebkr/r2modmanPlus/releases"),
        ("CurseForge", "https://download.curseforge.com/"),
    ];
    for (title, url) in tool_pages {
        records.push(json!({
            "id": format!("tool-catalog:{title}"),
            "title": title,
            "kind": "tool",
            "appType": "tool",
            "source": "Standalone",
            "origin": "builtin-tool",
            "installed": false,
            "installUrl": url,
            "catalogNote": "Opens the official download page when this mod manager is not installed."
        }));
        let mut candidates: Vec<PathBuf> = Vec::new();
        for item in entries.iter().filter(|e| tool_name(&e.display_name) == Some(title)) {
            if let Some(icon) = clean_icon_path(&item.display_icon)
                && Path::new(&icon)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(&format!("{title}.exe")))
            {
                candidates.push(PathBuf::from(icon));
            }
            if !item.install_location.is_empty() {
                candidates.push(Path::new(&item.install_location).join(format!("{title}.exe")));
            }
        }
        for env_key in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(env_key).map(PathBuf::from) {
                let roots = if env_key == "LOCALAPPDATA" {
                    vec![base.join("Programs"), base]
                } else {
                    vec![base]
                };
                for r in roots {
                    for folder in [title.to_owned(), format!("{title} Windows")] {
                        candidates.push(r.join(folder).join(format!("{title}.exe")));
                    }
                }
            }
        }
        for candidate in candidates {
            if candidate.is_file()
                && let Some(exe) = candidate.to_str()
            {
                let loc = candidate
                    .parent()
                    .and_then(Path::to_str)
                    .unwrap_or_default();
                records.push(json!({
                    "id": format!("mod-tool:{title}"),
                    "title": title,
                    "kind": "tool",
                    "appType": "tool",
                    "source": "Standalone",
                    "origin": "scan",
                    "installed": true,
                    "executable": exe,
                    "location": loc,
                    "installUrl": url,
                }));
                break;
            }
        }
    }
    records
}

fn read_proto_fields(buf: &[u8]) -> Option<Vec<(u64, ProtoValue<'_>)>> {
    let mut pos = 0usize;
    let mut out = Vec::new();
    let varint = |p: &mut usize| -> Option<u64> {
        let mut n = 0u64;
        let mut shift = 0u32;
        while *p < buf.len() && shift < 56 {
            let b = buf[*p];
            *p += 1;
            n |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(n);
            }
            shift += 7;
        }
        None
    };
    while pos < buf.len() {
        let tag = varint(&mut pos)?;
        let wire = tag & 7;
        let field = tag >> 3;
        match wire {
            0 => out.push((field, ProtoValue::Int(varint(&mut pos)?))),
            2 => {
                let len = varint(&mut pos)? as usize;
                let end = pos.checked_add(len)?;
                if end > buf.len() {
                    return None;
                }
                out.push((field, ProtoValue::Bytes(&buf[pos..end])));
                pos = end;
            }
            1 => pos = pos.checked_add(8).filter(|&p| p <= buf.len())?,
            5 => pos = pos.checked_add(4).filter(|&p| p <= buf.len())?,
            _ => return None,
        }
    }
    Some(out)
}

enum ProtoValue<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

fn resolve_loc<'a>(loc: &'a HashMap<String, String>, s: &'a str) -> &'a str {
    loc.get(s).map_or(s, String::as_str)
}
fn discover_ubisoft_catalog() -> Vec<Value> {
    let base = std::env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));
    let file = base.join("Ubisoft/Ubisoft Game Launcher/cache/configuration/configurations");
    let Some(bytes) = safe_read(&file, MAX_PROTO_FILE) else {
        return Vec::new();
    };
    let Some(outer) = read_proto_fields(&bytes) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for (num, val) in outer {
        if num != 1 {
            continue;
        }
        let ProtoValue::Bytes(item_bytes) = val else {
            continue;
        };
        let Some(fields) = read_proto_fields(item_bytes) else {
            continue;
        };
        let id = fields.iter().find_map(|(n, v)| match (n, v) {
            (1, ProtoValue::Int(id)) => Some(*id),
            _ => None,
        });
        let yaml_bytes = fields.iter().find_map(|(n, v)| match (n, v) {
            (3, ProtoValue::Bytes(b)) => Some(*b),
            _ => None,
        });
        let (Some(id), Some(yaml_bytes)) = (id, yaml_bytes) else {
            continue;
        };
        let Ok(yaml) = std::str::from_utf8(yaml_bytes) else {
            continue;
        };
        // Minimal section scanner matching root.{name,start_game,is_ulc,thumb_image,icon_image,background_image,steam_app_id} + localizations.default
        let mut section = "";
        let mut in_root = false;
        let mut in_loc_default = false;
        let mut has_start_game = false;
        let mut is_ulc = false;
        let mut name = String::new();
        let mut thumb = String::new();
        let mut icon = String::new();
        let mut bg = String::new();
        let mut steam_id = String::new();
        let mut loc: HashMap<String, String> = HashMap::new();
        for line in yaml.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let indent = line.len() - line.trim_start().len();
            if indent == 0 {
                section = trimmed.trim_end_matches(':');
                in_root = section == "root";
                in_loc_default = false;
                continue;
            }
            if section == "localizations" && indent <= 4 && trimmed.ends_with(':') {
                in_loc_default = trimmed.trim_end_matches(':') == "default";
                continue;
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                let k = k.trim();
                let v = v.trim().trim_matches('"').trim_matches('\'').to_owned();
                if in_root {
                    match k {
                        "start_game" => has_start_game = true,
                        "is_ulc" if v == "yes" => is_ulc = true,
                        "name" if indent <= 4 => name = v,
                        "thumb_image" if indent <= 4 => thumb = v,
                        "icon_image" if indent <= 4 => icon = v,
                        "background_image" if indent <= 4 => bg = v,
                        "steam_app_id" => steam_id = v,
                        _ => {}
                    }
                } else if in_loc_default && !v.is_empty() {
                    loc.insert(k.to_owned(), v);
                }
            }
        }
        if name.is_empty() || !has_start_game || is_ulc {
            continue;
        }
        let name_resolved = resolve_loc(&loc, &name).to_owned();
        let cover_ref = if !thumb.is_empty() { &thumb } else { &icon };
        let cover_val = if cover_ref.is_empty() {
            Value::Null
        } else {
            json!(format!(
                "https://ubistatic3-a.akamaihd.net/orbit/uplay_launcher_3_0/assets/{}",
                resolve_loc(&loc, cover_ref)
            ))
        };
        let hero_val = if bg.is_empty() {
            Value::Null
        } else {
            json!(format!(
                "https://ubistatic3-a.akamaihd.net/orbit/uplay_launcher_3_0/assets/{}",
                resolve_loc(&loc, &bg)
            ))
        };
        records.push(json!({
            "id": format!("ubisoft:{id}"),
            "appId": id.to_string(),
            "equivalentSteamId": steam_id,
            "title": name_resolved,
            "source": "Ubisoft Connect",
            "origin": "local-catalog",
            "installed": false,
            "catalogNote": "Ubisoft local library cache. Availability is checked by Ubisoft Connect when opened.",
            "cover": cover_val,
            "hero": hero_val,
            "launch": format!("uplay://launch/{id}/0"),
            "installUrl": format!("uplay://install/{id}"),
        }));
    }
    records
}

fn discover_epic_and_legendary_catalogs() -> Vec<Value> {
    let mut records = Vec::new();
    // 1) Epic offline catcache.bin + OC_*.dat
    if let Some(program_data) = std::env::var_os("ProgramData").map(PathBuf::from)
        && let Some(local_app_data) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    {
        let cat_path = program_data.join("Epic/EpicGamesLauncher/Data/Catalog/catcache.bin");
        if let Some(bytes) = safe_read(&cat_path, MAX_JSON_FILE) {
            let trimmed = String::from_utf8_lossy(&bytes).trim().to_owned();
            let decoded = if trimmed.starts_with('[') {
                Some(trimmed.into_bytes())
            } else {
                use base64::Engine;
                base64::engine::general_purpose::STANDARD.decode(&trimmed).ok()
            };
            if let Some(json_bytes) = decoded
                && let Ok(Value::Array(catalog)) = serde_json::from_slice::<Value>(&json_bytes)
            {
                let mut account_blobs = Vec::new();
                if let Ok(entries) = fs::read_dir(local_app_data.join("EpicGamesLauncher/Saved/Data")) {
                    for e in entries.flatten() {
                        let n = e.file_name();
                        let name = n.to_string_lossy();
                        if name.to_ascii_lowercase().starts_with("oc_")
                            && name.to_ascii_lowercase().ends_with(".dat")
                            && let Some(data) = safe_read(&e.path(), 8 * 1024 * 1024)
                        {
                            account_blobs.push(data);
                        }
                    }
                }
                for g in &catalog {
                    let Some(gid) = g["id"].as_str().filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    let Some(title) = g["title"].as_str().filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    if g["mainGameItem"]["id"].is_string() {
                        continue;
                    }
                    let is_game = g["categories"]
                        .as_array()
                        .is_some_and(|cats| cats.iter().any(|c| c["path"] == "games"));
                    if !is_game {
                        continue;
                    }
                    let needle = gid.as_bytes();
                    if !account_blobs.iter().any(|b| b.windows(needle.len()).any(|w| w == needle)) {
                        continue;
                    }
                    let Some(releases) = g["releaseInfo"].as_array().filter(|r| !r.is_empty()) else {
                        continue;
                    };
                    let rel = releases
                        .iter()
                        .find(|r| {
                            r["platform"]
                                .as_array()
                                .is_some_and(|p| p.iter().any(|v| v == "Windows"))
                        })
                        .unwrap_or(&releases[0]);
                    let Some(app_id) = rel["appId"].as_str().filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    let ns = g["namespace"].as_str().unwrap_or("");
                    let images = g["keyImages"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                    let cover = images
                        .iter()
                        .find(|i| {
                            i["type"].as_str().is_some_and(|t| {
                                t.eq_ignore_ascii_case("DieselGameBoxTall")
                                    || t.eq_ignore_ascii_case("OfferImageTall")
                            })
                        })
                        .or_else(|| images.first())
                        .and_then(|i| i["url"].as_str());
                    let hero = images
                        .iter()
                        .find(|i| {
                            i["type"].as_str().is_some_and(|t| {
                                t.eq_ignore_ascii_case("DieselGameBox")
                                    || t.eq_ignore_ascii_case("OfferImageWide")
                            })
                        })
                        .and_then(|i| i["url"].as_str());
                    let clean_title = title.strip_suffix('?').unwrap_or(title);
                    let epic_target = [ns, gid, app_id]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("%3A");
                    records.push(json!({
                        "id": format!("epic:{app_id}"),
                        "appId": app_id,
                        "title": clean_title,
                        "source": "Epic Games",
                        "installed": false,
                        "origin": "offline-entitlement",
                        "catalogNote": "Epic offline account catalog. Sign in to refresh the complete online library.",
                        "cover": cover,
                        "hero": hero,
                        "launch": format!("com.epicgames.launcher://apps/{epic_target}?action=launch&silent=true"),
                        "installUrl": "com.epicgames.launcher://store/library"
                    }));
                }
            }
        }
    }

    // 2) Legendary / Heroic metadata
    let mut leg_roots = Vec::new();
    if let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        leg_roots.push(profile.join(".config/legendary"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
        leg_roots.push(appdata.join("heroic/legendaryConfig/legendary"));
    }
    for root in leg_roots {
        let installed: Value = safe_read(&root.join("installed.json"), 8 * 1024 * 1024)
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_else(|| json!({}));
        let Ok(meta_files) = fs::read_dir(root.join("metadata")) else {
            continue;
        };
        for e in meta_files.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let Some(bytes) = safe_read(&p, 2 * 1024 * 1024) else {
                continue;
            };
            let Ok(g) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            let (Some(app_name), Some(app_title)) =
                (g["app_name"].as_str(), g["app_title"].as_str())
            else {
                continue;
            };
            if g["metadata"]["mainGameItem"].is_object() {
                continue;
            }
            let loc = installed[app_name]["install_path"].as_str();
            let cover = g["metadata"]["keyImages"]
                .as_array()
                .and_then(|imgs| {
                    imgs.iter().find(|x| {
                        x["type"].as_str().is_some_and(|t| {
                            t.eq_ignore_ascii_case("DieselGameBoxTall")
                                || t.eq_ignore_ascii_case("OfferImageTall")
                        })
                    })
                })
                .and_then(|x| x["url"].as_str())
                .filter(|u| u.starts_with("https://"));
            let ns = g["metadata"]["namespace"].as_str().unwrap_or("");
            let id = g["metadata"]["id"].as_str().unwrap_or("");
            let is_installed = loc.is_some_and(|p| Path::new(p).is_dir());
            let epic_target = [ns, id, app_name]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("%3A");
            records.push(json!({
                "id": format!("epic:{app_name}"),
                "appId": app_name,
                "title": app_title,
                "source": "Epic Games",
                "origin": "catalog",
                "installed": is_installed,
                "location": loc,
                "cover": cover,
                "launch": format!("com.epicgames.launcher://apps/{epic_target}?action=launch&silent=true"),
                "installUrl": "com.epicgames.launcher://library"
            }));
        }
    }
    records
}

#[cfg(windows)]
fn parse_shortcut_args(raw: &str) -> Option<Vec<String>> {
    use windows_sys::Win32::{Foundation::LocalFree, UI::Shell::CommandLineToArgvW};

    const MAX_RAW_CHARS: usize = 16_384;
    const MAX_ARG_CHARS: usize = 2_048;
    const MAX_ARGS: i32 = 64;
    if raw.len() > MAX_RAW_CHARS * 4
        || raw.encode_utf16().count() > MAX_RAW_CHARS
        || raw.contains('\0')
    {
        return None;
    }
    // The first token follows executable quoting rules, so prepend a placeholder.
    let command = wide(&format!("orbit-shortcut.exe {raw}"));
    let mut count = 0;
    let argv = unsafe { CommandLineToArgvW(command.as_ptr(), &mut count) };
    if argv.is_null() {
        return None;
    }
    let args = (1..=MAX_ARGS + 1).contains(&count).then(|| {
        // The parser provides count pointers to null-terminated UTF-16 arguments.
        unsafe { std::slice::from_raw_parts(argv.add(1), (count - 1) as usize) }
            .iter()
            .map(|&arg| {
                let len = (0..=MAX_ARG_CHARS).find(|&index| unsafe { *arg.add(index) } == 0)?;
                String::from_utf16(unsafe { std::slice::from_raw_parts(arg, len) }).ok()
            })
            .collect()
    });
    unsafe { LocalFree(argv.cast()) };
    args.flatten()
}

#[cfg(windows)]
fn resolve_lnk(lnk_path: &Path) -> Option<(String, Option<String>, Option<String>)> {
    use std::ffi::c_void;
    // COM IShellLinkW + IPersistFile in STA to read launch metadata without PowerShell.
    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }
    const CLSID_SHELL_LINK: Guid = Guid {
        data1: 0x00021401,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_ISHELL_LINK_W: Guid = Guid {
        data1: 0x000214F9,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IPERSIST_FILE: Guid = Guid {
        data1: 0x0000010b,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, coinit: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            p_unk_outer: *mut c_void,
            clsctx: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
    }
    type QueryInterfaceFn = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;
    type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
    type PersistLoadFn = unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32;
    type GetPathFn = unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> i32;
    type GetStringFn = unsafe extern "system" fn(*mut c_void, *mut u16, i32) -> i32;

    let co_init = unsafe { CoInitializeEx(std::ptr::null_mut(), 0x2) };
    struct CoGuard(bool);
    impl Drop for CoGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let _co = CoGuard(co_init == 0 || co_init == 1);
    let mut link_ptr: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_SHELL_LINK,
            std::ptr::null_mut(),
            1, /* CLSCTX_INPROC_SERVER */
            &IID_ISHELL_LINK_W,
            &mut link_ptr,
        )
    };
    if hr < 0 || link_ptr.is_null() {
        return None;
    }
    struct ComPtr(*mut c_void);
    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let vtable = *(self.0 as *const *const usize);
                    let release: ReleaseFn = std::mem::transmute(*vtable.add(2));
                    release(self.0);
                }
            }
        }
    }
    let link = ComPtr(link_ptr);
    let mut persist_ptr: *mut c_void = std::ptr::null_mut();
    unsafe {
        let vtable = *(link.0 as *const *const usize);
        let qi: QueryInterfaceFn = std::mem::transmute(*vtable);
        if qi(link.0, &IID_IPERSIST_FILE, &mut persist_ptr) < 0 || persist_ptr.is_null() {
            return None;
        }
    }
    let persist = ComPtr(persist_ptr);
    let path_w = wide(lnk_path.to_str()?);
    unsafe {
        let pv = *(persist.0 as *const *const usize);
        let load: PersistLoadFn = std::mem::transmute(*pv.add(5));
        if load(persist.0, path_w.as_ptr(), 0 /* STGM_READ */) < 0 {
            return None;
        }
        let sv = *(link.0 as *const *const usize);
        let get_path: GetPathFn = std::mem::transmute(*sv.add(3));
        let get_working_directory: GetStringFn = std::mem::transmute(*sv.add(8));
        let get_args: GetStringFn = std::mem::transmute(*sv.add(10));
        let mut target_buf = [0u16; 1024];
        let mut find_data = [0u8; 600]; // >= WIN32_FIND_DATAW size
        if get_path(link.0, target_buf.as_mut_ptr(), 1024, find_data.as_mut_ptr().cast(), 0) < 0 {
            return None;
        }
        let t_len = target_buf.iter().position(|&c| c == 0).unwrap_or(0);
        let target = String::from_utf16_lossy(&target_buf[..t_len]);
        if target.is_empty() {
            return None;
        }
        let read_string = |get: GetStringFn, buf: &mut [u16]| {
            if get(link.0, buf.as_mut_ptr(), buf.len() as i32) < 0 {
                return None;
            }
            let len = buf.iter().position(|&c| c == 0)?;
            String::from_utf16(&buf[..len]).ok()
        };
        let mut buf = vec![0u16; 32_768];
        let args = read_string(get_args, &mut buf);
        buf.fill(0);
        let working_directory = read_string(get_working_directory, &mut buf)
            .filter(|cwd| !cwd.is_empty());
        Some((target, args, working_directory))
    }
}

fn collect_lnk_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 || out.len() >= 1024 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_lnk_files(&p, depth + 1, out);
        } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
            out.push(p);
        }
    }
}

#[cfg(any(windows, test))]
fn riot_product_root(root: &str, product: &str) -> bool {
    root.split(['\\', '/']).any(|part| {
        part.eq_ignore_ascii_case(product)
            || (product == "league_of_legends" && part.eq_ignore_ascii_case("League of Legends"))
    })
}

#[cfg(any(windows, test))]
fn riot_client_for_shortcut<'a>(
    installs: &'a Value,
    product: &str,
    shortcut_target: &'a str,
    is_file: impl Fn(&str) -> bool,
) -> Option<&'a str> {
    let is_client = |path: &str| {
        path.rsplit(['\\', '/'])
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case("RiotClientServices.exe"))
    };
    if !is_client(shortcut_target) {
        return None;
    }
    let associated = installs["associated_client"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(root, _)| riot_product_root(root, product))
        .filter_map(|(_, client)| client.as_str());
    associated
        .chain(installs["rc_default"].as_str())
        .chain(installs["rc_live"].as_str())
        .chain(std::iter::once(shortcut_target))
        .find(|path| is_client(path) && is_file(path))
}

fn discover_shortcuts() -> Vec<Value> {
    let mut records = Vec::new();
    #[cfg(windows)]
    {
        static MATCH_NAME: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)Endfield|Arknights|VALORANT|League of Legends|Genshin|Star Rail|Zenless|Minecraft|Roblox Player|^Roblox$|Wuthering|Tower of Fantasy|Honkai|Warframe|Path of Exile|r2modman|CurseForge|Prism Launcher|Modrinth App").unwrap()
        });
        static SKIP_NAME: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)Uninstall|Studio").unwrap()
        });
        static LAUNCHER_EXE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)launcher|hoyoplay|gryphlink|riotclient|eadesktop|galaxyclient|ubisoftconnect").unwrap()
        });
        static DIRECT_ARG: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)--launch-product=|--launch-game(?:=|\s)|--game(?:-id)?(?:=|\s)|-applaunch\s").unwrap()
        });

        let mut dirs = Vec::new();
        if let Some(pd) = std::env::var_os("ProgramData").map(PathBuf::from) {
            dirs.push(pd.join(r"Microsoft\Windows\Start Menu\Programs"));
        }
        if let Some(ad) = std::env::var_os("APPDATA").map(PathBuf::from) {
            dirs.push(ad.join(r"Microsoft\Windows\Start Menu\Programs"));
        }
        if let Some(up) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            dirs.push(up.join("Desktop"));
        }
        if let Some(pub_dir) = std::env::var_os("PUBLIC").map(PathBuf::from) {
            dirs.push(pub_dir.join("Desktop"));
        }
        let riot_installs: Value = std::env::var_os("ProgramData")
            .map(|p| PathBuf::from(p).join("Riot Games/RiotClientInstalls.json"))
            .and_then(|p| safe_read(&p, 1024 * 1024))
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or(Value::Null);

        let mut lnk_files = Vec::new();
        for d in dirs {
            collect_lnk_files(&d, 0, &mut lnk_files);
        }
        let mut seen = HashSet::new();
        for lnk in lnk_files {
            let Some(stem) = lnk.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if !MATCH_NAME.is_match(stem) || SKIP_NAME.is_match(stem) {
                continue;
            }
            let Some((target, args, working_directory)) = resolve_lnk(&lnk) else {
                continue;
            };
            let lower_stem = stem.to_ascii_lowercase();
            let product = if lower_stem.contains("valorant") {
                Some("valorant")
            } else if lower_stem.contains("league of legends") {
                Some("league_of_legends")
            } else {
                None
            };
            let riot_launch = product.and_then(|product| {
                riot_client_for_shortcut(&riot_installs, product, &target, |path| {
                    Path::new(path).is_file()
                })
                .map(|client| (product, client))
            });
            let target = riot_launch.map_or(target.as_str(), |(_, client)| client);
            let target_path = Path::new(target);
            if !target.to_ascii_lowercase().ends_with(".exe") || !target_path.is_file() {
                continue;
            }
            let file_base = target_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            let tool = tool_name(stem).or_else(|| {
                (stem.eq_ignore_ascii_case("Minecraft Launcher")
                    || file_base.eq_ignore_ascii_case("MinecraftLauncher.exe"))
                .then_some("Minecraft Launcher")
            });
            let title = if let Some(t) = tool {
                t
            } else if lower_stem == "minecraft" || lower_stem == "minecraft launcher" {
                "Minecraft"
            } else if lower_stem.contains("endfield") {
                "Arknights: Endfield"
            } else if lower_stem.starts_with("roblox") {
                "Roblox"
            } else {
                stem
            };
            let t_lower = target.to_ascii_lowercase();
            let source = if t_lower.contains("gryph") {
                "GRYPHLINK"
            } else if riot_launch.is_some() || t_lower.contains("riot") {
                "Riot Games"
            } else if lower_stem.contains("minecraft") {
                "Minecraft"
            } else if lower_stem.contains("roblox") {
                "Roblox"
            } else if lower_stem.contains("genshin")
                || lower_stem.contains("honkai")
                || lower_stem.contains("star rail")
                || lower_stem.contains("zenless")
            {
                "HoYoPlay"
            } else {
                "Standalone"
            };
            let id = format!("shortcut:{source}:{title}");
            if !seen.insert(id.clone()) {
                continue;
            }
            let game_exe = !LAUNCHER_EXE.is_match(file_base)
                && !file_base.to_ascii_lowercase().contains("unins")
                && !file_base.to_ascii_lowercase().contains("setup");
            let shortcut_game_target = riot_launch.is_some()
                || game_exe
                || args.as_deref().is_some_and(|args| DIRECT_ARG.is_match(args));
            let loc = target_path
                .parent()
                .and_then(Path::to_str)
                .unwrap_or_default();

            let mut direct_launch = Value::Null;
            let mut extra_exes: Vec<String> = Vec::new();
            if let Some((product, riot_client)) = riot_launch {
                direct_launch = json!({
                    "file": riot_client,
                    "args": [format!("--launch-product={product}"), "--launch-patchline=live"]
                });
                if let Some(assoc) = riot_installs["associated_client"].as_object() {
                    for root in assoc.keys().filter(|root| riot_product_root(root, product)) {
                        collect_game_exes_bounded(Path::new(root), 3, &mut extra_exes);
                    }
                }
                if extra_exes.is_empty()
                    && let Some(riot_root) = Path::new(riot_client).parent().and_then(Path::parent)
                {
                    let guess = if product == "valorant" {
                        riot_root.join("VALORANT").join("live")
                    } else {
                        riot_root.join("League of Legends")
                    };
                    if guess.is_dir() {
                        collect_game_exes_bounded(&guess, 3, &mut extra_exes);
                    }
                }
            }
            let standalone_launcher_exe = !game_exe
                && direct_launch.is_null()
                && matches!(source, "HoYoPlay" | "GRYPHLINK" | "Minecraft")
                && target_path.is_file();
            let direct_shortcut = game_exe || standalone_launcher_exe || tool.is_some();
            if riot_launch.is_none() && direct_shortcut {
                direct_launch = args
                    .as_deref()
                    .and_then(parse_shortcut_args)
                    .map_or(Value::Null, |parsed_args| json!({
                        "file": target,
                        "args": parsed_args,
                        "cwd": working_directory,
                    }));
            }
            records.push(json!({
                "id": id,
                "title": title,
                "source": source,
                "origin": "shortcut",
                "installed": tool.is_some() || game_exe || !extra_exes.is_empty() || standalone_launcher_exe,
                "executable": if direct_shortcut && !direct_launch.is_null() { json!(target) } else { Value::Null },
                "gameExecutables": if extra_exes.is_empty() { Value::Null } else { json!(extra_exes) },
                "kind": if tool.is_some() { json!("tool") } else { Value::Null },
                "launcherAvailable": true,
                "shortcutGameTarget": shortcut_game_target,
                "shortcut": lnk.to_string_lossy().into_owned(),
                "launcherExecutable": target,
                "location": loc,
                "directLaunch": direct_launch,
                "directLaunchAvailable": !direct_launch.is_null(),
                "catalogNote": "Game-specific shortcut detected. Opens the original launcher, which checks installation and updates.",
            }));
        }
    }
    records
}

fn collect_game_exes_bounded(dir: &Path, depth: u8, out: &mut Vec<String>) {
    if out.len() >= 12 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= 12 {
            break;
        }
        let path = entry.path();
        if path.is_file() {
            if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            {
                let low = stem.to_ascii_lowercase();
                if !low.contains("crash")
                    && !low.contains("unins")
                    && !low.contains("setup")
                    && !low.contains("redist")
                    && !low.contains("bootstrap")
                    && !low.contains("riotclient")
                    && !low.contains("cef")
                    && let Some(s) = path.to_str()
                {
                    let cleaned = s.to_owned();
                    if !out.contains(&cleaned) {
                        out.push(cleaned);
                    }
                }
            }
        } else if depth > 0 && path.is_dir() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !matches!(
                name.as_str(),
                "content" | "paks" | "movies" | "logs" | "saved" | "engine" | "plugins" | "config"
            ) {
                collect_game_exes_bounded(&path, depth - 1, out);
            }
        }
    }
}

fn discover_minecraft_uwp() -> Vec<Value> {
    let mut records = Vec::new();
    #[cfg(windows)]
    {
        let subkey = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Families";
        let Some(root_key) = open_reg_key(HKEY_CURRENT_USER, subkey) else {
            return records;
        };
        for family in enum_subkeys(root_key.0) {
            let is_bedrock = family.starts_with("Microsoft.MinecraftUWP_");
            let is_launcher = family.starts_with("Microsoft.4297127D64EC6_");
            if !is_bedrock && !is_launcher {
                continue;
            }
            let Some((_, suffix)) = family.split_once('_') else {
                continue;
            };
            if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_alphanumeric()) {
                continue;
            }
            let app_id = if is_bedrock {
                format!("{family}!App")
            } else {
                format!("{family}!Minecraft")
            };
            records.push(json!({
                "id": format!("minecraft:windows:{app_id}"),
                "title": if is_bedrock { "Minecraft for Windows" } else { "Minecraft Launcher" },
                "source": "Minecraft",
                "kind": if is_bedrock { "game" } else { "tool" },
                "origin": "windows-app",
                "installed": is_bedrock,
                "launcherAvailable": !is_bedrock,
                "windowsAppId": app_id,
                "installUrl": "https://www.minecraft.net/download/",
                "catalogNote": if is_bedrock {
                    "Installed Minecraft Windows application."
                } else {
                    "Minecraft Launcher detected. This does not verify ownership of a Minecraft edition."
                }
            }));
        }
    }
    records
}

pub fn discover_additional() -> Vec<Value> {
    let uninstall = read_uninstall_entries();
    let mut records = discover_registry_and_tools(&uninstall);
    records.extend(discover_ubisoft_catalog());
    records.extend(discover_epic_and_legendary_catalogs());
    records.extend(discover_shortcuts());
    records.extend(discover_minecraft_uwp());
    records
}

#[cfg(test)]
mod tests {
    use super::*;

    const STALE: &str = "C:/Old Riot Client/RiotClientServices.exe";
    const LIVE: &str = "D:/Riot Client/RiotClientServices.exe";
    const ASSOCIATED: &str = "F:/Riot Client/RiotClientServices.exe";

    #[cfg(windows)]
    #[test]
    fn shortcut_args_preserve_quoting_and_backslashes() {
        assert_eq!(
            parse_shortcut_args(r#"--name "Game Profile" "" "C:\A Folder\\" quote\"here"#),
            Some(
                ["--name", "Game Profile", "", "C:\\A Folder\\", "quote\"here"]
                    .map(str::to_owned)
                    .to_vec()
            )
        );
    }

    #[cfg(windows)]
    #[test]
    fn shortcut_args_reject_overlong_and_malformed_input() {
        assert_eq!(parse_shortcut_args(""), Some(Vec::new()));
        assert_eq!(parse_shortcut_args("before\0after"), None);
        assert_eq!(parse_shortcut_args(&"x".repeat(2_049)), None);
        assert_eq!(parse_shortcut_args(&"x ".repeat(65)), None);
        assert_eq!(parse_shortcut_args(&" ".repeat(16_385)), None);
    }

    #[test]
    fn riot_client_uses_live_when_default_is_stale() {
        let installs = json!({"rc_default": STALE, "rc_live": LIVE});
        assert_eq!(
            riot_client_for_shortcut(&installs, "valorant", ASSOCIATED, |path| {
                [LIVE, ASSOCIATED].contains(&path)
            }),
            Some(LIVE)
        );
    }

    #[test]
    fn riot_client_prefers_the_requested_games_association() {
        let installs = json!({
            "rc_default": LIVE,
            "associated_client": {
                "D:/Riot Games/League of Legends": LIVE,
                "E:/Riot Games/VALORANT/live": ASSOCIATED,
            },
        });
        assert_eq!(
            riot_client_for_shortcut(&installs, "valorant", LIVE, |path| {
                [LIVE, ASSOCIATED].contains(&path)
            }),
            Some(ASSOCIATED)
        );
    }

    #[test]
    fn riot_client_can_repair_a_stale_shortcut_target() {
        let installs = json!({"rc_default": LIVE});
        assert_eq!(
            riot_client_for_shortcut(&installs, "valorant", STALE, |path| path == LIVE),
            Some(LIVE)
        );
    }

    #[test]
    fn riot_client_is_unavailable_if_only_game_binary_exists() {
        let shipping = "E:/VALORANT/live/ShooterGame/Binaries/Win64/VALORANT-Win64-Shipping.exe";
        let installs = json!({
            "rc_default": STALE,
            "rc_live": shipping,
            "associated_client": {"E:/VALORANT/live": shipping},
        });
        assert_eq!(
            riot_client_for_shortcut(&installs, "valorant", STALE, |path| path == shipping),
            None
        );
    }
}

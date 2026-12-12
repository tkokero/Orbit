//! Read-only launcher manifest discovery. A manifest can prove an installation,
//! but it cannot establish account ownership.
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    iter::Peekable,
    path::{Component, Path, PathBuf},
    str::Chars,
    sync::LazyLock,
};

const VDF_LIMIT: u64 = 4 * 1024 * 1024;
const ITEM_LIMIT: u64 = 2 * 1024 * 1024;
const SCAN_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ENTRIES: usize = 50_000;
const MAX_RECORDS: usize = 10_000;
const MAX_LIBRARIES: usize = 128;
const MAX_WARNINGS: usize = 32;
const MAX_SAFE_NUMBER: u64 = (1 << 53) - 1;
const COVER_HOST: &str = "https://cdn.akamai.steamstatic.com/steam/apps";

#[derive(Debug, Default)]
pub struct DiscoveryResult {
    pub records: Vec<Value>,
    pub warnings: Vec<String>,
}

struct Scan {
    result: DiscoveryResult,
    bytes: u64,
    entries: usize,
}

impl Scan {
    fn warn(&mut self, message: String) {
        match self.result.warnings.len() {
            0..MAX_WARNINGS => self.result.warnings.push(message),
            MAX_WARNINGS => self
                .result
                .warnings
                .push("Additional discovery warnings omitted.".into()),
            _ => {}
        }
    }

    fn read(&mut self, path: &Path, limit: u64) -> io::Result<Vec<u8>> {
        let meta = fs::symlink_metadata(path)?;
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Linked manifest.",
            ));
        }
        if !meta.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Not a regular manifest.",
            ));
        }
        let limit = limit.min(self.bytes);
        if meta.len() > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Manifest exceeds its read limit.",
            ));
        }
        let mut bytes = Vec::new();
        File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
        self.bytes = self.bytes.saturating_sub(bytes.len() as u64);
        if bytes.len() as u64 > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Manifest exceeds its read limit.",
            ));
        }
        Ok(bytes)
    }

    fn full(&self) -> bool {
        self.entries == MAX_ENTRIES || self.bytes == 0 || self.result.records.len() == MAX_RECORDS
    }

    fn manifests(
        &mut self,
        folder: &Path,
        label: &str,
        mut read: impl FnMut(&mut Self, &Path, &str) -> Result<Option<Value>, String>,
    ) {
        let entries = match fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    self.warn(format!("{label} manifest folder: {error}"));
                }
                return;
            }
        };
        for entry in entries {
            if self.full() {
                break;
            }
            self.entries += 1;
            let Ok(entry) = entry else {
                self.warn(format!(
                    "Could not read an entry in the {label} manifest folder."
                ));
                continue;
            };
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            match read(self, &entry.path(), name) {
                Ok(Some(record)) => self.result.records.push(record),
                Ok(None) => {}
                Err(error) => self.warn(format!("{label} manifest: {error}")),
            }
        }
    }
}

/// Scan explicitly configured locations. Steam's root contains `steamapps` and
/// may declare additional absolute Steam libraries in `libraryfolders.vdf`.
/// Epic's path is its launcher manifests directory. Missing sources are normal.
pub fn scan_installed_manifests(
    steam_root: Option<&Path>,
    epic_manifests: Option<&Path>,
) -> DiscoveryResult {
    scan_installed_manifests_with_libraries(steam_root, &[], epic_manifests)
}

/// Scan configured Steam/Epic locations plus additional discovered Steam library roots.
pub fn scan_installed_manifests_with_libraries(
    steam_root: Option<&Path>,
    extra_steam_libraries: &[PathBuf],
    epic_manifests: Option<&Path>,
) -> DiscoveryResult {
    let mut scan = Scan {
        result: DiscoveryResult::default(),
        bytes: SCAN_BYTES,
        entries: 0,
    };
    if steam_root.is_some() || !extra_steam_libraries.is_empty() {
        scan_steam_with_libraries(&mut scan, steam_root, extra_steam_libraries);
    }
    if let Some(folder) = epic_manifests.filter(|_| !scan.full()) {
        scan.manifests(folder, "Epic Games", epic_record);
    }
    if scan.full() {
        scan.warn("Launcher discovery reached its scan limit.".into());
    }
    scan.result
}

#[derive(Debug)]
enum Token {
    Word(String),
    Open,
    Close,
}

fn next_token(chars: &mut Peekable<Chars<'_>>) -> Result<Option<Token>, &'static str> {
    while let Some(first) = chars.next() {
        match first {
            c if c.is_whitespace() || c == '\u{feff}' => continue,
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '{' => return Ok(Some(Token::Open)),
            '}' => return Ok(Some(Token::Close)),
            '"' => {
                let mut word = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => return Ok(Some(Token::Word(word))),
                        '\\' => {
                            let next = chars.next().ok_or("Truncated VDF escape.")?;
                            if !matches!(next, '\\' | '"') {
                                word.push('\\');
                            }
                            word.push(next);
                        }
                        c => word.push(c),
                    }
                }
                return Err("Unterminated VDF string.");
            }
            c => {
                let mut word = String::from(c);
                while let Some(c) =
                    chars.next_if(|c| !c.is_whitespace() && !matches!(c, '{' | '}' | '"'))
                {
                    word.push(c);
                }
                return Ok(Some(Token::Word(word)));
            }
        }
    }
    Ok(None)
}

fn vdf_object(chars: &mut Peekable<Chars<'_>>, depth: usize) -> Result<Value, &'static str> {
    if depth > 40 {
        return Err("VDF nesting exceeds its limit.");
    }
    let mut values = Map::new();
    loop {
        let key = match next_token(chars)? {
            Some(Token::Word(key)) => key,
            Some(Token::Close) if depth > 0 => break,
            None if depth == 0 => break,
            _ => return Err("Expected VDF key or end of object."),
        };
        let value = match next_token(chars)? {
            Some(Token::Word(value)) => Value::String(value),
            Some(Token::Open) => vdf_object(chars, depth + 1)?,
            _ => return Err("Expected VDF value."),
        };
        values.insert(key, value);
    }
    Ok(Value::Object(values))
}

pub fn parse_vdf(bytes: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    vdf_object(&mut text.chars().peekable(), 0).map_err(str::to_string)
}

pub fn field<'a>(v: &'a Value, key: &str) -> &'a Value {
    match v.as_object() {
        Some(map) => map
            .get(key)
            .or_else(|| {
                map.iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(key))
                    .map(|(_, value)| value)
            })
            .unwrap_or(&Value::Null),
        None => &Value::Null,
    }
}

fn number(value: &Value) -> u64 {
    value
        .as_u64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|&n| n <= MAX_SAFE_NUMBER)
        .unwrap_or(0)
}

fn decimal_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 20 && value.bytes().all(|b| b.is_ascii_digit())
}

fn bounded_text(value: &Value, limit: usize) -> Option<&str> {
    value
        .as_str()
        .filter(|s| s.len() <= limit && !s.trim().is_empty() && !s.contains('\0'))
}

fn safe_relative(value: &str) -> Option<PathBuf> {
    if value.trim().is_empty() || value.contains([':', '\0']) {
        return None;
    }
    let path = PathBuf::from(value.replace('\\', "/"));
    let valid = path
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
        && path
            .components()
            .any(|part| matches!(part, Component::Normal(_)));
    valid.then_some(path)
}

fn scan_steam_with_libraries(scan: &mut Scan, root: Option<&Path>, extra_libraries: &[PathBuf]) {
    let mut libraries: Vec<(PathBuf, bool)> = Vec::new();
    if let Some(root) = root.filter(|r| r.is_dir()) {
        libraries.push((root.to_path_buf(), true));
        match scan.read(&root.join("steamapps/libraryfolders.vdf"), VDF_LIMIT) {
            Ok(bytes) => match parse_vdf(&bytes) {
                Ok(config) => {
                    if let Some(entries) = field(&config, "libraryfolders").as_object() {
                        let paths = entries
                            .iter()
                            .filter(|(key, _)| decimal_id(key))
                            .filter_map(|(_, value)| {
                                let path = Path::new(
                                    value.as_str().or_else(|| field(value, "path").as_str())?,
                                );
                                path.is_absolute().then_some(path)
                            });
                        for path in paths {
                            if libraries.len() == MAX_LIBRARIES {
                                scan.warn("Steam library list reached its scan limit.".into());
                                break;
                            }
                            libraries.push((path.to_path_buf(), true));
                        }
                    }
                }
                Err(error) => scan.warn(format!("Steam library folders: {error}")),
            },
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                scan.warn(format!("Steam library folders: {error}"));
            }
            _ => {}
        }
    }
    for extra in extra_libraries {
        if libraries.len() == MAX_LIBRARIES {
            break;
        }
        if extra.is_absolute() && extra.join("steamapps").is_dir() {
            libraries.push((extra.clone(), false));
        }
    }
    let mut seen = HashSet::new();
    for (library, configured) in libraries {
        if scan.full() {
            break;
        }
        let identity = fs::canonicalize(&library).unwrap_or_else(|_| library.clone());
        if !seen.insert(identity) {
            continue;
        }
        let folder = library.join("steamapps");
        if !folder.is_dir() {
            if configured {
                scan.warn("A Steam library drive is unavailable.".into());
            }
            continue;
        }
        scan.manifests(&folder, "Steam", steam_record);
    }
}

fn dir_has_runnable_exe(dir: &Path) -> bool {
    let mut queue = vec![(dir.to_path_buf(), 0usize)];
    let mut visited = 0usize;
    while let Some((current, depth)) = queue.pop() {
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > 128 {
                return false;
            }
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if depth < 2 {
                    let name = entry.file_name();
                    let lower = name.to_string_lossy().to_ascii_lowercase();
                    if !matches!(lower.as_str(), "_commonredist" | "redist" | "directx" | "__pycache__") {
                        queue.push((path, depth + 1));
                    }
                }
                continue;
            }
            if meta.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if !name.starts_with("unins")
                    && !name.starts_with("vcredist")
                    && !name.starts_with("vc_redist")
                    && !name.starts_with("dxsetup")
                    && !name.starts_with("dotnet")
                {
                    return true;
                }
            }
        }
    }
    false
}

fn steam_record(scan: &mut Scan, path: &Path, name: &str) -> Result<Option<Value>, String> {
    let Some(id) = name
        .strip_prefix("appmanifest_")
        .and_then(|s| s.strip_suffix(".acf"))
    else {
        return Ok(None);
    };
    if !decimal_id(id) || id == "228980" {
        return Ok(None);
    }
    let data = parse_vdf(&scan.read(path, VDF_LIMIT).map_err(|e| e.to_string())?)?;
    let app = field(&data, "AppState");
    if field(app, "appid").as_str() != Some(id) {
        return Err("App ID does not match its manifest filename.".into());
    }
    let raw_title = bounded_text(field(app, "name"), 1024).ok_or("Missing game name.")?;
    let relative = bounded_text(field(app, "installdir"), 1024).and_then(safe_relative);
    let placeholder = format!("appid_{id}");
    let recovered = raw_title.eq_ignore_ascii_case(&placeholder);
    let title = if recovered {
        relative
            .as_ref()
            .and_then(|dir| dir.file_name())
            .and_then(|name| name.to_str())
            .filter(|name| !name.eq_ignore_ascii_case(&placeholder))
            .unwrap_or(raw_title)
    } else {
        raw_title
    };
    let common = path
        .parent()
        .ok_or("Missing Steam library path.")?
        .join("common");
    let location = relative.as_ref().map(|dir| common.join(dir));
    let flags = number(field(app, "StateFlags"));
    let installed = location
        .as_deref()
        .is_some_and(|dir| dir.is_dir() && (flags & 4 != 0 || dir_has_runnable_exe(dir)));
    let last_played = number(field(app, "LastPlayed")).saturating_mul(1000);
    let manifest = path.to_str().ok_or("Manifest path is not valid Unicode.")?;
    let location = location.as_deref().and_then(Path::to_str);
    Ok(Some(json!({
        "id":format!("steam:{id}"), "appId":id, "title":title, "source":"Steam",
        "legacyTitle":recovered.then_some(raw_title),
        "origin":"scan", "installed":installed, "location":location, "manifestFile":manifest,
        "installationProgress":steam_progress(app, flags, location.as_deref()),
        "lastPlayed":if last_played <= 8_640_000_000_000_000 { last_played } else { 0 },
        "sizeBytes":number(field(app, "SizeOnDisk")),
        "launch":format!("steam://rungameid/{id}"), "installUrl":format!("steam://install/{id}"),
        "cover":format!("{COVER_HOST}/{id}/library_600x900.jpg"),
        "hero":format!("{COVER_HOST}/{id}/library_hero.jpg"),
    })))
}

fn percent_value(done: u64, total: u64) -> Value {
    if total == 0 {
        return Value::Null;
    }
    let clamped = done.min(total);
    if clamped == total {
        return json!(100);
    }
    let whole = (clamped as u128 * 100) / total as u128;
    if (clamped as u128 * 100) % total as u128 == 0 {
        json!(whole as u64)
    } else {
        let hundredths = ((clamped as u128 * 20_000 + total as u128) / (2 * total as u128))
            .max(u128::from(clamped > 0))
            .min(9999);
        json!((hundredths as f64) / 100.0)
    }
}

fn steam_progress(app: &Value, flags: u64, destination: Option<&str>) -> Value {
    let active = flags & (256 | 1024) != 0;
    let paused = flags & 512 != 0;
    if !active && !paused && flags & 4 != 0 && flags & 2 == 0 {
        return Value::Null;
    }
    let prefix = if paused {
        "Paused · "
    } else if active {
        ""
    } else {
        "Queued · "
    };
    let dl_total = number(field(app, "BytesToDownload"));
    let dl_done = number(field(app, "BytesDownloaded")).min(dl_total);
    let stg_total = number(field(app, "BytesToStage"));
    let stg_done = number(field(app, "BytesStaged")).min(stg_total);
    let install_percent = (stg_total > 0).then(|| percent_value(stg_done, stg_total));
    let allocating = flags & 256 != 0 && dl_done == 0;
    let verifying = flags & (65536 | 131072) != 0;

    let mut total_seen = false;
    for (phase, size, complete) in [
        ("Download", "BytesToDownload", "BytesDownloaded"),
        ("Installing", "BytesToStage", "BytesStaged"),
    ] {
        let total = number(field(app, size));
        let done = number(field(app, complete)).min(total);
        total_seen |= total > 0;
        if done < total {
            let percent = percent_value(done, total);
            let (stage, stage_label) = if paused {
                ("paused", "Download paused")
            } else if !active {
                ("queued", "Waiting in queue")
            } else if verifying {
                ("verifying", "Verifying game files")
            } else if allocating {
                ("allocating", "Allocating disk space")
            } else if phase == "Installing" {
                ("installing", "Unpacking and installing files")
            } else {
                ("downloading", "Downloading game files")
            };
            let mut obj = json!({
                "phase": format!("{prefix}{phase}"),
                "done": done,
                "total": total,
                "percent": percent,
                "active": active && !paused,
                "paused": paused,
                "queued": !active && !paused,
                "stage": stage,
                "stageLabel": stage_label,
                "confirmed": true,
                "telemetrySource": "steam_manifest",
                "stateFlags": flags,
            });
            if dl_total > 0 {
                obj["downloadedBytes"] = json!(dl_done);
                obj["downloadTotalBytes"] = json!(dl_total);
            }
            if stg_total > 0 {
                obj["installedBytes"] = json!(stg_done);
                obj["installTotalBytes"] = json!(stg_total);
                if let Some(p) = &install_percent {
                    obj["installPercent"] = p.clone();
                }
            }
            if verifying && stg_total > 0 {
                obj["verificationPercent"] = percent_value(stg_done, stg_total);
            }
            if let Some(dest) = destination.filter(|s| !s.is_empty()) {
                obj["destination"] = json!(dest);
            }
            return obj;
        }
    }
    if flags & 4 == 0 {
        let phase = if total_seen {
            "Finalizing"
        } else {
            "Installation pending"
        };
        let (stage, stage_label) = if paused {
            ("paused", "Download paused")
        } else if verifying {
            ("verifying", "Verifying game files")
        } else if total_seen {
            ("finalizing", "Finalizing installation")
        } else {
            ("preparing", "Preparing download")
        };
        let mut obj = json!({
            "phase": phase,
            "percent": Value::Null,
            "active": active && !paused,
            "paused": paused,
            "queued": !active && !paused,
            "stage": stage,
            "stageLabel": stage_label,
            "confirmed": true,
            "telemetrySource": "steam_manifest",
            "stateFlags": flags,
        });
        if let Some(dest) = destination.filter(|s| !s.is_empty()) {
            obj["destination"] = json!(dest);
        }
        return obj;
    }
    Value::Null
}

fn epic_record(scan: &mut Scan, path: &Path, name: &str) -> Result<Option<Value>, String> {
    if !name.ends_with(".item") {
        return Ok(None);
    }
    let bytes = scan.read(path, ITEM_LIMIT).map_err(|e| e.to_string())?;
    let data: Value =
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
            .map_err(|e| e.to_string())?;
    let (Some(id), Some(title)) = (
        bounded_text(&data["AppName"], 512),
        bounded_text(&data["DisplayName"], 1024),
    ) else {
        return Ok(None);
    };
    if data["MainGameAppName"]
        .as_str()
        .is_some_and(|parent| !parent.is_empty() && parent != id)
    {
        return Ok(None);
    }
    let location = bounded_text(&data["InstallLocation"], 4096)
        .map(Path::new)
        .filter(|dir| dir.is_absolute());
    let incomplete = data["bIsIncompleteInstall"]
        .as_bool()
        .unwrap_or(!data["bIsIncompleteInstall"].is_null());
    let executable = if incomplete {
        None
    } else {
        location.and_then(|root| epic_executable(root, &data["LaunchExecutable"]))
    };
    let namespace = bounded_text(&data["CatalogNamespace"], 512);
    let item = bounded_text(&data["CatalogItemId"], 512);
    let target = [namespace, item, Some(id)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(":");
    Ok(Some(json!({
        "id":format!("epic:{id}"), "appId":id, "title":title, "source":"Epic Games",
        "origin":"scan", "installed":executable.is_some(), "location":location,
        "manifestFile":path,
        "gameExecutables":executable.into_iter().collect::<Vec<_>>(),
        "installationProgress":if incomplete { json!({"phase":"Installing in Epic Games","percent":null}) } else { Value::Null },
        "sizeBytes":number(&data["InstallSize"]),
        "launch":format!("com.epicgames.launcher://apps/{}?action=launch&silent=true", uri_component(&target)),
        "installUrl":"com.epicgames.launcher://library",
    })))
}

fn epic_executable(root: &Path, value: &Value) -> Option<PathBuf> {
    static HELPER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)unins|setup|installer|crash|helper|update|config|^(?:skse64_loader|minecraftlauncher|curseforge|r2modman|overwolflauncher|overwolf|prismlauncher|modrinthapp|steam|epicgameslauncher|launcher|gryphlink|riotclientservices|riotclientux|ubisoftconnect|upc|battle\.net|eadesktop|ealauncher|gamelauncher|launch|easyanticheat(?:_eos)?|eaanticheat\.gameservicelauncher|start_protected_game|eac_launcher)\.exe$"
    ).expect("valid helper filename pattern")
    });
    let raw = bounded_text(value, 4096)?.trim();
    let raw = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw);
    let candidate = PathBuf::from(raw);
    let path = if candidate.is_absolute() {
        candidate
    } else {
        root.join(safe_relative(raw)?)
    };
    let name = path.file_name()?.to_str()?;
    if !path.extension()?.eq_ignore_ascii_case("exe") || HELPER.is_match(name) {
        return None;
    }
    let canonical_root = fs::canonicalize(root).ok()?;
    let target = fs::canonicalize(path).ok()?;
    if !target.starts_with(&canonical_root) || !target.is_file() {
        return None;
    }
    target.to_str()?;
    #[cfg(windows)]
    if let Some(text) = target.to_str() {
        if let Some(network) = text.strip_prefix(r"\\?\UNC\") {
            return Some(PathBuf::from(format!(r"\\{network}")));
        }
        if let Some(local) = text
            .strip_prefix(r"\\?\")
            .filter(|s| s.as_bytes().get(1) == Some(&b':'))
        {
            return Some(PathBuf::from(local));
        }
    }
    Some(target)
}

fn uri_component(value: &str) -> String {
    use std::fmt::Write;
    let mut escaped = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            escaped.push(char::from(b));
        } else {
            write!(escaped, "%{b:02X}").expect("writing to a String is infallible");
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SERIAL: AtomicUsize = AtomicUsize::new(0);
    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "orbit-discovery-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(fs::canonicalize(path).unwrap())
        }

        fn write(&self, name: &str, contents: &str) {
            let file = self.0.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, contents).unwrap();
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            if self.0.parent() == fs::canonicalize(std::env::temp_dir()).ok().as_deref()
                && self
                    .0
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("orbit-discovery-"))
            {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn steam_libraries_preserve_source_identity_and_progress() {
        let fixture = Temp::new();
        let root = fixture.0.join("Steam");
        let second = fixture.0.join("OtherSteam");
        fixture.write("Steam/steamapps/libraryfolders.vdf", &format!(
            r#""libraryfolders" {{ "0" {:?} "1" {{ "path" {:?} "apps" {{ "456" "100" }} }} }} "#,
            root.to_str().unwrap(), second.to_str().unwrap()
        ));
        fixture.write("Steam/steamapps/common/Example/game.exe", "");
        fixture.write(
            "Steam/steamapps/appmanifest_123.acf",
            r#"
            // Steam comments and ordinary escaped text
            AppState { "appid" "123" "name" "Example \"Game\"" "installdir" "Example" StateFlags 4
            "LastPlayed" "1700000000" "SizeOnDisk" "2048" }
        "#,
        );
        fixture.write(
            "OtherSteam/steamapps/appmanifest_456.acf",
            r#"
            "AppState" { "appid" "456" "name" "appid_456" "installdir" "Other" "StateFlags" "512"
            "BytesToDownload" "800" "BytesDownloaded" "251" }
        "#,
        );
        let result = scan_installed_manifests(Some(&root), None);
        assert_eq!(result.warnings, Vec::<String>::new());
        assert_eq!(result.records.len(), 2);
        assert_eq!(result.records[0]["id"], "steam:123");
        assert_eq!(result.records[0]["title"], "Example \"Game\"");
        assert_eq!(result.records[0]["lastPlayed"], 1_700_000_000_000u64);
        assert_eq!(result.records[0]["installed"], true);
        assert_eq!(result.records[0]["installUrl"], "steam://install/123");
        assert_eq!(result.records[1]["installed"], false);
        assert_eq!(result.records[1]["title"], "Other");
        assert_eq!(result.records[1]["legacyTitle"], "appid_456");
        let progress = &result.records[1]["installationProgress"];
        assert_eq!(progress["phase"], "Paused · Download");
        assert_eq!(progress["done"], 251);
        assert_eq!(progress["total"], 800);
        assert_eq!(progress["percent"], 31.38);
        assert_eq!(progress["paused"], true);
        assert_eq!(progress["stage"], "paused");
        assert_eq!(progress["stageLabel"], "Download paused");
        assert_eq!(progress["confirmed"], true);
        assert_eq!(progress["telemetrySource"], "steam_manifest");
        assert_eq!(
            progress["destination"].as_str().map(Path::new),
            Some(second.join("steamapps/common/Other").as_path())
        );
        let rows = crate::library::merge_library(&result.records, &json!({})).unwrap();
        assert!(rows.iter().any(|r| r["versions"][0]["id"] == "steam:123"));
        let mut previous = result.records[1].clone();
        previous["title"] = json!("appid_456");
        previous.as_object_mut().unwrap().remove("legacyTitle");
        let old_rows = crate::library::merge_library(&[previous], &json!({})).unwrap();
        assert_eq!(
            rows.iter()
                .find(|row| row["selected"] == "steam:456")
                .unwrap()["id"],
            old_rows[0]["id"]
        );
    }

    #[test]
    fn steam_keeps_good_manifests_and_rejects_unsafe_paths() {
        let fixture = Temp::new();
        fixture.write("steamapps/libraryfolders.vdf", "\"libraryfolders\" {");
        fixture.write("steamapps/appmanifest_789.acf", r#"AppState { appid 789 name Unsafe installdir "../test" StateFlags 4 LastPlayed "18446744073709551615" }"#);
        fixture.write(
            "steamapps/appmanifest_123.acf",
            "AppState { appid 321 name Mismatch }",
        );
        fixture.write(
            "steamapps/appmanifest_228980.acf",
            "AppState { appid 228980 name Redistributable }",
        );
        let result = scan_installed_manifests(Some(&fixture.0), None);
        assert_eq!(result.warnings.len(), 2);
        assert_eq!(result.records.len(), 1);
        assert_eq!(result.records[0]["id"], "steam:789");
        assert_eq!(result.records[0]["lastPlayed"], 0);
        assert_eq!(result.records[0]["installed"], false);
        assert_eq!(result.records[0]["location"], Value::Null);
    }

    #[test]
    fn epic_preserves_app_name_and_launch_route_without_claiming_ownership() {
        let fixture = Temp::new();
        let location = fixture.0.join("Epic");
        fixture.write("Epic/Binaries/Real Game.EXE", "");
        fixture.write("denied.exe", "");
        let good = json!({
            "AppName":"MyGame-a", "DisplayName":"Example Game", "MainGameAppName":"MyGame-a",
            "CatalogNamespace":"store", "CatalogItemId":"sample item",
            "InstallLocation":location, "LaunchExecutable":"\"Binaries\\Real Game.EXE\"",
            "InstallSize":512
        });
        fixture.write("Manifests/ready.item", &format!("\u{feff}{good}"));
        let mut incomplete = good.clone();
        incomplete["AppName"] = json!("Next");
        incomplete["MainGameAppName"] = json!("Next");
        incomplete["bIsIncompleteInstall"] = json!(true);
        fixture.write("Manifests/incomplete.item", &incomplete.to_string());
        let mut escape = good.clone();
        escape["AppName"] = json!("Escaped");
        escape["MainGameAppName"] = json!("Escaped");
        escape["LaunchExecutable"] = json!("../denied.exe");
        fixture.write("Manifests/escape.item", &escape.to_string());
        let mut absolute = good.clone();
        absolute["AppName"] = json!("Absolute");
        absolute["MainGameAppName"] = json!("Absolute");
        absolute["LaunchExecutable"] = json!(location.join("Binaries/Real Game.EXE"));
        fixture.write("Manifests/absolute.item", &absolute.to_string());
        let mut dlc = good;
        dlc["AppName"] = json!("Dlc");
        fixture.write("Manifests/dlc.item", &dlc.to_string());
        let result = scan_installed_manifests(None, Some(&fixture.0.join("Manifests")));
        assert!(result.warnings.is_empty());
        assert_eq!(result.records.len(), 4);
        let find = |id| result.records.iter().find(|r| r["id"] == id).unwrap();
        let ready = find("epic:MyGame-a");
        assert_eq!(ready["installed"], true);
        assert_eq!(ready["appId"], "MyGame-a");
        assert_eq!(
            ready["launch"],
            "com.epicgames.launcher://apps/store%3Asample%20item%3AMyGame-a?action=launch&silent=true"
        );
        assert_eq!(ready["origin"], "scan");
        assert_eq!(ready["ownershipVerified"], Value::Null);
        assert_eq!(ready["gameExecutables"].as_array().unwrap().len(), 1);
        assert_eq!(
            find("epic:Next")["installationProgress"]["phase"],
            "Installing in Epic Games"
        );
        assert_eq!(find("epic:Next")["gameExecutables"], json!([]));
        assert_eq!(find("epic:Escaped")["installed"], false);
        assert_eq!(find("epic:Absolute")["installed"], true);
    }

    #[test]
    fn malformed_vdf_and_manifest_limits_fail_closed() {
        assert!(parse_vdf(b"AppState { name \"unfinished").is_err());
        assert!(parse_vdf(b"AppState { appid 1").is_err());
        assert!(parse_vdf(format!("{}{}", "a { ".repeat(41), "}".repeat(41)).as_bytes()).is_err());
        let fixture = Temp::new();
        fixture.write("large.item", "1234");
        let mut scan = Scan {
            result: DiscoveryResult::default(),
            bytes: 3,
            entries: 0,
        };
        assert!(
            scan.read(&fixture.0.join("large.item"), ITEM_LIMIT)
                .is_err()
        );
        assert_eq!(scan.bytes, 3);
        assert!(safe_relative("D:example.exe").is_none());
        assert!(safe_relative("\\\\server\\game.exe").is_none());
    }

    #[test]
    fn steam_progress_reports_stages_verification_and_small_percentages() {
        let dl_app = json!({
            "BytesToDownload": 100_000u64,
            "BytesDownloaded": 450u64,
            "BytesToStage": 100_000u64,
            "BytesStaged": 120u64,
        });
        let dl = steam_progress(&dl_app, 1024, Some("C:\\Games\\Demo"));
        assert_eq!(dl["percent"], 0.45);
        assert_eq!(dl["stage"], "downloading");
        assert_eq!(dl["stageLabel"], "Downloading game files");
        assert_eq!(dl["installedBytes"], 120);
        assert_eq!(dl["installTotalBytes"], 100_000);
        assert_eq!(dl["installPercent"], 0.12);
        assert_eq!(dl["destination"], "C:\\Games\\Demo");

        let verify_app = json!({
            "BytesToDownload": 1000u64,
            "BytesDownloaded": 1000u64,
            "BytesToStage": 1000u64,
            "BytesStaged": 500u64,
        });
        let verify = steam_progress(&verify_app, 1024 | 65536, None);
        assert_eq!(verify["stage"], "verifying");
        assert_eq!(verify["verificationPercent"], 50);
    }

    #[test]
    fn paused_steam_update_with_runnable_exe_stays_installed() {
        let fixture = Temp::new();
        let root = fixture.0.join("Steam");
        fixture.write("Steam/steamapps/common/wallpaper_engine/wallpaper64.exe", "MZ");
        fixture.write(
            "Steam/steamapps/appmanifest_431960.acf",
            r#""AppState" { "appid" "431960" "name" "Wallpaper Engine" "StateFlags" "514" "installdir" "wallpaper_engine" "BytesToDownload" "365435440" "BytesDownloaded" "39684752" }"#,
        );
        // Brand-new paused install with empty dir stays uninstalled.
        fixture.write("Steam/steamapps/common/NewGame/.keep", "");
        fixture.write(
            "Steam/steamapps/appmanifest_999001.acf",
            r#""AppState" { "appid" "999001" "name" "New Game" "StateFlags" "514" "installdir" "NewGame" "BytesToDownload" "1000" "BytesDownloaded" "100" }"#,
        );
        let res = scan_installed_manifests(Some(&root), None);
        let we = res.records.iter().find(|r| r["appId"] == "431960").unwrap();
        assert_eq!(we["installed"], true);
        assert_eq!(we["installationProgress"]["paused"], true);
        let ng = res.records.iter().find(|r| r["appId"] == "999001").unwrap();
        assert_eq!(ng["installed"], false);
    }

    #[test]
    fn extra_steam_libraries_are_scanned_even_when_missing_from_libraryfolders_vdf() {
        let fixture = Temp::new();
        let root = fixture.0.join("MainSteam");
        let new_drive_lib = fixture.0.join("NewDrive/SteamLibrary");
        fixture.write(
            "MainSteam/steamapps/libraryfolders.vdf",
            &format!(r#""libraryfolders" {{ "0" {:?} }}"#, root.to_str().unwrap()),
        );
        fixture.write("NewDrive/SteamLibrary/steamapps/common/MovedGame/game.exe", "MZ");
        fixture.write(
            "NewDrive/SteamLibrary/steamapps/appmanifest_777001.acf",
            r#""AppState" { "appid" "777001" "name" "Moved Game" "StateFlags" "4" "installdir" "MovedGame" }"#,
        );
        let res = scan_installed_manifests_with_libraries(
            Some(&root),
            &[new_drive_lib],
            None,
        );
        let moved = res.records.iter().find(|r| r["appId"] == "777001").unwrap();
        assert_eq!(moved["installed"], true);
    }
}

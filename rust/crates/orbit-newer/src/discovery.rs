//! Bounded readers of launcher-owned installation manifests. Artwork is not ownership evidence.
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
pub fn read_json(path: &Path, limit: u64) -> Result<Value, String> {
    use std::io::Read;
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("File exceeds its size limit".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}
pub fn vdf(input: &str) -> Result<Value, String> {
    #[derive(PartialEq)]
    enum Token {
        Word(String),
        Open,
        Close,
    }
    let mut chars = input.chars().peekable();
    let mut tokens = Vec::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let mut s = String::new();
                let mut closed = false;
                while let Some(c) = chars.next() {
                    if c == '"' {
                        closed = true;
                        break;
                    }
                    if c == '\\' {
                        let next = chars.next().ok_or("Truncated VDF escape")?;
                        if next != '\\' && next != '"' {
                            s.push('\\')
                        }
                        s.push(next)
                    } else {
                        s.push(c)
                    }
                }
                if !closed {
                    return Err("Unterminated VDF string".into());
                }
                tokens.push(Token::Word(s));
            }
            '{' => tokens.push(Token::Open),
            '}' => tokens.push(Token::Close),
            '/' => {
                if chars.peek() == Some(&'/') {
                    for c in chars.by_ref() {
                        if c == '\n' {
                            break;
                        }
                    }
                } else {
                    return Err("Invalid VDF token".into());
                }
            }
            c if c.is_whitespace() || c == '\u{feff}' => {}
            _ => return Err("Unsupported VDF token".into()),
        }
    }
    fn object(
        tokens: &[Token],
        pos: &mut usize,
        depth: usize,
        nested: bool,
    ) -> Result<Value, String> {
        if depth > 16 {
            return Err("VDF nesting exceeds its limit".into());
        }
        let mut out = serde_json::Map::new();
        while *pos < tokens.len() {
            if tokens[*pos] == Token::Close {
                if !nested {
                    return Err("Unexpected VDF brace".into());
                }
                *pos += 1;
                return Ok(Value::Object(out));
            }
            let Token::Word(key) = &tokens[*pos] else {
                return Err("Expected VDF key".into());
            };
            let key = key.clone();
            *pos += 1;
            let value = match tokens.get(*pos) {
                Some(Token::Word(v)) => {
                    *pos += 1;
                    json!(v)
                }
                Some(Token::Open) => {
                    *pos += 1;
                    object(tokens, pos, depth + 1, true)?
                }
                _ => return Err("Expected VDF value".into()),
            };
            out.insert(key, value);
        }
        if nested {
            return Err("Unclosed VDF object".into());
        }
        Ok(Value::Object(out))
    }
    object(&tokens, &mut 0, 0, false)
}
fn read_vdf(path: &Path) -> Result<Value, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("Manifest exceeds its limit".into());
    }
    vdf(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)
}
pub fn digits(s: &str) -> bool {
    !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit())
}
pub fn steam(root: &Path) -> Result<Vec<Value>, String> {
    let mut folders = BTreeSet::from([root.to_owned()]);
    if let Ok(data) = read_vdf(&root.join("steamapps/libraryfolders.vdf")) {
        if let Some(map) = data["libraryfolders"].as_object() {
            for (key, v) in map {
                if digits(key) {
                    if let Some(p) = v.as_str().or_else(|| v["path"].as_str()) {
                        folders.insert(PathBuf::from(p));
                    }
                }
            }
        }
    }
    let mut games = Vec::new();
    for folder in folders {
        let Ok(entries) = fs::read_dir(folder.join("steamapps")) else {
            continue;
        };
        for entry in entries.flatten().take(50_000) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
                continue;
            }
            let Ok(data) = read_vdf(&entry.path()) else {
                continue;
            };
            let app = &data["AppState"];
            let id = app["appid"].as_str().unwrap_or("");
            let title = app["name"].as_str().unwrap_or("");
            let sub = app["installdir"].as_str().unwrap_or("");
            if !digits(id) || id == "228980" || title.is_empty() || sub.is_empty() {
                continue;
            }
            let common = folder.join("steamapps/common");
            let location = common.join(sub);
            if !location.starts_with(&common) || sub.contains("..") || sub.contains(':') {
                continue;
            }
            let installed = app["StateFlags"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0)
                & 4
                != 0
                && location.is_dir();
            if !installed {
                continue;
            }
            games.push(json!({"id":format!("steam:{id}"),"appId":id,"title":title,"source":"Steam","origin":"scan","installed":true,"location":location,"launch":format!("steam://rungameid/{id}"),"cover":format!("https://cdn.akamai.steamstatic.com/steam/apps/{id}/library_600x900.jpg"),"hero":format!("https://cdn.akamai.steamstatic.com/steam/apps/{id}/library_hero.jpg"),"lastPlayed":app["LastPlayed"].as_str().and_then(|s|s.parse::<u64>().ok()).unwrap_or(0)*1000,"sizeBytes":app["SizeOnDisk"].as_str().and_then(|s|s.parse::<u64>().ok()).unwrap_or(0)}));
        }
    }
    Ok(games)
}
pub fn epic(folder: &Path) -> Vec<Value> {
    let mut games = Vec::new();
    let Ok(entries) = fs::read_dir(folder) else {
        return games;
    };
    for entry in entries.flatten().take(10_000) {
        if entry.path().extension().is_none_or(|s| s != "item") {
            continue;
        }
        let Ok(v) = read_json(&entry.path(), 2 * 1024 * 1024) else {
            continue;
        };
        let title = v["DisplayName"].as_str().unwrap_or("");
        let app = v["AppName"].as_str().unwrap_or("");
        let dir = PathBuf::from(v["InstallLocation"].as_str().unwrap_or(""));
        if title.is_empty()
            || app.is_empty()
            || !dir.is_absolute()
            || !dir.is_dir()
            || v["bIsIncompleteInstall"] == true
        {
            continue;
        }
        let exe = v["LaunchExecutable"].as_str().unwrap_or("");
        let candidate = dir.join(exe);
        let safe = fs::canonicalize(&candidate)
            .ok()
            .zip(fs::canonicalize(&dir).ok())
            .filter(|(a, b)| a.starts_with(b))
            .map(|(a, _)| a.to_string_lossy().into_owned());
        games.push(json!({"id":format!("epic:{app}"),"appId":app,"title":title,"source":"Epic Games","origin":"scan","installed":true,"location":dir,"executable":safe,"launch":format!("com.epicgames.launcher://apps/{app}?action=launch&silent=true")}));
    }
    games
}
pub fn scan(include_steam: bool, include_epic: bool) -> (Vec<Value>, Vec<String>) {
    let mut games = Vec::new();
    let mut warnings = Vec::new();
    let mut roots = BTreeSet::new();
    if include_steam {
        for var in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(v) = std::env::var_os(var) {
                roots.insert(PathBuf::from(v).join("Steam"));
            }
        }
        if let Some(root) = crate::native::steam_root() {
            roots.insert(root);
        }
        for root in roots {
            if root.is_dir() {
                match steam(&root) {
                    Ok(v) => games.extend(v),
                    Err(e) => warnings.push(format!("Steam: {e}")),
                }
            }
        }
    }
    if include_epic {
        if let Some(v) = std::env::var_os("ProgramData") {
            games.extend(epic(
                &PathBuf::from(v).join("Epic/EpicGamesLauncher/Data/Manifests"),
            ));
        }
    }
    (games, warnings)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vdf_handles_comments_nested_paths_and_rejects_truncation() {
        let v = vdf("// note\n\"libraryfolders\" {\"1\" {\"path\" \"D:\\\\Games\"}}").unwrap();
        assert_eq!(v["libraryfolders"]["1"]["path"], "D:\\Games");
        assert!(vdf("\"key\" {").is_err());
        assert!(vdf("\"key").is_err());
    }
    #[test]
    fn only_numeric_steam_ids_are_accepted() {
        assert!(digits("379720"));
        for s in ["", "1/start", "12&x", "-1"] {
            assert!(!digits(s));
        }
    }
}

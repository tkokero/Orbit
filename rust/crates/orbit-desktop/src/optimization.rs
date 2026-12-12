use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, UNIX_EPOCH},
};

const MAX_BYTES: u64 = 1024 * 1024;
const RECORD_BYTES: u64 = 128 * 1024;
const QUALITY: &[&str] = &["Low", "Medium", "High", "Epic", "Cinematic"];
const OW_QUALITY: &[&str] = &["Low", "Medium", "High", "Ultra", "Epic"];
const OW_TEXTURE: &[&str] = &["Low", "Medium", "High"];
const OW_AA: &[&str] = &["FXAA", "SMAA Low", "SMAA Medium", "SMAA High"];
static SERIAL: AtomicU64 = AtomicU64::new(0);
static INI_ENTRY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^([\t ]*[^=\s]+[\t ]*=[\t ]*)("?[0-9]+"?)([\t ]*(?:[;#].*)?)$"#).unwrap()
});

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Unreal,
    Valorant,
    Overwatch,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Unreal => "unreal",
            Self::Valorant => "valorant",
            Self::Overwatch => "overwatch",
        }
    }

    fn filename(self) -> &'static str {
        if self == Self::Overwatch {
            "Settings_v0.ini"
        } else {
            "GameUserSettings.ini"
        }
    }

    fn note(self) -> &'static str {
        match self {
            Self::Unreal => {
                "Orbit can edit reviewed scalability values in compatible Unreal settings files."
            }
            Self::Valorant => {
                "Choose your VALORANT profile’s settings file. The game may replace engine quality values."
            }
            Self::Overwatch => "Overwatch can replace local graphics settings after launch.",
        }
    }
}

fn game_kind(game: &Value) -> Option<Kind> {
    if game["kind"] != "game" || !game["robloxPlaceId"].is_null() {
        return None;
    }
    let title = game["title"]
        .as_str()?
        .replace(['®', '™'], "")
        .trim()
        .to_ascii_lowercase();
    match title.as_str() {
        "valorant" => Some(Kind::Valorant),
        "overwatch" | "overwatch 2" => Some(Kind::Overwatch),
        "apex legends" | "vrchat" => None,
        _ => Some(Kind::Unreal),
    }
}

#[derive(Clone, Copy)]
struct Spec {
    key: &'static str,
    label: &'static str,
    choices: &'static [&'static str],
    first: u8,
    presets: Option<(u8, u8)>,
}

const UE: &[Spec] = &[
    Spec {
        key: "sg.TextureQuality",
        label: "Textures",
        choices: QUALITY,
        first: 0,
        presets: None,
    },
    Spec {
        key: "sg.AntiAliasingQuality",
        label: "Anti-aliasing",
        choices: QUALITY,
        first: 0,
        presets: None,
    },
    Spec {
        key: "sg.ViewDistanceQuality",
        label: "View distance",
        choices: QUALITY,
        first: 0,
        presets: None,
    },
    Spec {
        key: "sg.ShadowQuality",
        label: "Shadows",
        choices: QUALITY,
        first: 0,
        presets: Some((1, 0)),
    },
    Spec {
        key: "sg.PostProcessQuality",
        label: "Post-processing",
        choices: QUALITY,
        first: 0,
        presets: Some((1, 0)),
    },
    Spec {
        key: "sg.EffectsQuality",
        label: "Effects",
        choices: QUALITY,
        first: 0,
        presets: Some((1, 0)),
    },
    Spec {
        key: "sg.GlobalIlluminationQuality",
        label: "Global illumination",
        choices: QUALITY,
        first: 0,
        presets: Some((1, 0)),
    },
    Spec {
        key: "sg.ReflectionQuality",
        label: "Reflections",
        choices: QUALITY,
        first: 0,
        presets: Some((1, 0)),
    },
    Spec {
        key: "sg.FoliageQuality",
        label: "Foliage",
        choices: QUALITY,
        first: 0,
        presets: Some((1, 0)),
    },
    Spec {
        key: "sg.ShadingQuality",
        label: "Shading",
        choices: QUALITY,
        first: 0,
        presets: Some((1, 0)),
    },
];
const OW: &[Spec] = &[
    Spec {
        key: "GFXPresetLevel",
        label: "Overall graphics quality",
        choices: OW_QUALITY,
        first: 1,
        presets: Some((2, 1)),
    },
    Spec {
        key: "TextureDetail",
        label: "Texture quality",
        choices: OW_TEXTURE,
        first: 1,
        presets: Some((u8::MAX, 1)),
    },
    Spec {
        key: "AADetail",
        label: "Anti-aliasing quality",
        choices: OW_AA,
        first: 0,
        presets: Some((u8::MAX, 0)),
    },
];

struct Document {
    text: String,
    encoding: Encoding,
}

enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
}

impl Document {
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let invalid = "Choose a valid UTF-8 or UTF-16 LE settings file.";
        let (text, encoding) = if let Some(body) = bytes.strip_prefix(b"\xff\xfe") {
            if body.len() % 2 != 0 {
                return Err(invalid.into());
            }
            let chars: Vec<_> = body
                .chunks_exact(2)
                .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
                .collect();
            (
                String::from_utf16(&chars).map_err(|_| invalid)?,
                Encoding::Utf16Le,
            )
        } else {
            let (body, encoding) = bytes
                .strip_prefix(b"\xef\xbb\xbf")
                .map_or((bytes, Encoding::Utf8), |body| (body, Encoding::Utf8Bom));
            (
                std::str::from_utf8(body).map_err(|_| invalid)?.to_owned(),
                encoding,
            )
        };
        if text.contains('\0') {
            return Err(invalid.into());
        }
        Ok(Self { text, encoding })
    }

    fn encode(&self, text: &str) -> Vec<u8> {
        match self.encoding {
            Encoding::Utf8 => text.as_bytes().to_vec(),
            Encoding::Utf8Bom => [b"\xef\xbb\xbf".as_slice(), text.as_bytes()].concat(),
            Encoding::Utf16Le => b"\xff\xfe"
                .iter()
                .copied()
                .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
                .collect(),
        }
    }
}

struct Field {
    id: String,
    section: String,
    current: u8,
    range: Range<usize>,
    spec: Spec,
}

impl Field {
    fn label(&self, value: u8) -> Option<&str> {
        self.spec
            .choices
            .get(value.checked_sub(self.spec.first)? as usize)
            .copied()
    }

    fn view(&self) -> Value {
        let choices: Vec<_> = self
            .spec
            .choices
            .iter()
            .enumerate()
            .map(|(index, label)| json!({"value":self.spec.first as usize+index,"label":label}))
            .collect();
        json!({"id":self.id,"section":self.section,"key":self.spec.key,"label":self.spec.label,
            "type":"select","current":self.current,"options":choices})
    }
}

fn fields(text: &str, kind: Kind) -> Result<Vec<Field>, String> {
    let mut result = Vec::new();
    let mut cursor = 0;
    let mut section = "";
    let mut unreal_header = false;
    let mut valorant_header = false;
    let mut invalid = false;
    let mut overwatch_sections = HashSet::new();
    let mut seen = HashSet::new();
    let specs = if kind == Kind::Overwatch { OW } else { UE };
    for raw in text.split_inclusive('\n') {
        let offset = cursor;
        cursor += raw.len();
        let line = raw.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if heading.1.trim().is_empty() || heading.1.trim_start().starts_with([';', '#']) {
                section = heading.0;
                unreal_header |=
                    section.starts_with("/Script/") && section.ends_with("GameUserSettings");
                valorant_header |= section == "/Script/ShooterGame.ShooterGameUserSettings";
            }
            continue;
        }
        if trimmed.starts_with([';', '#']) {
            continue;
        }
        let recognized = if kind == Kind::Overwatch {
            section.strip_prefix("Render.").is_some_and(|suffix| {
                !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
            })
        } else {
            section == "ScalabilityGroups"
        };
        if !recognized {
            continue;
        }
        let Some((key, _)) = trimmed.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let Some(spec) = specs.iter().find(|spec| spec.key.eq_ignore_ascii_case(key)) else {
            continue;
        };
        if !seen.insert((section, spec.key)) {
            return Err("Duplicate graphics settings need manual review.".into());
        }
        if kind == Kind::Overwatch && spec.key == "GFXPresetLevel" {
            overwatch_sections.insert(section);
        }
        let captured = INI_ENTRY
            .captures(line)
            .and_then(|c| c.get(2))
            .and_then(|range| {
                let raw = range.as_str();
                let value = if raw.starts_with('"') {
                    raw.strip_suffix('"')?.strip_prefix('"')?
                } else if raw.ends_with('"') {
                    return None;
                } else {
                    raw
                };
                Some((
                    value.parse::<u8>().ok()?,
                    offset + range.start() + usize::from(raw.starts_with('"'))
                        ..offset + range.end() - usize::from(raw.ends_with('"')),
                ))
            });
        let Some((current, range)) = captured else {
            invalid = true;
            continue;
        };
        let mut setting = Field {
            id: format!("{section}/{}", spec.key),
            section: section.to_owned(),
            current,
            range,
            spec: *spec,
        };
        if kind == Kind::Valorant {
            setting.spec.choices = &QUALITY[..4];
        }
        if setting.label(current).is_none() {
            invalid = true;
            continue;
        }
        result.push(setting);
    }
    let supported = match kind {
        Kind::Unreal => {
            unreal_header
                && result
                    .iter()
                    .filter(|field| field.spec.presets.is_some())
                    .count()
                    >= 2
        }
        Kind::Valorant => {
            valorant_header
                && result
                    .iter()
                    .filter(|field| field.spec.presets.is_some())
                    .count()
                    >= 2
        }
        Kind::Overwatch => {
            if overwatch_sections.len() == 1 {
                result.retain(|field| overwatch_sections.contains(field.section.as_str()));
            }
            overwatch_sections.len() == 1
                && result
                    .iter()
                    .any(|field| field.spec.key == "GFXPresetLevel")
        }
    };
    if invalid || !supported {
        return Err("No verified graphics settings were found in this file.".into());
    }
    Ok(result)
}

#[derive(Clone, Serialize, Deserialize)]
struct Change {
    id: String,
    before: u8,
    after: u8,
}

fn patch(
    document: &Document,
    fields: &[Field],
    changes: &[Change],
    restore: bool,
) -> Result<Vec<u8>, String> {
    let mut edits = Vec::with_capacity(changes.len());
    for change in changes {
        let field = fields
            .iter()
            .find(|field| field.id == change.id)
            .ok_or("A reviewed graphics setting moved.")?;
        let (expected, next) = if restore {
            (change.after, change.before)
        } else {
            (change.before, change.after)
        };
        if field.current != expected || field.label(next).is_none() {
            return Err("A reviewed graphics value changed. Orbit kept your new settings.".into());
        }
        edits.push((field.range.clone(), next));
    }
    edits.sort_unstable_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut text = document.text.clone();
    for (range, value) in edits {
        text.replace_range(range, &value.to_string());
    }
    Ok(document.encode(&text))
}

fn no_links(path: &Path) -> Result<(), String> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err("Choose a local settings file.".into());
    }
    for ancestor in path.ancestors() {
        let metadata = match fs::symlink_metadata(ancestor) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return Err("The config path is unavailable.".into()),
        };
        if metadata.file_type().is_symlink() {
            return Err("Linked settings files are unavailable.".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err("Linked settings files are unavailable.".into());
            }
        }
    }
    Ok(())
}

fn single_link(file: &File) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        return unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0
            && info.nNumberOfLinks == 1
            && info.dwFileAttributes & 0x400 == 0;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        file.metadata().is_ok_and(|metadata| metadata.nlink() == 1)
    }
}

fn read_bounded(file: &Path, limit: u64) -> Result<Vec<u8>, String> {
    no_links(file)?;
    let input = File::open(file).map_err(|_| "The settings file is unavailable.")?;
    let info = input
        .metadata()
        .map_err(|_| "The settings file is unavailable.")?;
    if !single_link(&input) || !info.is_file() || info.len() > limit {
        return Err("Choose a regular settings file under 1 MB.".into());
    }
    let mut bytes = Vec::new();
    input
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Could not read the settings file.")?;
    if bytes.len() as u64 > limit {
        return Err("Choose a settings file under 1 MB.".into());
    }
    Ok(bytes)
}

fn fingerprint(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn assert_closed(game: &Value, _kind: Kind) -> Result<(), String> {
    let folders: Vec<_> = game["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["installed"] == true)
        .filter_map(|v| v["location"].as_str())
        .map(|v| {
            v.replace('/', "\\")
                .to_lowercase()
                .trim_end_matches('\\')
                .to_owned()
                + "\\"
        })
        .collect();
    let executables: Vec<_> = game["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["executable"].as_str())
        .map(|v| v.replace('/', "\\").to_lowercase())
        .collect();
    if folders.is_empty() && executables.is_empty() {
        return Err(
            "Locate the installed game so Orbit can check it is closed before changing settings."
                .into(),
        );
    }
    for process in crate::game_tracking::processes()? {
        let Some(path) = process.path else {
            continue;
        };
        let path = path
            .trim_start_matches(r"\\?\")
            .replace('/', "\\")
            .to_lowercase();
        if folders.iter().any(|folder| path.starts_with(folder)) || executables.contains(&path) {
            return Err("Close the game before changing its graphics settings.".into());
        }
    }
    Ok(())
}

fn tag() -> String {
    format!(
        "{}-{}-{}",
        std::process::id(),
        orbit_core::history::now_millis() as i64,
        SERIAL.fetch_add(1, Ordering::Relaxed)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviewed_ini_changes_keep_comments_unknown_values_and_restore_original_bytes() {
        let root = std::env::temp_dir().join(format!("orbit-graphics-{}", tag()));
        fs::create_dir_all(&root).unwrap();
        let file = root.join("GameUserSettings.ini");
        let original=b"; personal config\r\n[/Script/Engine.GameUserSettings]\r\nbUseVSync=False\r\n[ScalabilityGroups]\r\nsg.ShadowQuality = 3 ; keep comment\r\nsg.PostProcessQuality=3\r\nsg.TextureQuality=2\r\n[Other]\r\nUnrelated=123\r\n";
        fs::write(&file, original).unwrap();
        let game = json!({"id":"fixture","title":"Fixture","kind":"game","versions":[{"installed":true,"location":root}]});
        let config = Optimization::new(root.join("profile"));
        let selected = config.register(&game, &file).unwrap();
        let plan = config
            .preview(
                &game,
                &json!({"fileToken":selected["token"],"preset":"performance"}),
            )
            .unwrap();
        let ids: Vec<_> = plan["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].clone())
            .collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(
            config
                .apply(&game, &json!({"token":plan["token"],"selected":ids}))
                .unwrap()["applied"],
            2
        );
        let changed = fs::read_to_string(&file).unwrap();
        assert!(changed.contains("sg.ShadowQuality = 1 ; keep comment\r\n"));
        assert!(changed.contains("Unrelated=123"));
        assert!(
            config
                .preview(
                    &game,
                    &json!({"fileToken":selected["token"],"preset":"super"})
                )
                .unwrap()["canApply"]
                == false
        );
        config.restore(&game).unwrap();
        assert_eq!(fs::read(&file).unwrap(), original);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn stale_preview_and_invalid_config_leave_source_unchanged() {
        let root = std::env::temp_dir().join(format!("orbit-graphics-{}", tag()));
        fs::create_dir_all(&root).unwrap();
        let file = root.join("GameUserSettings.ini");
        let original=b"[/Script/Engine.GameUserSettings]\n[ScalabilityGroups]\nsg.ShadowQuality=3\nsg.PostProcessQuality=3\n";
        fs::write(&file, original).unwrap();
        let game = json!({"id":"fixture","title":"Fixture","kind":"game","versions":[{"installed":true,"location":root}]});
        let config = Optimization::new(root.join("profile"));
        let selected = config.register(&game, &file).unwrap();
        let plan = config
            .preview(
                &game,
                &json!({"fileToken":selected["token"],"preset":"performance"}),
            )
            .unwrap();
        let current=b"[/Script/Engine.GameUserSettings]\n[ScalabilityGroups]\nsg.ShadowQuality=2\nsg.PostProcessQuality=3\n";
        fs::write(&file, current).unwrap();
        let ids: Vec<_> = plan["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].clone())
            .collect();
        assert!(
            config
                .apply(&game, &json!({"token":plan["token"],"selected":ids}))
                .is_err()
        );
        assert_eq!(fs::read(&file).unwrap(), current);
        fs::write(&file, b"[Unrelated]\nToken=keep\n").unwrap();
        assert!(config.register(&game, &file).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}

fn atomic_write(file: &Path, bytes: &[u8], expected: Option<&str>) -> Result<(), String> {
    no_links(file)?;
    let parent = file.parent().ok_or("Missing settings folder.")?;
    let temp = parent.join(format!(".orbit-{}.tmp", tag()));
    let result = (|| {
        let mut staged = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|_| "Could not stage the settings file.")?;
        staged
            .write_all(bytes)
            .and_then(|_| staged.sync_all())
            .map_err(|_| "Could not stage the settings file.")?;
        drop(staged);
        if let Some(expected) = expected {
            let metadata = fs::metadata(file).map_err(|_| "The settings file moved.")?;
            if metadata.permissions().readonly() {
                return Err("The settings file is read-only.".into());
            }
            if fingerprint(&read_bounded(file, MAX_BYTES)?) != expected {
                return Err("The settings file changed. Preview again.".into());
            }
            fs::set_permissions(&temp, metadata.permissions())
                .map_err(|_| "Could not preserve settings file permissions.")?;
        }
        fs::rename(&temp, file).map_err(|_| "Windows could not replace the settings file.".into())
    })();
    let _ = fs::remove_file(temp);
    result
}

#[derive(Clone)]
struct Candidate {
    game: String,
    path: PathBuf,
    kind: Kind,
}

struct Plan {
    candidate: Candidate,
    hash: String,
    preset: String,
    changes: Vec<Change>,
    expires: Instant,
}

#[derive(Serialize, Deserialize)]
struct Recovery {
    version: u8,
    file: PathBuf,
    kind: Kind,
    preset: String,
    original: String,
    before: String,
    after: String,
    created: i64,
    changes: Vec<Change>,
    restored: bool,
}

#[derive(Default)]
struct State {
    candidates: HashMap<String, Candidate>,
    plans: HashMap<String, Plan>,
}

pub struct Optimization {
    folder: PathBuf,
    revision: AtomicU64,
    state: Mutex<State>,
}

fn game_id(game: &Value) -> Result<&str, String> {
    game["id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 300)
        .ok_or_else(|| "Choose a game.".into())
}

fn filename_matches(path: &Path, kind: Kind) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(kind.filename()))
}

fn valid_token(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|c| c.is_ascii_hexdigit())
}

fn roots(game: &Value, kind: Kind) -> Vec<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    match kind {
        Kind::Overwatch => {
            return home
                .into_iter()
                .map(|home| home.join("Documents/Overwatch/Settings/Settings_v0.ini"))
                .collect();
        }
        Kind::Valorant => {
            let Some(base) = local.map(|root| root.join("VALORANT/Saved/Config")) else {
                return Vec::new();
            };
            let mut roots = vec![base.clone()];
            if no_links(&base).is_ok()
                && let Ok(children) = fs::read_dir(base)
            {
                roots.extend(
                    children
                        .take(24)
                        .flatten()
                        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                        .map(|entry| entry.path()),
                );
            }
            return roots
                .into_iter()
                .flat_map(|path| {
                    ["Windows", "WindowsClient"].map(|name| path.join(name).join(kind.filename()))
                })
                .collect();
        }
        Kind::Unreal => (),
    }
    let title = game["title"]
        .as_str()
        .unwrap_or_default()
        .replace(['®', '™'], "");
    let title = title.trim();
    let mut names = vec![
        title.to_owned(),
        title.replace(' ', ""),
        title.replace(' ', "_"),
    ];
    match title.to_ascii_lowercase().as_str() {
        "palworld" => names.push("Pal".into()),
        "satisfactory" => names.push("FactoryGame".into()),
        "contractors vr" => names.push("Contractors_UE4_22".into()),
        _ => (),
    }
    let mut bases = Vec::new();
    for path in game["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|version| version["installed"] == true)
        .filter_map(|version| version["location"].as_str())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && path.parent().is_some())
        .take(3)
    {
        if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
            names.push(name.to_owned());
        }
        if no_links(&path).is_ok()
            && let Ok(entries) = fs::read_dir(&path)
        {
            for entry in entries
                .take(20)
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|ty| ty.is_dir()))
            {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if !["engine", "plugins", "binaries", "content"].contains(&name.as_str()) {
                    bases.push(entry.path());
                }
            }
        }
        bases.push(path);
    }
    if let Some(local) = local {
        bases.extend(
            names
                .into_iter()
                .filter(|name| {
                    name.len() >= 3
                        && name.len() <= 80
                        && name.chars().all(|c| {
                            c.is_alphanumeric() || matches!(c, ' ' | '_' | '-' | '\'' | '(' | ')')
                        })
                })
                .map(|name| local.join(name)),
        );
    }
    bases
        .into_iter()
        .flat_map(|base| {
            ["Windows", "WindowsClient", "WindowsNoEditor"].map(|platform| {
                base.join("Saved/Config")
                    .join(platform)
                    .join(kind.filename())
            })
        })
        .take(96)
        .collect()
}

impl Optimization {
    pub fn new(profile_root: PathBuf) -> Self {
        Self {
            folder: profile_root.join("graphics-config-backups"),
            revision: AtomicU64::new(0),
            state: Mutex::default(),
        }
    }

    pub fn cancel(&self) {
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    pub fn assert_no_backup(&self, id: &str) -> Result<(), String> {
        if self.recovery(id)?.is_some_and(|record| !record.restored) {
            return Err("Restore the graphics config backup before using NVIDIA presets.".into());
        }
        Ok(())
    }

    fn game_folder(&self, id: &str) -> PathBuf {
        self.folder.join(fingerprint(id.as_bytes()))
    }

    fn ensure_game_folder(&self, id: &str) -> Result<PathBuf, String> {
        let folder = self.game_folder(id);
        no_links(&folder)?;
        fs::create_dir_all(&folder)
            .map_err(|_| "Could not create the graphics recovery folder.")?;
        no_links(&folder)?;
        Ok(folder)
    }

    fn recovery(&self, id: &str) -> Result<Option<Recovery>, String> {
        let path = self.game_folder(id).join("latest.json");
        no_links(&path)?;
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("The graphics recovery record is unavailable.".into()),
            _ => (),
        }
        let record: Recovery = serde_json::from_slice(&read_bounded(&path, RECORD_BYTES)?)
            .map_err(|_| "The graphics backup needs manual review.")?;
        if record.version != 1
            || !valid_token(&record.original)
            || record.original != record.before
            || !valid_token(&record.after)
            || !filename_matches(&record.file, record.kind)
            || record.changes.is_empty()
            || record.changes.len() > 32
        {
            return Err("The graphics backup needs manual review.".into());
        }
        Ok(Some(record))
    }

    fn preferences(&self, id: &str) -> Result<Value, String> {
        let path = self.game_folder(id).join("choices.json");
        no_links(&path)?;
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(json!({"labels":{}}));
            }
            Err(_) => return Err("Saved graphics choices are unavailable.".into()),
            _ => (),
        }
        let value: Value = serde_json::from_slice(&read_bounded(&path, RECORD_BYTES)?)
            .map_err(|_| "Saved graphics choices need review.")?;
        if !value["labels"].is_object() {
            return Err("Saved graphics choices need review.".into());
        }
        Ok(value)
    }

    fn candidate_view(&self, token: &str, candidate: &Candidate) -> Value {
        let modified = fs::metadata(&candidate.path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|time| time.as_millis() as u64);
        let label = self
            .preferences(&candidate.game)
            .ok()
            .and_then(|prefs| prefs["labels"][token].as_str().map(str::to_owned))
            .unwrap_or_default();
        let profile = candidate
            .path
            .parent()
            .and_then(|parent| parent.parent())
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let name = candidate.kind.filename();
        let default = if profile.is_empty() {
            name.to_owned()
        } else {
            format!("{name} · {profile}")
        };
        json!({"token":token,"path":candidate.path,"name":name,"format":"INI",
            "modified":modified,"newFile":false,"label":if label.is_empty(){default}else{label.clone()},"customLabel":label})
    }

    pub fn register(&self, game: &Value, path: &Path) -> Result<Value, String> {
        let id = game_id(game)?;
        let kind = game_kind(game).ok_or("This game’s config format is unavailable.")?;
        if !filename_matches(path, kind) {
            return Err(format!("Choose {} for this game.", kind.filename()));
        }
        let bytes = read_bounded(path, MAX_BYTES)?;
        fields(&Document::decode(&bytes)?.text, kind)?;
        let token =
            fingerprint(format!("{id}\n{}", path.to_string_lossy().to_lowercase()).as_bytes());
        let candidate = Candidate {
            game: id.into(),
            path: path.to_owned(),
            kind,
        };
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Graphics settings are unavailable.")?;
        if state.candidates.len() >= 512 && !state.candidates.contains_key(&token) {
            if let Some(key) = state.candidates.keys().next().cloned() {
                state.candidates.remove(&key);
            }
        }
        state.candidates.insert(token.clone(), candidate.clone());
        drop(state);
        Ok(self.candidate_view(&token, &candidate))
    }

    pub fn game(&self, game: &Value) -> Result<Value, String> {
        self.discover(game, 96)
    }

    fn discover(&self, game: &Value, limit: usize) -> Result<Value, String> {
        let id = game_id(game)?;
        let Some(kind) = game_kind(game) else {
            return Ok(
                json!({"id":id,"title":game["title"],"supported":false,"candidates":[],
                "foundFiles":[],"unreadable":0,"note":"This game’s graphics config format is unavailable."}),
            );
        };
        let prefs = self.preferences(id)?;
        let mut paths = roots(game, kind);
        paths.extend(
            self.state
                .lock()
                .map_err(|_| "Graphics settings are unavailable.")?
                .candidates
                .values()
                .filter(|candidate| candidate.game == id)
                .map(|candidate| candidate.path.clone()),
        );
        if let Some(path) = prefs["path"].as_str().map(PathBuf::from) {
            paths.insert(0, path);
        }
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        let mut unreadable = 0;
        let mut checked = 0;
        for path in paths
            .into_iter()
            .filter(|path| seen.insert(path.clone()))
            .take(limit)
        {
            checked += 1;
            if !path.is_file() {
                continue;
            }
            match self.register(game, &path) {
                Ok(row) => found.push(row),
                Err(_) => unreadable += 1,
            }
        }
        found.sort_by(|a, b| b["modified"].as_u64().cmp(&a["modified"].as_u64()));
        let preferred = found
            .iter()
            .find(|row| row["path"] == prefs["path"])
            .map(|row| row["token"].clone());
        let backup=self.recovery(id)?.filter(|record|!record.restored).map(|record|
            json!({"state":"applied","created":record.created,"path":record.file,"preset":record.preset}));
        Ok(
            json!({"id":id,"title":game["title"],"kind":kind.name(),"supported":!found.is_empty(),"candidates":found,
            "foundFiles":[],"unreadable":unreadable,"preferredToken":preferred,
            "preset":prefs["preset"].as_str().unwrap_or("performance"),"custom":prefs["custom"],
            "backup":backup,"note":kind.note(),"discovery":{"scannedFolders":checked,"skipped":0,"limited":checked==limit}}),
        )
    }

    pub fn search(&self, games: &Value) -> Result<Value, String> {
        let generation = self
            .revision
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        let start = Instant::now();
        let mut results = Vec::new();
        let mut truncated = false;
        for game in games.as_array().into_iter().flatten().filter(|game| {
            game["hidden"] != true && game["kind"] == "game" && game["robloxPlaceId"].is_null()
        }) {
            if self.revision.load(Ordering::Relaxed) != generation {
                return Err("Graphics config search cancelled.".into());
            }
            if results.len() >= 1500 || start.elapsed() >= Duration::from_secs(7) {
                truncated = true;
                break;
            }
            results.push(self.discover(game, 30).unwrap_or_else(|_| {
                json!({"id":game["id"],"title":game["title"],
                "supported":false,"unreadable":1,"candidates":[],"foundFiles":[]})
            }));
        }
        let available = results
            .iter()
            .filter(|row| row["supported"] == true)
            .count();
        Ok(
            json!({"checked":results.len(),"results":results,"available":available,"truncated":truncated}),
        )
    }

    fn candidate(&self, game: &Value, token: &str) -> Result<Candidate, String> {
        let id = game_id(game)?;
        self.state
            .lock()
            .map_err(|_| "Graphics settings are unavailable.")?
            .candidates
            .get(token)
            .filter(|candidate| candidate.game == id)
            .cloned()
            .ok_or_else(|| "Find or choose this game’s config first.".into())
    }

    pub fn folder(&self, game: &Value, token: &str) -> Result<PathBuf, String> {
        let candidate = self.candidate(game, token)?;
        read_bounded(&candidate.path, MAX_BYTES)?;
        candidate
            .path
            .parent()
            .map(Path::to_owned)
            .ok_or_else(|| "The settings folder is unavailable.".into())
    }

    pub fn rename(&self, game: &Value, input: &Value) -> Result<Value, String> {
        let id = game_id(game)?;
        let token = input["fileToken"].as_str().ok_or("Choose a config.")?;
        let candidate = self.candidate(game, token)?;
        let name = input["label"]
            .as_str()
            .map(str::trim)
            .filter(|label| {
                label.encode_utf16().count() <= 40 && !label.chars().any(char::is_control)
            })
            .ok_or("Use a name of up to 40 characters.")?;
        let guard = self
            .state
            .lock()
            .map_err(|_| "Graphics settings are unavailable.")?;
        let mut prefs = self.preferences(id)?;
        let labels = prefs["labels"].as_object_mut().unwrap();
        if name.is_empty() {
            labels.remove(token);
        } else {
            if labels.len() >= 128 && !labels.contains_key(token) {
                return Err("Clear an older config name first.".into());
            }
            labels.insert(token.into(), json!(name));
        }
        self.save_prefs(id, &prefs)?;
        drop(guard);
        Ok(self.candidate_view(token, &candidate))
    }

    fn save_prefs(&self, id: &str, prefs: &Value) -> Result<(), String> {
        let bytes =
            serde_json::to_vec(prefs).map_err(|_| "Could not save the graphics choices.")?;
        atomic_write(
            &self.ensure_game_folder(id)?.join("choices.json"),
            &bytes,
            None,
        )
    }

    pub fn preview(&self, game: &Value, input: &Value) -> Result<Value, String> {
        let id = game_id(game)?;
        let selected = input["fileToken"].as_str().ok_or("Choose a config.")?;
        let candidate = self.candidate(game, selected)?;
        let bytes = read_bounded(&candidate.path, MAX_BYTES)?;
        let parsed = fields(&Document::decode(&bytes)?.text, candidate.kind)?;
        let preset = input["preset"]
            .as_str()
            .filter(|preset| matches!(*preset, "performance" | "super" | "custom"))
            .ok_or("Choose an available graphics preset.")?;
        let custom = input["custom"].as_object();
        if preset == "custom" {
            if !input["custom"].is_null() && custom.is_none() {
                return Err("Choose values from the available controls.".into());
            }
            if let Some(custom) = custom {
                for (id, value) in custom {
                    let field = parsed
                        .iter()
                        .find(|field| &field.id == id)
                        .ok_or("This setting is unavailable.")?;
                    if !value
                        .as_u64()
                        .and_then(|value| u8::try_from(value).ok())
                        .is_some_and(|value| field.label(value).is_some())
                    {
                        return Err(format!("Choose a valid value for {}.", field.spec.label));
                    }
                }
            }
        }
        let mut changes = Vec::new();
        let mut views = Vec::new();
        for field in &parsed {
            let next = if preset == "custom" {
                custom
                    .and_then(|custom| custom.get(&field.id))
                    .and_then(Value::as_u64)
                    .map(|value| value as u8)
            } else {
                field.spec.presets.map(|(performance, super_low)| {
                    field.current.min(if preset == "super" {
                        super_low
                    } else {
                        performance
                    })
                })
            };
            let Some(next) = next.filter(|&next| next != field.current) else {
                continue;
            };
            changes.push(Change {
                id: field.id.clone(),
                before: field.current,
                after: next,
            });
            views.push(json!({"id":field.id,"section":field.section,"key":field.spec.key,"label":field.spec.label,
                "before":field.current,"after":next,"beforeLabel":field.label(field.current),"afterLabel":field.label(next),
                "detail":"Changes this game setting after the next launch."}));
        }
        let token = tag();
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Graphics settings are unavailable.")?;
        let can_apply = self.recovery(id)?.is_none_or(|record| record.restored);
        state
            .plans
            .retain(|_, plan| plan.candidate.game != id && plan.expires > Instant::now());
        if state.plans.len() >= 8
            && let Some(key) = state.plans.keys().next().cloned()
        {
            state.plans.remove(&key);
        }
        state.plans.insert(
            token.clone(),
            Plan {
                candidate: candidate.clone(),
                hash: fingerprint(&bytes),
                preset: preset.into(),
                changes,
                expires: Instant::now() + Duration::from_secs(600),
            },
        );
        let mut prefs = self.preferences(id)?;
        let mut next = prefs.clone();
        next["path"] = json!(candidate.path);
        next["preset"] = json!(preset);
        if preset == "custom" {
            next["custom"] = json!(custom);
        }
        if prefs != next {
            self.save_prefs(id, &next)?;
            prefs = next;
        }
        let settings: Vec<_> = parsed.iter().map(Field::view).collect();
        Ok(
            json!({"token":token,"path":candidate.path,"preset":preset,"settings":settings,"custom":prefs["custom"],
            "changes":views,"canApply":can_apply,"newFile":false,"note":"Restart the game after applying."}),
        )
    }

    pub fn apply(&self, game: &Value, input: &Value) -> Result<Value, String> {
        let id = game_id(game)?;
        let token = input["token"].as_str().ok_or("Preview the config first.")?;
        let selected = input["selected"]
            .as_array()
            .filter(|items| !items.is_empty() && items.len() <= 32)
            .ok_or("Select reviewed graphics settings.")?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Graphics settings are unavailable.")?;
        if self.recovery(id)?.is_some_and(|record| !record.restored) {
            return Err(
                "Restore the current graphics settings before applying another profile.".into(),
            );
        }
        let plan = state
            .plans
            .get(token)
            .filter(|plan| plan.candidate.game == id && plan.expires > Instant::now())
            .ok_or("This preview expired. Preview the config again.")?;
        if selected
            .iter()
            .any(|value| !plan.changes.iter().any(|change| value == &change.id))
        {
            return Err("Select only settings shown in the preview.".into());
        }
        assert_closed(game, plan.candidate.kind)?;
        let current = read_bounded(&plan.candidate.path, MAX_BYTES)?;
        if fingerprint(&current) != plan.hash {
            return Err("The config changed. Preview it again.".into());
        }
        if fs::metadata(&plan.candidate.path)
            .map_err(|_| "Config unavailable.")?
            .permissions()
            .readonly()
        {
            return Err("The settings file is read-only.".into());
        }
        let document = Document::decode(&current)?;
        let fields = fields(&document.text, plan.candidate.kind)?;
        let changes: Vec<_> = plan
            .changes
            .iter()
            .filter(|change| selected.iter().any(|value| value == &change.id))
            .cloned()
            .collect();
        let edited = patch(&document, &fields, &changes, false)?;
        let folder = self.ensure_game_folder(id)?;
        let backup = folder.join(format!("original-{}.bak", plan.hash));
        if !backup.exists() {
            atomic_write(&backup, &current, None)?;
        }
        if fingerprint(&read_bounded(&backup, MAX_BYTES)?) != plan.hash {
            return Err("The graphics backup could not be verified.".into());
        }
        let record = Recovery {
            version: 1,
            file: plan.candidate.path.clone(),
            kind: plan.candidate.kind,
            preset: plan.preset.clone(),
            original: plan.hash.clone(),
            before: plan.hash.clone(),
            after: fingerprint(&edited),
            created: orbit_core::history::now_millis() as i64,
            changes,
            restored: false,
        };
        self.write_recovery(&folder, &record)?;
        assert_closed(game, plan.candidate.kind)?;
        atomic_write(&record.file, &edited, Some(&record.before))?;
        let applied = record.changes.len();
        state.plans.remove(token);
        Ok(json!({"applied":applied,"backup":true,"restartRequired":true}))
    }

    fn write_recovery(&self, folder: &Path, record: &Recovery) -> Result<(), String> {
        let content = serde_json::to_vec(record)
            .map_err(|_| "Could not save the graphics recovery record.")?;
        atomic_write(&folder.join("latest.json"), &content, None)
    }

    pub fn restore(&self, game: &Value) -> Result<Value, String> {
        let id = game_id(game)?;
        let _state = self
            .state
            .lock()
            .map_err(|_| "Graphics settings are unavailable.")?;
        let mut record = self
            .recovery(id)?
            .filter(|record| !record.restored)
            .ok_or("No active graphics backup for this game.")?;
        assert_closed(game, record.kind)?;
        let folder = self.game_folder(id);
        let original = read_bounded(
            &folder.join(format!("original-{}.bak", record.original)),
            MAX_BYTES,
        )?;
        if fingerprint(&original) != record.before {
            return Err("The graphics backup could not be verified.".into());
        }
        let current = read_bounded(&record.file, MAX_BYTES)?;
        let current_hash = fingerprint(&current);
        let already_original = current_hash == record.before;
        let newer = !already_original && current_hash != record.after;
        if !already_original {
            let result = if newer {
                let document = Document::decode(&current)?;
                let fields = fields(&document.text, record.kind)?;
                patch(&document, &fields, &record.changes, true)?
            } else {
                original
            };
            assert_closed(game, record.kind)?;
            atomic_write(&record.file, &result, Some(&current_hash))?;
        }
        record.restored = true;
        self.write_recovery(&folder, &record)?;
        Ok(
            json!({"restored":true,"alreadyOriginal":already_original,"preservedNewerUnrelatedSettings":newer}),
        )
    }
}

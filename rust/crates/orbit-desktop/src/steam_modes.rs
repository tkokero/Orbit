use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct SteamMode {
    pub id: String,
    pub label: String,
    pub executable: String,
    pub args: Vec<String>,
    pub working_dir: String,
    pub mode_type: String,
}

fn read_u32(buf: &[u8], offset: usize) -> Option<u32> {
    buf.get(offset..offset.checked_add(4)?)
        .and_then(|slice| slice.try_into().ok())
        .map(u32::from_le_bytes)
}

fn read_u64(buf: &[u8], offset: usize) -> Option<u64> {
    buf.get(offset..offset.checked_add(8)?)
        .and_then(|slice| slice.try_into().ok())
        .map(u64::from_le_bytes)
}

fn read_cstring(buf: &[u8], mut offset: usize, max: usize) -> Option<(String, usize)> {
    let start = offset;
    while offset < max && buf[offset] != 0 {
        offset += 1;
    }
    if offset < max {
        let s = String::from_utf8_lossy(&buf[start..offset]).into_owned();
        Some((s, offset + 1))
    } else {
        None
    }
}

fn parse_launch_args(s: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut chars = s.chars().peekable();
    let mut current = String::new();
    let mut in_quotes = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => in_quotes = !in_quotes,
            ' ' | '\t' if !in_quotes => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

#[derive(Debug, Default)]
struct VdfNode {
    strings: std::collections::HashMap<String, String>,
    subnodes: std::collections::HashMap<String, VdfNode>,
}

fn parse_binary_vdf(
    buf: &[u8],
    mut pos: usize,
    end: usize,
    strings: &[String],
    depth: usize,
) -> (VdfNode, usize) {
    let mut node = VdfNode::default();
    if depth > 32 {
        return (node, pos);
    }
    while pos < end {
        let type_byte = buf[pos];
        pos += 1;
        if type_byte == 8 || type_byte == 11 {
            return (node, pos);
        }
        if pos + 4 > end {
            break;
        }
        let key_idx = read_u32(buf, pos).unwrap_or(0) as usize;
        pos += 4;
        let key = if key_idx < strings.len() {
            strings[key_idx].clone()
        } else {
            String::new()
        };

        match type_byte {
            0 => {
                let (sub, next) = parse_binary_vdf(buf, pos, end, strings, depth + 1);
                pos = next;
                node.subnodes.insert(key, sub);
            }
            1 => {
                if let Some((val, next)) = read_cstring(buf, pos, end) {
                    node.strings.insert(key, val);
                    pos = next;
                } else {
                    break;
                }
            }
            2 | 3 | 4 | 6 => {
                if let Some(val) = read_u32(buf, pos) {
                    node.strings.insert(key, val.to_string());
                }
                pos += 4;
            }
            7 | 10 => {
                if let Some(val) = read_u64(buf, pos) {
                    node.strings.insert(key, val.to_string());
                }
                pos += 8;
            }
            _ => break,
        }
    }
    (node, pos)
}

fn parse_sharded_v42(steam_root: &Path, app_id: u32, title: &str) -> Option<Vec<SteamMode>> {
    let appinfo_dir = steam_root.join("appcache/appinfo");
    let entries = fs::read_dir(appinfo_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("vdf") {
            continue;
        }
        let buf = match fs::read(&path) {
            Ok(b) => b,
            Err(_) => continue,
        };
        if buf.len() < 44 || read_u32(&buf, 0) != Some(0x0756442a) {
            continue;
        }
        let count = read_u32(&buf, 16)? as usize;
        let mut found_entry: Option<(usize, usize)> = None;
        for i in 0..count {
            let offset = 44 + i * 80;
            if offset + 12 > buf.len() {
                break;
            }
            let cur_id = read_u32(&buf, offset)?;
            if cur_id == app_id {
                let f1 = read_u32(&buf, offset + 4)? as usize;
                let f2 = read_u32(&buf, offset + 8)? as usize;
                found_entry = Some((f1, f2));
                break;
            }
        }

        let Some((f1, f2)) = found_entry else {
            continue;
        };

        let str_off = read_u32(&buf, 20)? as usize;
        let str_count = read_u32(&buf, 24)? as usize;
        let str_size = read_u32(&buf, 28)? as usize;

        let mut strings = Vec::with_capacity(str_count);
        let mut cur_str_pos = str_off + 44;
        let str_end = cur_str_pos + str_size;
        for _ in 0..str_count {
            if let Some((s, next)) = read_cstring(&buf, cur_str_pos, str_end.min(buf.len())) {
                strings.push(s);
                cur_str_pos = next;
            } else {
                break;
            }
        }

        let data_start = str_off + 44 + str_size + 26;
        let app_offset = data_start + f1;
        let app_end = (app_offset + f2).min(buf.len());

        let (root_vdf, _) = parse_binary_vdf(&buf, app_offset, app_end, &strings, 0);

        let launch = root_vdf
            .subnodes
            .get("config")
            .and_then(|c| c.subnodes.get("launch"));

        let Some(launch_node) = launch else {
            return Some(Vec::new());
        };

        let mut modes = Vec::new();
        let mut keys: Vec<_> = launch_node.subnodes.keys().collect();
        keys.sort_by_key(|k| k.parse::<u32>().unwrap_or(9999));

        for key in keys {
            let row = &launch_node.subnodes[key];
            if let Some(config) = row.subnodes.get("config") {
                if let Some(oslist) = config.strings.get("oslist") {
                    if !oslist
                        .split(',')
                        .any(|os| os.trim().eq_ignore_ascii_case("windows"))
                    {
                        continue;
                    }
                }
            }
            let executable = row.strings.get("executable").cloned().unwrap_or_default();
            let args_str = row.strings.get("arguments").cloned().unwrap_or_default();
            let working_dir = row.strings.get("workingdir").cloned().unwrap_or_default();
            let mode_type = row.strings.get("type").cloned().unwrap_or_default();
            let desc = row
                .subnodes
                .get("description_loc")
                .and_then(|d| d.strings.get("english"))
                .or_else(|| row.strings.get("description"))
                .cloned()
                .unwrap_or_default();

            let desc_low = desc.to_ascii_lowercase();
            let mentions_vr = desc_low.contains("steam vr")
                || desc_low.contains("steamvr")
                || desc_low.contains("non-vr")
                || desc_low
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|w| w == "vr");
            let label = if mode_type.eq_ignore_ascii_case("vr") && !mentions_vr {
                format!("Launch {title} in Steam VR Mode")
            } else if desc_low.starts_with("in desktop") || args_str.contains("--no-vr") {
                if desc_low.starts_with("play") {
                    desc
                } else if desc_low.starts_with("in desktop") {
                    format!("Play {desc}")
                } else {
                    "Play in Desktop (Non-VR) Mode".into()
                }
            } else if !desc.is_empty() {
                desc
            } else if mode_type.eq_ignore_ascii_case("vr") {
                format!("Launch {title} in Steam VR Mode")
            } else {
                format!("Play {title}")
            };

            modes.push(SteamMode {
                id: key.clone(),
                label,
                executable,
                args: parse_launch_args(&args_str),
                working_dir,
                mode_type,
            });
        }
        return Some(modes);
    }
    None
}

pub fn get_steam_launch_modes(
    steam_root: &Path,
    app_id: u32,
    title: &str,
    _install_location: Option<&Path>,
) -> Vec<SteamMode> {
    static LAST_MODES: OnceLock<Mutex<Option<(PathBuf, u32, String, Instant, Vec<SteamMode>)>>> =
        OnceLock::new();
    let cache = LAST_MODES.get_or_init(|| Mutex::new(None));
    if let Ok(cached) = cache.lock()
        && let Some((root, id, cached_title, sampled, modes)) = cached.as_ref()
        && root == steam_root && *id == app_id && cached_title == title
        && sampled.elapsed() < Duration::from_secs(15)
    {
        return modes.clone();
    }
    let modes = parse_sharded_v42(steam_root, app_id, title).unwrap_or_default();
    if let Ok(mut cached) = cache.lock() {
        *cached = Some((steam_root.to_owned(), app_id, title.to_owned(), Instant::now(), modes.clone()));
    }
    modes
}

pub fn resolve_mode_executable(
    mode: &SteamMode,
    install_location: &Path,
) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    if mode.executable.is_empty() {
        return None;
    }
    let canon_root = install_location.canonicalize().ok()?;
    if !canon_root.is_dir() {
        return None;
    }
    let rel_exe = mode.executable.replace('\\', "/");
    let exe_candidate = canon_root.join(rel_exe.trim_start_matches('/'));
    let canon_exe = exe_candidate.canonicalize().ok()?;
    if !canon_exe.starts_with(&canon_root) || !canon_exe.is_file() {
        return None;
    }
    if canon_exe
        .extension()
        .is_none_or(|ext| !ext.eq_ignore_ascii_case("exe"))
    {
        return None;
    }
    let fname = canon_exe
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ["unins", "setup", "installer", "update", "updater", "crashreport"]
        .iter()
        .any(|prefix| fname.starts_with(prefix))
    {
        return None;
    }
    let canon_cwd = if mode.working_dir.trim().is_empty() {
        canon_root.clone()
    } else {
        let rel_cwd = mode.working_dir.replace('\\', "/");
        let resolved = canon_root
            .join(rel_cwd.trim_start_matches('/'))
            .canonicalize()
            .ok()?;
        if !resolved.starts_with(&canon_root) || !resolved.is_dir() {
            canon_root.clone()
        } else {
            resolved
        }
    };
    let strip_verbatim = |p: std::path::PathBuf| -> std::path::PathBuf {
        let s = p.to_string_lossy();
        s.strip_prefix(r"\\?\")
            .map(std::path::PathBuf::from)
            .unwrap_or(p)
    };
    Some((strip_verbatim(canon_exe), strip_verbatim(canon_cwd)))
}

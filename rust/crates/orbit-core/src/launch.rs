//! Resolve a local library entry into a launch plan without touching the filesystem.
use serde_json::{Value, json};
use std::path::PathBuf;

const EPIC_APPS: &str = "com.epicgames.launcher://apps/";
const EPIC_QUERY: &str = "?action=launch&silent=true";
const EPIC_LIBRARY: &str = "com.epicgames.launcher://library";
const EPIC_STORE_LIBRARY: &str = "com.epicgames.launcher://store/library";

#[derive(Debug, Eq, PartialEq)]
pub enum LaunchPlan {
    StoreUri {
        uri: String,
        install: bool,
        installed_location: Option<PathBuf>,
    },
    Executable {
        path: PathBuf,
        args: Vec<String>,
        cwd: Option<PathBuf>,
    },
}

fn optional_text<'a>(value: &'a Value, error: &str) -> Result<Option<&'a str>, String> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) => Ok((!text.is_empty()).then_some(text)),
        _ => Err(error.into()),
    }
}

fn windows_path(value: &str, executable: bool) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() < 3
        || value.encode_utf16().count() > 4096
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || !matches!(bytes[2], b'/' | b'\\')
    {
        return false;
    }
    let suffix = &value[3..];
    let path = if executable {
        suffix
    } else {
        suffix.trim_end_matches(['/', '\\'])
    };
    let allowed_part = |part: &str| {
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part
                .chars()
                .any(|c| c.is_control() || "<>:\"|?*".contains(c))
    };
    if path.is_empty() {
        return !executable;
    }
    let mut parts = path.split(['/', '\\']);
    if !parts.clone().all(allowed_part) {
        return false;
    }
    !executable
        || parts.next_back().is_some_and(|part| {
            part.rsplit_once('.')
                .is_some_and(|(stem, ext)| !stem.is_empty() && ext.eq_ignore_ascii_case("exe"))
        })
}

fn path_value(value: &str, executable: bool) -> Result<PathBuf, String> {
    if !windows_path(value, executable) {
        return Err(if executable {
            "Choose an absolute local .exe path."
        } else {
            "Choose an absolute local game folder."
        }
        .into());
    }
    Ok(PathBuf::from(value))
}

pub fn selected_profile(preference: &Value) -> Result<&Value, String> {
    let options = &preference["launchOptions"];
    if options.is_null() {
        return Ok(&preference["profile"]);
    }
    let items = options["items"]
        .as_array()
        .filter(|items| items.len() <= 12 && options["version"].as_u64() == Some(1))
        .ok_or("Invalid saved launch options.")?;
    let selected = optional_text(&options["selected"], "Invalid saved launch option.")?;
    let Some(selected) = selected.filter(|selected| *selected != "default") else {
        return Ok(&preference["profile"]);
    };
    let mut matches = items
        .iter()
        .filter(|item| item["id"].as_str() == Some(selected));
    let item = matches
        .next()
        .filter(|_| matches.next().is_none())
        .ok_or("The selected launch option is unavailable. Choose Default in Launch options.")?;
    if !item["profile"].is_object() {
        return Err("Invalid saved launch settings.".into());
    }
    Ok(&item["profile"])
}

pub fn stored_profile(input: &Value) -> Result<Value, String> {
    if !input.is_null() && !input.is_object() {
        return Err("Invalid launch settings.".into());
    }
    let args = arguments(&input["args"])?;
    let executable =
        optional_text(&input["executable"], "Invalid executable path.")?.unwrap_or_default();
    let cwd = optional_text(&input["cwd"], "Invalid starting folder.")?.unwrap_or_default();
    if !executable.is_empty() && !windows_path(executable, true) {
        return Err("Choose an absolute local .exe path.".into());
    }
    if !cwd.is_empty() && !windows_path(cwd, false) {
        return Err("Choose an absolute local starting folder.".into());
    }
    let mut tools = Vec::new();
    if let Some(ids) = input["tools"].as_array() {
        for id in ids.iter().filter_map(Value::as_str) {
            if !id.is_empty() && id.len() < 2048 && !tools.contains(&id) {
                tools.push(id);
                if tools.len() == 8 {
                    break;
                }
            }
        }
    }
    Ok(json!({
        "args":args,"executable":executable,"cwd":cwd,"steamVR":input["steamVR"] == true,
        "launchChoice":input["launchChoice"].as_str().filter(|value| value.len() <= 2048).unwrap_or("ask"),
        "controller":input["controller"].as_str().filter(|view| ["inherit","couch","desktop"].contains(view)).unwrap_or("inherit"),
        "tools":tools
    }))
}

fn arguments(value: &Value) -> Result<Vec<String>, String> {
    let error = "Arguments must be a JSON array of up to 64 strings.";
    if value.is_null() {
        return Ok(Vec::new());
    }
    value
        .as_array()
        .filter(|args| args.len() <= 64)
        .ok_or(error)?
        .iter()
        .map(|arg| {
            arg.as_str()
                .filter(|arg| arg.encode_utf16().count() <= 2048 && !arg.contains('\0'))
                .map(str::to_owned)
                .ok_or_else(|| error.into())
        })
        .collect()
}

fn supports_default_mode(mode: &str) -> bool {
    matches!(mode, "ask" | "steam") || is_steam_mode_id(mode)
}

fn direct_launch_plan(
    launch: &Value,
    extra_args: Vec<String>,
    cwd: Option<PathBuf>,
) -> Result<LaunchPlan, String> {
    let file = optional_text(&launch["file"], "Invalid saved launcher target.")?;
    // Electron profiles used `executable`; native discovery uses `file`.
    let legacy = optional_text(&launch["executable"], "Invalid saved launcher target.")?;
    if let (Some(file), Some(legacy)) = (file, legacy)
        && !file.replace('/', "\\").eq_ignore_ascii_case(&legacy.replace('/', "\\"))
    {
        return Err("Conflicting saved launcher targets. Refresh your library or review Launch options.".into());
    }
    let file = file.or(legacy)
        .ok_or("The saved launcher target is incomplete. Refresh your library or review Launch options.")?;
    let mut args = arguments(&launch["args"])?;
    args.extend(extra_args);
    if args.len() > 64 {
        return Err("Choose up to 64 launch arguments.".into());
    }
    let cwd = match cwd {
        Some(cwd) => Some(cwd),
        None => optional_text(&launch["cwd"], "Invalid launcher starting folder.")?
            .map(|path| path_value(path, false)).transpose()?,
    };
    Ok(LaunchPlan::Executable { path: path_value(file, true)?, args, cwd })
}

fn is_steam_mode_id(mode: &str) -> bool {
    let Some(rest) = mode.strip_prefix("steam:") else {
        return false;
    };
    let Some((app_id, mode_idx)) = rest.split_once(':') else {
        return false;
    };
    !app_id.is_empty()
        && app_id.bytes().all(|b| b.is_ascii_digit())
        && !mode_idx.is_empty()
        && mode_idx.bytes().all(|b| b.is_ascii_digit())
}

fn steam_uri(version: &Value, installed: bool) -> Result<String, String> {
    let app_id = version["appId"]
        .as_str()
        .filter(|id| id.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|id| id.parse::<u32>().ok())
        .or_else(|| {
            version["appId"]
                .as_u64()
                .and_then(|id| u32::try_from(id).ok())
        })
        .filter(|id| *id != 0)
        .ok_or("Steam requires a valid app ID. Refresh your library.")?;
    let launch = format!("steam://rungameid/{app_id}");
    let install = format!("steam://install/{app_id}");
    let error = "The Steam route does not match the selected app. Refresh your library.";
    if optional_text(&version["launch"], error)?.is_some_and(|saved| saved != launch)
        || (!installed
            && optional_text(&version["installUrl"], error)?.is_some_and(|saved| saved != install))
    {
        return Err(error.into());
    }
    Ok(if installed { launch } else { install })
}

fn epic_id(text: &str) -> bool {
    if text.is_empty()
        || text.len() > 200
        || !text.as_bytes()[0].is_ascii_alphanumeric()
    {
        return false;
    }
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_alphanumeric() || b"-_.".contains(&b) {
            i += 1;
        } else if b == b'%' && i + 2 < bytes.len() {
            let h1 = bytes[i + 1];
            let h2 = bytes[i + 2];
            if !h1.is_ascii_hexdigit() || !h2.is_ascii_hexdigit() {
                return false;
            }
            let pair = [h1.to_ascii_uppercase(), h2.to_ascii_uppercase()];
            // Reject encoded %, /, \, or NUL to preserve path/escape safety.
            if matches!(&pair, b"25" | b"2F" | b"5C" | b"00") {
                return false;
            }
            i += 3;
        } else {
            return false;
        }
    }
    true
}

fn epic_uri(version: &Value, installed: bool) -> Result<String, String> {
    let app = version["appId"]
        .as_str()
        .filter(|app| epic_id(app))
        .ok_or("Epic Games requires a valid app ID. Refresh your library.")?;
    let error = "The Epic Games route does not match the selected app. Refresh your library.";
    let target = match optional_text(&version["launch"], error)? {
        Some(uri) => uri
            .strip_prefix(EPIC_APPS)
            .and_then(|target| target.strip_suffix(EPIC_QUERY))
            .ok_or(error)?
            .replace("%3a", "%3A"),
        None => app.to_owned(),
    };
    let parts: Vec<_> = target.split("%3A").collect();
    if target.len() > 610
        || parts.len() > 3
        || parts.iter().any(|part| !epic_id(part))
        || parts.last() != Some(&app)
    {
        return Err(error.into());
    }
    if installed {
        return Ok(format!("{EPIC_APPS}{target}{EPIC_QUERY}"));
    }
    let library = optional_text(&version["installUrl"], error)?.unwrap_or(EPIC_LIBRARY);
    if ![EPIC_LIBRARY, EPIC_STORE_LIBRARY].contains(&library) {
        return Err(error.into());
    }
    Ok(library.into())
}

fn safe_store_uri<'a>(
    value: &'a Value,
    prefixes: &[&str],
    error: &str,
) -> Result<String, String> {
    let uri = optional_text(value, error)?.ok_or(error)?;
    if uri.len() > 1024
        || uri.chars().any(|c| c.is_control() || c.is_whitespace() || "\"<>".contains(c))
        || !prefixes.iter().any(|p| uri.starts_with(p))
    {
        return Err(error.into());
    }
    Ok(uri.to_owned())
}

fn store_uri_for_source(version: &Value, installed: bool) -> Result<String, String> {
    match version["source"].as_str() {
        Some("Steam") => steam_uri(version, installed),
        Some("Epic Games") => epic_uri(version, installed),
        Some("Ubisoft Connect") => safe_store_uri(
            &version["launch"],
            &["uplay://launch/", "uplay://open/"],
            "The selected Ubisoft Connect game has an invalid launcher link.",
        ),
        Some("EA") => safe_store_uri(
            &version["launch"],
            &["origin2://", "ea://"],
            "The selected EA game has an invalid launcher link.",
        ),
        Some("Battle.net") => safe_store_uri(
            &version["launch"],
            &["battlenet://"],
            "The selected Battle.net game has an invalid launcher link.",
        ),
        Some("GOG") => safe_store_uri(
            &version["launch"],
            &["goggalaxy://"],
            "The selected GOG game has an invalid launcher link.",
        ),
        Some("Roblox") => {
            if let Some(place) = optional_text(&version["robloxPlaceId"], "Invalid Roblox place.")?
                && place.bytes().all(|b| b.is_ascii_digit())
            {
                return Ok(format!("roblox://placeId={place}"));
            }
            if version["origin"] == "roblox-launcher" {
                return Ok("https://www.roblox.com/".into());
            }
            safe_store_uri(
                &version["launch"],
                &["roblox://", "https://www.roblox.com/"],
                "Open Roblox or choose RobloxPlayerBeta.exe.",
            )
        }
        Some("Xbox" | "Minecraft") => {
            if let Some(aumid) = optional_text(&version["windowsAppId"], "Invalid Windows app ID.")?
                && !aumid.chars().any(|c| c.is_control() || c.is_whitespace() || "\"<>".contains(c))
            {
                return Ok(format!("shell:AppsFolder\\{aumid}"));
            }
            Err(if version["source"] == "Minecraft" {
                "Open Minecraft Launcher or choose this game's executable.".into()
            } else {
                "Open the Xbox app or choose this game's executable.".into()
            })
        }
        _ => Err("Open the original launcher or choose this game's executable.".into()),
    }
}

/// Expects a backend-selected merged game and its own saved preferences.
pub fn plan_launch(
    game: &Value,
    preference: &Value,
    mode: Option<&str>,
) -> Result<LaunchPlan, String> {
    let selected = game["selected"].as_str().filter(|id| !id.is_empty());
    let version = game["versions"]
        .as_array()
        .and_then(|versions| versions.first())
        .filter(|version| selected.is_some() && version["id"].as_str() == selected)
        .ok_or("The selected game copy is unavailable. Refresh your library.")?;
    let profile = selected_profile(preference)?;
    if !profile.is_null() && !profile.is_object() {
        return Err("Invalid saved launch settings.".into());
    }
    if profile["steamVR"] == true
        || profile["tools"]
            .as_array()
            .is_some_and(|tools| !tools.is_empty())
    {
        return Err(
            "SteamVR preparation and supporting tools are not supported in this build.".into(),
        );
    }
    if mode.is_some_and(|mode| !supports_default_mode(mode)) {
        return Err("This launch mode is not supported in this build.".into());
    }
    let args = arguments(&profile["args"])?;
    let cwd = optional_text(&profile["cwd"], "Invalid saved game folder.")?
        .map(|cwd| path_value(cwd, false))
        .transpose()?;
    if let Some(exe) = optional_text(&profile["executable"], "Invalid saved executable.")? {
        return Ok(LaunchPlan::Executable {
            path: path_value(exe, true)?,
            args,
            cwd,
        });
    }
    let launch_choice = optional_text(&profile["launchChoice"], "Invalid saved launch mode.")?;
    if mode
        .or(launch_choice)
        .is_some_and(|mode| !supports_default_mode(mode))
    {
        return Err("This launch mode is not supported in this build.".into());
    }
    let installed = version["installed"]
        .as_bool()
        .ok_or("The selected copy has no installation status. Refresh your library.")?;
    let id = selected.unwrap_or_default();
    let origin = version["origin"].as_str().unwrap_or_default();
    let source = version["source"].as_str().unwrap_or_default();
    let allow_direct_exe = installed
        && ((origin == "manual" && (id.starts_with("manual:") || id.starts_with("custom:")))
            || (matches!(origin, "shortcut" | "scan")
                && !matches!(source, "Steam" | "Epic Games" | "Other" | "")));
    let manual = origin == "manual" && (id.starts_with("manual:") || id.starts_with("custom:"));
    // Keep a shortcut's product arguments and Start In folder together with its target.
    // A user-selected executable above, or an explicitly added manual target, retains priority.
    if installed && !manual && !matches!(source, "Steam" | "Epic Games")
        && !version["directLaunch"].is_null()
    {
        return direct_launch_plan(&version["directLaunch"], args, cwd);
    }
    if allow_direct_exe
        && let Some(exe) = optional_text(&version["executable"], "Invalid saved executable.")?
    {
        return Ok(LaunchPlan::Executable {
            path: path_value(exe, true)?,
            args,
            cwd,
        });
    }
    if installed && origin == "manual" && (id.starts_with("manual:") || id.starts_with("custom:")) {
        return Err("Choose this game's executable before playing.".into());
    }
    if !args.is_empty() || cwd.is_some() {
        return Err(
            "Launch arguments and a starting folder currently require a selected executable."
                .into(),
        );
    }
    let uri = store_uri_for_source(version, installed)?;
    let installed_location = if installed {
        optional_text(&version["location"], "Invalid saved game folder.")?
            // Windows canonicalization can return a verbatim drive prefix for discovered paths.
            .map(|path| path_value(path.strip_prefix(r"\\?\").unwrap_or(path), false))
            .transpose()?
    } else {
        None
    };
    Ok(LaunchPlan::StoreUri {
        uri,
        install: !installed,
        installed_location,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn game(mut version: Value) -> Value {
        if version["id"].is_null() {
            version["id"] = json!("first");
        }
        json!({"selected": version["id"], "versions": [version]})
    }

    #[test]
    fn canonical_windows_installation_folders_resolve_as_local_drive_paths() {
        let entry = game(json!({
            "source":"Steam","appId":"123","installed":true,"location":r"\\?\C:\Games\Example"
        }));
        assert_eq!(
            plan_launch(&entry, &Value::Null, None).unwrap(),
            LaunchPlan::StoreUri {
                uri: "steam://rungameid/123".into(),
                install: false,
                installed_location: Some(PathBuf::from(r"C:\Games\Example")),
            }
        );
        for path in [r"\\?\UNC\remote\Games", r"\\?\GLOBALROOT\Device\Games"] {
            let entry =
                game(json!({"source":"Steam","appId":"123","installed":true,"location":path}));
            assert!(plan_launch(&entry, &Value::Null, None).is_err());
        }
    }

    #[test]
    fn steam_launches_and_installs_only_the_selected_app() {
        let version = json!({
            "source":"Steam","appId":"379720","installed":true,"location":r"C:\Games\DOOM",
            "launch":"steam://rungameid/379720","installUrl":"steam://install/379720"
        });
        assert_eq!(
            plan_launch(&game(version.clone()), &Value::Null, None).unwrap(),
            LaunchPlan::StoreUri {
                uri: "steam://rungameid/379720".into(),
                install: false,
                installed_location: Some(PathBuf::from(r"C:\Games\DOOM"))
            }
        );
        let mut uninstalled = version;
        uninstalled["installed"] = json!(false);
        uninstalled["location"] = json!("");
        assert_eq!(
            plan_launch(&game(uninstalled), &Value::Null, Some("steam")).unwrap(),
            LaunchPlan::StoreUri {
                uri: "steam://install/379720".into(),
                install: true,
                installed_location: None
            }
        );
    }

    #[test]
    fn epic_preserves_current_manifest_routes_and_known_library_targets() {
        let mut version = json!({
            "source":"Epic Games","appId":"Game-1","installed":true,
            "launch":"com.epicgames.launcher://apps/space%3Aitem%3aGame-1?action=launch&silent=true",
            "installUrl":EPIC_STORE_LIBRARY
        });
        assert_eq!(
            plan_launch(&game(version.clone()), &Value::Null, None).unwrap(),
            LaunchPlan::StoreUri {
                uri:
                    "com.epicgames.launcher://apps/space%3Aitem%3AGame-1?action=launch&silent=true"
                        .into(),
                install: false,
                installed_location: None
            }
        );
        version["installed"] = json!(false);
        assert_eq!(
            plan_launch(&game(version), &Value::Null, None).unwrap(),
            LaunchPlan::StoreUri {
                uri: EPIC_STORE_LIBRARY.into(),
                install: true,
                installed_location: None
            }
        );
    }

    #[test]
    fn only_explicit_manual_paths_or_saved_overrides_provide_executables() {
        let manual = game(json!({
            "id":"manual:c:/games/actual.exe","origin":"manual","source":"Steam",
            "installed":true,"executable":r"C:\Games\Actual.EXE"
        }));
        assert_eq!(
            plan_launch(&manual, &Value::Null, None).unwrap(),
            LaunchPlan::Executable {
                path: PathBuf::from(r"C:\Games\Actual.EXE"),
                args: vec![],
                cwd: None
            }
        );
        let located = game(json!({
            "id":"custom:launcher-portal","origin":"manual","source":"Other",
            "installed":true,"executable":r"C:\Games\Located.exe","shortcut":r"C:\Games\Shortcut.lnk"
        }));
        assert_eq!(
            plan_launch(&located, &Value::Null, None).unwrap(),
            LaunchPlan::Executable {
                path: PathBuf::from(r"C:\Games\Located.exe"),
                args: vec![],
                cwd: None
            }
        );
        let stored = json!({"launchOptions":{"version":1,"selected":"custom","items":[{
            "id":"custom","profile":{"executable":r"D:\Games\Local Game\play.exe",
                "cwd":r"D:\Games\Local Game","args":["-map","An example with spaces"]}
        }]}});
        let uninstalled = game(json!({"source":"Steam","appId":"11","installed":false}));
        assert_eq!(
            plan_launch(&uninstalled, &stored, None).unwrap(),
            LaunchPlan::Executable {
                path: PathBuf::from(r"D:\Games\Local Game\play.exe"),
                args: vec!["-map".into(), "An example with spaces".into()],
                cwd: Some(PathBuf::from(r"D:\Games\Local Game"))
            }
        );
        let cached = game(json!({
            "installed":true,"origin":"scan","source":"Other","executable":r"C:\Games\Actual.exe"
        }));
        assert!(plan_launch(&cached, &Value::Null, None).is_err());
    }

    #[test]
    fn malformed_or_unsupported_routes_fail_without_falling_back() {
        for version in [
            json!({"source":"Steam","appId":"123&run=bad","installed":true}),
            json!({"source":"Steam","appId":"123","installed":true,"launch":"steam://rungameid/456"}),
            json!({"source":"Steam","appId":"123","installed":false,"installUrl":"steam://uninstall/123"}),
            json!({"source":"Steam","appId":0,"installed":true}),
            json!({"source":"Epic Games","appId":"Game","installed":true,
                "launch":"com.epicgames.launcher://apps/game%252fGame?action=launch&silent=true"}),
            json!({"source":"Epic Games","appId":"Game","installed":true,
                "launch":"com.epicgames.launcher://apps/Other?action=launch&silent=true"}),
            json!({"source":"Epic Games","appId":"Game","installed":true,
                "launch":"com.epicgames.launcher://apps/Game?action=uninstall&silent=true"}),
            json!({"source":"Epic Games","appId":"Game","installed":false,"installUrl":"https://example.com"}),
        ] {
            assert!(plan_launch(&game(version), &Value::Null, None).is_err());
        }
        for path in [
            "game.exe",
            r"C:relative.exe",
            r"C:\Games\..\play.exe",
            r"C:\Games\play.exe:stream",
            r"\\?\C:\Games\play.exe",
            r"\\remote\games\play.exe",
            r#"C:\Games\play.exe" -x"#,
            r"C:\Games\script.cmd",
            "C:/Games/play.exe\0",
        ] {
            assert!(!windows_path(path, true), "{path:?}");
        }
        let steam = game(json!({"source":"Steam","appId":"123","installed":true}));
        assert!(plan_launch(&steam, &Value::Null, Some("unknown")).is_err());
        assert!(plan_launch(&steam, &Value::Null, Some("steam:123:1")).is_ok());
        assert!(plan_launch(&steam, &json!({"profile":{"launchChoice":"steam:123:1"}}), None).is_ok());
        assert!(plan_launch(&steam, &json!({"profile":{"steamVR":true}}), None).is_err());
        assert!(plan_launch(&steam, &json!({"profile":{"args":["-x"]}}), None).is_err());
        assert!(
            plan_launch(
                &json!({"selected":"missing","versions":steam["versions"]}),
                &Value::Null,
                None
            )
            .is_err()
        );
    }

    #[test]
    fn resolves_roblox_ubisoft_and_shortcut_executables() {
        let roblox = game(json!({
            "source": "Roblox",
            "origin": "shortcut",
            "installed": true,
            "executable": r"C:\Users\Test\AppData\Local\Roblox\RobloxPlayerBeta.exe"
        }));
        assert_eq!(
            plan_launch(&roblox, &Value::Null, None).unwrap(),
            LaunchPlan::Executable {
                path: PathBuf::from(r"C:\Users\Test\AppData\Local\Roblox\RobloxPlayerBeta.exe"),
                args: vec![],
                cwd: None
            }
        );
        let ubisoft = game(json!({
            "source": "Ubisoft Connect",
            "origin": "scan",
            "installed": true,
            "launch": "uplay://launch/16382/0"
        }));
        assert_eq!(
            plan_launch(&ubisoft, &Value::Null, None).unwrap(),
            LaunchPlan::StoreUri {
                uri: "uplay://launch/16382/0".into(),
                install: false,
                installed_location: None
            }
        );
        let riot = game(json!({
            "source": "Riot Games",
            "origin": "shortcut",
            "installed": true,
            "directLaunch": {
                "file": r"C:\Riot Games\Riot Client\RiotClientServices.exe",
                "args": ["--launch-product=valorant", "--launch-patchline=live"]
            }
        }));
        assert_eq!(
            plan_launch(&riot, &Value::Null, None).unwrap(),
            LaunchPlan::Executable {
                path: PathBuf::from(r"C:\Riot Games\Riot Client\RiotClientServices.exe"),
                args: vec!["--launch-product=valorant".into(), "--launch-patchline=live".into()],
                cwd: None
            }
        );
        let minecraft = game(json!({
            "source": "Minecraft",
            "origin": "scan",
            "installed": true,
            "windowsAppId": "Microsoft.MinecraftUWP_8wekyb3d8bbwe!App"
        }));
        assert_eq!(
            plan_launch(&minecraft, &Value::Null, None).unwrap(),
            LaunchPlan::StoreUri {
                uri: r"shell:AppsFolder\Microsoft.MinecraftUWP_8wekyb3d8bbwe!App".into(),
                install: false,
                installed_location: None
            }
        );
        let epic_encoded = game(json!({
            "source": "Epic Games",
            "appId": "Game%20One",
            "installed": true,
            "launch": "com.epicgames.launcher://apps/ns%3Aitem%3AGame%20One?action=launch&silent=true"
        }));
        assert!(plan_launch(&epic_encoded, &Value::Null, None).is_ok());
    }

    #[test]
    fn legacy_and_native_launcher_targets_preserve_product_arguments_and_working_folder() {
        for field in ["file", "executable"] {
            for source in ["Riot Games", "Standalone", "HoYoPlay", "GRYPHLINK", "GOG", "EA", "Battle.net", "Ubisoft Connect", "Roblox", "Minecraft"] {
                let mut direct = json!({"args":["--launch-product=valorant","--launch-patchline=live",""],"cwd":r"C:\Clients\Start Here"});
                direct[field] = json!(r"C:\Clients\Client.exe");
                let entry = game(json!({"source":source,"origin":"shortcut","installed":true,
                    "executable":r"D:\Games\DoNotBypassClient.exe","directLaunch":direct}));
                assert_eq!(plan_launch(&entry, &json!({"profile":{"args":["--user"]}}), None).unwrap(), LaunchPlan::Executable {
                    path:PathBuf::from(r"C:\Clients\Client.exe"),
                    args:vec!["--launch-product=valorant".into(),"--launch-patchline=live".into(),"".into(),"--user".into()],
                    cwd:Some(PathBuf::from(r"C:\Clients\Start Here")),
                }, "{source}: {field}");
                let custom = json!({"profile":{"executable":r"E:\Custom\Override.exe","args":["--custom"],"cwd":r"E:\Custom"}});
                assert_eq!(plan_launch(&entry,&custom,None).unwrap(),LaunchPlan::Executable {
                    path:PathBuf::from(r"E:\Custom\Override.exe"),args:vec!["--custom".into()],cwd:Some(PathBuf::from(r"E:\Custom")),
                });
                let folder = json!({"profile":{"cwd":r"D:\User Start"}});
                assert!(matches!(plan_launch(&entry,&folder,None).unwrap(), LaunchPlan::Executable { cwd:Some(path),.. } if path == PathBuf::from(r"D:\User Start")));
            }
        }
    }

    #[test]
    fn store_routes_ignore_obsolete_shortcut_metadata_and_still_target_the_selected_game() {
        for (source,app,launch,expected) in [
            ("Steam","123","steam://rungameid/123","steam://rungameid/123"),
            ("Epic Games","Fixture","com.epicgames.launcher://apps/ns%3Aitem%3AFixture?action=launch&silent=true","com.epicgames.launcher://apps/ns%3Aitem%3AFixture?action=launch&silent=true"),
        ] {
            let entry = game(json!({"source":source,"appId":app,"installed":true,"launch":launch,
                "shortcut":r"C:\Old\Missing.lnk","directLaunch":{"file":r"C:\Old\Wrong.exe"}}));
            assert!(matches!(plan_launch(&entry,&Value::Null,None).unwrap(),LaunchPlan::StoreUri {uri,install:false,..} if uri==expected));
        }
        for (source,uri) in [("Ubisoft Connect","uplay://launch/123/0"),("EA","origin2://game/launch?offerIds=fixture"),
            ("Battle.net","battlenet://fixture"),("GOG","goggalaxy://launch/123")] {
            let entry=game(json!({"source":source,"installed":true,"launch":uri}));
            assert!(matches!(plan_launch(&entry,&Value::Null,None).unwrap(),LaunchPlan::StoreUri {uri:actual,..} if actual==uri));
        }
    }

    #[test]
    fn malformed_or_conflicting_direct_launch_targets_cannot_be_guessed() {
        for direct in [json!({"executable":"relative.exe"}),json!({"file":42}),json!({"file":r"C:\One.exe","executable":r"D:\Two.exe"}),
            json!({"executable":r"C:\One.exe","args":"--raw"}),json!({"file":r"C:\One.exe","cwd":"relative"}),json!({"args":[]})] {
            assert!(plan_launch(&game(json!({"source":"Riot Games","installed":true,"directLaunch":direct})),&Value::Null,None).is_err());
        }
        let entry=game(json!({"source":"Standalone","installed":true,"directLaunch":{"file":r"C:\One.exe","args":vec!["x";64]}}));
        assert!(plan_launch(&entry,&json!({"profile":{"args":["extra"]}}),None).is_err());
    }
}

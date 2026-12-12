use crate::steam_friends::SteamFriends;
use serde_json::{Value, json};
use std::sync::Mutex;

pub fn open_target(target: &str, smoke: bool) -> Result<(), String> {
    if smoke {
        return Ok(());
    }
    if target.contains('\0') {
        return Err("Invalid destination.".into());
    }
    let wide: Vec<u16> = target.encode_utf16().chain([0]).collect();
    // Callers restrict this to a web address, a fixed launcher URI, or a verified local folder.
    let result = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            std::ptr::null_mut(),
            windows_sys::w!("open"),
            wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if result as isize <= 32 {
        return Err("Windows could not open the destination.".into());
    }
    Ok(())
}

pub fn open_web(input: &Value, smoke: bool) -> Result<Value, String> {
    let value = input
        .as_str()
        .filter(|value| value.len() <= 2048)
        .ok_or("Choose a web address.")?;
    let url = tauri::Url::parse(value).map_err(|_| "Invalid web address.")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Choose a web address without sign-in credentials.".into());
    }
    open_target(url.as_str(), smoke)?;
    Ok(json!(true))
}

pub(crate) fn combine(mut steam: Value, discord: &Value, hint: &str) -> Value {
    let steam_connected = steam["connected"] == true;
    let discord_connected = discord["connected"] == true;
    let steam_saved = steam["saved"] == true;
    let reauth = steam["reauthNotice"].as_str().map(str::to_owned);
    steam["steamIdHint"] = json!(
        steam["steamId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .unwrap_or(hint)
    );
    steam["steamSelf"] = steam["self"].clone();
    steam["discordSelf"] = discord["self"].clone();
    steam["saved"] = json!(discord["saved"] == true || steam_saved);
    steam["secureStorageAvailable"] = json!(true);
    steam["connected"] = json!(steam_connected || discord_connected);
    steam["stale"] = json!(
        (!steam_connected || steam["stale"] == true)
            && (!discord_connected || discord["stale"] == true)
    );
    if discord_connected {
        steam["checkedAt"] = if steam_connected {
            json!(
                steam["checkedAt"]
                    .as_f64()
                    .unwrap_or_default()
                    .min(discord["checkedAt"].as_f64().unwrap_or_default())
            )
        } else {
            discord["checkedAt"].clone()
        };
    }
    let mut rows = Vec::new();
    for provider in [&steam, discord] {
        for person in provider["friends"].as_array().into_iter().flatten() {
            let mut person = person.clone();
            person["stale"] = json!(provider["stale"] == true);
            rows.push(person);
        }
    }
    steam["friends"] = json!(rows);
    if let Some(error) = discord["error"].as_str().filter(|error| !error.is_empty()) {
        steam["error"] = json!(
            format!(
                "{} Discord: {error}",
                steam["error"].as_str().unwrap_or_default()
            )
            .trim()
        );
    }
    let discord_available = discord["available"] == true;
    let steam_msg = if steam_connected {
        "Friends and presence connected"
    } else if let Some(msg) = reauth.as_deref() {
        msg
    } else {
        "Connect your Steam friends list"
    };
    steam["providers"] = json!([
        {"id":"steam","name":"Steam","friendsSupported":true,"connected":steam_connected,
         "saved":steam_saved,"reauth":reauth.is_some(),
         "statusMode":"official-client","statusLabel":"Change in Steam","message":steam_msg},
        {"id":"epic","name":"Epic Games","friendsSupported":false,"connected":false,"statusMode":"official-client","statusLabel":"Open Epic Games","message":"Friends access needs Epic account setup for Orbit."},
        {"id":"discord","name":"Discord","friendsSupported":discord_available,"connected":discord_connected,
         "saved":discord["saved"],"connecting":discord["connecting"],"statusMode":"official-client","statusLabel":"Open Discord",
         "message":if discord_connected {"Discord friends connected"} else if discord_available {"Connect your friends while Discord is open."} else {"Discord friends setup is not included in this build."}}
    ]);
    steam
}

pub fn command(
    name: &str,
    input: &Value,
    steam: &Mutex<SteamFriends>,
    discord: &Value,
    profile_root: &std::path::Path,
    hint: &str,
    remember_accounts: bool,
    offline: bool,
    smoke: bool,
) -> Result<Value, String> {
    if name == "social:open-client" {
        let (url, message) = match input.as_str() {
            Some("steam") => ("steam://open/friends", "Steam Friends & Chat opened."),
            Some("discord") => ("https://discord.com/channels/@me", "Discord opened."),
            Some("epic") => ("com.epicgames.launcher://library", "Epic Games opened."),
            _ => return Err("Unknown social platform.".into()),
        };
        open_target(url, smoke)?;
        return Ok(json!({"message":message,"route":smoke.then_some(url)}));
    }
    let mut service = steam
        .try_lock()
        .map_err(|_| "Steam friends are busy. Try again shortly.")?;
    match name {
        "social:connect-steam" => {
            if smoke {
                return Err("Account linking is disabled in test runs.".into());
            }
            if offline {
                return Err("Turn off Offline mode to connect Steam friends.".into());
            }
            service.connect(input, profile_root, remember_accounts)?;
        }
        "social:get" if !offline && !smoke => service.resume(profile_root, remember_accounts),
        "social:refresh" if !offline && !smoke => service.refresh(),
        "social:disconnect" if input.as_str().unwrap_or("steam") == "steam" => {
            if !smoke {
                let _ = SteamFriends::forget(profile_root);
            }
            *service = SteamFriends::default();
        }
        "social:disconnect" if input == "discord" => {}
        "social:get" | "social:refresh" | "social:connect-discord" => {}
        "social:activity" => return Ok(json!({"games":[],"unavailable":true})),
        "social:image" | "social:profile" => {
            let snapshot = combine(service.snapshot(), discord, hint);
            let id = if name == "social:image" {
                &input["id"]
            } else {
                input
            };
            let person = snapshot["friends"]
                .as_array()
                .unwrap()
                .iter()
                .chain([&snapshot["steamSelf"], &snapshot["discordSelf"]])
                .find(|person| person["id"].is_string() && person["id"] == *id);
            if name == "social:image" {
                return Ok(if offline || !input["gameId"].is_null() {
                    Value::Null
                } else {
                    person
                        .map(|person| person["avatar"].clone())
                        .unwrap_or_default()
                });
            }
            let person = person.ok_or("Friend is not in the connected list.")?;
            let id = person["platformId"]
                .as_str()
                .ok_or("Invalid friend profile.")?;
            if !id.bytes().all(|b| b.is_ascii_digit()) || !(17..=20).contains(&id.len()) {
                return Err("Invalid friend profile.".into());
            }
            let url = if person["platform"] == "Discord" {
                format!("https://discord.com/users/{id}")
            } else {
                format!("https://steamcommunity.com/profiles/{id}/")
            };
            drop(service);
            return open_web(&json!(url), smoke);
        }
        _ => return Err("Unknown friends action.".into()),
    }
    Ok(combine(service.snapshot(), discord, hint))
}

use crate::dpapi;
use orbit_core::{history::now_millis, profile::Profile};
use serde_json::{Value, json};
use std::{collections::HashSet, path::Path};

const BAD_CREDENTIALS: &str = "Enter a 17-digit SteamID64 and a 32-character Steam Web API key.";
const HIDDEN_LIBRARY: &str =
    "Steam did not return a library. Make Game details public in Steam and try again.";
const SECRET_FILE: &str = "steam-library-credentials.dpapi";
const RECORD_LIMIT: usize = 30_000;

struct Credentials {
    id: String,
    key: String,
}

impl Credentials {
    fn new(id: &str, key: &str) -> Result<Self, String> {
        let (id, key) = (id.trim(), key.trim());
        if id.len() != 17
            || !id.bytes().all(|c| c.is_ascii_digit())
            || key.len() != 32
            || !key.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(BAD_CREDENTIALS.into());
        }
        Ok(Self {
            id: id.to_owned(),
            key: key.to_owned(),
        })
    }
}

pub struct SteamSync {
    account: Credentials,
    rows: Vec<Value>,
    player_name: String,
}

fn owned_rows(payload: &Value, checked: f64) -> Result<Vec<Value>, String> {
    let response = &payload["response"];
    let rows = match response["games"].as_array() {
        Some(rows) => rows,
        None if response["game_count"] == 0 => return Ok(Vec::new()),
        None => return Err(HIDDEN_LIBRARY.into()),
    };
    if rows.len() > RECORD_LIMIT {
        return Err("Steam returned too many games to import.".into());
    }
    if rows.is_empty()
        && response["game_count"]
            .as_u64()
            .is_some_and(|count| count > 0)
    {
        return Err("Steam returned an incomplete game list. Try the import again.".into());
    }
    let mut seen = HashSet::new();
    let mut records = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(app_id) = row["appid"]
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())
            .filter(|&id| id != 0)
        else {
            continue;
        };
        if app_id == 228980 || !seen.insert(app_id) {
            continue;
        }
        let id = app_id.to_string();
        let title = bounded_text(&row["name"], 512).unwrap_or_else(|| format!("Steam app {id}"));
        let art = format!("https://cdn.akamai.steamstatic.com/steam/apps/{id}");
        records.push(json!({
            "id":format!("steam:{id}"),
            "appId":id,"title":title,"source":"Steam","origin":"steam-account",
            "ownershipVerified":true,"installed":false,
            "playtime":row["playtime_forever"].as_u64().unwrap_or(0),
            "playtimeKnown":row["playtime_forever"].is_u64(),
            "playtimeRecent":row["playtime_2weeks"].as_u64(),
            "lastPlayed":row["rtime_last_played"].as_u64()
                .and_then(|time| time.checked_mul(1000)).filter(|&time| time <= 8_640_000_000_000_000)
                .unwrap_or(0),
            "statsSource":"Steam API","statsUpdatedAt":checked,
            "launch":format!("steam://rungameid/{id}"),"installUrl":format!("steam://install/{id}"),
            "cover":format!("{art}/library_600x900.jpg"),"hero":format!("{art}/library_hero.jpg"),
        }));
    }
    if !rows.is_empty() && records.is_empty() && !rows.iter().all(|row| row["appid"] == 228980) {
        return Err("Steam returned an invalid game list.".into());
    }
    Ok(records)
}

fn bounded_text(value: &Value, limit: usize) -> Option<String> {
    let text: String = value
        .as_str()?
        .chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn fetch_using(
    account: Credentials,
    request: impl Fn(&str, usize) -> Result<Value, String>,
) -> Result<SteamSync, String> {
    let arguments = format!(
        "%7B%22steamid%22%3A{}%2C%22include_appinfo%22%3Atrue%2C%22include_played_free_games%22%3Atrue%7D",
        account.id
    );
    let owned = request(
        &format!(
            "/IPlayerService/GetOwnedGames/v1/?key={}&input_json={arguments}",
            account.key
        ),
        12 * 1024 * 1024,
    )?;
    let rows = owned_rows(&owned, now_millis())?;
    let summaries = request(
        &format!(
            "/ISteamUser/GetPlayerSummaries/v2/?key={}&steamids={}",
            account.key, account.id
        ),
        512 * 1024,
    )?;
    let player = summaries["response"]["players"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["steamid"] == account.id)
        .ok_or("Steam did not return the requested account.")?;
    let player_name = bounded_text(&player["personaname"], 120).unwrap_or_default();
    Ok(SteamSync {
        account,
        rows,
        player_name,
    })
}

pub fn fetch(input: &Value, root: &Path, remember_enabled: bool) -> Result<SteamSync, String> {
    let id = input["steamId"].as_str().unwrap_or_default();
    let key = input["apiKey"].as_str().unwrap_or_default();
    let account = if id.trim().is_empty() && key.trim().is_empty() && remember_enabled {
        load(root)?
    } else {
        Credentials::new(id, key)?
    };
    fetch_using(account, |path, limit| {
        super::steam_friends::steam_request_limited(path, limit, true)
    })
}

fn merged_library(current: &Value, result: &SteamSync, cached: usize) -> Result<Value, String> {
    let mut next = current.clone();
    let imports = next["imports"]
        .as_array_mut()
        .ok_or("Library imports are unavailable.")?;
    imports.retain(|row| row["origin"] != "steam-account");
    if cached
        .saturating_add(imports.len())
        .saturating_add(result.rows.len())
        > RECORD_LIMIT
    {
        return Err("This Steam library exceeds Orbit’s library size limit.".into());
    }
    imports.extend_from_slice(&result.rows);
    next["steamId"] = json!(result.account.id);
    next["steamAccountName"] = json!(result.player_name);
    next["steamAccountVerified"] = json!(true);
    next["steamConnected"] = json!(true);
    Ok(next)
}

/// Apply only after the caller has rechecked Offline mode and any account reset.
pub fn apply(profile: &mut Profile, result: SteamSync) -> Result<(), String> {
    let cached = profile.cache["records"].as_array().map_or(0, Vec::len);
    let next = merged_library(&profile.library, &result, cached)?;
    let remember = profile.library["settings"]["rememberAccounts"] != false;
    let switched = profile.library["steamId"] != result.account.id;
    if !remember {
        forget(&profile.root)?;
    }
    let credential = remember.then(|| encode(&result.account)).transpose()?;
    profile.save_library(next)?;
    if let Some(bytes) = credential {
        if let Err(error) = save(&profile.root, &bytes) {
            if switched {
                forget(&profile.root)?;
            }
            return Err(error);
        }
    }
    Ok(())
}

fn encode(account: &Credentials) -> Result<Vec<u8>, String> {
    dpapi::encode_steam_pair(&account.id, &account.key)
}

fn load(root: &Path) -> Result<Credentials, String> {
    let (id, key) = dpapi::load_steam_pair(root, SECRET_FILE)?;
    Credentials::new(&id, &key)
}

fn save(root: &Path, bytes: &[u8]) -> Result<(), String> {
    dpapi::save_vault(root, SECRET_FILE, bytes).map_err(|_| {
        "Steam library imported, but Windows could not save the remembered connection.".into()
    })
}

pub fn forget(root: &Path) -> Result<(), String> {
    dpapi::forget_vault(root, SECRET_FILE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const ID: &str = "76561198000000000";
    const KEY: &str = "00000000000000000000000000000000";

    #[test]
    fn only_verified_steam_account_records_replace_previous_owned_games() {
        let requests = Cell::new(0);
        let result = fetch_using(Credentials::new(ID, KEY).unwrap(), |path, limit| {
            requests.set(requests.get() + 1);
            if path.starts_with("/IPlayerService/GetOwnedGames/v1/") {
                assert!(limit > 2 * 1024 * 1024);
                assert!(path.contains("include_appinfo"));
                return Ok(json!({"response":{"game_count":2,"games":[
                    {"appid":400,"name":"Portal","playtime_forever":125,"playtime_2weeks":40,"rtime_last_played":1234567},
                    {"appid":620,"name":"Portal 2","playtime_forever":0}
                ]}}));
            }
            assert!(path.starts_with("/ISteamUser/GetPlayerSummaries/v2/"));
            Ok(json!({"response":{"players":[{"steamid":ID,"personaname":"Fixture Player"}]}}))
        }).unwrap();
        assert_eq!(requests.get(), 2);
        let current = json!({"imports":[{"id":"old","origin":"steam-account"},{"id":"manual"}],"settings":{"rememberAccounts":false}});
        let next = merged_library(&current, &result, 2).unwrap();
        assert_eq!(next["steamAccountVerified"], true);
        assert_eq!(next["steamAccountName"], "Fixture Player");
        assert_eq!(next["imports"][0]["id"], "manual");
        let portal = &next["imports"][1];
        assert_eq!(portal["id"], "steam:400");
        assert_eq!(portal["installed"], false);
        assert_eq!(portal["playtime"], 125);
        assert_eq!(portal["playtimeRecent"], 40);
        assert_eq!(portal["lastPlayed"], 1234567000);
        assert_eq!(portal["ownershipVerified"], true);
        assert!(
            portal["cover"]
                .as_str()
                .unwrap()
                .ends_with("/400/library_600x900.jpg")
        );
        assert!(!serde_json::to_string(&next).unwrap().contains(KEY));
        assert!(merged_library(&current, &result, RECORD_LIMIT).is_err());
    }

    #[test]
    fn private_or_mismatched_accounts_do_not_import() {
        assert!(Credentials::new(ID, &"z".repeat(32)).is_err());
        assert!(owned_rows(&json!({"response":{}}), 1.0).is_err());
        assert!(
            owned_rows(&json!({"response":{"game_count":0}}), 1.0)
                .unwrap()
                .is_empty()
        );
        assert!(
            fetch_using(Credentials::new(ID, KEY).unwrap(), |path, _| {
                if path.contains("GetPlayerSummaries") {
                    return Ok(json!({"response":{"players":[{"steamid":"76561198000000001"}]}}));
                }
                Ok(json!({"response":{"game_count":0}}))
            })
            .is_err()
        );
    }
}

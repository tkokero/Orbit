use crate::dpapi;
use orbit_core::history::now_millis;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    ffi::c_void,
    path::Path,
    ptr::{null, null_mut},
    time::Instant,
};
use windows_sys::Win32::Networking::WinHttp::*;

struct Handle(*mut c_void);
impl Handle {
    fn new(value: *mut c_void) -> Result<Self, String> {
        if value.is_null() {
            Err(network_error())
        } else {
            Ok(Self(value))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        // Each handle is owned by this request and closed before its parent.
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn network_error() -> String {
    "Could not reach Steam. Check your connection and try again.".into()
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn steam_request(path: &str) -> Result<Value, String> {
    steam_request_limited(path, 2 * 1024 * 1024, false)
}

pub(super) fn steam_request_limited(
    path: &str,
    limit: usize,
    owned_library: bool,
) -> Result<Value, String> {
    let started = Instant::now();
    let agent = wide("Orbit");
    let host = wide("api.steampowered.com");
    let method = wide("GET");
    let path = wide(path);
    // WinHTTP validates TLS certificates. The host and HTTPS port are fixed.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        if WinHttpSetTimeouts(session.0, 5000, 5000, 10000, 10000) == 0 {
            return Err(network_error());
        }
        let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            method.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let disabled =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        if WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&raw const disabled).cast(),
            4,
        ) == 0
            || WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(network_error());
        }
        let mut status = 0u32;
        let mut size = 4u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        ) == 0
        {
            return Err(network_error());
        }
        match status {
            200 => {}
            401 | 403 if owned_library => {
                return Err("Steam denied access. Check your Web API key and Game details privacy settings.".into());
            }
            401 | 403 => return Err(
                "Steam denied access. Check your Web API key and Friends List privacy settings."
                    .into(),
            ),
            429 => {
                return Err("Steam is rate limiting requests. Wait a minute and try again.".into());
            }
            _ if owned_library => return Err("The Steam library service is unavailable.".into()),
            _ => return Err("The Steam friends service is unavailable.".into()),
        }
        let mut body = Vec::new();
        let mut buffer = [0u8; 16_384];
        loop {
            let remaining = std::time::Duration::from_secs(25).saturating_sub(started.elapsed());
            if remaining.is_zero() {
                return Err(network_error());
            }
            let receive_timeout = remaining.as_millis().clamp(1, 10_000) as u32;
            if receive_timeout < 10_000
                && WinHttpSetOption(
                    request.0,
                    WINHTTP_OPTION_RECEIVE_TIMEOUT,
                    (&raw const receive_timeout).cast(),
                    4,
                ) == 0
            {
                return Err(network_error());
            }
            let mut read = 0;
            if WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            ) == 0
            {
                return Err(network_error());
            }
            if read == 0 {
                break;
            }
            if body.len() + read as usize > limit {
                return Err("Steam returned too much data.".into());
            }
            body.extend_from_slice(&buffer[..read as usize]);
        }
        serde_json::from_slice(&body).map_err(|_| {
            if owned_library {
                "Steam returned an invalid library response.".into()
            } else {
                "Steam returned an invalid friends response.".into()
            }
        })
    }
}

fn steam_id(id: &str) -> bool {
    id.len() == 17 && id.bytes().all(|b| b.is_ascii_digit())
}

fn avatar(row: &Value) -> Option<&str> {
    ["avatarmedium", "avatarfull", "avatar"]
        .into_iter()
        .filter_map(|key| row[key].as_str())
        .find(|value| {
            let Ok(url) = tauri::Url::parse(value) else {
                return false;
            };
            url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && url.port().is_none()
                && url.host_str().is_some_and(|host| {
                    host.ends_with(".steamstatic.com")
                        || matches!(host, "steamcdn-a.akamaihd.net" | "media.steampowered.com")
                })
        })
}

fn player(id: &str, row: &Value, now: f64) -> Value {
    let (state, label) = match row["personastate"].as_u64() {
        Some(0) => ("offline", "Offline or hidden"),
        Some(1 | 5 | 6) => ("online", "Online"),
        Some(2) => ("busy", "Busy"),
        Some(3 | 4) => ("away", "Away"),
        _ => ("unknown", "Unavailable"),
    };
    let activity = row["gameextrainfo"]
        .as_str()
        .map(str::trim)
        .filter(|title| !title.is_empty() && !matches!(state, "offline" | "unknown"));
    let name: String = row["personaname"]
        .as_str()
        .unwrap_or("Steam player")
        .chars()
        .take(120)
        .collect();
    let game_id = activity.and_then(|_| row["gameid"].as_str()).filter(|id| {
        !id.is_empty() && id.len() <= 20 && id.bytes().all(|byte| byte.is_ascii_digit())
    });
    json!({"id":format!("steam:{id}"),"platform":"Steam","platformId":id,"name":name,
        "state":state,"stateLabel":label,"checkedAt":now,"avatar":avatar(row),"gameId":game_id,
        "activity":activity.map(|title|format!("Playing {}", title.chars().take(180).collect::<String>()))})
}

fn fetch_friends(
    id: &str,
    key: &str,
    request: impl Fn(&str) -> Result<Value, String>,
) -> Result<(Vec<Value>, Value), String> {
    let started = Instant::now();
    let raw = request(&format!(
        "/ISteamUser/GetFriendList/v1/?key={key}&steamid={id}&relationship=friend"
    ))?;
    let list = raw["friendslist"]["friends"]
        .as_array()
        .ok_or("Steam did not expose this friends list. Check its privacy settings.")?;
    if list.len() > 2000 {
        return Err("Steam returned more than 2,000 friends.".into());
    }
    let mut seen = HashSet::from([id]);
    let ids: Vec<_> = list
        .iter()
        .filter_map(|row| row["steamid"].as_str())
        .filter(|candidate| steam_id(candidate) && seen.insert(candidate))
        .collect();
    let all: Vec<_> = std::iter::once(id).chain(ids.iter().copied()).collect();
    let mut players = HashMap::new();
    let now = now_millis();
    for batch in all.chunks(100) {
        if started.elapsed().as_secs() >= 30 {
            return Err("Steam friends refresh timed out.".into());
        }
        let data = request(&format!(
            "/ISteamUser/GetPlayerSummaries/v2/?key={key}&steamids={}",
            batch.join(",")
        ))?;
        let rows = data["response"]["players"]
            .as_array()
            .ok_or("Steam did not return presence information.")?;
        for row in rows {
            if let Some(player_id) = row["steamid"]
                .as_str()
                .filter(|candidate| batch.contains(candidate))
            {
                players.insert(player_id.to_owned(), player(player_id, row, now));
            }
        }
    }
    let own = players
        .remove(id)
        .ok_or("Steam did not return the requested account.")?;
    let friends = ids
        .into_iter()
        .map(|friend| {
            players
                .remove(friend)
                .unwrap_or_else(|| player(friend, &Value::Null, now))
        })
        .collect();
    Ok((friends, own))
}

pub const FRIENDS_SECRET_FILE: &str = "steam-friends-credentials.dpapi";

#[derive(Default)]
pub struct SteamFriends {
    id: String,
    key: String,
    friends: Vec<Value>,
    own: Value,
    checked_at: f64,
    last_attempt: Option<Instant>,
    error: Option<String>,
    saved: bool,
    reauth_notice: Option<String>,
}

impl SteamFriends {
    pub fn has_saved(root: &Path) -> bool {
        dpapi::has_vault(root, FRIENDS_SECRET_FILE)
    }

    pub fn forget(root: &Path) -> Result<(), String> {
        dpapi::forget_vault(root, FRIENDS_SECRET_FILE)
    }

    pub fn set_reauth_notice(&mut self, notice: Option<String>) {
        self.reauth_notice = notice;
    }

    pub fn connect(&mut self, input: &Value, root: &Path, allow_remember: bool) -> Result<(), String> {
        let id = input["steamId"].as_str().filter(|id| steam_id(id));
        let key = input["apiKey"]
            .as_str()
            .filter(|key| key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()));
        let (Some(id), Some(key)) = (id, key) else {
            return Err("Enter a 17-digit SteamID64 and a 32-character Steam Web API key.".into());
        };
        let remember = allow_remember && input["remember"] == true;
        let (friends, own) = fetch_friends(id, key, steam_request)?;
        if remember {
            let bytes = dpapi::encode_steam_pair(id, key)?;
            dpapi::save_vault(root, FRIENDS_SECRET_FILE, &bytes)?;
        } else {
            let _ = Self::forget(root);
        }
        *self = Self {
            id: id.into(),
            key: key.into(),
            friends,
            own,
            checked_at: now_millis(),
            last_attempt: Some(Instant::now()),
            error: None,
            saved: remember,
            reauth_notice: None,
        };
        Ok(())
    }

    pub fn resume(&mut self, root: &Path, allow_remember: bool) {
        if !self.key.is_empty() || !allow_remember || !Self::has_saved(root) {
            return;
        }
        match dpapi::load_steam_pair(root, FRIENDS_SECRET_FILE) {
            Ok((id, key)) => {
                if !steam_id(&id) || key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
                    let _ = Self::forget(root);
                    self.reauth_notice = Some("Saved Steam friends credentials expired. Connect again.".into());
                    return;
                }
                match fetch_friends(&id, &key, steam_request) {
                    Ok((friends, own)) => {
                        *self = Self {
                            id,
                            key,
                            friends,
                            own,
                            checked_at: now_millis(),
                            last_attempt: Some(Instant::now()),
                            error: None,
                            saved: true,
                            reauth_notice: None,
                        };
                    }
                    Err(error) => {
                        self.saved = true;
                        self.error = Some(error);
                        self.last_attempt = Some(Instant::now());
                    }
                }
            }
            Err(_) => {
                let _ = Self::forget(root);
                self.reauth_notice = Some("Saved Steam friends credentials could not be accessed on this Windows session. Connect again.".into());
            }
        }
    }

    pub fn refresh(&mut self) {
        if self.key.is_empty()
            || self
                .last_attempt
                .is_some_and(|time| time.elapsed().as_secs() < 30)
        {
            return;
        }
        self.last_attempt = Some(Instant::now());
        match fetch_friends(&self.id, &self.key, steam_request) {
            Ok((friends, own)) => {
                self.friends = friends;
                self.own = own;
                self.error = None;
                self.checked_at = now_millis();
            }
            Err(error) => self.error = Some(error),
        }
    }
    pub fn snapshot(&self) -> Value {
        json!({"friends":self.friends,"self":self.own,"steamId":self.id,"checkedAt":self.checked_at,
            "connected":!self.key.is_empty(),"saved":self.saved,"reauthNotice":self.reauth_notice,
            "stale":self.error.is_some()||now_millis()-self.checked_at>120000.0,
            "error":self.error.as_deref().unwrap_or("")})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalizes_only_friends_returned_for_the_requested_account() {
        let owner = "76561198000000001";
        let friend = "76561198000000002";
        let (rows, own) = fetch_friends(owner, "test", |path| Ok(if path.contains("GetFriendList") {
            json!({"friendslist":{"friends":[{"steamid":friend},{"steamid":friend},{"steamid":owner},{"steamid":"invalid"}]}})
        } else {
            json!({"response":{"players":[{"steamid":owner},{"steamid":friend,"personastate":1,"gameextrainfo":"Portal 2","avatarmedium":"https://evil.test/cover"},{"steamid":"76561198000000003"}]}})
        })).unwrap();
        assert_eq!(own["platformId"], owner);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["activity"], "Playing Portal 2");
        assert!(rows[0]["avatar"].is_null());
    }
}

use serde_json::{Value, json};
use std::collections::HashSet;
use url::Url;

const MAX_SAVED: usize = 200; // Legacy Orbit backups can hold more than the normal editor limit.

fn place_id(input: &str) -> Option<&str> {
    if input.is_empty() || input.len() > 20 || !input.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let id = input.trim_start_matches('0');
    (!id.is_empty()).then_some(id)
}

fn official_url(id: &str) -> String {
    format!("https://www.roblox.com/games/{id}/")
}

fn id_from_url(input: &str) -> Option<String> {
    let input = input.trim();
    if let Some(id) = place_id(input) {
        return Some(id.to_owned());
    }
    if input.len() > 2048 {
        return None;
    }
    let url = Url::parse(input).ok()?;
    if url.scheme() != "https"
        || !matches!(url.host_str(), Some("roblox.com" | "www.roblox.com"))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    if url.path() == "/games/start" {
        return url
            .query_pairs()
            .find(|(key, _)| key == "placeId")
            .and_then(|(_, value)| place_id(&value).map(str::to_owned));
    }
    url.path()
        .strip_prefix("/games/")?
        .split('/')
        .next()
        .and_then(place_id)
        .map(str::to_owned)
}

/// Return the validated public experience index in the shape used by Electron's renderer.
pub fn saved_experiences(saved: &Value) -> Value {
    let mode = if saved["mode"] == "app" {
        "app"
    } else {
        "browser"
    };
    let mut games = Vec::new();
    let mut seen = HashSet::new();
    if let Some(rows) = saved["games"].as_array() {
        for row in rows.iter().take(MAX_SAVED) {
            let Some(title) = row["title"]
                .as_str()
                .map(str::trim)
                .filter(|title| !title.is_empty() && title.encode_utf16().count() <= 120)
            else {
                continue;
            };
            let Some(id) = row["url"].as_str().and_then(id_from_url) else {
                continue;
            };
            if !seen.insert(id.clone()) {
                continue;
            }
            let last_opened = row["lastOpened"]
                .as_f64()
                .filter(|stamp| (0.0..=8_640_000_000_000_000.0).contains(stamp))
                .unwrap_or_default() as u64;
            games.push(json!({
                "id": id,
                "placeId": id,
                "url": official_url(&id),
                "title": title,
                "lastOpened": last_opened,
            }));
        }
    }
    json!({"mode": mode, "games": games})
}

/// Yield saved library entries and a launcher card if discovery did not find Roblox.
pub fn library_entries(saved: &Value, records: &[Value]) -> Vec<Value> {
    let index = saved_experiences(saved);
    let Some(games) = index["games"].as_array().filter(|games| !games.is_empty()) else {
        return Vec::new();
    };
    let has_launcher = records.iter().any(|record| {
        record["source"] == "Roblox"
            && record["robloxPlaceId"].as_str().is_none_or(str::is_empty)
            && record["title"].as_str().is_some_and(|title| {
                title.eq_ignore_ascii_case("Roblox") || title.eq_ignore_ascii_case("Roblox Player")
            })
    });
    let mut entries = Vec::with_capacity(games.len() + usize::from(!has_launcher));
    if !has_launcher {
        entries.push(json!({
            "id": "roblox:launcher",
            "title": "Roblox",
            "source": "Roblox",
            "kind": "game",
            "origin": "roblox-launcher",
            "installed": false,
            "launcherAvailable": true,
            "launch": "https://www.roblox.com/",
            "installUrl": "https://www.roblox.com/",
        }));
    }
    entries.extend(games.iter().map(|game| {
        let id = game["placeId"].as_str().unwrap_or_default();
        json!({
            "id": format!("roblox:experience:{id}"),
            "robloxPlaceId": id,
            "title": game["title"],
            "source": "Roblox",
            "kind": "game",
            "origin": "roblox-experience",
            "installed": false,
            "launcherAvailable": true,
            "lastPlayed": game["lastOpened"],
            "launch": game["url"],
            "catalogNote": "Saved experience. Per-experience playtime is not available.",
        })
    }));
    entries
}

/// Resolve a saved experience to a canonical public URL or an exact native Roblox app URI.
pub fn launch_target(saved: &Value, id: &str, force_browser: bool) -> Option<String> {
    let id = place_id(id)?;
    let index = saved_experiences(saved);
    let _entry = index["games"]
        .as_array()?
        .iter()
        .find(|game| game["id"] == id)?;
    if !force_browser && index["mode"] == "app" {
        Some(format!("roblox://placeId={id}"))
    } else {
        Some(official_url(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::merge_library;

    #[test]
    fn accepts_electron_urls_and_canonicalizes_without_floating_point() {
        assert_eq!(id_from_url(" 000123 "), Some("123".into()));
        assert_eq!(
            id_from_url("https://www.roblox.com/games/99999999999999999999/Place?foo=bar"),
            Some("99999999999999999999".into())
        );
        assert_eq!(
            id_from_url("https://roblox.com/games/start?placeId=0007"),
            Some("7".into())
        );
        for url in [
            "0",
            "100000000000000000000",
            "http://roblox.com/games/1",
            "https://roblox.com.evil.test/games/1",
            "https://name@roblox.com/games/1",
            "https://roblox.com:8080/games/1",
            "https://roblox.com/share?placeId=1",
            "https://roblox.com/games/+1",
        ] {
            assert_eq!(id_from_url(url), None, "{url}");
        }
    }

    #[test]
    fn derives_read_only_index_without_retaining_unknown_fields_or_bad_rows() {
        let saved = json!({"mode":"app","games":[
            {"id":"stale","title":" Example ","url":"https://roblox.com/games/7/Example","lastOpened":42,"token":"private"},
            {"title":"Duplicate","url":"7"},
            {"title":"Rejected","url":"https://notroblox.com/games/2"}
        ]});
        assert_eq!(
            saved_experiences(&saved),
            json!({"mode":"app","games":[
                {"id":"7","placeId":"7","title":"Example","url":"https://www.roblox.com/games/7/","lastOpened":42}
            ]})
        );
        assert_eq!(
            saved_experiences(&Value::Null),
            json!({"mode":"browser","games":[]})
        );
        assert_eq!(
            launch_target(&saved, "7", false).as_deref(),
            Some("roblox://placeId=7")
        );
        assert_eq!(
            launch_target(&saved, "7", true).as_deref(),
            Some("https://www.roblox.com/games/7/")
        );
        assert_eq!(launch_target(&saved, "8", false), None);
    }

    #[test]
    fn merged_library_retains_specific_experiences_without_claiming_install_or_playtime() {
        let mut records = vec![
            json!({"title":"Roblox Player","source":"Roblox","id":"roblox:player","installed":true}),
        ];
        let saved = json!({"games":[
            {"title":"Shared name","url":"21","lastOpened":42},
            {"title":"Shared name","url":"22"}
        ]});
        let entries = library_entries(&saved, &records);
        assert_eq!(entries.len(), 2);
        assert_eq!(library_entries(&saved, &[])[0]["id"], "roblox:launcher");
        records.extend(entries);
        let merged = merge_library(&records, &json!({})).unwrap();
        let experience = merged
            .iter()
            .find(|game| game["robloxPlaceId"] == "21")
            .unwrap();
        assert_eq!(experience["id"], "0fbea0ff8d882f931f34");
        assert_eq!(experience["installed"], false);
        assert_eq!(experience["playtimeKnown"], false);
        assert_eq!(experience["lastPlayed"].as_f64(), Some(42.0));
        assert!(merged.iter().any(|game| game["robloxPlaceId"] == "22"));
    }
}

impl crate::profile::Profile {
    pub fn change_roblox(&mut self, action: &str, input: &Value) -> Result<Value, String> {
        let mut next = self.library.clone();
        let saved = &mut next["roblox"];
        if saved.is_null() {
            *saved = json!({"mode":"browser","games":[]});
        }
        if !saved.is_object() {
            return Err("Saved Roblox settings are invalid.".into());
        }
        if action == "roblox:mode" {
            let mode = input
                .as_str()
                .filter(|mode| matches!(*mode, "browser" | "app"))
                .ok_or("Choose Browser or Roblox app.")?;
            saved["mode"] = json!(mode);
        } else {
            if saved["games"].is_null() {
                saved["games"] = json!([]);
            }
            let rows = saved["games"]
                .as_array_mut()
                .ok_or("Saved Roblox experiences are invalid.")?;
            let id = if action == "roblox:remove" {
                input.as_str().and_then(place_id).map(str::to_owned)
            } else {
                input["url"].as_str().and_then(id_from_url)
            }
            .ok_or("Choose an official Roblox experience URL or place ID.")?;
            let existing = rows
                .iter()
                .position(|row| row["url"].as_str().and_then(id_from_url).as_deref() == Some(&id));
            if action == "roblox:remove" {
                rows.remove(existing.ok_or("That Roblox experience is no longer saved.")?);
            } else {
                let title = input["title"]
                    .as_str()
                    .map(str::trim)
                    .filter(|title| {
                        !title.is_empty()
                            && title.encode_utf16().count() <= 120
                            && !title.chars().any(char::is_control)
                    })
                    .ok_or("Enter a Roblox experience name of up to 120 characters.")?;
                if let Some(index) = existing {
                    rows[index]["title"] = json!(title);
                    rows[index]["id"] = json!(id);
                    rows[index]["placeId"] = json!(id);
                    rows[index]["url"] = json!(official_url(&id));
                } else {
                    if rows.len() >= 64 {
                        return Err("You can save up to 64 Roblox experiences.".into());
                    }
                    rows.push(json!({"id":id,"placeId":id,"title":title,"url":official_url(&id),"lastOpened":0}));
                }
            }
        }
        self.save_library(next)?;
        Ok(saved_experiences(&self.library["roblox"]))
    }
}

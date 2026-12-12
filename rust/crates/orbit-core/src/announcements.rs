use crate::profile::{read_json, replace_json};
use serde_json::{Value, json};
use std::{collections::HashSet, path::Path};

pub const MAX_SEEN: usize = 1000;

#[derive(Clone, Debug)]
pub struct AnnouncementItem {
    pub id: String,
    pub title: String,
    pub body: String,
    pub published_at: String,
    pub expires_at: Option<String>,
    pub min_version: Option<String>,
    pub max_version: Option<String>,
    pub release_url: Option<String>,
}

impl AnnouncementItem {
    pub fn from_value(val: &Value) -> Result<Self, String> {
        let id = val["id"].as_str().ok_or("Invalid announcement ID.")?;
        if id.is_empty()
            || id.len() > 80
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
            || !id.chars().next().unwrap().is_ascii_alphanumeric()
        {
            return Err("Announcement IDs must be unique.".into());
        }
        let title = val["title"]
            .as_str()
            .ok_or("Invalid announcement text.")?
            .trim();
        if title.is_empty() || title.chars().count() > 120 {
            return Err("Invalid announcement text.".into());
        }
        let body = val["body"]
            .as_str()
            .ok_or("Invalid announcement text.")?
            .trim();
        if body.is_empty() || body.chars().count() > 8000 {
            return Err("Invalid announcement text.".into());
        }
        let published_at = val["publishedAt"]
            .as_str()
            .ok_or("Invalid announcement dates.")?;
        if chrono::DateTime::parse_from_rfc3339(published_at).is_err() {
            return Err("Invalid announcement dates.".into());
        }
        let expires_at = if val["expiresAt"].is_null() {
            None
        } else if let Some(exp) = val["expiresAt"].as_str() {
            if chrono::DateTime::parse_from_rfc3339(exp).is_err() {
                return Err("Invalid announcement dates.".into());
            }
            Some(exp.to_string())
        } else {
            None
        };
        let min_version = val["minVersion"].as_str().map(String::from);
        let max_version = val["maxVersion"].as_str().map(String::from);
        let release_url = if let Some(url) = val["releaseUrl"].as_str() {
            Some(validate_release_url(url)?)
        } else {
            None
        };

        Ok(Self {
            id: id.to_string(),
            title: title.to_string(),
            body: body.to_string(),
            published_at: published_at.to_string(),
            expires_at,
            min_version,
            max_version,
            release_url,
        })
    }

    pub fn to_value(&self, seen: bool) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "body": self.body,
            "publishedAt": self.published_at,
            "expiresAt": self.expires_at,
            "minVersion": self.min_version,
            "maxVersion": self.max_version,
            "releaseUrl": self.release_url,
            "seen": seen
        })
    }
}

pub fn validate_release_url(value: &str) -> Result<String, String> {
    if value.len() > 600 {
        return Err("Invalid announcement link.".into());
    }
    let parsed = url::Url::parse(value).map_err(|_| "Invalid announcement link.")?;
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("github.com")
        || parsed.username() != ""
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err("Announcement links must point to Orbit releases.".into());
    }
    let path = parsed.path();
    let re = regex::Regex::new(r"^/tkokero/Orbit/releases(?:/tag/[^/]+)?/?$").unwrap();
    if !re.is_match(path) {
        return Err("Announcement links must point to Orbit releases.".into());
    }
    Ok(parsed.to_string())
}

fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let parts: Vec<&str> = v.trim().split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let major = parts[0].parse().ok()?;
    let minor = parts[1].parse().ok()?;
    let patch = parts[2].parse().ok()?;
    Some((major, minor, patch))
}

pub struct Announcements {
    pub items: Vec<AnnouncementItem>,
    pub welcome: Option<AnnouncementItem>,
    pub seen: HashSet<String>,
    pub checked_at: Option<String>,
}

impl Announcements {
    pub fn load(root: &Path) -> Result<Self, String> {
        let fallback = json!({"schemaVersion": 1, "items": [], "seen": []});
        let state = read_json(root, "orbit-announcements.json", 256 * 1024, fallback)?;
        let mut items = Vec::new();
        if let Some(arr) = state["items"].as_array() {
            for v in arr {
                if let Ok(item) = AnnouncementItem::from_value(v) {
                    items.push(item);
                }
            }
        }
        let mut seen = HashSet::new();
        if let Some(arr) = state["seen"].as_array() {
            for v in arr {
                if let Some(id) = v.as_str() {
                    seen.insert(id.to_string());
                }
            }
        }
        let checked_at = state["checkedAt"].as_str().map(String::from);

        let welcome_val = json!({
            "id": "orbit-040-rust-welcome",
            "title": "Welcome to Orbit 0.4.0",
            "body": "Orbit 0.4.0 is rebuilt with Rust and Tauri for faster startup, lower memory usage, and smooth animations.\n\nYour library, custom themes, collections, and settings are fully preserved.",
            "publishedAt": "2026-11-20T00:00:00Z",
            "minVersion": "0.4.0",
            "maxVersion": "0.4.0"
        });
        let welcome = AnnouncementItem::from_value(&welcome_val).ok();

        Ok(Self {
            items,
            welcome,
            seen,
            checked_at,
        })
    }

    pub fn eligible_items(&self, current_version: &str, now_ms: f64) -> Vec<AnnouncementItem> {
        let cur_ver = parse_version(current_version);
        let mut all = self.items.clone();
        if let Some(w) = &self.welcome {
            if !all.iter().any(|i| i.id == w.id) {
                all.push(w.clone());
            }
        }

        all.into_iter()
            .filter(|item| {
                let pub_dt = match chrono::DateTime::parse_from_rfc3339(&item.published_at) {
                    Ok(dt) => dt.timestamp_millis() as f64,
                    Err(_) => return false,
                };
                if pub_dt > now_ms {
                    return false;
                }
                if let Some(exp) = &item.expires_at {
                    if let Ok(exp_dt) = chrono::DateTime::parse_from_rfc3339(exp) {
                        if exp_dt.timestamp_millis() as f64 <= now_ms {
                            return false;
                        }
                    }
                }
                if let Some(min_v_str) = &item.min_version {
                    if let (Some(cur), Some(min_v)) = (cur_ver, parse_version(min_v_str)) {
                        if cur < min_v {
                            return false;
                        }
                    }
                }
                if let Some(max_v_str) = &item.max_version {
                    if let (Some(cur), Some(max_v)) = (cur_ver, parse_version(max_v_str)) {
                        if cur > max_v {
                            return false;
                        }
                    }
                }
                true
            })
            .collect()
    }

    pub fn snapshot(&self, current_version: &str, now_ms: f64, offline: bool) -> Value {
        let mut eligible = self.eligible_items(current_version, now_ms);
        eligible.sort_by(|a, b| {
            let t_a = chrono::DateTime::parse_from_rfc3339(&a.published_at)
                .map(|dt| dt.timestamp_millis())
                .unwrap_or(0);
            let t_b = chrono::DateTime::parse_from_rfc3339(&b.published_at)
                .map(|dt| dt.timestamp_millis())
                .unwrap_or(0);
            t_b.cmp(&t_a)
        });

        let mut items_val = Vec::new();
        let mut unread = 0;
        for item in &eligible {
            let seen = self.seen.contains(&item.id);
            if !seen {
                unread += 1;
            }
            items_val.push(item.to_value(seen));
        }

        json!({
            "items": items_val,
            "unread": unread,
            "checkedAt": self.checked_at,
            "error": "",
            "offline": offline
        })
    }

    pub fn mark_read(
        &mut self,
        root: &Path,
        id: &str,
        current_version: &str,
        now_ms: f64,
        offline: bool,
    ) -> Result<Value, String> {
        let eligible = self.eligible_items(current_version, now_ms);
        if !eligible.iter().any(|i| i.id == id) {
            return Err("This announcement is no longer available.".into());
        }
        if self.seen.contains(id) {
            return Ok(self.snapshot(current_version, now_ms, offline));
        }
        self.seen.insert(id.to_string());
        self.persist(root)?;
        Ok(self.snapshot(current_version, now_ms, offline))
    }

    pub fn release_url(
        &self,
        id: &str,
        current_version: &str,
        now_ms: f64,
    ) -> Result<String, String> {
        let eligible = self.eligible_items(current_version, now_ms);
        let item = eligible
            .iter()
            .find(|i| i.id == id)
            .ok_or("This announcement is no longer available.")?;
        item.release_url
            .clone()
            .ok_or_else(|| "This announcement has no release page.".into())
    }

    fn persist(&self, root: &Path) -> Result<(), String> {
        let mut seen_vec: Vec<_> = self.seen.iter().cloned().collect();
        if seen_vec.len() > MAX_SEEN {
            seen_vec.drain(0..seen_vec.len() - MAX_SEEN);
        }
        let items_val: Vec<_> = self.items.iter().map(|i| i.to_value(false)).collect();
        let state = json!({
            "schemaVersion": 1,
            "items": items_val,
            "seen": seen_vec,
            "checkedAt": self.checked_at
        });
        replace_json(root, "orbit-announcements.json", &state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_url_validation_accepts_only_orbit_releases() {
        assert!(validate_release_url("https://github.com/tkokero/Orbit/releases").is_ok());
        assert!(
            validate_release_url("https://github.com/tkokero/Orbit/releases/tag/v0.3.1").is_ok()
        );
        assert!(validate_release_url("https://github.com/tkokero/Orbit/releases/").is_ok());

        assert!(validate_release_url("http://github.com/tkokero/Orbit/releases").is_err());
        assert!(validate_release_url("https://malicious.com/tkokero/Orbit/releases").is_err());
        assert!(validate_release_url("https://github.com/other/Orbit/releases").is_err());
        assert!(validate_release_url("https://github.com/tkokero/Orbit/issues").is_err());
        assert!(validate_release_url("https://github.com/tkokero/Orbit/releases?query=1").is_err());
    }

    #[test]
    fn announcements_snapshot_and_mark_read() {
        let temp = std::env::temp_dir().join(format!(
            "orbit-ann-test-{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&temp);

        let now_ms = 1795500000000.0;
        let mut ann = Announcements::load(&temp).unwrap();
        let snap = ann.snapshot("0.4.0", now_ms, true);
        assert!(snap["items"].as_array().unwrap().len() >= 1);
        assert_eq!(snap["unread"], 1);

        let id = snap["items"][0]["id"].as_str().unwrap().to_string();
        let updated = ann.mark_read(&temp, &id, "0.4.0", now_ms, true).unwrap();
        assert_eq!(updated["unread"], 0);

        let reloaded = Announcements::load(&temp).unwrap();
        let reloaded_snap = reloaded.snapshot("0.4.0", now_ms, true);
        assert_eq!(reloaded_snap["unread"], 0);

        let _ = std::fs::remove_dir_all(temp);
    }
}

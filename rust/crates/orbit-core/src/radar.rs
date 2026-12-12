//! Local custom releases and read-only release caches in Electron's file formats.
mod artwork;

use crate::profile::{Profile, read_json, replace_json};
use chrono::{Days, Local, NaiveDate, Utc};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const FILE: &str = "upcoming-calendar.json.custom";
const STEAM_FILE: &str = "upcoming-calendar.json";
const PLATFORMS_FILE: &str = "upcoming-calendar.json.platforms";
const SCHEDULE_LINK: &str = "https://www.gamesradar.com/video-game-release-dates/";
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_RELEASES: usize = 500;
const MAX_IMAGE: usize = 350_000;
const IMAGE_PREFIX: &str = "data:image/webp;base64,";
static SERIAL: AtomicU64 = AtomicU64::new(0);

pub struct Radar {
    root: PathBuf,
    rows: Vec<Value>,
    read_failed: bool,
    cached: CachedCalendar,
    artwork: artwork::SavedArtwork,
}

impl Radar {
    /// Open the local calendar in an already validated Orbit profile.
    pub fn open(profile: &Profile) -> Self {
        let root = profile.root.clone();
        let (rows, read_failed) = match read_json(&root, FILE, MAX_BYTES, json!([])) {
            Ok(Value::Array(rows)) if rows.len() <= MAX_RELEASES => (rows, false),
            _ => (Vec::new(), true),
        };
        let now = Utc::now().timestamp_millis();
        let cached = CachedCalendar::open(&root, now);
        let artwork = artwork::SavedArtwork::open(&root, now);
        Self {
            root,
            rows,
            read_failed,
            cached,
            artwork,
        }
    }

    pub fn snapshot(&self) -> Value {
        self.snapshot_on(Local::now().date_naive())
    }

    /// Commit independently successful feeds; missing values keep the old cache.
    pub fn apply_feeds(
        &mut self,
        steam: Option<Value>,
        platforms: Option<Value>,
    ) -> Result<(), String> {
        let now = Utc::now().timestamp_millis();
        for (name, feed, limit, row_limit) in [
            (STEAM_FILE, steam, 2 * 1024 * 1024, 6000),
            (PLATFORMS_FILE, platforms, 1024 * 1024, 2000),
        ] {
            let Some(mut feed) = feed else {
                continue;
            };
            let checked = feed["checkedAt"]
                .as_i64()
                .filter(|n| *n >= 0 && *n <= now + 60_000)
                .ok_or("The release feed has an invalid timestamp.")?;
            if feed["windowDays"] != 31 || feed["artVersion"] != 1 {
                return Err("The release feed has an unsupported format.".into());
            }
            let rows = feed["games"]
                .as_array()
                .filter(|rows| rows.len() <= row_limit)
                .ok_or("The release feed is too large.")?;
            if rows.iter().any(|row| {
                if name == STEAM_FILE {
                    CachedRelease::steam(row).is_none()
                } else {
                    CachedRelease::gamesradar(row).is_none()
                }
            }) {
                return Err("The release feed contains invalid entries.".into());
            }
            if name == STEAM_FILE && feed["partial"] == true {
                if let Some(previous) = SavedFeed::read(&self.root, name, limit, row_limit, now) {
                    let mut ids: std::collections::HashSet<_> = rows
                        .iter()
                        .filter_map(|r| r["id"].as_str().map(str::to_owned))
                        .collect();
                    let today = Local::now().date_naive();
                    let end = window_end(today);
                    let extra: Vec<_> = previous
                        .rows
                        .into_iter()
                        .filter(|r| {
                            CachedRelease::steam(r).is_some_and(|(_, release)| {
                                release.day >= today && release.day < end
                            }) && r["id"].as_str().is_some_and(|id| ids.insert(id.to_owned()))
                        })
                        .collect();
                    feed["games"].as_array_mut().unwrap().extend(extra);
                }
            }
            if feed["games"].as_array().unwrap().len() > row_limit
                || serde_json::to_vec(&feed).map_err(|e| e.to_string())?.len() as u64 > limit
            {
                return Err("The release feed exceeds its cache limit.".into());
            }
            feed["checkedAt"] = json!(checked);
            replace_json(&self.root, name, &feed)?;
            // Update memory after each successful file write, even if the other fails.
            self.cached = CachedCalendar::open(&self.root, now);
        }
        Ok(())
    }

    fn snapshot_on(&self, today: NaiveDate) -> Value {
        let end = window_end(today);
        let mut custom = Vec::new();
        let mut games: Vec<_> = self
            .cached
            .releases
            .iter()
            .filter(|(_, release)| today <= release.day && release.day < end)
            .map(|(id, release)| {
                let cached_art = self.artwork.image(&self.root, id, release);
                release.as_json(
                    id,
                    self.artwork.rank(id, &release.title),
                    cached_art.as_deref(),
                )
            })
            .collect();
        for row in &self.rows {
            let Some(id) = row["id"].as_str().filter(|id| valid_id(id)) else {
                continue;
            };
            let Some(fields) = ReleaseFields::from_value(row) else {
                continue;
            };
            let mut view = json!({
                "id":id,"title":fields.title,"date":fields.date,"platforms":fields.platforms,
                "source":"Custom","url":fields.url,
            });
            if today <= fields.day && fields.day < end {
                games.push(view.clone());
            }
            if !fields.image.is_empty() {
                view["image"] = json!(fields.image);
            }
            custom.push(view);
        }
        games.sort_by(|a, b| {
            a["date"]
                .as_str()
                .cmp(&b["date"].as_str())
                .then_with(|| a["title"].as_str().cmp(&b["title"].as_str()))
        });
        let mut result = json!({
            "start":today.format("%Y-%m-%d").to_string(),
            "end":end.format("%Y-%m-%d").to_string(),
            "localOnly":true, "offline":true, "loading":false,
            "stale":!self.cached.releases.is_empty(),
            "partial":self.cached.steam.is_some_and(|status| status.partial),
            "checkedAt":self.cached.steam.and_then(|status| status.checked_at)
                .or_else(|| self.cached.platforms.and_then(|status| status.checked_at)),
            "nextCheckAt":null, "sources":self.cached.sources(),
            "error": self.read_failed.then_some("Saved custom releases could not be read. The original file was kept."),
            "crossPlatformLoading":false,
        });
        result["games"] = Value::Array(games);
        result["customReleases"] = Value::Array(custom);
        result
    }

    pub fn save(&mut self, input: &Value) -> Result<Value, String> {
        self.ensure_writable()?;
        let fields = ReleaseFields::from_value(input)
            .ok_or("Enter a title, a valid release date, and an optional HTTPS link.")?;
        let mut next = self.rows.clone();
        let input_id = optional_text(input, "id").ok_or("Custom release not found.")?;
        let (id, mut row) = if input_id.is_empty() {
            if next.len() >= MAX_RELEASES {
                return Err("You can save up to 500 custom releases.".into());
            }
            (new_id(&next), json!({}))
        } else {
            let index = find_row(&next, input_id).ok_or("Custom release not found.")?;
            (input_id.into(), next.remove(index))
        };
        row["id"] = Value::String(id);
        row["title"] = json!(fields.title);
        row["date"] = json!(fields.date);
        row["platforms"] = json!(fields.platforms);
        row["source"] = json!("Custom");
        row["url"] = json!(fields.url);
        if fields.image.is_empty() {
            row.as_object_mut()
                .expect("validated release is an object")
                .remove("image");
        } else {
            row["image"] = json!(fields.image);
        }
        next.push(row);
        self.write(next)
    }

    pub fn remove(&mut self, id: &str) -> Result<Value, String> {
        self.ensure_writable()?;
        let index = find_row(&self.rows, id).ok_or("Custom release not found.")?;
        let mut next = self.rows.clone();
        next.remove(index);
        self.write(next)
    }

    pub fn image(&self, id: &str) -> Option<String> {
        if let Some(release) = self.cached.releases.get(id) {
            if let Some(img) = self.artwork.image(&self.root, id, release) {
                return Some(img);
            }
            if let Some(art) = release.artwork.as_ref() {
                return Some(art.clone());
            }
        }
        let index = find_row(&self.rows, id)?;
        let image = ReleaseFields::from_value(&self.rows[index])?.image;
        (!image.is_empty()).then(|| image.to_owned())
    }

    /// Return a validated link for the shell to open on an explicit user action.
    pub fn link(&self, id: &str) -> Result<&str, String> {
        self.link_on(id, Local::now().date_naive())
    }

    fn link_on(&self, id: &str, today: NaiveDate) -> Result<&str, String> {
        if let Some(release) = self
            .cached
            .releases
            .get(id)
            .filter(|release| today <= release.day && release.day < window_end(today))
        {
            return Ok(&release.url);
        }
        let index = find_row(&self.rows, id).ok_or("Release not found.")?;
        ReleaseFields::from_value(&self.rows[index])
            .map(|fields| fields.url)
            .filter(|url| !url.is_empty())
            .ok_or_else(|| "This release has no link.".into())
    }

    fn ensure_writable(&self) -> Result<(), String> {
        if self.read_failed {
            return Err(
                "Saved custom releases could not be read. The original file was kept.".into(),
            );
        }
        Ok(())
    }

    fn write(&mut self, next: Vec<Value>) -> Result<Value, String> {
        let value = Value::Array(next);
        let size = serde_json::to_vec_pretty(&value)
            .map_err(|e| e.to_string())?
            .len();
        if size as u64 > MAX_BYTES {
            return Err(
                "Custom release previews use too much space. Remove a preview first.".into(),
            );
        }
        replace_json(&self.root, FILE, &value)?;
        let Value::Array(rows) = value else {
            unreachable!()
        };
        self.rows = rows;
        Ok(self.snapshot())
    }
}

fn window_end(today: NaiveDate) -> NaiveDate {
    today
        .checked_add_days(Days::new(31))
        .unwrap_or(NaiveDate::MAX)
}

#[derive(Clone, Copy)]
struct FeedStatus {
    checked_at: Option<i64>,
    partial: bool,
}

struct SavedFeed {
    rows: Vec<Value>,
    status: FeedStatus,
}

impl SavedFeed {
    fn read(root: &Path, name: &str, byte_limit: u64, row_limit: usize, now: i64) -> Option<Self> {
        let mut data = read_json(root, name, byte_limit, Value::Null).ok()?;
        let timestamp = data["checkedAt"].as_i64()?;
        if timestamp < 0 || timestamp > now.saturating_add(60_000) {
            return None;
        }
        let status = FeedStatus {
            checked_at: (timestamp > 0 && data["windowDays"] == 31 && data["artVersion"] == 1)
                .then_some(timestamp),
            partial: data["partial"] == true,
        };
        let Value::Array(mut rows) = data.as_object_mut()?.remove("games")? else {
            return None;
        };
        rows.truncate(row_limit);
        Some(Self { rows, status })
    }
}

#[derive(Default)]
struct CachedCalendar {
    releases: BTreeMap<String, CachedRelease>,
    steam: Option<FeedStatus>,
    platforms: Option<FeedStatus>,
}

impl CachedCalendar {
    fn open(root: &Path, now: i64) -> Self {
        let mut cache = Self::default();
        let mut by_title_and_date = HashMap::new();
        if let Some(feed) = SavedFeed::read(root, STEAM_FILE, 2 * 1024 * 1024, 6000, now) {
            cache.steam = Some(feed.status);
            for (id, release) in feed.rows.iter().filter_map(CachedRelease::steam) {
                if cache.releases.contains_key(id) {
                    continue;
                }
                if let Some(key) = release.identity() {
                    by_title_and_date.insert(key, id.to_owned());
                }
                cache.releases.insert(id.to_owned(), release);
            }
        }
        if let Some(feed) = SavedFeed::read(root, PLATFORMS_FILE, 1024 * 1024, 2000, now) {
            cache.platforms = Some(feed.status);
            for (id, release) in feed.rows.iter().filter_map(CachedRelease::gamesradar) {
                let key = release.identity();
                if let Some(merged) = key
                    .as_ref()
                    .and_then(|key| by_title_and_date.get(key))
                    .and_then(|id| cache.releases.get_mut(id))
                {
                    merged.platforms = release.platforms;
                    if merged.source == "Steam" {
                        merged.source = "Steam · GamesRadar+";
                    }
                    continue;
                }
                if cache.releases.contains_key(id) {
                    continue;
                }
                if let Some(key) = key {
                    by_title_and_date.insert(key, id.to_owned());
                }
                cache.releases.insert(id.to_owned(), release);
            }
        }
        cache
    }

    fn sources(&self) -> Vec<Value> {
        [("Steam", self.steam), ("GamesRadar+", self.platforms)]
            .into_iter()
            .filter_map(|(name, status)| {
                status
                    .map(|source| json!({"name":name, "checkedAt":source.checked_at, "error":null}))
            })
            .collect()
    }
}

struct CachedRelease {
    title: String,
    day: NaiveDate,
    platforms: String,
    source: &'static str,
    url: String,
    artwork: Option<String>,
}

impl CachedRelease {
    fn steam(row: &Value) -> Option<(&str, Self)> {
        let id = row["id"].as_str()?;
        if !id.bytes().all(|byte| byte.is_ascii_digit())
            || id.len() > 10
            || id.parse::<u32>().ok()? == 0
        {
            return None;
        }
        let release = Self {
            title: release_title(row)?.to_owned(),
            day: date(row["date"].as_str()?)?,
            platforms: "PC".into(),
            source: "Steam",
            url: format!("https://store.steampowered.com/app/{id}/"),
            artwork: row["image"].as_str().and_then(artwork::steam_url),
        };
        Some((id, release))
    }

    fn gamesradar(row: &Value) -> Option<(&str, Self)> {
        let id = row["id"].as_str()?;
        let hash = id.strip_prefix("schedule:")?;
        let platforms = optional_text(row, "platforms")?.trim();
        if hash.len() != 20
            || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            || row["url"] != SCHEDULE_LINK
            || platforms.encode_utf16().count() > 150
        {
            return None;
        }
        let release = Self {
            title: release_title(row)?.to_owned(),
            day: date(row["date"].as_str()?)?,
            platforms: platforms.into(),
            source: "GamesRadar+",
            url: SCHEDULE_LINK.into(),
            artwork: None,
        };
        Some((id, release))
    }

    fn identity(&self) -> Option<(NaiveDate, String)> {
        let title: String = self
            .title
            .to_lowercase()
            .chars()
            .filter(|ch| ch.is_alphanumeric())
            .collect();
        (!title.is_empty()).then_some((self.day, title))
    }

    fn as_json(&self, id: &str, rank: Option<usize>, cached_art: Option<&str>) -> Value {
        let mut obj = json!({
            "id":id, "title":self.title, "date":self.day.format("%Y-%m-%d").to_string(),
            "platforms":self.platforms, "source":self.source, "url":self.url, "popularityRank":rank,
        });
        if let Some(art) = cached_art.or(self.artwork.as_deref()) {
            obj["image"] = json!(art);
        }
        obj
    }
}

fn new_id(rows: &[Value]) -> String {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    loop {
        let sequence = SERIAL.fetch_add(1, Ordering::Relaxed);
        let id = format!("custom:{time:x}-{:x}-{sequence:x}", std::process::id());
        if !rows
            .iter()
            .any(|row| row["id"].as_str() == Some(id.as_str()))
        {
            return id;
        }
    }
}

fn steam_id(id: &str) -> bool {
    id.len() <= 10
        && id.bytes().all(|byte| byte.is_ascii_digit())
        && id.parse::<u32>().is_ok_and(|number| number > 0)
}

fn valid_id(id: &str) -> bool {
    id.strip_prefix("custom:").is_some_and(|s| {
        !s.is_empty()
            && s.len() <= 72
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

fn find_row(rows: &[Value], id: &str) -> Option<usize> {
    if !valid_id(id) {
        return None;
    }
    rows.iter().position(|row| row["id"].as_str() == Some(id))
}

fn date(value: &str) -> Option<NaiveDate> {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || !bytes.iter().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return None;
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()
}

fn optional_text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    match value.get(key) {
        None | Some(Value::Null) => Some(""),
        Some(other) => other.as_str(),
    }
}

fn release_title(row: &Value) -> Option<&str> {
    let title = row["title"].as_str()?.trim();
    (!title.is_empty() && title.encode_utf16().count() <= 200).then_some(title)
}

struct ReleaseFields<'a> {
    title: &'a str,
    date: &'a str,
    day: NaiveDate,
    platforms: &'a str,
    url: &'a str,
    image: &'a str,
}

impl<'a> ReleaseFields<'a> {
    fn from_value(value: &'a Value) -> Option<Self> {
        let title = release_title(value)?;
        let release_date = value["date"].as_str()?;
        let day = date(release_date)?;
        let platforms = optional_text(value, "platforms")?.trim();
        let url = optional_text(value, "url")?.trim();
        let image = optional_text(value, "image")?;
        if platforms.encode_utf16().count() > 150
            || (!url.is_empty() && !safe_https(url))
            || !valid_image(image)
        {
            return None;
        }
        Some(Self {
            title,
            date: release_date,
            day,
            platforms,
            url,
            image,
        })
    }
}

fn valid_image(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    if value.len() > MAX_IMAGE {
        return false;
    }
    let Some(payload) = value.strip_prefix(IMAGE_PREFIX) else {
        return false;
    };
    let base = payload.trim_end_matches('=');
    !base.is_empty()
        && payload.len() % 4 == 0
        && payload.len() - base.len() <= 2
        && base
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

fn safe_https(value: &str) -> bool {
    if value.encode_utf16().count() > 2000
        || value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return false;
    }
    let Some((scheme, rest)) = value.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port),
        None => (authority, "443"),
    };
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) || port.parse::<u16>().is_err()
    {
        return false;
    }
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.len() > 253
        || !host.contains('.')
        || host.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return false;
    }
    let final_label = host
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(final_label.as_str(), "local" | "localhost" | "internal") {
        return false;
    }
    if final_label.bytes().all(|b| b.is_ascii_digit())
        || final_label
            .strip_prefix("0x")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        let Ok(ip) = host.parse::<Ipv4Addr>() else {
            return false;
        };
        return !(ip.is_private()
            || ip.is_loopback()
            || ip.is_link_local()
            || ip.is_unspecified()
            || ip.is_multicast()
            || ip.is_broadcast()
            || ip.octets()[0] == 0);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const IMAGE: &str = "data:image/webp;base64,UklGRgQAAABXRUJQ";
    const URL: &str = "https://store.example.com/game#details";

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "orbit-radar-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            Self(fs::canonicalize(root).unwrap())
        }

        fn seed(&self, value: &Value) {
            self.seed_file(FILE, value);
        }

        fn seed_file(&self, name: &str, value: &Value) {
            fs::write(self.0.join(name), serde_json::to_vec(value).unwrap()).unwrap();
        }

        fn open(&self) -> Radar {
            Radar::open(&Profile::open(&self.0).unwrap())
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            if self.0.parent() == fs::canonicalize(std::env::temp_dir()).ok().as_deref()
                && self
                    .0
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("orbit-radar-"))
            {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn keeps_out_of_range_rows_editable_and_builds_31_day_calendar() {
        let fixture = Fixture::new();
        fixture.seed(&json!([
            {"id":"custom:later", "title":"Future", "date":"2024-03-31"},
            {"id":"custom:before", "title":"Past", "date":"2024-02-28"},
            {"id":"custom:last", "title":"Last day", "date":"2024-03-30"},
            {"id":"custom:alpha", "title":"Alpha", "date":"2024-03-30"},
            {"id":"custom:first", "title":"Leap day", "date":"2024-02-29", "image":IMAGE},
        ]));
        let radar = fixture.open();
        let snapshot = radar.snapshot_on(NaiveDate::from_ymd_opt(2024, 2, 29).unwrap());
        assert_eq!(snapshot["start"], "2024-02-29");
        assert_eq!(snapshot["end"], "2024-03-31");
        assert_eq!(snapshot["localOnly"], true);
        assert_eq!(snapshot["loading"], false);
        assert_eq!(snapshot["customReleases"].as_array().unwrap().len(), 5);
        assert_eq!(
            snapshot["games"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["custom:first", "custom:alpha", "custom:last"]
        );
        assert!(snapshot["games"][0].get("image").is_none());
        assert_eq!(radar.image("custom:first").as_deref(), Some(IMAGE));
    }

    #[test]
    fn merges_saved_feeds_with_custom_rows_and_uses_known_source_links() {
        let fixture = Fixture::new();
        let platforms_id = "schedule:0123456789abcdef0123";
        let merged_id = "schedule:fedcba9876543210fedc";
        fixture.seed_file(STEAM_FILE, &json!({
            "checkedAt":1709182023000_i64,"windowDays":31,"artVersion":1,"partial":true,
            "games":[
                {"id":"42","title":"Moon Race!","date":"2024-02-29","url":"https://untrusted.example.com","image":"https://untrusted.example.com/preview"},
                {"id":"43","title":"Outer window","date":"2024-03-31"},
                {"id":"44","title":"Steam only","date":"2024-03-01"},
            ],
        }));
        fixture.seed_file(PLATFORMS_FILE, &json!({
            "checkedAt":1709182024000_i64,"windowDays":31,"artVersion":1,
            "games":[
                {"id":merged_id,"title":"moon race","date":"2024-02-29","url":SCHEDULE_LINK,"platforms":"PC, Switch"},
                {"id":platforms_id,"title":"Console release","date":"2024-03-30","url":SCHEDULE_LINK,"platforms":"PS5"},
            ],
        }));
        fixture.seed(&json!([{"id":"custom:manual","title":"Manual release","date":"2024-03-02"}]));

        let mut radar = fixture.open();
        let today = NaiveDate::from_ymd_opt(2024, 2, 29).unwrap();
        let snapshot = radar.snapshot_on(today);
        let games = snapshot["games"].as_array().unwrap();
        assert_eq!(
            games
                .iter()
                .map(|game| game["id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["42", "44", "custom:manual", platforms_id,]
        );
        assert_eq!(games[0]["source"], "Steam · GamesRadar+");
        assert_eq!(games[0]["platforms"], "PC, Switch");
        assert!(games[0].get("image").is_none());
        assert_eq!(games[1]["source"], "Steam");
        assert_eq!(games[3]["source"], "GamesRadar+");
        assert_eq!(snapshot["customReleases"].as_array().unwrap().len(), 1);
        assert_eq!(snapshot["offline"], true);
        assert_eq!(snapshot["stale"], true);
        assert_eq!(snapshot["partial"], true);
        assert_eq!(snapshot["checkedAt"], 1709182023000_i64);
        assert_eq!(snapshot["sources"][1]["checkedAt"], 1709182024000_i64);
        assert!(snapshot["nextCheckAt"].is_null());
        assert_eq!(
            radar.link_on("42", today).unwrap(),
            "https://store.steampowered.com/app/42/"
        );
        assert_eq!(radar.link_on(platforms_id, today).unwrap(), SCHEDULE_LINK);
        assert!(radar.link_on("43", today).is_err());
        assert!(radar.link_on(merged_id, today).is_err());
        assert_eq!(radar.image("42"), None);

        let steam_bytes = fs::read(fixture.0.join(STEAM_FILE)).unwrap();
        let platform_bytes = fs::read(fixture.0.join(PLATFORMS_FILE)).unwrap();
        assert!(radar.remove("42").is_err());
        radar.remove("custom:manual").unwrap();
        assert_eq!(fs::read(fixture.0.join(STEAM_FILE)).unwrap(), steam_bytes);
        assert_eq!(
            fs::read(fixture.0.join(PLATFORMS_FILE)).unwrap(),
            platform_bytes
        );
    }

    #[test]
    fn ignores_future_stamps_and_invalid_rows_but_reads_legacy_cache_dates() {
        let fixture = Fixture::new();
        fixture.seed_file(
            STEAM_FILE,
            &json!({
                "checkedAt":253402300799000_i64,"windowDays":31,"artVersion":1,
                "games":[{"id":"42","title":"Wrong clock","date":"2024-03-01"}],
            }),
        );
        let known = "schedule:0123456789abcdef0123";
        let wrong_link = "schedule:aaaaaaaaaaaaaaaaaaaa";
        let wrong_date = "schedule:bbbbbbbbbbbbbbbbbbbb";
        fixture.seed_file(PLATFORMS_FILE, &json!({
            "checkedAt":1709182023000_i64,"windowDays":30,
            "games":[
                {"id":known,"title":"Legacy row","date":"2024-03-01","url":SCHEDULE_LINK},
                {"id":wrong_link,"title":"Wrong host","date":"2024-03-01","url":"https://www.gamesradar.com.example.com/"},
                {"id":wrong_date,"title":"Impossible date","date":"2024-02-30","url":SCHEDULE_LINK},
                {"id":"schedule:bad","title":"Invalid key","date":"2024-03-01","url":SCHEDULE_LINK},
            ],
        }));
        let radar = fixture.open();
        let today = NaiveDate::from_ymd_opt(2024, 2, 29).unwrap();
        let snapshot = radar.snapshot_on(today);
        let games = snapshot["games"].as_array().unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0]["id"], known);
        assert_eq!(snapshot["sources"].as_array().unwrap().len(), 1);
        assert!(snapshot["checkedAt"].is_null());
        assert!(snapshot["sources"][0]["checkedAt"].is_null());
        assert!(radar.link_on("42", today).is_err());
        assert!(radar.link_on(wrong_link, today).is_err());
        assert!(radar.link_on(wrong_date, today).is_err());
    }

    #[test]
    fn keeps_the_custom_calendar_available_when_a_feed_cache_cannot_be_read() {
        let fixture = Fixture::new();
        let steam_file = fixture.0.join(STEAM_FILE);
        fs::File::create(&steam_file)
            .unwrap()
            .set_len(2 * 1024 * 1024 + 1)
            .unwrap();
        fs::write(fixture.0.join(PLATFORMS_FILE), b"unfinished").unwrap();
        fixture.seed(&json!([{"id":"custom:manual","title":"Manual release","date":"2024-03-02"}]));
        let radar = fixture.open();
        let today = NaiveDate::from_ymd_opt(2024, 2, 29).unwrap();
        let snapshot = radar.snapshot_on(today);
        assert_eq!(snapshot["games"].as_array().unwrap().len(), 1);
        assert_eq!(snapshot["games"][0]["id"], "custom:manual");
        assert_eq!(snapshot["sources"], json!([]));
        assert_eq!(fs::metadata(steam_file).unwrap().len(), 2 * 1024 * 1024 + 1);
        assert_eq!(
            fs::read(fixture.0.join(PLATFORMS_FILE)).unwrap(),
            b"unfinished"
        );
    }

    #[test]
    fn saves_edits_and_removes_through_the_electron_companion_file() {
        let fixture = Fixture::new();
        fixture.seed(&json!([{
            "id":"custom:1557261e-009c-4ad9-af2f-e47b4886184a",
            "title":"Imported", "date":"2024-05-10", "platforms":"Switch",
            "source":"Custom", "url":URL, "image":IMAGE, "preserveField":{"future":true},
        }]));
        let imported = "custom:1557261e-009c-4ad9-af2f-e47b4886184a";
        let mut radar = fixture.open();
        assert_eq!(radar.link(imported).unwrap(), URL);
        assert_eq!(radar.image(imported).as_deref(), Some(IMAGE));
        let saved = radar
            .save(&json!({"title":"  New game  ","date":"2026-11-30","platforms":"  PC  "}))
            .unwrap();
        let created = saved["customReleases"][1]["id"].as_str().unwrap();
        assert!(valid_id(created));
        assert_ne!(created, imported);
        assert_eq!(saved["customReleases"][1]["title"], "New game");
        assert_eq!(saved["customReleases"][1]["platforms"], "PC");
        assert!(radar.link(created).is_err());

        let mut reopened = fixture.open();
        let altered = reopened
            .save(&json!({"id":imported,"title":"Renamed","date":"2024-06-10","image":""}))
            .unwrap();
        assert_eq!(altered["customReleases"][1]["id"], imported);
        assert_eq!(altered["customReleases"][1]["title"], "Renamed");
        assert_eq!(reopened.image(imported), None);
        let persisted: Value =
            serde_json::from_slice(&fs::read(fixture.0.join(FILE)).unwrap()).unwrap();
        assert_eq!(persisted[1]["preserveField"]["future"], true);
        reopened.remove(imported).unwrap();
        let remaining = fixture.open().snapshot();
        assert_eq!(remaining["customReleases"].as_array().unwrap().len(), 1);
        assert_eq!(remaining["customReleases"][0]["id"], created);
    }

    #[test]
    fn rejects_invalid_updates_without_touching_saved_rows() {
        let fixture = Fixture::new();
        fixture.seed(&json!([{"id":"custom:sample","title":"One","date":"2024-02-29"}]));
        let original = fs::read(fixture.0.join(FILE)).unwrap();
        let mut radar = fixture.open();
        for (field, bad) in [
            ("date", json!("2023-02-29")),
            ("date", json!("2024-2-29")),
            ("title", json!("😀".repeat(101))),
            ("platforms", json!("A".repeat(151))),
            ("url", json!("http://example.com/")),
            ("url", json!("https://person@example.com/")),
            ("url", json!("https://www.example.com%40evil.example/")),
            ("url", json!("https://192.168.1.5/game")),
            ("url", json!("https://0177.0.0.1/game")),
            ("url", json!("https://0x7f.0.0.1/game")),
            ("url", json!("https://www.example.com\\@evil.example/game")),
            ("image", json!("data:image/png;base64,UklGRgQAAABXRUJQ")),
            ("image", json!("data:image/webp;base64,=aa=")),
            ("id", json!("custom:missing")),
        ] {
            let mut input = json!({"id":"custom:sample","title":"Altered","date":"2024-02-29"});
            input[field] = bad;
            assert!(radar.save(&input).is_err(), "unexpectedly accepted {input}");
        }
        assert!(radar.remove("custom:missing").is_err());
        assert_eq!(fs::read(fixture.0.join(FILE)).unwrap(), original);
        assert_eq!(radar.snapshot()["customReleases"][0]["title"], "One");
    }

    #[test]
    fn keeps_unreadable_existing_file_intact() {
        let fixture = Fixture::new();
        let invalid = b"[{\"id\": \"custom:incomplete\"}";
        fs::write(fixture.0.join(FILE), invalid).unwrap();
        let mut radar = fixture.open();
        assert!(radar.snapshot()["error"].is_string());
        assert!(
            radar
                .save(&json!({"title":"New","date":"2026-11-30"}))
                .is_err()
        );
        assert_eq!(fs::read(fixture.0.join(FILE)).unwrap(), invalid);
    }

    #[test]
    fn failed_atomic_commit_keeps_memory_and_disk_in_sync() {
        let fixture = Fixture::new();
        fixture.seed(&json!([{"id":"custom:sample","title":"One","date":"2024-02-29"}]));
        let original = fs::read(fixture.0.join(FILE)).unwrap();
        fs::create_dir(fixture.0.join(format!("{FILE}.bak"))).unwrap();
        let mut radar = fixture.open();
        assert!(radar.remove("custom:sample").is_err());
        assert_eq!(fs::read(fixture.0.join(FILE)).unwrap(), original);
        assert_eq!(radar.snapshot()["customReleases"][0]["title"], "One");
    }
}

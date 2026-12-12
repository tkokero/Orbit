use crate::profile::{read_json, regular};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};
use unicode_normalization::UnicodeNormalization;
use url::Url;

const FOLDER: &str = "release-artwork";
const MAX_PREVIEW: u64 = 256 * 1024;

#[derive(Default)]
pub(super) struct SavedArtwork {
    by_id: HashMap<String, usize>,
    by_title: HashMap<String, usize>,
    highlights: Vec<Option<String>>,
    cache: HashMap<String, String>,
}

impl SavedArtwork {
    pub(super) fn open(root: &Path, now: i64) -> Self {
        let mut saved = Self::default();
        if let Ok(data) = read_json(
            root,
            "upcoming-calendar.json.highlights",
            500_000,
            Value::Null,
        ) && checked_at(&data["checkedAt"], now).is_some()
            && let Some(cards) = data["cards"].as_array()
        {
            for card in cards.iter().take(500) {
                let Some(id) = card["id"].as_str().filter(|id| super::steam_id(id)) else {
                    continue;
                };
                let Some(title) = super::release_title(card) else {
                    continue;
                };
                let rank = saved.highlights.len() + 1;
                saved.by_id.insert(id.to_owned(), rank);
                let title = normalized(title);
                if !title.is_empty() {
                    saved.by_title.insert(title, rank);
                }
                saved
                    .highlights
                    .push(card["image"].as_str().and_then(steam_url));
            }
        }
        let folder = root.join(FOLDER);
        let alternate = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .map(|p| p.join("Orbit").join(FOLDER));
        let open_folder = if regular(&folder).is_ok() {
            Some(folder)
        } else if let Some(ref alt) = alternate.filter(|f| regular(f).is_ok()) {
            Some(alt.clone())
        } else {
            None
        };
        if let Some(folder) = open_folder
            && let Ok(data) = read_json(&folder, "release-art.json", 1024 * 1024, Value::Null)
            && let Some(rows) = data.as_array()
        {
            for row in rows.iter().skip(rows.len().saturating_sub(2000)) {
                if let Some(id) = row[0].as_str().filter(|id| id.len() <= 32)
                    && checked_at(&row[1]["at"], now).is_some()
                    && let Some(value) = row[1]["url"].as_str().and_then(cache_url)
                {
                    saved.cache.insert(id.to_owned(), value);
                }
            }
        }
        saved
    }

    pub(super) fn rank(&self, id: &str, title: &str) -> Option<usize> {
        self.by_id
            .get(id)
            .or_else(|| self.by_title.get(&normalized(title)))
            .copied()
    }

    pub(super) fn image(
        &self,
        root: &Path,
        id: &str,
        release: &super::CachedRelease,
    ) -> Option<String> {
        let ranked = self
            .rank(id, &release.title)
            .and_then(|rank| self.highlights.get(rank - 1)?.as_deref());
        let fallback = super::steam_id(id)
            .then(|| format!("https://cdn.akamai.steamstatic.com/steam/apps/{id}/header.jpg"));
        let folder = root.join(FOLDER);
        let alternate = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .map(|p| p.join("Orbit").join(FOLDER));
        let folders: Vec<PathBuf> = std::iter::once(folder)
            .chain(alternate)
            .filter(|f| regular(f).is_ok())
            .collect();
        if folders.is_empty() {
            return None;
        }
        [
            release.artwork.as_deref(),
            ranked,
            self.cache.get(id).map(String::as_str),
            fallback.as_deref(),
        ]
        .into_iter()
        .flatten()
        .find_map(|url| folders.iter().find_map(|f| load_preview(f, url)))
    }
}

fn checked_at(value: &Value, now: i64) -> Option<i64> {
    value
        .as_i64()
        .filter(|at| (0..=now.saturating_add(60_000)).contains(at))
}

fn normalized(title: &str) -> String {
    title
        .nfkc()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn valid_url(input: &str) -> Option<Url> {
    let url = Url::parse(input).ok()?;
    (input.len() <= 2048
        && url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none())
    .then_some(url)
}

pub(super) fn steam_url(input: &str) -> Option<String> {
    let url = valid_url(&input.replace("&amp;", "&"))?;
    let host = url.host_str()?;
    if !(host == "steamstatic.com"
        || host.ends_with(".steamstatic.com")
        || host == "steamcdn-a.akamaihd.net"
        || host.ends_with(".steamcdn-a.akamaihd.net"))
        || !url
            .path_segments()?
            .collect::<Vec<_>>()
            .windows(2)
            .any(|parts| parts[0] == "apps" && super::steam_id(parts[1]))
    {
        return None;
    }
    Some(url.into())
}

fn cache_url(input: &str) -> Option<String> {
    steam_url(input).or_else(|| {
        let url = valid_url(input)?;
        (url.host_str()? == "cdn.mos.cms.futurecdn.net").then(|| url.into())
    })
}

fn load_preview(folder: &Path, url: &str) -> Option<String> {
    // Match Electron's v3 news image key for remote artwork.
    let hash = format!("{:x}", Sha256::digest(format!("{url}:::news:v3")));
    let path = folder.join(format!("{}-news.webp", &hash[..28]));
    regular(&path).ok()?;
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_PREVIEW {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_PREVIEW + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_PREVIEW
        || bytes.get(..4)? != b"RIFF"
        || bytes.get(8..12)? != b"WEBP"
        || u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize != bytes.len() - 8
    {
        return None;
    }
    Some(format!("{}{}", super::IMAGE_PREFIX, STANDARD.encode(bytes)))
}

//! Local Radar wishlist and validation for existing regional price records.
use crate::profile::Profile;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

const ENTRY_LIMIT: usize = 100;
const MAX_SAFE_INT: u64 = 9_007_199_254_740_991;
const STEAM_STORE: &str = "store.steampowered.com";
const CURRENCIES: [&str; 6] = ["USD", "GBP", "CAD", "AUD", "EUR", "JPY"];

fn region_currency(country: &str) -> Result<&'static str, String> {
    match country {
        "US" => Ok("USD"),
        "GB" => Ok("GBP"),
        "CA" => Ok("CAD"),
        "AU" => Ok("AUD"),
        "DE" => Ok("EUR"),
        "JP" => Ok("JPY"),
        _ => Err("Choose a supported region.".into()),
    }
}

fn safe_amount(value: &Value, max: u64) -> Option<u64> {
    let number = value.as_f64()?;
    (number >= 0.0 && number.fract() == 0.0 && number <= max as f64).then_some(number as u64)
}

fn steam_app_id(path: &str) -> Option<&str> {
    let id = path.strip_prefix("/app/")?.split('/').next()?;
    let number = id.parse::<u32>().ok()?;
    (number > 0 && number.to_string() == id).then_some(id)
}

fn store_url(value: &Value) -> Result<(Url, Option<String>), String> {
    let url = value
        .as_str()
        .and_then(|text| Url::parse(text).ok())
        .ok_or("Enter a public HTTPS store page.")?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some_and(|password| !password.is_empty())
        || url.port().is_some()
        || url.as_str().encode_utf16().count() > 2048
    {
        return Err("Use a public HTTPS store page without credentials.".into());
    }
    if url.host_str() == Some(STEAM_STORE) {
        let app_id = steam_app_id(url.path()).ok_or("Use a Steam game page.")?;
        let game = Url::parse(&format!("https://{STEAM_STORE}/app/{app_id}/"))
            .map_err(|_| "Use a Steam game page.")?;
        return Ok((game, Some(app_id.to_owned())));
    }
    if url.query().is_some_and(|query| !query.is_empty())
        || url.fragment().is_some_and(|fragment| !fragment.is_empty())
    {
        return Err("Remove query parameters and fragments from the store link.".into());
    }
    Ok((url, None))
}

fn validate_target(value: &Value) -> Result<Value, String> {
    if value.is_null() {
        return Ok(Value::Null);
    }
    let error = "Enter a valid target price and currency.";
    let amount = safe_amount(&value["amount"], 100_000_000).ok_or(error)?;
    let currency = value["currency"]
        .as_str()
        .filter(|currency| CURRENCIES.contains(currency))
        .ok_or(error)?;
    Ok(json!({"amount":amount,"currency":currency}))
}

pub fn entry(input: &Value) -> Result<Value, String> {
    if !input.is_object() {
        return Err("Invalid wishlist entry.".into());
    }
    let title = input["title"]
        .as_str()
        .map(|title| title.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}'))
        .filter(|title| !title.is_empty() && title.encode_utf16().count() <= 200)
        .ok_or("Enter a title under 200 characters.")?;
    let (url, app_id) = store_url(&input["url"])?;
    let target = validate_target(&input["target"])?;
    let hash = format!("{:x}", Sha256::digest(url.as_str().as_bytes()));
    Ok(json!({"id":&hash[..24],"title":title,"url":url.as_str(),"appId":app_id,"target":target}))
}

fn cached_price(value: &Value, currency: &str, now: f64) -> Option<Value> {
    let checked_at = value["checkedAt"].as_f64()?;
    if checked_at <= 0.0 || checked_at > now + 60_000.0 {
        return None;
    }
    if value["available"] != true {
        return Some(json!({"available":false,"checkedAt":checked_at}));
    }
    if value["currency"] != currency {
        return None;
    }
    let price = safe_amount(&value["final"], MAX_SAFE_INT)?;
    let original =
        safe_amount(&value["original"], MAX_SAFE_INT).filter(|initial| *initial >= price)?;
    let discount = value["discount"]
        .as_f64()
        .or_else(|| value["discount"].as_str()?.trim().parse::<f64>().ok())
        .filter(|discount| discount.is_finite())
        .unwrap_or(0.0)
        .clamp(0.0, 100.0)
        .round() as u8;
    Some(
        json!({"available":true,"free":value["free"]==true,"final":price,
        "original":original,"currency":currency,"discount":discount,"checkedAt":checked_at}),
    )
}

fn supported_id(id: &str) -> bool {
    id.len() == 24
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn rows(library: &Value) -> Result<&[Value], String> {
    if library["wishlist"].is_null() {
        return Ok(&[]);
    }
    library["wishlist"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "The saved wishlist could not be read. Original data was kept.".into())
}

impl Profile {
    pub fn wishlist_snapshot(&self, country: &str, now: f64) -> Result<Value, String> {
        let currency = region_currency(country)?;
        let entries: Vec<_> = rows(&self.library)?
            .iter()
            .take(ENTRY_LIMIT)
            .filter_map(|saved| {
                let id = saved["id"].as_str().filter(|id| supported_id(id))?;
                let mut item = entry(saved).ok()?;
                // Keep the saved identity and its price key when reading a legacy entry.
                item["id"] = json!(id);
                let cache_key = format!("{id}:{country}");
                let price =
                    cached_price(&self.library["wishlistPrices"][&cache_key], currency, now)
                        .unwrap_or(Value::Null);
                let target_met = price["available"] == true
                    && item["target"]["currency"] == currency
                    && price["final"]
                        .as_u64()
                        .zip(item["target"]["amount"].as_u64())
                        .is_some_and(|(price, target)| price <= target);
                item["price"] = price;
                item["targetMet"] = json!(target_met);
                Some(item)
            })
            .collect();
        Ok(json!({"country":country,"currency":currency,"entries":entries}))
    }

    pub fn save_wishlist(&mut self, input: &Value) -> Result<Value, String> {
        let item = entry(input)?;
        let saved = rows(&self.library)?;
        if !saved.iter().any(|row| row["id"] == item["id"]) && saved.len() >= ENTRY_LIMIT {
            return Err("You can save up to 100 entries.".into());
        }
        let mut next = self.library.clone();
        next["wishlist"] = Value::Array(
            saved
                .iter()
                .filter(|row| row["id"] != item["id"])
                .cloned()
                .chain([item.clone()])
                .collect(),
        );
        self.save_library(next)?;
        Ok(item)
    }

    pub fn remove_wishlist(&mut self, id: &str) -> Result<bool, String> {
        if !supported_id(id) {
            return Err("Choose a wishlist entry.".into());
        }
        let mut next = self.library.clone();
        let saved = rows(&next)?;
        let mut changed = saved.iter().any(|row| row["id"] == id);
        if changed {
            next["wishlist"] = Value::Array(
                saved
                    .iter()
                    .filter(|row| row["id"] != id)
                    .cloned()
                    .collect(),
            );
        }
        if let Some(prices) = next
            .get_mut("wishlistPrices")
            .and_then(Value::as_object_mut)
        {
            let prefix = format!("{id}:");
            let before = prices.len();
            prices.retain(|key, _| !key.starts_with(&prefix));
            changed |= prices.len() != before;
        }
        if changed {
            self.save_library(next)?;
        }
        Ok(true)
    }

    pub fn wishlist_url(&self, id: &str) -> Result<String, String> {
        let saved = rows(&self.library)?
            .iter()
            .find(|row| row["id"] == id && supported_id(id))
            .ok_or("Wishlist entry no longer exists.")?;
        let (url, _) = store_url(&saved["url"])?;
        Ok(url.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static SERIAL: AtomicUsize = AtomicUsize::new(0);
            let id = SERIAL.fetch_add(1, Ordering::Relaxed);
            let root =
                std::env::temp_dir().join(format!("orbit-wishlist-{}-{id}", std::process::id()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_file(self.0.join("library.json"));
            let _ = fs::remove_file(self.0.join("library.json.bak"));
            let _ = fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn steam_links_canonicalize_like_electron_and_invalid_links_are_rejected() {
        let steam = entry(&json!({"title":" Portal 2 ",
            "url":"https://STORE.STEAMPOWERED.COM:443/app/620/Portal_2/?snr=example#overview",
            "target":{"amount":499,"currency":"USD"}}))
        .unwrap();
        assert_eq!(steam["title"], "Portal 2");
        assert_eq!(steam["url"], "https://store.steampowered.com/app/620/");
        assert_eq!(steam["id"], "37add06569e850d58877f4a6");
        assert_eq!(steam["appId"], "620");
        assert_eq!(steam["target"], json!({"amount":499,"currency":"USD"}));
        let external =
            entry(&json!({"title":"Fixture","url":"https://EXAMPLE.invalid/a/../store"})).unwrap();
        assert_eq!(external["url"], "https://example.invalid/store");
        assert_eq!(external["appId"], Value::Null);
        for url in [
            "http://example.invalid/store",
            "https://name:password@example.invalid/store",
            "https://example.invalid:42/store",
            "https://example.invalid/store?private=example",
            "https://example.invalid/store#private",
            "https://store.steampowered.com/bundle/620/",
            "https://store.steampowered.com/app/4294967296/",
            "https://store.steampowered.com/app/0620/",
        ] {
            assert!(
                entry(&json!({"title":"Fixture","url":url})).is_err(),
                "{url}"
            );
        }
        assert!(
            entry(
                &json!({"title":"Fixture","url":"https://example.invalid/store",
            "target":{"amount":12.5,"currency":"USD"}})
            )
            .is_err()
        );
        assert!(
            entry(
                &json!({"title":"Fixture","url":"https://example.invalid/store",
            "target":{"amount":12,"currency":"XXX"}})
            )
            .is_err()
        );
    }

    #[test]
    fn cached_prices_follow_region_currency_and_keep_a_saved_target() {
        let fixture = Fixture::new();
        let mut profile = Profile::open(&fixture.0).unwrap();
        let item = profile
            .save_wishlist(&json!({"title":"Portal 2",
            "url":"https://store.steampowered.com/app/620/",
            "target":{"amount":500,"currency":"USD"}}))
            .unwrap();
        let id = item["id"].as_str().unwrap();
        let now = 1_000_000.0;
        profile.library["wishlistPrices"] = json!({
            format!("{id}:US"):{"available":true,"final":499,"original":999,"currency":"USD","discount":500,"checkedAt":now-10.0},
            format!("{id}:GB"):{"available":true,"final":399,"original":999,"currency":"GBP","discount":60,"checkedAt":now-20.0},
            format!("{id}:DE"):{"available":true,"final":399,"original":999,"currency":"USD","checkedAt":now},
            format!("{id}:CA"):{"available":false,"checkedAt":now},
            format!("{id}:JP"):{"available":true,"final":0,"original":0,"currency":"JPY","checkedAt":now+60_001.0},
        });
        let us = profile.wishlist_snapshot("US", now).unwrap();
        assert_eq!(us["currency"], "USD");
        assert_eq!(us["entries"][0]["price"]["discount"], 100);
        assert_eq!(us["entries"][0]["targetMet"], true);
        let uk = profile.wishlist_snapshot("GB", now).unwrap();
        assert_eq!(uk["entries"][0]["price"]["currency"], "GBP");
        assert_eq!(uk["entries"][0]["target"]["currency"], "USD");
        assert_eq!(uk["entries"][0]["targetMet"], false);
        assert_eq!(
            profile.wishlist_snapshot("DE", now).unwrap()["entries"][0]["price"],
            Value::Null
        );
        assert_eq!(
            profile.wishlist_snapshot("CA", now).unwrap()["entries"][0]["price"]["available"],
            false
        );
        assert_eq!(
            profile.wishlist_snapshot("JP", now).unwrap()["entries"][0]["price"],
            Value::Null
        );
        assert!(profile.wishlist_snapshot("FR", now).is_err());
    }

    #[test]
    fn edits_preserve_prices_and_removal_clears_only_that_entries_cache() {
        let fixture = Fixture::new();
        let mut profile = Profile::open(&fixture.0).unwrap();
        let initial = profile
            .save_wishlist(&json!({
                "title":"Portal","url":"https://store.steampowered.com/app/400/Portal/"
            }))
            .unwrap();
        let id = initial["id"].as_str().unwrap();
        let keep = profile
            .save_wishlist(&json!({
                "title":"Another game","url":"https://store.steampowered.com/app/620/"
            }))
            .unwrap();
        let keep_id = keep["id"].as_str().unwrap();
        profile.library["wishlistPrices"] = json!({
          format!("{id}:US"):{"available":false,"checkedAt":100},
          format!("{id}:JP"):{"available":false,"checkedAt":101},
          format!("{keep_id}:US"):{"available":false,"checkedAt":102},
        });
        profile.library["futureSetting"] = json!({"keep":true});
        let edited = profile.save_wishlist(&json!({
            "title":"Portal (edited)","url":"https://store.steampowered.com/app/400/?tracking=strip"
        })).unwrap();
        assert_eq!(edited["id"], id);
        let mut reopened = Profile::open(&fixture.0).unwrap();
        assert_eq!(
            reopened.wishlist_url(id).unwrap(),
            "https://store.steampowered.com/app/400/"
        );
        assert_eq!(
            reopened.wishlist_snapshot("US", 1_000.0).unwrap()["entries"][1]["price"]["available"],
            false
        );
        assert!(reopened.remove_wishlist(id).unwrap());
        let reopened = Profile::open(&fixture.0).unwrap();
        assert_eq!(reopened.library["wishlist"], json!([keep]));
        assert_eq!(
            reopened.library["wishlistPrices"]
                .as_object()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(reopened.library["futureSetting"], json!({"keep":true}));
        assert!(reopened.wishlist_url(id).is_err());
    }
}

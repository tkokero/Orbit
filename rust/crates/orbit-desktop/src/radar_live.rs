use regex::{Captures, Regex};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
    time::{Duration, Instant},
};

const STEAM: &str = "store.steampowered.com";
const PLATFORM_HOST: &str = "www.gamesradar.com";
const PLATFORM_PATH: &str = "/video-game-release-dates/";
const PLATFORM_LINK: &str = "https://www.gamesradar.com/video-game-release-dates/";
const SOURCE_LIMIT: usize = 3 * 1024 * 1024;
pub const FEED_TTL_MS: f64 = 12.0 * 60.0 * 60.0 * 1000.0;
static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
static ENTITIES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"&(?:[A-Za-z]+|#\d+|#[xX][0-9a-fA-F]+);").unwrap());
static STEAM_ROWS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<a\b[^>]*\bdata-ds-appid="(\d+)"[^>]*>(.*?)</a>"#).unwrap()
});
static STEAM_TITLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<span\b[^>]*\bclass="title"[^>]*>(.*?)</span>"#).unwrap());
static STEAM_DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<div\b[^>]*\bclass="[^"]*search_released[^"]*"[^>]*>(.*?)</div>"#).unwrap()
});
static STEAM_IMAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<img\b[^>]*\bsrc="([^"]+)""#).unwrap());
static HEADINGS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<h[23]\b[^>]*>(.*?)</h[23]>").unwrap());
static LIST_ITEMS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<li\b[^>]*>(.*?)</li>").unwrap());
static SCHEDULE_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(.+?)\s+\(([^)]+)\)\s*(?:[–—-]\s*)?([A-Za-z]+)\s+(\d{1,2})(?:,\s*(20\d{2}))?(?:\s*\[[^\]]+\])?$").unwrap()
});
static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b20\d{2}\b").unwrap());
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub struct FeedRefresh {
    pub steam: Result<Value, String>,
    pub platforms: Result<Value, String>,
}

pub fn refresh(snapshot: &Value) -> Result<FeedRefresh, String> {
    let start = snapshot["start"]
        .as_str()
        .ok_or("Missing Radar start date.")?;
    let end = snapshot["end"].as_str().ok_or("Missing Radar end date.")?;
    Ok(std::thread::scope(|scope| {
        let platforms = scope.spawn(move || {
            let bytes =
                super::public_services::request_bytes(PLATFORM_HOST, PLATFORM_PATH, SOURCE_LIMIT)?;
            let html = std::str::from_utf8(&bytes)
                .map_err(|_| "GamesRadar+ supplied an invalid schedule.")?;
            let games = platform_rows(html, start, end)?;
            Ok(feed(games, false, checked_at()))
        });
        let steam = steam_feed(
            start,
            end,
            |path| {
                let bytes = super::public_services::request_bytes(STEAM, path, SOURCE_LIMIT)?;
                serde_json::from_slice(&bytes)
                    .map_err(|_| "Steam supplied an invalid release list.".into())
            },
            Duration::from_millis(1200),
        );
        FeedRefresh {
            steam,
            platforms: platforms
                .join()
                .unwrap_or_else(|_| Err("GamesRadar+ refresh stopped.".into())),
        }
    }))
}

fn checked_at() -> i64 {
    orbit_core::history::now_millis() as i64
}

fn feed(mut games: Vec<Value>, partial: bool, now: i64) -> Value {
    games.sort_unstable_by(|a, b| {
        a["date"]
            .as_str()
            .cmp(&b["date"].as_str())
            .then_with(|| a["title"].as_str().cmp(&b["title"].as_str()))
    });
    json!({"windowDays":31,"artVersion":1,"checkedAt":now,"partial":partial,"games":games})
}

fn clean(html: &str) -> String {
    let text = TAGS.replace_all(html, "");
    let decoded = ENTITIES.replace_all(&text, |matched: &Captures<'_>| {
        let entity = &matched[0][1..matched[0].len() - 1];
        match entity {
            "amp" => "&".into(),
            "quot" => "\"".into(),
            "apos" => "'".into(),
            "nbsp" => " ".into(),
            "ndash" => "–".into(),
            "mdash" => "—".into(),
            "lt" => "<".into(),
            "gt" => ">".into(),
            _ => {
                let number = entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| {
                        entity
                            .strip_prefix('#')
                            .and_then(|number| number.parse().ok())
                    });
                number
                    .and_then(char::from_u32)
                    .filter(|c| !c.is_control())
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| matched[0].to_owned())
            }
        }
    });
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn day(year: &str, month: usize, day: &str) -> Option<String> {
    let year: u16 = year.parse().ok()?;
    let day: u8 = day.parse().ok()?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    (year >= 2000 && day > 0 && day <= *month_days.get(month)?)
        .then(|| format!("{year:04}-{:02}-{day:02}", month + 1))
}

fn steam_day(input: &str) -> Option<String> {
    let text = clean(input);
    let parts: Vec<_> = text.split_whitespace().collect();
    let [first, second, year] = parts.as_slice() else {
        return None;
    };
    if year.len() != 4 || !year.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let (month, day_text) = if first.bytes().all(|byte| byte.is_ascii_digit()) {
        (second.trim_end_matches(','), *first)
    } else {
        (*first, second.strip_suffix(',')?)
    };
    if month.len() != 3
        || !(1..=2).contains(&day_text.len())
        || !day_text.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    day(
        year,
        MONTHS.iter().position(|name| &name[..3] == month)?,
        day_text,
    )
}

fn steam_row(app: &str, html: &str) -> Option<Value> {
    let numeric = app.parse::<u32>().ok()?;
    if numeric == 0 || app != numeric.to_string() {
        return None;
    }
    let title: String = clean(&STEAM_TITLE.captures(html)?[1])
        .chars()
        .take(200)
        .collect();
    let date = steam_day(&STEAM_DATE.captures(html)?[1])?;
    if title.is_empty() {
        return None;
    }
    let mut row = json!({"id":app,"title":title,"date":date});
    if let Some(image) = STEAM_IMAGE.captures(html) {
        let url = &image[1];
        if url.starts_with("https://") && url.len() <= 2000 {
            row["image"] = json!(url);
        }
    }
    Some(row)
}

fn steam_feed(
    start: &str,
    end: &str,
    request: impl Fn(&str) -> Result<Value, String>,
    pause: Duration,
) -> Result<Value, String> {
    let started = Instant::now();
    let mut rows = HashMap::new();
    let mut offset = 0usize;
    let mut complete = false;
    for page in 0..8 {
        if page > 0 {
            if started.elapsed() >= Duration::from_secs(20) {
                break;
            }
            std::thread::sleep(pause);
        }
        let payload = request(&format!(
            "/search/results/?filter=comingsoon&sort_by=Released_ASC&category1=998&start={offset}&count=100&infinite=1&l=english&cc=US"
        ))?;
        let html = payload["results_html"]
            .as_str()
            .ok_or("Steam changed its release list format.")?;
        let count = html.matches("data-ds-appid=").count();
        let total = payload["total_count"].as_u64();
        if count == 0 && total != Some(0) && !total.is_some_and(|total| offset as u64 >= total) {
            return Err("Steam changed its release list format.".into());
        }
        let mut reached_end = false;
        for capture in STEAM_ROWS.captures_iter(html) {
            let Some(row) = steam_row(&capture[1], &capture[2]) else {
                continue;
            };
            let date = row["date"].as_str().unwrap();
            reached_end |= date >= end;
            if date >= start && date < end {
                rows.insert(capture[1].to_owned(), row);
            }
        }
        offset = offset.saturating_add(count);
        if reached_end || count == 0 || total.is_some_and(|total| offset as u64 >= total) {
            complete = true;
            break;
        }
    }
    Ok(feed(rows.into_values().collect(), !complete, checked_at()))
}

fn platform_rows(html: &str, start: &str, end: &str) -> Result<Vec<Value>, String> {
    let sections: Vec<_> = HEADINGS.captures_iter(html).collect();
    let mut games = Vec::new();
    let mut recognized = false;
    let mut seen = HashSet::new();
    for (index, section) in sections.iter().enumerate() {
        let heading = clean(&section[1]);
        let Some(heading_year) = YEAR.find(&heading) else {
            continue;
        };
        let heading_lower = heading.to_ascii_lowercase();
        let first = section.get(0).unwrap().end();
        let last = sections
            .get(index + 1)
            .and_then(|next| next.get(0))
            .map_or(html.len(), |next| next.start());
        for item in LIST_ITEMS.captures_iter(&html[first..last]) {
            let line = clean(&item[1]);
            let Some(parts) = SCHEDULE_LINE.captures(&line) else {
                continue;
            };
            let Some(month) = MONTHS.iter().position(|name| *name == &parts[3]) else {
                continue;
            };
            let year = parts.get(5).map(|value| value.as_str()).or_else(|| {
                heading_lower
                    .contains(&MONTHS[month].to_ascii_lowercase())
                    .then_some(heading_year.as_str())
            });
            let Some(day) = year.and_then(|year| day(year, month, &parts[4])) else {
                continue;
            };
            recognized = true;
            if day.as_str() < start || day.as_str() >= end {
                continue;
            }
            let title: String = parts[1].chars().take(200).collect();
            let platforms: String = parts[2]
                .split(',')
                .map(|platform| match platform.trim() {
                    "NS2" => "Switch 2",
                    "NS" => "Switch",
                    "XSX" => "Xbox Series X|S",
                    "XBO" => "Xbox One",
                    other => other,
                })
                .collect::<Vec<_>>()
                .join(", ")
                .chars()
                .take(150)
                .collect();
            let hash = format!("{:x}", Sha256::digest(format!("{title}|{day}|{platforms}")));
            let id = format!("schedule:{}", &hash[..20]);
            if seen.insert(id.clone()) {
                games.push(json!({"id":id,"title":title,"date":day,"platforms":platforms,"source":"GamesRadar+","url":PLATFORM_LINK}));
            }
            if games.len() >= 2000 {
                return Ok(games);
            }
        }
    }
    if !recognized {
        return Err("GamesRadar+ changed its schedule format.".into());
    }
    Ok(games)
}

pub struct PriceRefresh {
    pub country: String,
    pub errors: Vec<String>,
    updates: Vec<(String, u32, Value)>,
}

fn currency(country: &str) -> Option<&'static str> {
    match country {
        "US" => Some("USD"),
        "GB" => Some("GBP"),
        "CA" => Some("CAD"),
        "AU" => Some("AUD"),
        "DE" => Some("EUR"),
        "JP" => Some("JPY"),
        _ => None,
    }
}

fn app_id(input: &Value) -> Option<u32> {
    let text = input.as_str()?;
    let id = text.parse::<u32>().ok()?;
    (id > 0 && id.to_string() == text).then_some(id)
}

pub fn check_wishlist(snapshot: &Value, input: &Value) -> Result<PriceRefresh, String> {
    wishlist_with(snapshot, input, |app, country| {
        super::public_services::request(
            STEAM,
            &format!("/api/appdetails?appids={app}&cc={country}&l=english"),
        )
    })
}

fn wishlist_with(
    snapshot: &Value,
    input: &Value,
    request: impl Fn(u32, &str) -> Result<Value, String> + Sync,
) -> Result<PriceRefresh, String> {
    let country = input["country"]
        .as_str()
        .ok_or("Choose a supported store region.")?;
    let currency = currency(country).ok_or("Choose a supported store region.")?;
    let ids = input["ids"]
        .as_array()
        .filter(|ids| ids.len() <= 10)
        .ok_or("Choose up to 10 wishlist entries.")?;
    let mut seen = HashSet::new();
    let entries: Vec<_> = snapshot["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let id = row["id"].as_str()?;
            let app = app_id(&row["appId"])?;
            (ids.contains(&row["id"]) && seen.insert(id)).then_some((id, app))
        })
        .take(10)
        .collect();
    let started = Instant::now();
    let work = |offset| {
        entries
            .iter()
            .skip(offset)
            .step_by(2)
            .map(|&(id, app)| {
                let data = if started.elapsed() < Duration::from_secs(25) {
                    request(app, country).and_then(|data| price(&data, app, currency))
                } else {
                    Err("The price check timed out.".into())
                };
                (id.to_owned(), app, data)
            })
            .collect::<Vec<_>>()
    };
    let checks = std::thread::scope(|scope| {
        let other = scope.spawn(|| work(1));
        let mut checks = work(0);
        checks.extend(other.join().unwrap_or_default());
        checks
    });
    let mut result = PriceRefresh {
        country: country.into(),
        errors: Vec::new(),
        updates: Vec::new(),
    };
    for (id, app, check) in checks {
        match check {
            Ok(value) => result.updates.push((id, app, value)),
            Err(_) => result.errors.push(id),
        }
    }
    Ok(result)
}

fn price(response: &Value, app: u32, currency: &str) -> Result<Value, String> {
    let row = &response[app.to_string()];
    let data = &row["data"];
    if row["success"] != true || data["steam_appid"] != app {
        return Err("Steam did not return a matching store price.".into());
    }
    let checked = checked_at();
    if data["is_free"] == true {
        return Ok(
            json!({"available":true,"free":true,"original":0,"final":0,"discount":0,
            "currency":currency,"checkedAt":checked}),
        );
    }
    let price = &data["price_overview"];
    if price.is_null() {
        return Ok(json!({"available":false,"checkedAt":checked}));
    }
    let amount = |name: &str| price[name].as_u64().filter(|&n| n <= 9_007_199_254_740_991);
    let (Some(final_price), Some(initial)) = (amount("final"), amount("initial")) else {
        return Err("Steam returned an invalid price.".into());
    };
    if price["currency"] != currency || initial < final_price {
        return Err("Steam did not return the requested currency.".into());
    }
    Ok(
        json!({"available":true,"free":false,"original":initial,"final":final_price,
        "discount":price["discount_percent"].as_u64().unwrap_or(0).min(100),
        "currency":currency,"checkedAt":checked}),
    )
}

pub fn merge_prices(library: &mut Value, result: &PriceRefresh) -> Result<bool, String> {
    let saved: HashSet<_> = library["wishlist"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| orbit_core::wishlist::entry(row).ok())
        .filter_map(|row| Some((row["id"].as_str()?.to_owned(), app_id(&row["appId"])?)))
        .collect();
    let updates = result
        .updates
        .iter()
        .filter(|(id, app, _)| saved.contains(&(id.clone(), *app)));
    let mut changed = false;
    for (id, _, value) in updates {
        let prices = &mut library["wishlistPrices"];
        if prices.is_null() {
            *prices = json!({});
        }
        let map = prices
            .as_object_mut()
            .ok_or("Saved wishlist prices need repair. Existing prices were kept.")?;
        map.insert(format!("{id}:{}", result.country), value.clone());
        changed = true;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radar_keeps_only_confirmed_dates_in_the_window() {
        let html = r#"<a data-ds-appid="10"><span class="title">Game &#38; One</span><div class="col search_released">Nov 25, 2026</div></a>
        <a data-ds-appid="11"><span class="title">Unknown</span><div class="search_released">November 2026</div></a>
        <a data-ds-appid="12"><span class="title">Later</span><div class="search_released">23 Dec, 2026</div></a>"#;
        let fetched = steam_feed(
            "2026-11-22",
            "2026-12-23",
            |_| Ok(json!({"results_html":html,"total_count":3})),
            Duration::ZERO,
        )
        .unwrap();
        assert_eq!(fetched["partial"], false);
        assert_eq!(
            fetched["games"],
            json!([{"id":"10","title":"Game & One","date":"2026-11-25"}])
        );
        assert!(steam_day("Feb 29, 2025").is_none());
        assert_eq!(steam_day("29 Feb, 2028").as_deref(), Some("2028-02-29"));
        assert!(
            steam_feed(
                "2026-11-22",
                "2026-12-23",
                |_| { Ok(json!({"results_html":"error","total_count":10})) },
                Duration::ZERO
            )
            .is_err()
        );

        let html = r#"<h3>November 2026</h3><li><a href="https://example.com">Another &amp; Game</a> (PC, NS2) – November 29</li>
        <li>Unknown (PC) – November</li><h3>2027</h3><li>Other (XSX) – January 2, 2027</li>"#;
        let rows = platform_rows(html, "2026-11-22", "2027-01-04").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["platforms"], "PC, Switch 2");
        assert_eq!(rows[1]["date"], "2027-01-02");
        assert_eq!(rows[1]["platforms"], "Xbox Series X|S");
    }

    #[test]
    fn price_results_preserve_failed_regions_and_ignore_removed_entries() {
        let first = orbit_core::wishlist::entry(
            &json!({"title":"One","url":"https://store.steampowered.com/app/10/"}),
        )
        .unwrap();
        let second = orbit_core::wishlist::entry(
            &json!({"title":"Two","url":"https://store.steampowered.com/app/11/"}),
        )
        .unwrap();
        let second_id = second["id"].as_str().unwrap();
        let snapshot = json!({"entries":[first,second]});
        let input = json!({"country":"GB","ids":[first["id"],second["id"]]});
        let result = wishlist_with(&snapshot, &input, |app, country| {
            assert_eq!(country, "GB");
            let region = if app == 10 {"GBP"} else {"USD"};
            Ok(json!({app.to_string():{"success":true,"data":{"steam_appid":app,
                "price_overview":{"currency":region,"final":500,"initial":1000,"discount_percent":50}}}}))
        }).unwrap();
        assert_eq!(result.errors, vec![second_id]);
        let prior =
            json!({"available":true,"currency":"GBP","final":700,"original":1000,"checkedAt":1});
        let mut library =
            json!({"wishlist":[second],"wishlistPrices":{format!("{second_id}:GB"):prior}});
        assert!(!merge_prices(&mut library, &result).unwrap());
        assert_eq!(library["wishlistPrices"][format!("{second_id}:GB")], prior);
        library["wishlist"]
            .as_array_mut()
            .unwrap()
            .push(first.clone());
        assert!(merge_prices(&mut library, &result).unwrap());
        assert_eq!(
            library["wishlistPrices"][format!("{}:GB", first["id"].as_str().unwrap())]["final"],
            500
        );
    }
}

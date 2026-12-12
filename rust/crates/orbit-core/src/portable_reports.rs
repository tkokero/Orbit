use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn first_text<'a>(values: &[&'a Value]) -> &'a str {
    values
        .iter()
        .map(|value| text(value))
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

fn join(values: &Value) -> String {
    items(values)
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(" / ")
}

fn number(value: &Value) -> String {
    value
        .as_number()
        .map(|number| {
            number
                .to_string()
                .strip_suffix(".0")
                .map(str::to_owned)
                .unwrap_or_else(|| number.to_string())
        })
        .unwrap_or_default()
}

fn iso_date(value: &Value) -> String {
    value
        .as_f64()
        .filter(|ms| *ms > 0.0)
        .and_then(|ms| DateTime::from_timestamp_millis(ms as i64))
        .map(|date| date.to_rfc3339_opts(SecondsFormat::Millis, true))
        .unwrap_or_default()
}

fn csv_cell(value: &str) -> String {
    let value = value.replace('\0', "");
    let prefix = if value
        .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .starts_with(['=', '+', '@', '-'])
    {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", value.replace('"', "\"\""))
}

fn csv_row<'a>(csv: &mut String, columns: impl IntoIterator<Item = &'a str>) {
    for (index, column) in columns.into_iter().enumerate() {
        if index > 0 {
            csv.push(',');
        }
        csv.push_str(&csv_cell(column));
    }
    csv.push_str("\r\n");
}

pub fn library_table(games: &Value, include_hidden: bool) -> String {
    let mut csv = String::from("\u{feff}");
    csv_row(
        &mut csv,
        [
            "Title",
            "Kind",
            "Platforms",
            "Installed",
            "Favorite",
            "Hours",
            "Last played",
            "Reported bytes",
            "Achievements unlocked",
            "Achievements total",
            "Collections",
            "Tags",
        ],
    );

    let yes_no = |value: &Value| if *value == true { "Yes" } else { "No" };
    for game in items(games)
        .iter()
        .filter(|game| include_hidden || game["hidden"] != true)
    {
        let hours = if game["playtimeKnown"] == true {
            format!(
                "{:.2}",
                game["playtime"].as_f64().unwrap_or_default() / 60.0
            )
        } else {
            String::new()
        };
        let size = if game["sizeBytes"].as_f64().is_some_and(|size| size > 0.0) {
            number(&game["sizeBytes"])
        } else {
            String::new()
        };
        csv_row(
            &mut csv,
            [
                text(&game["title"]),
                text(&game["kind"]),
                &join(&game["sources"]),
                yes_no(&game["installed"]),
                yes_no(&game["favorite"]),
                &hours,
                &iso_date(&game["lastPlayed"]),
                &size,
                &number(&game["achievements"]["unlocked"]),
                &number(&game["achievements"]["total"]),
                &join(&game["collections"]),
                &join(&game["tags"]),
            ],
        );
    }
    csv
}

pub fn library_catalog(games: &Value) -> Value {
    let rows: Vec<_> = items(games)
        .iter()
        .flat_map(|game| {
            items(&game["versions"]).iter().map(|version| {
                let mut row = json!({"title": game["title"], "source": version["source"]});
                for (target, source) in [
                    ("appId", "appId"),
                    ("launchUrl", "launch"),
                    ("installUrl", "installUrl"),
                ] {
                    if !version[source].is_null() {
                        row[target] = version[source].clone();
                    }
                }
                row
            })
        })
        .collect();
    json!({ "games": rows })
}

fn launch_health(
    games: &[Value],
    preferences: &Value,
    mut exists: impl FnMut(&str) -> bool,
) -> Value {
    let mut checked = 0;
    let mut affected = 0;
    let mut locate = 0;
    let mut review = 0;
    let mut profile_issues = 0;
    let mut path_cache = HashMap::new();

    for game in games
        .iter()
        .filter(|game| game["hidden"] != true && game["robloxPlaceId"].is_null())
    {
        let profile = &preferences[text(&game["id"])]["profile"];
        let versions = items(&game["versions"]);
        let profile_exe = text(&profile["executable"]);
        if game["installed"] != true
            && profile_exe.is_empty()
            && !versions.iter().any(|v| v["origin"] == "manual")
        {
            continue;
        }
        let Some(version) = versions.first() else {
            continue;
        };
        checked += 1;

        let mut present = |target: &str| {
            let key = if cfg!(windows) {
                target.to_lowercase()
            } else {
                target.to_owned()
            };
            *path_cache.entry(key).or_insert_with(|| exists(target))
        };
        let mut available = false;
        let mut missing = 0;
        let mut targets = HashSet::new();
        let mut game_review = 0;
        for copy in versions {
            let local_target = first_text(&[&copy["executable"], &copy["shortcut"]]);
            let target = first_text(&[&copy["executable"], &copy["shortcut"], &copy["location"]]);
            if !target.is_empty() {
                if present(target) {
                    available |= copy["installed"] == true;
                } else if copy["installed"] == true || copy["origin"] == "manual" {
                    missing += 1;
                }
            }
            let key = if local_target.is_empty() {
                text(&copy["launch"]).to_owned()
            } else {
                local_target.replace('/', "\\").to_lowercase()
            };
            if !key.is_empty() && !targets.insert(key) {
                game_review += 1;
            }
        }
        if available {
            game_review += missing;
        }

        let executable = first_text(&[&profile["executable"], &version["executable"]]);
        let location = text(&version["location"]);
        let launch = text(&version["launch"]);
        let steam_uri = version["source"] == "Steam"
            && version["installed"] == true
            && launch
                .strip_prefix("steam://rungameid/")
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()));
        let needs_profile = !items(&profile["args"]).is_empty()
            && executable.is_empty()
            && version["directLaunch"].is_null()
            && !steam_uri;
        let mut game_locate = 0;
        if missing == 0 {
            game_locate += usize::from(!location.is_empty() && !present(location));
            game_locate += usize::from(!executable.is_empty() && !present(executable));
        }
        game_locate += usize::from(
            version["installed"] != true
                && version["launcherAvailable"] != true
                && profile_exe.is_empty(),
        );
        game_locate += usize::from(
            version["installed"] == true
                && launch.is_empty()
                && executable.is_empty()
                && version["directLaunch"].is_null()
                && text(&version["windowsAppId"]).is_empty(),
        );

        review += game_review;
        locate += game_locate;
        profile_issues += usize::from(needs_profile);
        affected += usize::from(missing + game_review + game_locate > 0 || needs_profile);
    }

    let mut actions = serde_json::Map::new();
    for (action, count) in [
        ("locate", locate),
        ("profile", profile_issues),
        ("review", review),
    ] {
        if count > 0 {
            actions.insert(action.to_owned(), json!(count));
        }
    }
    json!({"checked": checked, "affected": affected, "actions": actions})
}

pub fn diagnostics(
    games: &Value,
    preferences: &Value,
    settings: &Value,
    include_titles: bool,
    version: &str,
) -> Value {
    let games = items(games);
    let mut flags = serde_json::Map::new();
    for key in [
        "offlineMode",
        "autoDiscover",
        "closeToTray",
        "localPlaytime",
        "autoLoadFriends",
        "autoUpdates",
        "recordHistory",
    ] {
        flags.insert(key.to_owned(), json!(settings[key] == true));
    }
    let mut report = json!({
        "format": "orbit-diagnostics",
        "version": 1,
        "generatedAt": Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
        "app": {
            "version": version,
            "platform": if cfg!(windows) { "win32" } else { std::env::consts::OS },
            "arch": match std::env::consts::ARCH {
                "x86_64" => "x64",
                "aarch64" => "arm64",
                "x86" => "ia32",
                arch => arch,
            },
        },
        "library": {
            "entries": games.len(),
            "installed": games.iter().filter(|game| game["installed"] == true).count(),
            "tools": games.iter().filter(|game| game["kind"] == "tool").count(),
            "withProgress": games.iter().filter(|game| !game["installationProgress"].is_null()).count(),
        },
        "health": launch_health(games, preferences, |path| std::path::Path::new(path).exists()),
        "settings": flags,
        "excluded": [
            "Account identifiers and credentials",
            "File paths and launch arguments",
            "Notes, aliases, tags and save contents",
            "Raw logs and hardware identifiers",
        ],
    });
    if include_titles {
        report["titles"] = json!(
            games
                .iter()
                .filter(|game| game["hidden"] != true)
                .map(|game| text(&game["title"]).chars().take(200).collect::<String>())
                .collect::<Vec<_>>()
        );
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_matches_regular_orbit_columns_and_excludes_private_fields() {
        let games = json!([
            {"title":" \t=SUM(\"a\", \"b\")","kind":"game","sources":["Steam","Other"],"installed":true,
                "playtimeKnown":true,"playtime":90,"lastPlayed":1_700_000_000_000_i64,"sizeBytes":500.0,
                "achievements":{"unlocked":0,"total":2},"collections":["One"],"tags":["Two"],"notes":"private-note"},
            {"title":"Hidden Game","hidden":true,"versions":[{"executable":"private-path"}]}
        ]);
        let csv = library_table(&games, false);
        assert!(csv.starts_with("\u{feff}\"Title\",\"Kind\",\"Platforms\""));
        assert!(csv.ends_with("\"' \t=SUM(\"\"a\"\", \"\"b\"\")\",\"game\",\"Steam / Other\",\"Yes\",\"No\",\"1.50\",\"2023-11-14T22:13:20.000Z\",\"500\",\"0\",\"2\",\"One\",\"Two\"\r\n"));
        assert!(!csv.contains("Hidden Game"));
        let all = library_table(&games, true);
        assert!(all.contains("Hidden Game"));
        assert!(!all.contains("private-note"));
        assert!(!all.contains("private-path"));
    }

    #[test]
    fn catalog_emits_one_portable_row_per_version() {
        let catalog = library_catalog(&json!([{"title":"Doom","versions":[
            {"source":"Steam","appId":"379720","launch":"steam://rungameid/379720","installUrl":"steam://install/379720"},
            {"source":"Other","executable":"private-path"}
        ]}]));
        assert_eq!(catalog["games"][0]["launchUrl"], "steam://rungameid/379720");
        assert_eq!(
            catalog["games"][1],
            json!({"title":"Doom","source":"Other"})
        );
    }

    #[test]
    fn diagnostic_output_redacts_settings_and_only_includes_opted_in_visible_titles() {
        let games = json!([{"title":"Visible Game","installed":true,"versions":[
            {"installed":true,"launch":"store:game"}
        ]},{"title":"Hidden Game","hidden":true}]);
        let settings = json!({"offlineMode":true,"steamKey":"private-key","recordHistory":false});
        let report = diagnostics(&games, &Value::Null, &settings, false, "0.4.0");
        assert!(report.get("titles").is_none());
        assert_eq!(report["health"]["checked"], 1);
        assert_eq!(report["settings"]["offlineMode"], true);
        assert!(!report.to_string().contains("private-key"));
        let opted_in = diagnostics(&games, &Value::Null, &settings, true, "0.4.0");
        assert_eq!(opted_in["titles"], json!(["Visible Game"]));
    }

    #[test]
    fn health_counts_duplicates_and_missing_targets_without_exposing_paths() {
        let games = json!([{"id":"one","installed":true,"versions":[
            {"installed":true,"executable":"available"},
            {"installed":true,"executable":"available"},
            {"installed":true,"executable":"missing"}
        ]}]);
        let mut reads = 0;
        let health = launch_health(items(&games), &Value::Null, |path| {
            reads += 1;
            path == "available"
        });
        assert_eq!(reads, 2);
        assert_eq!(
            health,
            json!({"checked":1,"affected":1,"actions":{"review":2}})
        );
    }
}

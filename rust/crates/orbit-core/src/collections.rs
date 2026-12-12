//! Manual library collections and their shared appearance settings.
use crate::profile::Profile;
use serde_json::{Map, Value, json};
use std::{collections::HashSet, fmt::Write};

const MAX_COLLECTIONS: usize = 50;
const ICONS: &[&str] = &[
    "folder",
    "gamepad",
    "favorites",
    "library",
    "activity",
    "downloads",
    "home",
    "tune",
];
const COLORS: &[&str] = &["accent", "green", "cool", "warm", "text"];

fn normalized_name(value: &Value) -> Result<&str, String> {
    let name = value
        .as_str()
        .ok_or("Enter a collection name.")?
        .trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}');
    if name.is_empty() || name.encode_utf16().count() > 40 || name.chars().any(|c| c <= '\u{1f}') {
        return Err("Use a collection name under 40 characters.".into());
    }
    Ok(name)
}

fn manual_key(name: &str) -> String {
    let mut key = String::from("manual:");
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            key.push(char::from(byte));
        } else {
            write!(key, "%{byte:02X}").expect("writing to a String is infallible");
        }
    }
    key
}

fn names(library: &Value) -> &[Value] {
    library["collections"].as_array().map_or(&[], Vec::as_slice)
}

fn writable_names(library: &mut Value) -> Result<&mut Vec<Value>, String> {
    if library["collections"].is_null() {
        library["collections"] = json!(["Playing", "Backlog", "Finished"]);
    }
    library["collections"]
        .as_array_mut()
        .ok_or_else(|| "Saved collections are invalid.".into())
}

pub(crate) fn validate_style(value: &Value) -> Result<Value, String> {
    let icon = value["icon"].as_str().filter(|icon| ICONS.contains(icon));
    let color = value["color"]
        .as_str()
        .filter(|color| COLORS.contains(color));
    match (icon, color) {
        (Some(icon), Some(color)) => Ok(json!({"icon":icon,"color":color})),
        _ => Err("Choose a collection icon and color.".into()),
    }
}

fn known_smart(library: &Value, key: &str) -> bool {
    let Some(id) = key.strip_prefix("smart:") else {
        return false;
    };
    ["installed", "unplayed", "recent-added", "recent-played"].contains(&id)
        || library["smartCollections"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["id"].as_str() == Some(id)))
}

fn edit_memberships(library: &mut Value, previous: &str, replacement: Option<&str>) {
    let Some(preferences) = library["preferences"].as_object_mut() else {
        return;
    };
    for pref in preferences.values_mut() {
        let Some(rows) = pref.get_mut("collections").and_then(Value::as_array_mut) else {
            continue;
        };
        if !rows.iter().any(|row| row.as_str() == Some(previous)) {
            continue;
        }
        let mut seen_replacement = false;
        rows.retain_mut(|row| {
            if row.as_str() == Some(previous) {
                let Some(name) = replacement else {
                    return false;
                };
                *row = Value::String(name.into());
            }
            if replacement.is_some_and(|name| row.as_str() == Some(name)) {
                return !std::mem::replace(&mut seen_replacement, true);
            }
            true
        });
    }
}

fn collection_styles(library: &Value) -> Value {
    let styles = library["collectionStyles"]
        .as_object()
        .into_iter()
        .flat_map(Map::iter)
        .filter(|(key, _)| {
            key.len() <= 512 && (key.starts_with("manual:") || key.starts_with("smart:"))
        })
        .filter_map(|(key, value)| validate_style(value).ok().map(|style| (key.clone(), style)))
        .take(100)
        .collect::<Map<_, _>>();
    Value::Object(styles)
}

fn set_style(library: &mut Value, key: &str, style: Value) -> Result<(), String> {
    if library["collectionStyles"].is_null() {
        library["collectionStyles"] = json!({});
    }
    let styles = library["collectionStyles"]
        .as_object_mut()
        .ok_or("Saved collection styles are invalid.")?;
    let fields = styles.entry(key).or_insert_with(|| json!({}));
    if let Some(fields) = fields.as_object_mut() {
        fields.insert("icon".into(), style["icon"].clone());
        fields.insert("color".into(), style["color"].clone());
    } else {
        *fields = style;
    }
    Ok(())
}

fn rename_style(library: &mut Value, from: &str, to: &str) {
    let Some(styles) = library["collectionStyles"].as_object_mut() else {
        return;
    };
    let Some(style) = styles.remove(from) else {
        return;
    };
    let target = styles.entry(to).or_insert(Value::Null);
    if let (Some(target), Some(style)) = (target.as_object_mut(), style.as_object()) {
        target.extend(style.clone());
    } else {
        *target = style;
    }
}

impl Profile {
    pub fn collection_names(&self) -> Value {
        json!(
            names(&self.library)
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
        )
    }

    pub fn collection_details(&self) -> Value {
        json!({"collections":self.collection_names(),"styles":collection_styles(&self.library)})
    }

    /// Create or remove a manual collection without touching existing game entries.
    pub fn save_collection(&mut self, input: &Value) -> Result<Value, String> {
        let name = normalized_name(&input["name"])?;
        let remove = match input.get("remove") {
            None => false,
            Some(value) => value.as_bool().ok_or("Invalid collection action.")?,
        };
        let mut next = self.library.clone();
        let rows = writable_names(&mut next)?;
        if remove {
            rows.retain(|row| row.as_str() != Some(name));
            edit_memberships(&mut next, name, None);
            if let Some(styles) = next["collectionStyles"].as_object_mut() {
                styles.remove(&manual_key(name));
            }
        } else if !rows.iter().any(|row| row.as_str() == Some(name)) {
            let lowercase = name.to_lowercase();
            if rows
                .iter()
                .filter_map(Value::as_str)
                .any(|existing| existing.to_lowercase() == lowercase)
            {
                return Err("A collection with that name already exists.".into());
            }
            if rows.len() >= MAX_COLLECTIONS {
                return Err("You can create up to 50 collections.".into());
            }
            rows.push(Value::String(name.into()));
        }
        if next != self.library {
            self.save_library(next)?;
        }
        Ok(self.collection_names())
    }

    /// Rename and/or style a collection. The encoded key remap lets the existing
    /// renderer update the active filter and sidebar pin after a successful save.
    pub fn edit_collection(&mut self, input: &Value) -> Result<Value, String> {
        let mut key = input["key"]
            .as_str()
            .filter(|key| key.len() <= 512)
            .ok_or("This collection is no longer available.")?
            .to_owned();
        let manual = names(&self.library)
            .iter()
            .enumerate()
            .find_map(|(index, row)| {
                let name = row.as_str()?;
                (manual_key(name) == key).then_some((index, name))
            });
        if manual.is_none() && !known_smart(&self.library, &key) {
            return Err("This collection is no longer available.".into());
        }
        let style = input.get("style").map(validate_style).transpose()?;
        let mut renamed = Value::Null;
        let mut next = self.library.clone();
        if let Some(to) = input.get("renameTo") {
            let (position, previous) =
                manual.ok_or("Rename smart collections in their rule editor.")?;
            let name = normalized_name(to)?;
            if name != previous {
                let rows = writable_names(&mut next)?;
                let lowercase = name.to_lowercase();
                if rows.iter().enumerate().any(|(i, row)| {
                    i != position && row.as_str().is_some_and(|s| s.to_lowercase() == lowercase)
                }) {
                    return Err("A collection with that name already exists.".into());
                }
                rows[position] = Value::String(name.into());
                edit_memberships(&mut next, previous, Some(name));
                let destination = manual_key(name);
                rename_style(&mut next, &key, &destination);
                renamed = json!({"from":key,"to":destination});
                key = destination;
            }
        }
        if let Some(style) = style {
            set_style(&mut next, &key, style)?;
        }
        if next != self.library {
            self.save_library(next)?;
        }
        let mut output = self.collection_details();
        output["renamed"] = renamed;
        Ok(output)
    }

    /// Replace manual memberships. The caller resolves the game ID against the
    /// current catalog before passing it here.
    pub fn assign_collections(&mut self, id: &str, value: &Value) -> Result<(), String> {
        let requested = value
            .as_array()
            .filter(|rows| rows.len() <= 100)
            .ok_or("Choose an existing collection.")?;
        let available = names(&self.library)
            .iter()
            .filter_map(Value::as_str)
            .collect::<HashSet<_>>();
        let mut seen = HashSet::new();
        let mut selected = Vec::new();
        for row in requested {
            let name = row
                .as_str()
                .filter(|name| available.contains(name))
                .ok_or("Choose an existing collection.")?;
            if seen.insert(name) {
                selected.push(row.clone());
            }
        }
        let selected = Value::Array(selected);
        if self.library["preferences"][id]["collections"] == selected {
            return Ok(());
        }
        self.save_preferences(id, &Map::from_iter([("collections".into(), selected)]))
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

    const ID: &str = "0123456789abcdef0123";
    const SECOND: &str = "feedface0123456789ab";
    static SERIAL: AtomicUsize = AtomicUsize::new(0);

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "orbit-collection-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            Self(fs::canonicalize(root).unwrap())
        }
        fn open(&self) -> Profile {
            Profile::open(&self.0).unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            if self.0.parent() == fs::canonicalize(std::env::temp_dir()).ok().as_deref()
                && self
                    .0
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("orbit-collection-"))
            {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn create_assign_rename_and_remove_survive_reopen() {
        let fixture = Fixture::new();
        let mut profile = fixture.open();
        profile.library["futureField"] = json!({"keep":true});
        profile.library["preferences"][ID] = json!({"favorite":true,"note":"keep"});
        profile.library["preferences"][SECOND] = json!({"favorite":false});
        assert_eq!(
            profile
                .save_collection(&json!({"name":"  Café / co-op  "}))
                .unwrap(),
            json!(["Café / co-op"])
        );
        profile.save_collection(&json!({"name":"Backlog"})).unwrap();
        profile
            .assign_collections(ID, &json!(["Backlog", "Café / co-op", "Café / co-op"]))
            .unwrap();
        profile
            .assign_collections(SECOND, &json!(["Café / co-op"]))
            .unwrap();
        profile.library["collectionStyles"] = json!({
            "manual:Caf%C3%A9%20%2F%20co-op":{"icon":"folder","color":"accent","futureStyle":17},
            "manual:Backlog":{"icon":"activity","color":"warm","futureStyle":"keep"},
            "smart:installed":{"icon":"gamepad","color":"green"},
            "future:reserved":{"future":"keep"}
        });
        let result = profile
            .edit_collection(&json!({
                "key":"manual:Caf%C3%A9%20%2F%20co-op",
                "renameTo":"With friends",
                "style":{"icon":"favorites","color":"cool"}
            }))
            .unwrap();
        assert_eq!(
            result["renamed"],
            json!({"from":"manual:Caf%C3%A9%20%2F%20co-op","to":"manual:With%20friends"})
        );
        assert_eq!(
            result["styles"]["manual:With%20friends"],
            json!({"icon":"favorites","color":"cool"})
        );
        let mut reopened = fixture.open();
        assert_eq!(
            reopened.library["preferences"][ID]["collections"],
            json!(["Backlog", "With friends"])
        );
        assert_eq!(
            reopened.library["preferences"][SECOND]["collections"],
            json!(["With friends"])
        );
        assert_eq!(
            reopened.library["collectionStyles"]["manual:With%20friends"]["futureStyle"],
            17
        );
        assert_eq!(
            reopened.library["collectionStyles"]["future:reserved"]["future"],
            "keep"
        );
        assert_eq!(
            reopened
                .save_collection(&json!({"name":"With friends","remove":true}))
                .unwrap(),
            json!(["Backlog"])
        );
        let saved = fixture.open();
        assert_eq!(
            saved.library["preferences"][ID],
            json!({"favorite":true,"note":"keep","collections":["Backlog"]})
        );
        assert_eq!(
            saved.library["preferences"][SECOND],
            json!({"favorite":false,"collections":[]})
        );
        assert_eq!(saved.library["futureField"]["keep"], true);
        assert_eq!(
            saved.library["collectionStyles"]["smart:installed"]["icon"],
            "gamepad"
        );
        assert_eq!(
            saved.library["collectionStyles"]["manual:With%20friends"],
            Value::Null
        );
    }

    #[test]
    fn collisions_and_malformed_inputs_leave_the_profile_unchanged() {
        let fixture = Fixture::new();
        let mut profile = fixture.open();
        profile.save_collection(&json!({"name":"Café"})).unwrap();
        profile
            .save_collection(&json!({"name":"Finished"}))
            .unwrap();
        let before = profile.library.clone();
        for candidate in [
            "CAFÉ".to_owned(),
            "x\0y".to_owned(),
            "🌕".repeat(21),
            String::new(),
        ] {
            assert!(profile.save_collection(&json!({"name":candidate})).is_err());
        }
        assert!(
            profile
                .edit_collection(&json!({"key":"manual:Caf%C3%A9","renameTo":"fINISHED"}))
                .is_err()
        );
        assert!(profile.edit_collection(&json!({"key":"manual:Caf%C3%A9","renameTo":"Unread","style":{"icon":"wrong","color":"accent"}})).is_err());
        assert!(
            profile
                .edit_collection(&json!({"key":"manual:Café","renameTo":"Unread"}))
                .is_err()
        );
        assert!(
            profile
                .assign_collections(ID, &json!(["Not saved"]))
                .is_err()
        );
        assert!(profile.assign_collections(ID, &json!([3])).is_err());
        assert_eq!(profile.library, before);
        assert_eq!(fixture.open().library, before);
        let renamed = profile
            .edit_collection(&json!({"key":"manual:Caf%C3%A9","renameTo":"CAFÉ"}))
            .unwrap();
        assert_eq!(renamed["renamed"]["to"], "manual:CAF%C3%89");
    }

    #[test]
    fn size_limit_and_existing_smart_appearance_do_not_change_smart_rules() {
        let fixture = Fixture::new();
        let mut profile = fixture.open();
        profile.library["collections"] = json!(
            (0..MAX_COLLECTIONS)
                .map(|i| format!("List {i}"))
                .collect::<Vec<_>>()
        );
        profile.library["smartCollections"] =
            json!([{"id":"custom-id", "name":"My filter", "rule":{"custom":true}}]);
        let before = profile.library.clone();
        assert!(profile.save_collection(&json!({"name":"Extra"})).is_err());
        assert_eq!(
            profile
                .save_collection(&json!({"name":"List 0"}))
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            MAX_COLLECTIONS
        );
        assert!(
            profile
                .edit_collection(&json!({"key":"smart:installed","renameTo":"New name"}))
                .is_err()
        );
        assert!(
            profile
                .edit_collection(
                    &json!({"key":"smart:gone","style":{"icon":"folder","color":"accent"}})
                )
                .is_err()
        );
        let result = profile
            .edit_collection(
                &json!({"key":"smart:custom-id","style":{"icon":"folder","color":"text"}}),
            )
            .unwrap();
        assert_eq!(result["styles"]["smart:custom-id"]["color"], "text");
        assert_eq!(
            profile.library["smartCollections"],
            before["smartCollections"]
        );
    }

    #[test]
    fn commit_failure_does_not_apply_rename_or_memberships() {
        let fixture = Fixture::new();
        let mut profile = fixture.open();
        profile.library["preferences"][ID] = json!({"collections":["Work"],"favorite":true});
        profile.save_collection(&json!({"name":"Work"})).unwrap();
        let before = profile.library.clone();
        fs::create_dir(fixture.0.join("library.json.bak")).unwrap();
        assert!(
            profile
                .edit_collection(&json!({"key":"manual:Work","renameTo":"New"}))
                .is_err()
        );
        assert_eq!(profile.library, before);
        assert_eq!(fixture.open().library, before);
    }
}

pub(crate) fn smart_definition(id: &str, input: &Value) -> Result<Value, String> {
    let name = normalized_name(&input["name"])?;
    let rule = &input["rule"];
    let field = |key: &str, allowed: &[&str]| {
        rule[key]
            .as_str()
            .is_some_and(|value| allowed.contains(&value))
    };
    if !field("status", &["any", "installed", "uninstalled"])
        || !field("kind", &["any", "game", "tool"])
        || !field("playtime", &["any", "played", "unplayed"])
        || !rule["platform"]
            .as_str()
            .is_some_and(|platform| platform.encode_utf16().count() <= 80)
        || ["addedDays", "playedDays"]
            .iter()
            .any(|key| !matches!(rule[*key].as_u64(), Some(0 | 7 | 30)))
    {
        return Err("Choose valid smart collection rules.".into());
    }
    Ok(json!({"id":id,"name":name,"rule":{
        "status":rule["status"],"kind":rule["kind"],"playtime":rule["playtime"],
        "platform":rule["platform"],"addedDays":rule["addedDays"],"playedDays":rule["playedDays"],
        "favorite":rule["favorite"] == true
    }}))
}

impl Profile {
    pub fn save_smart_collection(&mut self, input: &Value) -> Result<Value, String> {
        let mut next = self.library.clone();
        if next["smartCollections"].is_null() {
            next["smartCollections"] = json!([]);
        }
        let definitions = next["smartCollections"]
            .as_array_mut()
            .ok_or("Saved smart collections are invalid.")?;
        let id = input["id"].as_str();
        let existing = id.and_then(|id| definitions.iter().position(|row| row["id"] == id));
        if input["remove"] == true {
            let removed =
                definitions.remove(existing.ok_or("Choose a custom smart collection to remove.")?);
            let id = removed["id"]
                .as_str()
                .ok_or("Invalid smart collection identifier.")?;
            let key = format!("smart:{id}");
            if let Some(styles) = next["collectionStyles"].as_object_mut() {
                styles.remove(&key);
            }
        } else {
            let name = normalized_name(&input["name"])?;
            if let Some(index) = existing {
                definitions[index] = smart_definition(id.unwrap(), input)?;
            } else {
                if id.is_some() {
                    return Err("That smart collection no longer exists.".into());
                }
                if definitions.len() >= 20 {
                    return Err("You can save up to 20 custom smart collections.".into());
                }
                use sha2::{Digest, Sha256};
                use std::sync::atomic::{AtomicU64, Ordering};
                static NEXT_ID: AtomicU64 = AtomicU64::new(0);
                let seed = format!(
                    "{name}:{}:{}:{}",
                    crate::history::now_millis(),
                    std::process::id(),
                    NEXT_ID.fetch_add(1, Ordering::Relaxed)
                );
                let hex = format!("{:x}", Sha256::digest(seed));
                let id = format!(
                    "custom-{}-{}-{}-{}-{}",
                    &hex[..8],
                    &hex[8..12],
                    &hex[12..16],
                    &hex[16..20],
                    &hex[20..32]
                );
                definitions.push(smart_definition(&id, input)?);
            }
        }
        self.save_library(next)?;
        Ok(self.library["smartCollections"].clone())
    }
}

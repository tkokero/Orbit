use orbit_core::{library::merge_library, profile::Profile};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
static ID: AtomicU64 = AtomicU64::new(0);

#[test]
fn removal_persists_across_restart_and_explicit_reimport_restores_the_game() {
    let fixture = Temp::new();
    let record = json!({"id":"steam:123","appId":"123","source":"Steam",
        "title":"Example","installed":true,"location":"C:/Games/Example"});
    let mut profile = Profile::open(&fixture.0).unwrap();
    profile.add_manual_game(record.clone()).unwrap();
    let games = merge_library(&[record.clone()], &profile.library["preferences"]).unwrap();
    let id = games[0]["id"].as_str().unwrap();
    profile.remove_game(id, games[0]["versions"].as_array().unwrap()).unwrap();
    drop(profile);
    let mut profile = Profile::open(&fixture.0).unwrap();
    assert!(merge_library(&[record.clone()], &profile.library["preferences"]).unwrap().is_empty());
    profile.add_manual_game(record.clone()).unwrap();
    assert_eq!(merge_library(&[record], &profile.library["preferences"]).unwrap().len(), 1);
}

#[test]
fn saved_decimal_values_keep_the_same_floating_point_value() {
    let value: Value =
        serde_json::from_str(r#"{"timestamp":1787004686124.8337,"rarity":12.100000381469727}"#)
            .unwrap();
    assert_eq!(
        value["timestamp"].as_f64().unwrap().to_bits(),
        1787004686124.8337_f64.to_bits()
    );
    assert_eq!(
        value["rarity"].as_f64().unwrap().to_bits(),
        12.100000381469727_f64.to_bits()
    );
}
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "orbit-rust-core-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| equal(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|o| equal(v, o)))
        }
        _ => a == b,
    }
}
#[test]
fn library_matches_electron_identity_ownership_selection_and_stats() {
    let cases: Value =
        serde_json::from_str(include_str!("../../../fixtures/library-golden.json")).unwrap();
    let fields = [
        "id",
        "title",
        "kind",
        "installed",
        "selected",
        "sources",
        "favorite",
        "hidden",
        "collections",
        "playtime",
        "playtimeKnown",
        "lastPlayed",
        "sizeBytes",
        "ownership",
        "launchRoute",
        "achievements",
    ];
    let vf = [
        "id",
        "recordId",
        "title",
        "source",
        "installed",
        "ownershipVerified",
        "playtime",
        "lastPlayed",
        "cover",
        "achievements",
    ];
    for case in cases.as_array().unwrap() {
        let actual =
            merge_library(case["records"].as_array().unwrap(), &case["preferences"]).unwrap();
        let mut projected: Vec<_> = actual
            .iter()
            .map(|g| {
                let mut p = json!({});
                for k in fields {
                    p[k] = g[k].clone();
                }
                p["versions"] = json!(
                    g["versions"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| {
                            let mut p = json!({});
                            for k in vf {
                                p[k] = v[k].clone();
                            }
                            p
                        })
                        .collect::<Vec<_>>()
                );
                p
            })
            .collect();
        let mut expected = case["expected"].as_array().unwrap().clone();
        projected.sort_by_key(|g| g["id"].to_string());
        expected.sort_by_key(|g| g["id"].to_string());
        assert!(
            equal(&json!(projected), &json!(expected)),
            "{}: {:?}",
            case["name"],
            projected
        );
    }
}
#[test]
fn profile_round_trip_preserves_unknown_fields_and_custom_theme_data() {
    let t = Temp::new();
    let raw = json!({"version":1,"preferences":{},"imports":[],"settings":{"recordHistory":true,"futureToggle":"kept"},"future":{"opaque":[1,2,3]}});
    fs::write(t.0.join("library.json"), serde_json::to_vec(&raw).unwrap()).unwrap();
    let ui = json!({"schemaVersion":1,"futureMetadata":"kept","values":{"orbit-themes-v1":"{\"active\":\"custom-sample\",\"custom\":[{\"name\":\"Saved\",\"image\":\"opaque\"}]}","orbit-startup-style":"afterglow","orbit-popup-size-v1":"{\"shared\":false}","orbit-profile-links-v1":"confirmed"}});
    fs::write(
        t.0.join("ui-preferences.json"),
        serde_json::to_vec(&ui).unwrap(),
    )
    .unwrap();
    let mut p = Profile::open(&t.0).unwrap();
    p.save_ui("orbit-motion", Some("off")).unwrap();
    assert_eq!(p.ui["futureMetadata"], "kept");
    for (k, v) in ui["values"].as_object().unwrap() {
        assert_eq!(p.ui["values"][k], *v);
    }
    p.save_preferences(
        "0123456789abcdef0123",
        json!({"favorite":true}).as_object().unwrap(),
    )
    .unwrap();
    assert_eq!(p.library["future"], raw["future"]);
    assert_eq!(p.library["settings"], raw["settings"]);
    assert_eq!(Profile::open(&t.0).unwrap().ui, p.ui);
    assert!(t.0.join("library.json.bak").is_file());
}
#[test]
fn invalid_or_oversized_preferences_do_not_replace_saved_choices() {
    let t = Temp::new();
    let mut p = Profile::open(&t.0).unwrap();
    p.save_ui("orbit-motion", Some("on")).unwrap();
    let before = fs::read(t.0.join("ui-preferences.json")).unwrap();
    assert!(p.save_ui("outside", Some("bad")).is_err());
    assert!(
        p.save_ui("orbit-motion", Some(&"x".repeat(4 * 1024 * 1024 + 1)))
            .is_err()
    );
    assert_eq!(fs::read(t.0.join("ui-preferences.json")).unwrap(), before);
    assert_eq!(p.ui["values"]["orbit-motion"], "on");
}
#[test]
fn a_failed_atomic_save_keeps_disk_and_memory_unchanged() {
    let t = Temp::new();
    let mut p = Profile::open(&t.0).unwrap();
    p.save_ui("orbit-motion", Some("on")).unwrap();
    fs::create_dir(t.0.join("ui-preferences.json.bak")).unwrap();
    let before = fs::read(t.0.join("ui-preferences.json")).unwrap();
    assert!(p.save_ui("orbit-motion", Some("off")).is_err());
    assert_eq!(p.ui["values"]["orbit-motion"], "on");
    assert_eq!(fs::read(t.0.join("ui-preferences.json")).unwrap(), before);
    assert!(
        !fs::read_dir(&t.0).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains(".tmp-"))
    );
}
#[test]
fn invalid_profiles_are_reported_and_never_reset() {
    let t = Temp::new();
    fs::write(t.0.join("library.json"), "{broken").unwrap();
    assert!(Profile::open(&t.0).is_err());
    assert_eq!(
        fs::read_to_string(t.0.join("library.json")).unwrap(),
        "{broken"
    );
}
#[test]
fn credentials_and_recordings_are_never_loaded_or_rewritten() {
    let t = Temp::new();
    for name in [
        "social-credentials.json",
        "discord-friends.dpapi",
        "Orbit original.mp4",
    ] {
        fs::write(t.0.join(name), "DO NOT READ OR CHANGE").unwrap();
    }
    let mut p = Profile::open(&t.0).unwrap();
    p.save_ui("orbit-motion", Some("off")).unwrap();
    for name in [
        "social-credentials.json",
        "discord-friends.dpapi",
        "Orbit original.mp4",
    ] {
        assert_eq!(
            fs::read_to_string(t.0.join(name)).unwrap(),
            "DO NOT READ OR CHANGE"
        );
    }
}
#[test]
fn malformed_theme_updates_keep_the_previous_theme() {
    let t = Temp::new();
    let mut p = Profile::open(&t.0).unwrap();
    p.save_ui(
        "orbit-themes-v1",
        Some("{\"active\":\"rose\",\"custom\":[]}"),
    )
    .unwrap();
    let before = fs::read(t.0.join("ui-preferences.json")).unwrap();
    for value in ["null", "[]", "\"rose\"", "{broken"] {
        assert!(p.save_ui("orbit-themes-v1", Some(value)).is_err());
    }
    assert_eq!(fs::read(t.0.join("ui-preferences.json")).unwrap(), before);
}

use orbit_core::{
    history::{History, local_day},
    profile::Profile,
};
use serde_json::{Value, json};
use std::{
    fs,
    sync::atomic::{AtomicU64, Ordering},
};
static SERIAL: AtomicU64 = AtomicU64::new(0);
fn compare(a: &Value, b: &Value, path: &str) {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => assert!(
            (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 0.000001,
            "{path}: {a} != {b}"
        ),
        (Value::Array(a), Value::Array(b)) => {
            assert_eq!(a.len(), b.len(), "{path}: length");
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                compare(a, b, &format!("{path}/{i}"));
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            assert_eq!(a.len(), b.len(), "{path}: keys");
            for (key, a) in a {
                compare(
                    a,
                    b.get(key).unwrap_or_else(|| panic!("Missing {path}/{key}")),
                    &format!("{path}/{key}"),
                );
            }
        }
        _ => assert_eq!(a, b, "{path}"),
    }
}
#[test]
fn history_matches_electron_for_thirty_retention_count_streak_and_timeline_cases() {
    let cases: Value =
        serde_json::from_str(include_str!("../../../fixtures/history-golden.json")).unwrap();
    assert_eq!(cases.as_array().unwrap().len(), 30);
    for c in cases.as_array().unwrap() {
        let now = c["now"].as_f64().unwrap();
        let history = History::read(&c["data"], now);
        if c["error"] == true {
            assert!(history.is_err(), "{}", c["name"]);
            continue;
        }
        let history = history.unwrap_or_else(|e| panic!("{}: {e}", c["name"]));
        let result = history.snapshot_with_day(c["scope"].as_str(), now, |t| {
            c["days"][format!("{t}")].as_i64()
        });
        compare(&result, &c["expected"], c["name"].as_str().unwrap());
    }
}
#[test]
fn read_only_history_preserves_original_bytes_and_recovery() {
    let path = std::env::temp_dir().join(format!(
        "orbit-history-{}-{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    let now = orbit_core::history::now_millis();
    let bytes=serde_json::to_vec(&json!({"version":1,"sessions":[{"id":"one","gameId":"doom","title":"DOOM","startedAt":now-60000.0,"endedAt":now}],"correctionRecovery":{"futureField":"keep"},"futureHistoryField":[1,2]})).unwrap();
    fs::write(path.join("activity-history.json"), &bytes).unwrap();
    let p = Profile::open(&path).unwrap();
    assert!(p.history.has_game("doom"));
    assert_eq!(p.history.summary(Some("doom"), now)["timesPlayed"], 1);
    assert_eq!(fs::read(path.join("activity-history.json")).unwrap(), bytes);
    assert!(!path.join("activity-history.json.bak").exists());
    fs::write(path.join("activity-history.json"), b"{broken").unwrap();
    assert!(Profile::open(&path).is_err());
    assert_eq!(
        fs::read(path.join("activity-history.json")).unwrap(),
        b"{broken"
    );
    fs::remove_dir_all(path).unwrap();
}
#[test]
fn local_calendar_day_handles_submilliseconds_and_invalid_timestamps() {
    assert_eq!(
        local_day(1_794_336_000_000.0),
        local_day(1_794_336_000_000.9)
    );
    assert!(local_day(f64::INFINITY).is_none());
    assert!(local_day(9e18).is_none());
}

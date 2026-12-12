use crate::{discovery, native::Process, store::Store};
use serde_json::json;
use std::{fs, path::PathBuf};
fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("newer-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}
#[test]
fn steam_requires_an_installed_manifest_and_real_folder() {
    let dir = temp("steam");
    let apps = dir.join("steamapps");
    fs::create_dir_all(apps.join("common/Test Game")).unwrap();
    fs::write(apps.join("appmanifest_100.acf"),r#""AppState" { "appid" "100" "name" "Test Game" "installdir" "Test Game" "StateFlags" "4" }"#).unwrap();
    fs::write(apps.join("appmanifest_200.acf"),r#""AppState" { "appid" "200" "name" "Missing game" "installdir" "Missing" "StateFlags" "4" }"#).unwrap();
    fs::write(apps.join("appmanifest_300.acf"),r#""AppState" { "appid" "300" "name" "Incomplete" "installdir" "Test Game" "StateFlags" "2" }"#).unwrap();
    let records = discovery::steam(&dir).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["title"], "Test Game");
    fs::remove_dir_all(dir).unwrap();
}
#[test]
fn epic_ignores_incomplete_and_missing_installs() {
    let dir = temp("epic");
    let install = dir.join("Game");
    fs::create_dir_all(&install).unwrap();
    for (name, location, incomplete) in [
        ("good", install.clone(), false),
        ("missing", dir.join("gone"), false),
        ("incomplete", install.clone(), true),
    ] {
        fs::write(dir.join(format!("{name}.item")),serde_json::to_vec(&json!({"DisplayName":name,"AppName":name,"InstallLocation":location,"bIsIncompleteInstall":incomplete})).unwrap()).unwrap();
    }
    let records = discovery::epic(&dir);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["title"], "good");
    fs::remove_dir_all(dir).unwrap();
}
#[test]
fn tracking_handles_case_boundaries_uncertain_processes_and_restart() {
    let dir = temp("tracking");
    let mut s = Store::open(&dir, false).unwrap();
    let folder = dir.join("Game");
    fs::create_dir_all(&folder).unwrap();
    s.add_records(vec![json!({"id":"manual:test","title":"Test","source":"Other","origin":"manual","installed":true,"location":folder,"launch":folder.join("game.exe")})],false).unwrap();
    let id = s.games().unwrap()[0]["id"].as_str().unwrap().to_string();
    let now = orbit_core::history::now_millis() as u64 - 180_000;
    let p = Process {
        pid: 12,
        path: Some(folder.join("game.exe")),
        started: Some(now - 1000),
    };
    assert!(s.observe(&[p.clone()], now).unwrap());
    s.observe(&[p.clone()], now + 30_000).unwrap();
    assert_eq!(s.history(Some(&id)).unwrap()["timesPlayed"], 1);
    assert_eq!(
        s.history(Some(&id)).unwrap()["sessions"][0]["seconds"],
        30.0
    );
    assert_eq!(
        s.history(Some(&id)).unwrap()["sessions"][0]["running"],
        true
    );
    assert_eq!(s.snapshot().unwrap()["games"][0]["running"], true);
    s.observe(
        &[Process {
            pid: 12,
            path: None,
            started: p.started,
        }],
        now + 40_000,
    )
    .unwrap();
    assert_eq!(s.snapshot().unwrap()["games"][0]["running"], true);
    assert_eq!(s.data["history"]["sessions"][0]["endedAt"], now + 30_000);
    s.observe(&[], now + 50_000).unwrap();
    assert_eq!(s.snapshot().unwrap()["games"][0]["running"], false);
    let mut reopened = Store::open(&dir, false).unwrap();
    reopened.observe(&[p], now + 60_000).unwrap();
    assert_eq!(reopened.history(Some(&id)).unwrap()["timesPlayed"], 1);
    let wrong = Process {
        pid: 13,
        path: Some(dir.join("Game2/game.exe")),
        started: Some(now),
    };
    reopened.observe(&[wrong], now + 70_000).unwrap();
    assert_eq!(reopened.snapshot().unwrap()["games"][0]["running"], false);
    fs::remove_dir_all(dir).unwrap();
}
#[test]
fn corrupt_profile_and_oversize_import_never_reset_saved_data() {
    let dir = temp("corrupt");
    let mut s = Store::open(&dir, true).unwrap();
    s.view(&json!({"theme":"light"})).unwrap();
    let before = fs::read(dir.join("newer-state.json")).unwrap();
    let mut ui = json!({"schemaVersion":1,"values":{}});
    ui["values"]["orbit-large"] = json!("x".repeat(orbit_core::profile::UI_VALUE_LIMIT + 1));
    assert!(
        s.import_snapshot(
            json!({"records":[]}),
            json!({"preferences":{}}),
            ui,
            json!({"version":1,"sessions":[]})
        )
        .is_err()
    );
    assert_eq!(fs::read(dir.join("newer-state.json")).unwrap(), before);
    fs::write(dir.join("newer-state.json"), "broken").unwrap();
    assert!(Store::open(&dir, true).is_err());
    assert_eq!(
        fs::read_to_string(dir.join("newer-state.json")).unwrap(),
        "broken"
    );
    fs::remove_dir_all(dir).unwrap();
}
#[test]
fn windows_folder_matching_respects_case_and_directory_boundary() {
    assert!(super::store::within(
        &PathBuf::from(r"C:\Games\DOOM\game.exe"),
        &PathBuf::from(r"c:\games\doom")
    ));
    assert!(!super::store::within(
        &PathBuf::from(r"C:\Games\DOOM2\game.exe"),
        &PathBuf::from(r"c:\games\doom")
    ));
}

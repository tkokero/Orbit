use crate::public_services;
use orbit_core::history::now_millis;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

const REPOSITORY: &str = "https://github.com/tkokero/Orbit";
const RELEASES_PATH: &str = "/repos/tkokero/Orbit/releases?per_page=20";
const MAX_INSTALLER_BYTES: u64 = 256 * 1024 * 1024;
const RESUME_WINDOW_MS: f64 = 15.0 * 60.0 * 1000.0;
const RESTART_FILE: &str = ".update-restart.json";
const ROLLBACK_FILE: &str = "rollback.json";
const PENDING_FILE: &str = "pending-update.json";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateResume {
    pub resume: bool,
    pub background: bool,
}

fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn version_parts(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some([major, minor, patch])
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn file_sha256_hex(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("Could not read file for verification: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("Could not hash file: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn idle() -> Value {
    json!({
        "supported": true,
        "manual": true,
        "version": current(),
        "latest": null,
        "percent": 0,
        "downloaded": false,
        "postponedUntil": 0,
        "releaseNotes": "",
        "releasePage": null,
        "downloadUrl": null,
        "sha256": null,
        "stagedPath": null,
        "message": "Ready to check for Orbit updates."
    })
}

fn extract_sha256_from_body(body: &str, asset_name: &str) -> Option<String> {
    for line in body.lines() {
        let trimmed = line.trim();
        let low = trimmed.to_ascii_lowercase();
        if let Some(rest) = low.strip_prefix("sha256:") {
            let candidate = rest.split_whitespace().next().unwrap_or_default();
            if is_valid_sha256_hex(candidate) {
                return Some(candidate.to_owned());
            }
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.len() >= 2
            && is_valid_sha256_hex(tokens[0])
            && tokens[1].trim_start_matches('*').eq_ignore_ascii_case(asset_name)
        {
            return Some(tokens[0].to_ascii_lowercase());
        }
    }
    None
}

fn release(release: &Value) -> Option<([u32; 3], &str, &str, Option<String>, Option<String>)> {
    if release["draft"] == true || release["prerelease"] == true {
        return None;
    }
    let tag = release["tag_name"].as_str()?;
    let number = tag
        .strip_prefix("orbit-rust-v")
        .or_else(|| tag.strip_prefix('v'))?;
    let parsed = version_parts(number)?;
    let candidates = [
        format!("Orbit-{number}-Setup.exe"),
        "Orbit-Setup.exe".to_owned(),
        format!("Orbit-Rust-{number}-Setup.exe"),
    ];
    let assets = release["assets"].as_array()?;
    let (asset, expected) = candidates.iter().find_map(|name| {
        let prefix = format!("{REPOSITORY}/releases/download/{tag}/{name}");
        assets
            .iter()
            .find(|asset| {
                asset["name"].as_str() == Some(name.as_str())
                    && asset["state"].as_str().is_none_or(|state| state == "uploaded")
                    && asset["size"].as_u64().is_some_and(|size| size > 0)
                    && asset["browser_download_url"]
                        .as_str()
                        .is_some_and(|url| url == prefix)
            })
            .map(|a| (a, name.clone()))
    })?;
    let download_url = asset["browser_download_url"].as_str()?.to_owned();
    let manifest_url = assets
        .iter()
        .find(|a| {
            matches!(
                a["name"].as_str(),
                Some("orbit-manifest.json" | "orbit-rust-manifest.json")
            ) && a["browser_download_url"]
                .as_str()
                .is_some_and(|u| u.starts_with(&format!("{REPOSITORY}/releases/download/{tag}/")))
        })
        .and_then(|a| a["browser_download_url"].as_str().map(str::to_owned));
    let mut sha256 = release["body"]
        .as_str()
        .and_then(|b| extract_sha256_from_body(b, &expected));
    if sha256.is_none()
        && let Some(m_url) = manifest_url
        && let Ok(bytes) = public_services::request_url_bytes(&m_url, 256 * 1024)
        && let Ok(manifest) = serde_json::from_slice::<Value>(&bytes)
        && manifest["version"].as_str() == Some(number)
        && let Some(digest) = manifest["sha256"].as_str().filter(|s| is_valid_sha256_hex(s))
    {
        sha256 = Some(digest.to_ascii_lowercase());
    }
    Some((
        parsed,
        number,
        tag,
        Some(download_url),
        sha256,
    ))
}

pub fn compare_releases(current_version: &str, payload: &Value) -> Value {
    let Some(current_parts) = version_parts(current_version) else {
        return json!({"supported":true,"manual":true,"version":current_version,"latest":null,
            "percent":0,"downloaded":false,"postponedUntil":0,"releaseNotes":"","releasePage":null,
            "downloadUrl":null,"sha256":null,"stagedPath":null,
            "phase":"error","message":"Current Orbit version is invalid."});
    };
    let Some(releases) = payload.as_array() else {
        return json!({"supported":true,"manual":true,"version":current_version,"latest":null,
            "percent":0,"downloaded":false,"postponedUntil":0,"releaseNotes":"","releasePage":null,
            "downloadUrl":null,"sha256":null,"stagedPath":null,
            "phase":"error","message":"GitHub returned an unreadable release list."});
    };
    let mut best: Option<([u32; 3], &str, &str, String, Option<String>, Option<String>)> = None;
    for item in releases {
        let Some((parsed, number, tag, download_url, sha256)) = release(item) else {
            continue;
        };
        if best.as_ref().is_none_or(|(other, ..)| parsed > *other) {
            best = Some((
                parsed,
                number,
                tag,
                item["body"].as_str().unwrap_or_default().chars().take(8_000).collect(),
                download_url,
                sha256,
            ));
        }
    }
    match best {
        None => json!({"supported":true,"manual":true,"version":current_version,"latest":null,
            "percent":0,"downloaded":false,"postponedUntil":0,"releaseNotes":"","releasePage":null,
            "downloadUrl":null,"sha256":null,"stagedPath":null,
            "phase":"current","message":"No public Orbit installer was found in recent releases."}),
        Some((parsed, number, tag, notes, download_url, sha256)) if parsed > current_parts => {
            let can_auto_download = download_url.is_some() && sha256.is_some();
            json!({
                "supported": true,
                "manual": !can_auto_download,
                "version": current_version,
                "latest": number,
                "percent": 0,
                "downloaded": false,
                "postponedUntil": 0,
                "releaseNotes": notes,
                "releasePage": format!("{REPOSITORY}/releases/tag/{tag}"),
                "downloadUrl": download_url,
                "sha256": sha256,
                "stagedPath": null,
                "phase": "available",
                "message": if can_auto_download {
                    format!("Orbit {number} is available to download.")
                } else {
                    format!("Orbit {number} is available on GitHub.")
                }
            })
        }
        Some(_) => json!({"supported":true,"manual":true,"version":current_version,"latest":null,
            "percent":0,"downloaded":false,"postponedUntil":0,"releaseNotes":"","releasePage":null,
            "downloadUrl":null,"sha256":null,"stagedPath":null,
            "phase":"current","message":"Orbit is up to date."}),
    }
}

pub fn check(offline: bool) -> Value {
    if offline {
        return json!({"supported":true,"manual":true,"version":current(),"latest":null,"percent":0,
            "downloaded":false,"postponedUntil":0,"releaseNotes":"","releasePage":null,
            "downloadUrl":null,"sha256":null,"stagedPath":null,
            "phase":"error","message":"Turn off Offline mode to check for updates."});
    }
    match public_services::request("api.github.com", RELEASES_PATH) {
        Ok(payload) => compare_releases(current(), &payload),
        Err(error) => json!({"supported":true,"manual":true,"version":current(),"latest":null,"percent":0,
            "downloaded":false,"postponedUntil":0,"releaseNotes":"","releasePage":null,
            "downloadUrl":null,"sha256":null,"stagedPath":null,
            "phase":"error","message":error}),
    }
}

/// Stages and SHA-256-verifies a downloaded release installer into `<profile_root>/updates/`.
pub fn stage_verified_file(
    profile_root: &Path,
    version: &str,
    expected_sha256: &str,
    source_part: &Path,
) -> Result<PathBuf, String> {
    if version_parts(version).is_none() || !is_valid_sha256_hex(expected_sha256) {
        let _ = fs::remove_file(source_part);
        return Err("Invalid update manifest metadata.".into());
    }
    let updates_dir = profile_root.join("updates");
    fs::create_dir_all(&updates_dir).map_err(|e| e.to_string())?;
    let actual = file_sha256_hex(source_part)?;
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        let _ = fs::remove_file(source_part);
        return Err("Downloaded update failed integrity verification and was removed.".into());
    }
    let final_path = updates_dir.join(format!("Orbit-{version}-Setup.exe"));
    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(source_part, &final_path).map_err(|e| format!("Could not stage update: {e}"))?;
    Ok(final_path)
}

pub fn download_and_stage(
    profile_root: &Path,
    status: &mut Value,
    mut on_progress: impl FnMut(&Value),
) -> Result<PathBuf, String> {
    let version = status["latest"]
        .as_str()
        .filter(|v| version_parts(v).is_some())
        .ok_or("No downloadable update version is available.")?
        .to_owned();
    let url = status["downloadUrl"]
        .as_str()
        .ok_or("No verified download URL is available for this release.")?
        .to_owned();
    let expected_sha = status["sha256"]
        .as_str()
        .filter(|s| is_valid_sha256_hex(s))
        .ok_or("Update integrity checksum is unavailable for automatic download.")?
        .to_owned();

    let updates_dir = profile_root.join("updates");
    fs::create_dir_all(&updates_dir).map_err(|e| e.to_string())?;
    let staged_path = updates_dir.join(format!("Orbit-{version}-Setup.exe"));
    if staged_path.is_file()
        && file_sha256_hex(&staged_path).is_ok_and(|h| h.eq_ignore_ascii_case(&expected_sha))
    {
        status["phase"] = json!("ready");
        status["downloaded"] = json!(true);
        status["percent"] = json!(100);
        status["manual"] = json!(false);
        status["stagedPath"] = json!(staged_path.to_string_lossy());
        status["message"] = json!("Update ready to install.");
        on_progress(status);
        return Ok(staged_path);
    }

    let part_path = updates_dir.join(format!(
        "Orbit-{version}-Setup.exe.part-{}",
        std::process::id()
    ));
    let _ = fs::remove_file(&part_path);
    status["phase"] = json!("downloading");
    status["percent"] = json!(0);
    status["message"] = json!("Downloading update…");
    on_progress(status);

    let mut last_percent = 0u64;
    if let Err(err) = public_services::download_github_file(&url, &part_path, MAX_INSTALLER_BYTES, |done, total| {
        let pct = total
            .filter(|t| *t > 0)
            .map(|t| (done.saturating_mul(100) / t).min(100))
            .unwrap_or(0);
        if pct >= last_percent + 5 || pct == 100 {
            last_percent = pct;
            status["phase"] = json!("downloading");
            status["percent"] = json!(pct);
            status["message"] = json!(format!("Downloading update… {pct}%"));
            on_progress(status);
        }
    }) {
        status["phase"] = json!("error");
        status["downloaded"] = json!(false);
        status["message"] = json!(err);
        on_progress(status);
        return Err(err);
    }

    match stage_verified_file(profile_root, &version, &expected_sha, &part_path) {
        Ok(final_path) => {
            status["phase"] = json!("ready");
            status["downloaded"] = json!(true);
            status["percent"] = json!(100);
            status["manual"] = json!(false);
            status["stagedPath"] = json!(final_path.to_string_lossy());
            status["message"] = json!("Update ready to install.");
            on_progress(status);
            Ok(final_path)
        }
        Err(err) => {
            status["phase"] = json!("error");
            status["downloaded"] = json!(false);
            status["message"] = json!(err);
            on_progress(status);
            Err(err)
        }
    }
}

pub fn save_update_restart(profile_root: &Path, background: bool) -> Result<(), String> {
    let dest = profile_root.join(RESTART_FILE);
    let tmp = profile_root.join(format!("{RESTART_FILE}.tmp-{}", std::process::id()));
    let body = serde_json::to_vec(&json!({
        "version": 1,
        "at": now_millis(),
        "background": background
    }))
    .map_err(|e| e.to_string())?;
    fs::write(&tmp, body).map_err(|e| e.to_string())?;
    let res = fs::rename(&tmp, &dest).map_err(|e| e.to_string());
    let _ = fs::remove_file(tmp);
    res
}

pub fn consume_update_restart(profile_root: &Path, updated: bool, now: f64) -> UpdateResume {
    consume_update_restart_with_legacy(profile_root, None, updated, now)
}

pub fn consume_update_restart_with_legacy(
    profile_root: &Path,
    legacy_root: Option<&Path>,
    updated: bool,
    now: f64,
) -> UpdateResume {
    let mut candidates = vec![profile_root.join(RESTART_FILE)];
    if let Some(legacy) = legacy_root
        && legacy != profile_root
    {
        candidates.push(legacy.join(RESTART_FILE));
    }
    let mut chosen = UpdateResume::default();
    for path in candidates {
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let _ = fs::remove_file(&path);
        if !updated || chosen.resume {
            continue;
        }
        let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        let age = val["at"]
            .as_f64()
            .filter(|t| t.is_finite())
            .map(|t| now - t)
            .unwrap_or(-1.0);
        if val["version"] == 1
            && age >= 0.0
            && age <= RESUME_WINDOW_MS
            && let Some(bg) = val["background"].as_bool()
        {
            chosen = UpdateResume {
                resume: true,
                background: bg,
            };
        }
    }
    chosen
}

pub fn prepare_rollback(
    profile_root: &Path,
    running_exe: &Path,
    target_version: &str,
) -> Result<(), String> {
    if !running_exe.is_file() {
        return Err("Current executable could not be located for rollback backup.".into());
    }
    let updates_dir = profile_root.join("updates");
    let rollback_dir = updates_dir.join("rollback");
    fs::create_dir_all(&rollback_dir).map_err(|e| e.to_string())?;
    let backup_exe = rollback_dir.join(format!("Orbit-{}.exe.prev", current()));
    fs::copy(running_exe, &backup_exe).map_err(|e| format!("Could not save rollback copy: {e}"))?;
    let backup_sha = file_sha256_hex(&backup_exe)?;
    let rollback_meta = json!({
        "version": 1,
        "previousVersion": current(),
        "targetVersion": target_version,
        "backupExe": backup_exe.to_string_lossy(),
        "installedExe": running_exe.to_string_lossy(),
        "backupSha256": backup_sha,
        "createdAt": now_millis()
    });
    fs::write(
        updates_dir.join(ROLLBACK_FILE),
        serde_json::to_vec_pretty(&rollback_meta).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        updates_dir.join(PENDING_FILE),
        serde_json::to_vec_pretty(&json!({
            "targetVersion": target_version,
            "previousVersion": current(),
            "startedAt": now_millis(),
            "verified": false
        }))
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

pub fn mark_boot_verified(profile_root: &Path) {
    let updates_dir = profile_root.join("updates");
    let pending_path = updates_dir.join(PENDING_FILE);
    if let Ok(bytes) = fs::read(&pending_path)
        && let Ok(mut pending) = serde_json::from_slice::<Value>(&bytes)
    {
        if pending["targetVersion"].as_str() == Some(current()) {
            pending["verified"] = json!(true);
            pending["verifiedAt"] = json!(now_millis());
            if let Ok(out) = serde_json::to_vec_pretty(&pending) {
                let _ = fs::write(&pending_path, out);
            }
        }
    }
    // Prune stale installers (version <= current) and leftover .part-* temp downloads, preserving rollback/.
    let Some(cur_parts) = version_parts(current()) else {
        return;
    };
    if let Ok(entries) = fs::read_dir(&updates_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.contains(".part-") && path.is_file() {
                let _ = fs::remove_file(&path);
                continue;
            }
            if let Some(ver) = name
                .strip_prefix("Orbit-")
                .and_then(|s| s.strip_suffix("-Setup.exe"))
                && let Some(parts) = version_parts(ver)
                && parts <= cur_parts
            {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

pub fn rollback_to_previous(profile_root: &Path) -> Result<String, String> {
    let updates_dir = profile_root.join("updates");
    let rollback_path = updates_dir.join(ROLLBACK_FILE);
    let bytes = fs::read(&rollback_path).map_err(|_| "No rollback image was saved.")?;
    let meta: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let prev = meta["previousVersion"]
        .as_str()
        .ok_or("Invalid rollback metadata.")?
        .to_owned();
    let backup_exe = PathBuf::from(
        meta["backupExe"]
            .as_str()
            .ok_or("Missing rollback executable path.")?,
    );
    let installed_exe = PathBuf::from(
        meta["installedExe"]
            .as_str()
            .ok_or("Missing target executable path.")?,
    );
    let expected_sha = meta["backupSha256"]
        .as_str()
        .filter(|s| is_valid_sha256_hex(s))
        .ok_or("Missing rollback checksum.")?;
    if !backup_exe.is_file() {
        return Err("Saved rollback executable is missing.".into());
    }
    let actual_sha = file_sha256_hex(&backup_exe)?;
    if !actual_sha.eq_ignore_ascii_case(expected_sha) {
        return Err("Saved rollback executable failed checksum verification.".into());
    }
    if let Some(parent) = installed_exe.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::copy(&backup_exe, &installed_exe)
        .map_err(|e| format!("Could not restore previous executable: {e}"))?;
    let _ = fs::remove_file(updates_dir.join(PENDING_FILE));
    Ok(prev)
}

pub fn launch_staged_installer(
    profile_root: &Path,
    status: &Value,
    background: bool,
) -> Result<(), String> {
    if status["downloaded"] != true {
        return Err("Update is not downloaded yet.".into());
    }
    let staged = status["stagedPath"]
        .as_str()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .ok_or("Staged update installer could not be found.")?;
    let expected_sha = status["sha256"]
        .as_str()
        .filter(|s| is_valid_sha256_hex(s))
        .ok_or("Missing update verification checksum.")?;
    let target_ver = status["latest"]
        .as_str()
        .filter(|v| version_parts(v).is_some())
        .ok_or("Invalid update target version.")?;
    let actual_sha = file_sha256_hex(&staged)?;
    if !actual_sha.eq_ignore_ascii_case(expected_sha) {
        return Err("Staged update installer failed checksum verification.".into());
    }
    let current_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    prepare_rollback(profile_root, &current_exe, target_ver)?;
    save_update_restart(profile_root, background)?;

    let mut args = vec!["/S", "/LAUNCH"];
    if background {
        args.push("/BACKGROUND");
    }
    Command::new(&staged)
        .args(args)
        .spawn()
        .map_err(|e| format!("Could not start Orbit update installer: {e}"))?;
    Ok(())
}

pub fn release_page(status: &Value) -> Option<&str> {
    if status["phase"] != "available" && status["phase"] != "postponed" && status["phase"] != "ready" {
        return None;
    }
    let page = status["releasePage"].as_str()?;
    let version = status["latest"].as_str()?;
    version_parts(version)?;
    let tag = page.strip_prefix("https://github.com/tkokero/Orbit/releases/tag/")?;
    (tag.strip_prefix("orbit-rust-v")
        .or_else(|| tag.strip_prefix('v'))
        == Some(version))
    .then_some(page)
}

pub fn postpone(status: &mut Value, minutes: u64, now_ms: u64) -> Result<Value, String> {
    if ![15, 60, 240].contains(&minutes) {
        return Err("Choose a 15 minute, 1 hour, or 4 hour reminder delay.".into());
    }
    if status["latest"].is_null()
        && !matches!(status["phase"].as_str(), Some("available" | "postponed" | "ready"))
    {
        return Err("No pending update is ready to postpone.".into());
    }
    let until = now_ms.saturating_add(minutes * 60_000);
    status["phase"] = json!(if status["downloaded"] == true { "ready" } else { "postponed" });
    status["postponedUntil"] = json!(until);
    status["message"] = json!(format!("Update reminder postponed for {minutes} minutes."));
    Ok(status.clone())
}

pub fn installer_destination(status: &Value, offline: bool) -> Result<String, String> {
    if let Some(page) = release_page(status) {
        return Ok(page.to_owned());
    }
    if !offline {
        let checked = check(false);
        if let Some(page) = release_page(&checked) {
            return Ok(page.to_owned());
        }
    }
    Ok(format!("{REPOSITORY}/releases"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            static SERIAL: AtomicUsize = AtomicUsize::new(0);
            let p = std::env::temp_dir().join(format!(
                "orbit-updates-{name}-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn rust_release(version: &str) -> Value {
        let tag = format!("orbit-rust-v{version}");
        let name = format!("Orbit-Rust-{version}-Setup.exe");
        let digest = "a".repeat(64);
        json!({
            "tag_name":tag, "draft":false, "prerelease":false,
            "published_at":"2026-11-22T00:00:00Z", "body":format!("Release notes\nsha256:{digest}"),
            "assets":[{"name":name, "state":"uploaded", "size":50,
                "browser_download_url":format!("{REPOSITORY}/releases/download/{tag}/{name}")}]
        })
    }

    #[test]
    fn picks_highest_published_rust_installer_by_version() {
        let mut draft = rust_release("9.0.0");
        draft["draft"] = json!(true);
        let mut prerelease = rust_release("8.0.0");
        prerelease["prerelease"] = json!(true);
        let mut electron = rust_release("7.0.0");
        electron["assets"][0]["name"] = json!("Orbit-7.0.0-Setup.exe");
        let mut foreign = rust_release("6.0.0");
        foreign["assets"][0]["browser_download_url"] = json!("https://example.test/setup.exe");
        let mut ordinary_tag = rust_release("0.10.0");
        ordinary_tag["tag_name"] = json!("v0.10.0");
        ordinary_tag["assets"][0]["browser_download_url"] = json!(format!(
            "{REPOSITORY}/releases/download/v0.10.0/Orbit-Rust-0.10.0-Setup.exe"
        ));
        let status = compare_releases(
            "0.4.0",
            &json!([
                draft,
                prerelease,
                electron,
                foreign,
                ordinary_tag,
                rust_release("0.9.0")
            ]),
        );
        assert_eq!(status["latest"], "0.10.0");
        assert_eq!(status["phase"], "available");
        assert_eq!(status["manual"], false);
        assert_eq!(status["sha256"], "a".repeat(64));
        assert_eq!(
            release_page(&status),
            Some("https://github.com/tkokero/Orbit/releases/tag/v0.10.0")
        );
    }

    #[test]
    fn distinguishes_missing_older_and_unreadable_releases() {
        assert_eq!(
            compare_releases("0.4.0", &json!([]))["message"],
            "No public Orbit installer was found in recent releases."
        );
        assert_eq!(
            compare_releases("0.4.0", &json!([rust_release("0.4.0")]))["phase"],
            "current"
        );
        assert_eq!(
            compare_releases("0.4.0", &json!({"message":"invalid"}))["phase"],
            "error"
        );
        assert_eq!(check(true)["phase"], "error");
        let mut avail = rust_release("0.9.0");
        avail["phase"] = json!("available");
        avail["latest"] = json!("0.9.0");
        assert!(postpone(&mut avail, 30, 1000).is_err());
        let p = postpone(&mut avail, 60, 1000).unwrap();
        assert_eq!(p["phase"], "postponed");
        assert_eq!(p["postponedUntil"], 3_601_000);
    }

    #[test]
    fn sha256_staging_rejects_corruption_and_rollback_restores_previous_binary() {
        let dir = TempDir::new("rollback");
        let profile = dir.0.join("profile");
        let install = dir.0.join("install");
        fs::create_dir_all(&profile).unwrap();
        fs::create_dir_all(&install).unwrap();

        // Checksum mismatch removes corrupted partial file
        let bad_part = dir.0.join("bad.part");
        fs::write(&bad_part, b"corrupted-installer").unwrap();
        assert!(stage_verified_file(&profile, "0.4.1", &"0".repeat(64), &bad_part).is_err());
        assert!(!bad_part.exists());

        // Matching checksum stages atomically
        let good_part = dir.0.join("good.part");
        fs::write(&good_part, b"valid-installer-payload").unwrap();
        let expected = file_sha256_hex(&good_part).unwrap();
        let staged = stage_verified_file(&profile, "0.4.1", &expected, &good_part).unwrap();
        assert!(staged.is_file());

        // Rollback snapshot preserves original exe and restores accurately
        let running = install.join("Orbit.exe");
        fs::write(&running, b"original-040-binary").unwrap();
        prepare_rollback(&profile, &running, "0.4.1").unwrap();
        fs::write(&running, b"broken-041-binary").unwrap();
        let restored_ver = rollback_to_previous(&profile).unwrap();
        assert_eq!(restored_ver, current());
        assert_eq!(fs::read(&running).unwrap(), b"original-040-binary");

        // UpdateRestart honors resume window and background flag
        save_update_restart(&profile, true).unwrap();
        let kept = consume_update_restart(&profile, false, now_millis());
        assert!(!kept.resume);
        save_update_restart(&profile, true).unwrap();
        let resumed = consume_update_restart(&profile, true, now_millis());
        assert_eq!(
            resumed,
            UpdateResume {
                resume: true,
                background: true
            }
        );

        // Electron legacy .update-restart.json fallback preserves background update restart during games
        let legacy = TempDir::new("electron-legacy");
        save_update_restart(&legacy.0, true).unwrap();
        let from_legacy =
            consume_update_restart_with_legacy(&profile, Some(&legacy.0), true, now_millis());
        assert_eq!(
            from_legacy,
            UpdateResume {
                resume: true,
                background: true
            }
        );
        assert!(!legacy.0.join(RESTART_FILE).exists());

        // mark_boot_verified prunes stale installers & .part-* temps while leaving rollback intact
        let updates_dir = profile.join("updates");
        let stale_old = updates_dir.join("Orbit-0.2.9-Setup.exe");
        let stale_part = updates_dir.join("Orbit-0.5.0-Setup.exe.part-123");
        let newer_staged = updates_dir.join("Orbit-9.9.9-Setup.exe");
        fs::write(&stale_old, b"old").unwrap();
        fs::write(&stale_part, b"part").unwrap();
        fs::write(&newer_staged, b"newer").unwrap();
        mark_boot_verified(&profile);
        assert!(!stale_old.exists());
        assert!(!stale_part.exists());
        assert!(newer_staged.is_file());
        assert!(updates_dir.join("rollback").is_dir());
    }
}

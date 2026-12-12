use crate::profile::{Profile, read_json, regular};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub fn folder(profile: &Profile, default: &Path, smoke: bool) -> PathBuf {
    if smoke {
        return profile.root.join("test-clips");
    }
    profile.library["clipsFolder"]
        .as_str()
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .unwrap_or(default)
        .to_owned()
}

fn valid_name(name: &str) -> bool {
    name.starts_with("Orbit ")
        && name.ends_with(".mp4")
        && name.len() > "Orbit .mp4".len()
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
}

pub fn file(folder: &Path, name: &str) -> Result<PathBuf, String> {
    if !valid_name(name) {
        return Err("Choose a saved Orbit recording.".into());
    }
    regular(folder)?;
    let path = folder.join(name);
    regular(&path)?;
    if !path.is_file() {
        return Err("The recording is no longer available.".into());
    }
    Ok(path)
}

pub fn list(folder: &Path) -> Result<Value, String> {
    if !folder.exists() {
        return Ok(json!({"items": []}));
    }
    regular(folder)?;
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)
        .map_err(|error| format!("Could not read the clips folder: {error}"))?
        .flatten()
    {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !valid_name(&name) || regular(&entry.path()).is_err() {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_file() {
            let changed = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |time| time.as_millis() as u64);
            files.push((name, changed, metadata.len()));
        }
    }
    files.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let details = folder.join(".orbit");
    let has_details = regular(&details).is_ok() && details.is_dir();
    let items: Vec<_> = files.into_iter().take(100).map(|(name, changed, bytes)| {
        let sidecar = format!("{name}.json");
        let loaded = if has_details { read_json(&details, &sidecar, 128 * 1024, Value::Null).unwrap_or_default() } else { Value::Null };
        let meta = if loaded.is_object() { loaded } else { read_json(folder, &sidecar, 128 * 1024, Value::Null).unwrap_or_default() };
        json!({
            "name": name, "bytes": bytes,
            "createdAt": meta["createdAt"].as_f64().filter(|time| *time > 0.0 && *time <= 8_640_000_000_000_000.0).map(|time| time as u64).unwrap_or(changed),
            "gameTitle": meta["gameTitle"].as_str().map(|title| title.chars().take(200).collect::<String>()),
            "seconds": meta["seconds"].as_f64().filter(|seconds| *seconds > 0.0),
            "source":meta["source"].as_str().map(|title|title.chars().take(200).collect::<String>()),
            "bookmarks":meta["bookmarks"].as_array().into_iter().flatten().take(1000).filter_map(|row|{let seconds=row["seconds"].as_f64().filter(|value|value.is_finite()&&*value>=0.0&&meta["seconds"].as_f64().is_some_and(|end|*value<=end))?;Some(json!({"seconds":seconds}))}).collect::<Vec<_>>(),
            "kind": if meta["kind"] == "session" { "session" } else { "replay" },
        })
    }).collect();
    Ok(json!({"items": items}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_completed_recordings_without_migrating_legacy_metadata() {
        let root =
            std::env::temp_dir().join(format!("orbit-clip-inventory-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let clip = "Orbit Example.mp4";
        fs::write(root.join(clip), b"saved recording").unwrap();
        fs::write(root.join("Orbit Active.mp4.partial"), b"active recording").unwrap();
        let sidecar = root.join(format!("{clip}.json"));
        let legacy = br#"{"gameTitle":"Example","source":"Window","createdAt":42,"seconds":9,"kind":"session","bookmarks":[{"seconds":2},{"seconds":99},{"seconds":-1}]}"#;
        fs::write(&sidecar, legacy).unwrap();

        let items = list(&root).unwrap();
        assert_eq!(items["items"].as_array().unwrap().len(), 1);
        assert_eq!(items["items"][0]["gameTitle"], "Example");
        assert_eq!(items["items"][0]["createdAt"], 42);
        assert_eq!(items["items"][0]["source"], "Window");
        assert_eq!(items["items"][0]["bookmarks"], json!([{"seconds":2.0}]));
        assert_eq!(file(&root, clip).unwrap(), root.join(clip));
        assert!(file(&root, "Orbit ../Other.mp4").is_err());
        assert!(file(&root, "Orbit Example.mp4:other.mp4").is_err());
        assert_eq!(fs::read(&sidecar).unwrap(), legacy);
        assert!(!root.join(".orbit").exists());

        fs::remove_file(root.join(clip)).unwrap();
        fs::remove_file(root.join("Orbit Active.mp4.partial")).unwrap();
        fs::remove_file(sidecar).unwrap();
        fs::remove_dir(root).unwrap();
    }
}

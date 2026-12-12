//! Usage and cleanup for the image caches shared with regular Orbit.
use crate::profile::{Profile, protect_live_profiles};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    io::{self, ErrorKind},
    path::Path,
    time::{Duration, SystemTime},
};

const CACHE_FOLDERS: [&str; 3] = ["artwork", "store-artwork", "friend-avatars"];
const MAX_ENTRIES: usize = 100_000;
const WRITE_GRACE: Duration = Duration::from_secs(60);

fn cache_image(name: &str) -> bool {
    let Some((digest, kind)) = name.split_once('-') else {
        return false;
    };
    let Some((kind, extension)) = kind.split_once('.') else {
        return false;
    };
    digest.len() == 28
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && matches!(kind, "cover" | "hero" | "icon" | "news" | "article")
        && matches!(extension, "jpg" | "webp")
}

fn metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Ok(None);
                }
            }
            Ok((!meta.is_symlink()).then_some(meta))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn visit_images(
    root: &Path,
    mut visit: impl FnMut(&Path, fs::Metadata) -> Result<(), String>,
) -> Result<(), String> {
    let mut scanned = 0;
    for folder in CACHE_FOLDERS {
        let folder_path = root.join(folder);
        if !metadata(&folder_path)
            .map_err(|error| format!("Could not inspect the image cache. {error}"))?
            .is_some_and(|meta| meta.is_dir())
        {
            continue;
        }
        let entries = match fs::read_dir(&folder_path) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("Could not read the image cache. {error}")),
        };
        for entry in entries {
            scanned += 1;
            if scanned > MAX_ENTRIES {
                return Err("The image cache has too many entries to measure.".into());
            }
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(format!("Could not read the image cache. {error}")),
            };
            if !entry.file_name().to_str().is_some_and(cache_image) {
                continue;
            }
            if let Some(meta) = metadata(&entry.path())
                .map_err(|error| format!("Could not inspect the image cache. {error}"))?
                .filter(fs::Metadata::is_file)
            {
                visit(&entry.path(), meta)?;
            }
        }
    }
    Ok(())
}

/// Count only regular files in Orbit's cache namespace.
pub fn usage(root: &Path) -> Result<Value, String> {
    let mut bytes = 0u64;
    let mut files = 0u64;
    visit_images(root, |_, meta| {
        files += 1;
        bytes = bytes
            .checked_add(meta.len())
            .ok_or("The image cache is too large to measure.")?;
        Ok(())
    })?;
    Ok(json!({"bytes": bytes, "files": files}))
}

fn referenced_names(value: &Value, names: &mut HashSet<String>) {
    match value {
        Value::Object(fields) => fields
            .values()
            .for_each(|value| referenced_names(value, names)),
        Value::Array(values) => values
            .iter()
            .for_each(|value| referenced_names(value, names)),
        Value::String(value) => {
            if value.len() > 4096 {
                return;
            }
            let file = value.split(['?', '#']).next().unwrap_or(value);
            let name = file
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(file)
                .to_ascii_lowercase();
            if cache_image(&name) {
                // Copied profiles can still hold file URLs with the original profile location.
                names.insert(name);
            } else if file.starts_with("file:") && file.contains('%') {
                if let Some(name) = url::Url::parse(file)
                    .ok()
                    .and_then(|url| url.to_file_path().ok())
                    .and_then(|path| path.file_name()?.to_str().map(str::to_ascii_lowercase))
                    .filter(|name| cache_image(name))
                {
                    names.insert(name);
                }
            }
        }
        _ => {}
    }
}

#[cfg(windows)]
fn pin_folder(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    // Hold the directory without sharing delete access while removing its child files.
    fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(0x1 | 0x2)
        .custom_flags(0x02000000 | 0x00200000)
        .open(path)
}

fn clean(root: &Path, names: &HashSet<String>, now: SystemTime) -> Result<Value, String> {
    let mut before_bytes = 0u64;
    let mut rows = Vec::new();
    let old_enough = |meta: &fs::Metadata| {
        meta.modified()
            .ok()
            .and_then(|time| now.duration_since(time).ok())
            .is_some_and(|age| age >= WRITE_GRACE)
    };
    visit_images(root, |path, meta| {
        before_bytes = before_bytes
            .checked_add(meta.len())
            .ok_or("The image cache is too large to measure.")?;
        if old_enough(&meta)
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| !names.contains(name))
        {
            rows.push(path.to_owned());
        }
        Ok(())
    })?;
    let mut freed_bytes = 0u64;
    let mut removed = 0u64;
    let mut skipped = 0u64;
    #[cfg(windows)]
    let _root =
        pin_folder(root).map_err(|error| format!("Could not access the copied cache. {error}"))?;
    for folder in CACHE_FOLDERS {
        let directory = root.join(folder);
        let mut candidates = rows
            .iter()
            .filter(|path| path.parent() == Some(directory.as_path()))
            .peekable();
        if candidates.peek().is_none() {
            continue;
        }
        #[cfg(windows)]
        let _folder = match pin_folder(&directory) {
            Ok(handle) => handle,
            Err(_) => {
                skipped += candidates.count() as u64;
                continue;
            }
        };
        if !metadata(&directory)
            .ok()
            .flatten()
            .is_some_and(|meta| meta.is_dir())
            || fs::canonicalize(&directory).ok().as_deref() != Some(directory.as_path())
        {
            skipped += candidates.count() as u64;
            continue;
        }
        for path in candidates {
            let Ok(Some(meta)) = metadata(path) else {
                continue;
            };
            if !meta.is_file() || !old_enough(&meta) {
                continue;
            }
            match fs::remove_file(path) {
                Ok(()) => {
                    removed += 1;
                    freed_bytes = freed_bytes.saturating_add(meta.len());
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(_) => skipped += 1,
            }
        }
    }
    Ok(
        json!({"beforeBytes":before_bytes, "afterBytes":before_bytes.saturating_sub(freed_bytes),
        "freedBytes":freed_bytes,"removed":removed,"skipped":skipped}),
    )
}

/// Remove old, unreferenced files from Orbit Rust's copied cache folders.
pub fn clean_unused(profile: &Profile, games: &[Value]) -> Result<Value, String> {
    crate::profile::regular(&profile.root)?;
    let root = fs::canonicalize(&profile.root).map_err(|error| error.to_string())?;
    protect_live_profiles(&root)?;
    let mut names = HashSet::new();
    for source in [
        &profile.cache,
        &profile.library["imports"],
        &profile.library["remembered"],
    ] {
        referenced_names(source, &mut names);
    }
    for record in games.iter().chain(&profile.discovery.records) {
        referenced_names(record, &mut names);
    }
    clean(&root, &names, SystemTime::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_recognizable_files_in_the_three_cache_folders() {
        let root = std::env::temp_dir().join(format!(
            "orbit-cache-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let name = "0123456789abcdef0123456789ab-cover.webp";
        assert_eq!(usage(&root).unwrap(), json!({"bytes": 0, "files": 0}));

        for (index, folder) in CACHE_FOLDERS.iter().enumerate() {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join(name), vec![0; index + 1]).unwrap();
        }
        for folder in ["custom-artwork", "release-artwork", "artwork/nested"] {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join(name), [1; 10]).unwrap();
        }
        fs::write(
            root.join("artwork/0123456789abcdef0123456789ab-cover.png"),
            [0; 10],
        )
        .unwrap();
        fs::write(root.join("artwork/family-portrait.webp"), [0; 10]).unwrap();
        fs::create_dir(root.join("artwork/0123456789abcdef0123456789ab-hero.jpg")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(
                root.join("custom-artwork").join(name),
                root.join("artwork/0123456789abcdef0123456789ab-icon.webp"),
            )
            .unwrap();
            fs::remove_file(root.join("friend-avatars").join(name)).unwrap();
            fs::remove_dir(root.join("friend-avatars")).unwrap();
            symlink(root.join("custom-artwork"), root.join("friend-avatars")).unwrap();
            assert_eq!(usage(&root).unwrap(), json!({"bytes": 3, "files": 2}));
        }
        #[cfg(not(unix))]
        assert_eq!(usage(&root).unwrap(), json!({"bytes": 6, "files": 3}));
        assert!(root.join("custom-artwork").join(name).is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn removes_only_old_unused_copies_and_reports_successful_removals() {
        let root = std::env::temp_dir().join(format!("orbit-cache-clean-{}", std::process::id()));
        fs::create_dir_all(root.join("artwork")).unwrap();
        fs::create_dir_all(root.join("custom-artwork")).unwrap();
        let root = fs::canonicalize(root).unwrap();
        let current = "0123456789abcdef0123456789ab-cover.webp";
        let unused = "abcdef0123456789abcdef012345-cover.webp";
        let keep = root.join("artwork").join(current);
        let remove = root.join("artwork").join(unused);
        let original = root.join("custom-artwork").join(unused);
        fs::write(&keep, [1; 3]).unwrap();
        fs::write(&remove, [2; 7]).unwrap();
        fs::write(&original, [3; 11]).unwrap();
        let value =
            json!({"versions":[{"cover":format!("file:///another/profile/artwork/{current}")}]});
        let mut names = HashSet::new();
        referenced_names(&value, &mut names);

        let now = SystemTime::now();
        assert_eq!(clean(&root, &names, now).unwrap()["removed"], 0);
        let result = clean(&root, &names, now + WRITE_GRACE).unwrap();
        assert_eq!(
            result,
            json!({"beforeBytes":10,"afterBytes":3,"freedBytes":7,"removed":1,"skipped":0})
        );
        assert!(!remove.exists());
        assert_eq!(fs::read(&keep).unwrap(), [1; 3]);
        assert_eq!(fs::read(&original).unwrap(), [3; 11]);
        fs::remove_dir_all(root).unwrap();
    }
}

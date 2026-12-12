use crate::{
    history::now_millis,
    profile::{protect_live_profiles, read_json, regular, replace_json},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, FileTimes, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_FILES: usize = 10_000;
const MAX_ENTRIES: usize = 20_000;
const MAX_BYTES: u64 = 5 * 1024 * 1024 * 1024;
const INDEX_LIMIT: u64 = 32 * 1024 * 1024;
const MAX_DEPTH: usize = 32;
static SERIAL: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Deserialize, Serialize, Default)]
struct Index {
    folders: BTreeMap<String, PathBuf>,
    backups: BTreeMap<String, Vec<Snapshot>>,
    #[serde(default)]
    schedules: BTreeMap<String, Schedule>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Schedule {
    after_exit: bool,
    keep: usize,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            after_exit: false,
            keep: 5,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct Snapshot {
    key: String,
    at: f64,
    files: Vec<Stamp>,
    bytes: u64,
    #[serde(default)]
    recovery: bool,
    #[serde(default)]
    automatic: bool,
}

#[derive(Clone, Deserialize, Serialize)]
struct Stamp {
    relative: PathBuf,
    size: u64,
    mtime: f64,
    sha256: String,
}

#[derive(Clone, Eq, PartialEq)]
struct LocalFile {
    bytes: u64,
    modified: SystemTime,
    sha256: String,
}

#[derive(Eq, PartialEq)]
struct Diff {
    relative: PathBuf,
    current: Option<LocalFile>,
    status: &'static str,
}

struct Preview {
    id: String,
    key: String,
    folder: PathBuf,
    token: String,
    rows: Vec<Diff>,
}

pub struct GameSaves {
    root: PathBuf,
    preview: Option<Preview>,
}

fn identifier(id: &str) -> Result<&str, String> {
    if id.is_empty() || id.encode_utf16().count() > 2048 || id.chars().any(char::is_control) {
        return Err("Choose a game.".into());
    }
    Ok(id)
}

fn hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn nonce(scope: &str) -> String {
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    format!(
        "{:x}",
        Sha256::digest(format!(
            "{scope}-{}-{}-{serial}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ))
    )[..24]
        .to_owned()
}

fn relative_path(path: &Path) -> bool {
    let mut depth = 0;
    for part in path.components() {
        let Component::Normal(name) = part else {
            return false;
        };
        let Some(name) = name.to_str() else {
            return false;
        };
        depth += 1;
        if depth > MAX_DEPTH
            || name.ends_with(['.', ' '])
            || name.chars().any(|c| {
                c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '<' | '>' | '|' | '"')
            })
        {
            return false;
        }
        #[cfg(windows)]
        {
            let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
            if matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            ) || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit())
            {
                return false;
            }
        }
    }
    depth > 0
}

fn stamp_ms(time: SystemTime) -> f64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1_000.0
}

fn file_time(stamp: f64) -> Result<SystemTime, String> {
    if !(0.0..=8_640_000_000_000_000.0).contains(&stamp) {
        return Err("A save timestamp is invalid.".into());
    }
    UNIX_EPOCH
        .checked_add(Duration::from_secs_f64(stamp / 1_000.0))
        .ok_or("A save timestamp is invalid.".into())
}

fn link_free(path: &Path) -> Result<fs::Metadata, String> {
    regular(path).map_err(|_| "Save folders cannot contain links or junctions.")?;
    fs::symlink_metadata(path).map_err(|error| error.to_string())
}

fn existing(path: &Path) -> Result<Option<fs::Metadata>, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => link_free(path).map(Some),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn directory(path: &Path) -> Result<(), String> {
    if !link_free(path)?.is_dir() {
        return Err("Choose a folder.".into());
    }
    Ok(())
}

fn path_child(root: &Path, relative: &Path, create_parents: bool) -> Result<PathBuf, String> {
    if !relative_path(relative) {
        return Err("A save path is invalid.".into());
    }
    directory(root)?;
    let parts: Vec<_> = relative.components().collect();
    let mut path = root.to_path_buf();
    for part in &parts[..parts.len() - 1] {
        path.push(part);
        if create_parents && existing(&path)?.is_none() {
            fs::create_dir(&path).map_err(|error| error.to_string())?;
        }
        directory(&path)?;
    }
    path.push(parts.last().unwrap());
    Ok(path)
}

fn scan(root: &Path) -> Result<BTreeMap<PathBuf, (u64, SystemTime)>, String> {
    directory(root)?;
    let mut pending = vec![PathBuf::new()];
    let mut entries = 0;
    let mut bytes = 0u64;
    let mut files = BTreeMap::new();
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(root.join(&directory)).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            entries += 1;
            if entries > MAX_ENTRIES {
                return Err("This save folder has too many entries.".into());
            }
            let relative = directory.join(entry.file_name());
            if !relative_path(&relative) {
                return Err("This save folder contains an unsupported path.".into());
            }
            let metadata = link_free(&entry.path())?;
            if metadata.is_dir() {
                pending.push(relative);
            } else if metadata.is_file() {
                bytes = bytes.saturating_add(metadata.len());
                if bytes > MAX_BYTES || files.len() >= MAX_FILES {
                    return Err("Choose a save folder within 5 GiB and 10,000 files.".into());
                }
                files.insert(
                    relative,
                    (
                        metadata.len(),
                        metadata.modified().map_err(|e| e.to_string())?,
                    ),
                );
            } else {
                return Err("Choose a save folder with regular files only.".into());
            }
        }
    }
    Ok(files)
}

fn transfer(source: &Path, mut target: Option<&mut File>) -> Result<LocalFile, String> {
    let before = link_free(source)?;
    if !before.is_file() || before.len() > MAX_BYTES {
        return Err("A save file is unavailable or too large.".into());
    }
    let initial = before.modified().map_err(|e| e.to_string())?;
    let input = File::open(source).map_err(|e| e.to_string())?;
    let mut input = input.take(before.len() + 1);
    let mut hash = Sha256::new();
    let mut bytes = 0;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = input.read(&mut buffer).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        bytes += read as u64;
        hash.update(&buffer[..read]);
        if let Some(output) = target.as_deref_mut() {
            output
                .write_all(&buffer[..read])
                .map_err(|e| e.to_string())?;
        }
    }
    let after = link_free(source)?;
    if bytes != before.len() || after.len() != bytes || after.modified().ok() != Some(initial) {
        return Err("A save changed during backup. Close the game and try again.".into());
    }
    if let Some(output) = target {
        output
            .set_times(FileTimes::new().set_modified(initial))
            .and_then(|_| output.sync_all())
            .map_err(|e| e.to_string())?;
    }
    Ok(LocalFile {
        bytes,
        modified: initial,
        sha256: format!("{:x}", hash.finalize()),
    })
}

fn atomic_copy(source: &Path, target: &Path, expected: &Stamp) -> Result<(), String> {
    let temporary = target.with_file_name(format!(".orbit-save-{}.tmp", nonce("save")));
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?;
    let copied = transfer(source, Some(&mut output)).and_then(|file| {
        if file.bytes != expected.size || file.sha256 != expected.sha256 {
            return Err("A backup file is damaged or changed.".into());
        }
        output
            .set_times(FileTimes::new().set_modified(file_time(expected.mtime)?))
            .and_then(|_| output.sync_all())
            .map_err(|e| e.to_string())
    });
    drop(output);
    let result = copied.and_then(|_| {
        if existing(target)?.is_some_and(|metadata| !metadata.is_file()) {
            return Err("A save destination conflicts with an existing folder.".into());
        }
        fs::rename(&temporary, target).map_err(|e| e.to_string())
    });
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn local_file(path: &Path) -> Result<Option<LocalFile>, String> {
    let Some(_) = existing(path)? else {
        return Ok(None);
    };
    transfer(path, None).map(Some)
}

impl GameSaves {
    pub fn new(profile_root: &Path) -> Self {
        Self {
            root: profile_root.join("save-backups"),
            preview: None,
        }
    }

    fn index(&self) -> Result<Index, String> {
        if existing(&self.root)?.is_none() {
            return Ok(Index::default());
        }
        directory(&self.root)?;
        for name in ["index.json", "index.previous.json", "index.json.bak"] {
            if let Ok(value) = read_json(&self.root, name, INDEX_LIMIT, Value::Null)
                && let Ok(index) = serde_json::from_value::<Index>(value)
            {
                return Ok(index);
            }
        }
        if ["index.json", "index.previous.json", "index.json.bak"]
            .into_iter()
            .any(|name| fs::symlink_metadata(self.root.join(name)).is_ok())
        {
            return Err("The backup index needs repair. Existing snapshots were kept.".into());
        }
        Ok(Index::default())
    }

    fn save_index(&self, index: &Index) -> Result<(), String> {
        let profile = self.root.parent().unwrap();
        directory(profile)?;
        protect_live_profiles(profile)?;
        if existing(&self.root)?.is_none() {
            fs::create_dir(&self.root).map_err(|e| e.to_string())?;
        }
        directory(&self.root)?;
        let data = serde_json::to_value(index).map_err(|e| e.to_string())?;
        if serde_json::to_vec_pretty(&data)
            .map_err(|e| e.to_string())?
            .len() as u64
            > INDEX_LIMIT
        {
            return Err("Save backup index is full. Existing snapshots were kept.".into());
        }
        replace_json(&self.root, "index.json", &data)
    }

    fn folder<'a>(&self, index: &'a Index, id: &str) -> Result<&'a Path, String> {
        let path = index.folders.get(id).ok_or("Choose a save folder first.")?;
        self.validate_folder(path)?;
        Ok(path)
    }

    fn validate_folder(&self, path: &Path) -> Result<PathBuf, String> {
        if !path.is_absolute() || path.parent().is_none() {
            return Err("Choose this game’s save folder.".into());
        }
        directory(path)?;
        let root = fs::canonicalize(path).map_err(|e| e.to_string())?;
        let profile = self.root.parent().ok_or("Orbit profile unavailable.")?;
        protect_live_profiles(profile)?;
        protect_live_profiles(&root)?;
        if root.parent().is_none()
            || root.starts_with(profile)
            || profile.starts_with(&root)
            || ["USERPROFILE", "HOME"]
                .into_iter()
                .filter_map(std::env::var_os)
                .filter_map(|home| fs::canonicalize(home).ok())
                .any(|home| home == root)
        {
            return Err(
                "Choose the game’s save folder outside Orbit’s profile and your home folder."
                    .into(),
            );
        }
        Ok(root)
    }

    fn bucket(&self, id: &str) -> PathBuf {
        let hash = format!("{:x}", Sha256::digest(id.as_bytes()));
        self.root.join(&hash[..20])
    }

    fn snapshot_path(&self, id: &str, key: &str) -> Result<PathBuf, String> {
        if !hex(key, 24) {
            return Err("Choose a valid save backup.".into());
        }
        let bucket = self.bucket(id);
        directory(&self.root)?;
        directory(&bucket)?;
        let path = bucket.join(key);
        directory(&path)?;
        Ok(path)
    }

    pub fn list(&self, id: &str) -> Result<Value, String> {
        identifier(id)?;
        let index = self.index()?;
        let backups: Vec<_> = index
            .backups
            .get(id)
            .into_iter()
            .flatten()
            .map(|item| {
                json!({"key":item.key,"at":item.at,"bytes":item.bytes,"count":item.files.len(),
                "recovery":item.recovery,"automatic":item.automatic})
            })
            .collect();
        Ok(
            json!({"schedule":index.schedules.get(id).cloned().unwrap_or_default(),
            "folder":index.folders.get(id).map(|path|path.to_string_lossy()).unwrap_or_default(),
            "backups":backups,"status":null}),
        )
    }

    pub fn set_folder(&mut self, id: &str, path: &Path) -> Result<Value, String> {
        identifier(id)?;
        let path = self.validate_folder(path)?;
        let mut next = self.index()?;
        next.folders.insert(id.into(), path);
        self.save_index(&next)?;
        self.preview = None;
        self.list(id)
    }

    pub fn set_schedule(
        &self,
        id: &str,
        input: &Value,
        automatic_available: bool,
    ) -> Result<Value, String> {
        identifier(id)?;
        let schedule = serde_json::from_value::<Schedule>(input.clone())
            .ok()
            .filter(|schedule| [3, 5, 10].contains(&schedule.keep))
            .ok_or("Keep 3, 5, or 10 automatic backups.")?;
        if schedule.after_exit && !automatic_available {
            return Err(
                "Automatic backup after game exit is unavailable in this Orbit Rust build.".into(),
            );
        }
        let mut next = self.index()?;
        if schedule.after_exit {
            self.folder(&next, id)?;
        }
        next.schedules.insert(id.into(), schedule);
        self.save_index(&next)?;
        self.list(id)
    }

    fn capture(
        &self,
        index: &mut Index,
        id: &str,
        recovery: bool,
        automatic: bool,
    ) -> Result<Snapshot, String> {
        let source = self.validate_folder(self.folder(index, id)?)?;
        let entries = scan(&source)?;
        directory(&self.root)?;
        let bucket = self.bucket(id);
        if existing(&bucket)?.is_none() {
            fs::create_dir(&bucket).map_err(|e| e.to_string())?;
        }
        directory(&bucket)?;
        let key = nonce(id);
        let target = bucket.join(&key);
        fs::create_dir(&target).map_err(|e| e.to_string())?;
        let written = (|| {
            let mut files = Vec::new();
            let mut bytes = 0;
            for (relative, (size, mtime)) in &entries {
                let input = path_child(&source, relative, false)?;
                let dest = path_child(&target, relative, true)?;
                let mut output = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(dest)
                    .map_err(|e| e.to_string())?;
                let actual = transfer(&input, Some(&mut output))?;
                if actual.bytes != *size || actual.modified != *mtime {
                    return Err(
                        "A save changed during backup. Close the game and try again.".into(),
                    );
                }
                bytes += size;
                files.push(Stamp {
                    relative: relative.clone(),
                    size: *size,
                    mtime: stamp_ms(*mtime),
                    sha256: actual.sha256,
                });
            }
            if scan(&source)? != entries {
                return Err(
                    "Save files changed during backup. Close the game and try again.".into(),
                );
            }
            let item = Snapshot {
                key,
                at: now_millis(),
                files,
                bytes,
                recovery,
                automatic,
            };
            index
                .backups
                .entry(id.into())
                .or_default()
                .insert(0, item.clone());
            self.save_index(index)?;
            Ok(item)
        })();
        if written.is_err() {
            // This path was created by this operation under the checked backup bucket.
            let _ = fs::remove_dir_all(&target);
        }
        written
    }

    pub fn create(&mut self, id: &str) -> Result<Value, String> {
        identifier(id)?;
        self.capture(&mut self.index()?, id, false, false)?;
        self.list(id)
    }

    fn compare(&self, id: &str, folder: &Path, backup: &Snapshot) -> Result<Vec<Diff>, String> {
        let source = self.snapshot_path(id, &backup.key)?;
        let saved = scan(&source)?;
        let current = scan(folder)?;
        if backup.files.len() != saved.len() || backup.files.len() > MAX_FILES {
            return Err("Backup files have changed or are missing.".into());
        }
        let mut seen = HashSet::new();
        let mut rows = Vec::new();
        for stamp in &backup.files {
            if !relative_path(&stamp.relative)
                || !seen.insert(&stamp.relative)
                || !hex(&stamp.sha256, 64)
                || !saved
                    .get(&stamp.relative)
                    .is_some_and(|(size, _)| *size == stamp.size)
            {
                return Err("A backup file is damaged or missing.".into());
            }
            let saved = transfer(&path_child(&source, &stamp.relative, false)?, None)?;
            if saved.sha256 != stamp.sha256 {
                return Err("A backup file is damaged.".into());
            }
            let local = if current.contains_key(&stamp.relative) {
                Some(transfer(
                    &path_child(folder, &stamp.relative, false)?,
                    None,
                )?)
            } else {
                None
            };
            let status = match &local {
                None => "Missing",
                Some(file) if file.sha256 == stamp.sha256 => "Same",
                Some(file) if stamp_ms(file.modified) > stamp.mtime + 1_000.0 => {
                    "Newer on computer"
                }
                Some(_) => "Different",
            };
            rows.push(Diff {
                relative: stamp.relative.clone(),
                current: local,
                status,
            });
        }
        Ok(rows)
    }

    pub fn preview(&mut self, id: &str, key: &str) -> Result<Value, String> {
        self.preview = None;
        identifier(id)?;
        let index = self.index()?;
        let folder = self.validate_folder(self.folder(&index, id)?)?;
        let backup = index
            .backups
            .get(id)
            .into_iter()
            .flatten()
            .find(|b| b.key == key)
            .ok_or("Backup not found.")?;
        let rows = self.compare(id, &folder, backup)?;
        let token = nonce("preview");
        let public: Vec<_> = rows
            .iter()
            .zip(&backup.files)
            .map(
                |(row, file)| json!({"relative":row.relative,"size":file.size,"status":row.status}),
            )
            .collect();
        self.preview = Some(Preview {
            id: id.into(),
            key: key.into(),
            folder,
            token: token.clone(),
            rows,
        });
        Ok(json!({"token":token,"at":backup.at,"rows":public}))
    }

    pub fn restore(
        &mut self,
        id: &str,
        token: &str,
        overwrite_newer: bool,
    ) -> Result<Value, String> {
        let staged = self
            .preview
            .take()
            .filter(|preview| preview.id == id && preview.token == token)
            .ok_or("Preview this backup again before restoring.")?;
        let mut index = self.index()?;
        let folder = self.validate_folder(self.folder(&index, id)?)?;
        if folder != staged.folder {
            return Err("The save folder changed. Preview the backup again.".into());
        }
        let backup = index
            .backups
            .get(id)
            .into_iter()
            .flatten()
            .find(|b| b.key == staged.key)
            .cloned()
            .ok_or("Backup not found.")?;
        if self.compare(id, &folder, &backup)? != staged.rows {
            return Err("Save files changed since preview. Review them again.".into());
        }
        let plan: Vec<_> = staged
            .rows
            .iter()
            .zip(&backup.files)
            .filter(|(row, _)| {
                row.status != "Same" && (overwrite_newer || row.status != "Newer on computer")
            })
            .collect();
        let skipped = staged.rows.len() - plan.len();
        if plan.is_empty() {
            return Ok(
                json!({"restored":0,"skipped":skipped,"message":"No save files needed to be replaced."}),
            );
        }
        let recovery = self.capture(&mut index, id, true, false)?;
        let recovery_path = self.snapshot_path(id, &recovery.key)?;
        let source = self.snapshot_path(id, &backup.key)?;
        let mut installed = Vec::new();
        let result = (|| {
            for (row, file) in plan {
                let dest = path_child(&folder, &row.relative, true)?;
                if local_file(&dest)? != row.current {
                    return Err("A destination changed after preview.".to_owned());
                }
                atomic_copy(&path_child(&source, &row.relative, false)?, &dest, file)?;
                installed.push((row, file));
            }
            Ok(())
        })();
        if let Err(error) = result {
            let mut repaired = true;
            for (row, file) in installed.into_iter().rev() {
                let rollback = (|| {
                    let dest = path_child(&folder, &row.relative, false)?;
                    if !local_file(&dest)?.is_some_and(|saved| {
                        saved.sha256 == file.sha256 && saved.bytes == file.size
                    }) {
                        return Err("A restored file changed before rollback.".into());
                    }
                    if row.current.is_none() {
                        fs::remove_file(&dest).map_err(|e| e.to_string())
                    } else {
                        let original = recovery
                            .files
                            .iter()
                            .find(|stamp| stamp.relative == row.relative)
                            .ok_or("Recovery file is missing.")?;
                        atomic_copy(
                            &path_child(&recovery_path, &row.relative, false)?,
                            &dest,
                            original,
                        )
                    }
                })();
                repaired &= rollback.is_ok();
            }
            let note = if repaired {
                "Replaced files were rolled back."
            } else {
                "Open the saved recovery backup to review affected files."
            };
            return Err(format!("Could not restore saves. {note} {error}"));
        }
        let restored = installed.len();
        Ok(json!({"restored":restored,"skipped":skipped,
            "message":format!("Restored {restored} files and kept {skipped}. A recovery copy was saved.")}))
    }

    /// Call after a verified game exit, once saves have settled and the game is still closed.
    pub fn automatic(&mut self, id: &str) -> Result<Value, String> {
        identifier(id)?;
        let mut index = self.index()?;
        let schedule = index.schedules.get(id).cloned().unwrap_or_default();
        if !schedule.after_exit {
            return Ok(json!({"skipped":true}));
        }
        let folder = self.validate_folder(self.folder(&index, id)?)?;
        if let Some(previous) = index.backups.get(id).and_then(|items| items.first()) {
            let rows = self.compare(id, &folder, previous)?;
            if rows.iter().all(|row| row.status == "Same") && scan(&folder)?.len() == rows.len() {
                return Ok(json!({"unchanged":true}));
            }
        }
        self.capture(&mut index, id, false, true)?;
        let items = index.backups.get_mut(id).unwrap();
        let expired: HashSet<_> = items
            .iter()
            .filter(|item| item.automatic && !item.recovery)
            .skip(schedule.keep)
            .map(|item| item.key.clone())
            .collect();
        if !expired.is_empty() {
            items.retain(|item| !expired.contains(&item.key));
            self.save_index(&index)?;
            for key in expired {
                if let Ok(path) = self.snapshot_path(id, &key) {
                    // Remove only a checked, owned snapshot after removing its index entry.
                    if scan(&path).is_ok() {
                        let _ = fs::remove_dir_all(path);
                    }
                }
            }
        }
        Ok(json!({"unchanged":false}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Profile;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("orbit-save-test-{}", nonce("fixture")));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn preview_restore_keeps_newer_and_extra_files_and_retains_recovery() {
        let fixture = Fixture::new();
        let profile = Profile::open(&fixture.0.join("profile")).unwrap();
        let folder = fixture.0.join("saves");
        fs::create_dir(&folder).unwrap();
        let a = folder.join("one.sav");
        let b = folder.join("two.sav");
        fs::write(&a, b"old one").unwrap();
        fs::write(&b, b"old two").unwrap();
        for file in [&a, &b] {
            File::options()
                .write(true)
                .open(file)
                .unwrap()
                .set_times(
                    FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(1_600_000_000)),
                )
                .unwrap();
        }
        let mut saves = GameSaves::new(&profile.root);
        saves.set_folder("one", &folder).unwrap();
        let created = saves.create("one").unwrap();
        let key = created["backups"][0]["key"].as_str().unwrap();
        assert_eq!(created["backups"][0]["count"], 2);
        fs::write(&a, b"new one").unwrap();
        fs::remove_file(&b).unwrap();
        fs::write(folder.join("extra.sav"), b"kept").unwrap();

        let preview = saves.preview("one", key).unwrap();
        assert_eq!(preview["rows"][0]["status"], "Newer on computer");
        assert_eq!(preview["rows"][1]["status"], "Missing");
        let result = saves
            .restore("one", preview["token"].as_str().unwrap(), false)
            .unwrap();
        assert_eq!(result["restored"], 1);
        assert_eq!(result["skipped"], 1);
        assert_eq!(fs::read(&a).unwrap(), b"new one");
        assert_eq!(fs::read(&b).unwrap(), b"old two");
        assert_eq!(fs::read(folder.join("extra.sav")).unwrap(), b"kept");
        assert_eq!(saves.list("one").unwrap()["backups"][0]["recovery"], true);
    }

    #[test]
    fn stale_preview_and_damaged_snapshot_keep_destination_unchanged() {
        let fixture = Fixture::new();
        let profile = Profile::open(&fixture.0.join("profile")).unwrap();
        let folder = fixture.0.join("saves");
        fs::create_dir(&folder).unwrap();
        let file = folder.join("save.sav");
        fs::write(&file, b"snapshot").unwrap();
        let mut saves = GameSaves::new(&profile.root);
        saves.set_folder("game", &folder).unwrap();
        let captured = saves.create("game").unwrap();
        let key = captured["backups"][0]["key"].as_str().unwrap();
        let preview = saves.preview("game", key).unwrap();
        fs::write(&file, b"changed").unwrap();
        assert!(
            saves
                .restore("game", preview["token"].as_str().unwrap(), true)
                .is_err()
        );
        assert_eq!(fs::read(&file).unwrap(), b"changed");

        fs::write(
            saves.snapshot_path("game", key).unwrap().join("save.sav"),
            b"corrupt!",
        )
        .unwrap();
        assert!(saves.preview("game", key).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"changed");
        assert!(saves.set_folder("game", &profile.root).is_err());
        assert!(
            saves
                .set_schedule("game", &json!({"afterExit":true,"keep":3}), false)
                .is_err()
        );
    }

    #[test]
    fn a_later_destination_conflict_rolls_back_files_already_replaced() {
        let fixture = Fixture::new();
        let profile = Profile::open(&fixture.0.join("profile")).unwrap();
        let folder = fixture.0.join("saves");
        fs::create_dir(&folder).unwrap();
        let first = folder.join("a.sav");
        let second = folder.join("b.sav");
        fs::write(&first, b"saved a").unwrap();
        fs::write(&second, b"saved b").unwrap();
        let mut saves = GameSaves::new(&profile.root);
        saves.set_folder("game", &folder).unwrap();
        let snapshot = saves.create("game").unwrap();
        let key = snapshot["backups"][0]["key"].as_str().unwrap();
        fs::write(&first, b"current a").unwrap();
        fs::remove_file(&second).unwrap();
        fs::create_dir(&second).unwrap();
        let preview = saves.preview("game", key).unwrap();
        let error = saves
            .restore("game", preview["token"].as_str().unwrap(), true)
            .unwrap_err();
        assert!(error.contains("rolled back"));
        assert_eq!(fs::read(&first).unwrap(), b"current a");
        assert!(second.is_dir());
        assert_eq!(saves.list("game").unwrap()["backups"][0]["recovery"], true);
    }

    #[test]
    fn regular_orbit_index_and_snapshot_open_without_rewriting_the_copy() {
        let fixture = Fixture::new();
        let profile = Profile::open(&fixture.0.join("profile")).unwrap();
        let saves_folder = fixture.0.join("game-saves");
        fs::create_dir(&saves_folder).unwrap();
        let mut saves = GameSaves::new(&profile.root);
        let saved = b"regular Orbit save";
        let key = "abcdef0123456789abcdef01";
        let bucket = format!("{:x}", Sha256::digest(b"regular-game"));
        let folder = profile
            .root
            .join("save-backups")
            .join(&bucket[..20])
            .join(key);
        fs::create_dir_all(folder.join("nested")).unwrap();
        fs::write(folder.join("nested").join("slot.sav"), saved).unwrap();
        let relative = Path::new("nested").join("slot.sav");
        let index = json!({
            "folders":{"regular-game":saves_folder},
            "backups":{"regular-game":[{
                "key":key,"at":1_700_000_000_000u64,"bytes":saved.len(),"recovery":false,"automatic":true,
                "files":[{"relative":relative,"size":saved.len(),"mtime":1_699_999_000_123.456,
                    "sha256":format!("{:x}",Sha256::digest(saved))}]
            }]},
            "schedules":{"regular-game":{"afterExit":true,"keep":3}}
        });
        let index_path = profile.root.join("save-backups").join("index.json");
        let original = serde_json::to_vec_pretty(&index).unwrap();
        fs::write(&index_path, &original).unwrap();
        let list = saves.list("regular-game").unwrap();
        assert_eq!(list["folder"], json!(saves_folder));
        assert_eq!(list["backups"][0]["automatic"], true);
        assert_eq!(list["schedule"], json!({"afterExit":true,"keep":3}));
        let preview = saves.preview("regular-game", key).unwrap();
        assert_eq!(preview["rows"][0]["status"], "Missing");
        assert_eq!(fs::read(index_path).unwrap(), original);
        assert_eq!(fs::read(folder.join(relative)).unwrap(), saved);
    }
}

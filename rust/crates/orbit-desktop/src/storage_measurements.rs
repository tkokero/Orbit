use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct StorageMeasurements {
    active: Mutex<Option<Arc<AtomicBool>>>,
    saved: Mutex<VecDeque<(String, Value)>>,
}

impl StorageMeasurements {
    pub fn cancel(&self) {
        if let Ok(active) = self.active.lock()
            && let Some(cancelled) = active.as_ref()
        {
            cancelled.store(true, Ordering::Relaxed);
        }
    }

    pub fn apply(&self, snapshot: &mut Value) {
        if let (Ok(saved), Some(rows)) =
            (self.saved.lock(), snapshot["installations"].as_array_mut())
        {
            for row in rows {
                let Some((_, measured)) = saved.iter().find(|(id, _)| row["id"] == id.as_str())
                else {
                    continue;
                };
                row["bytes"] = measured["bytes"].clone();
                row["sizeSource"] = json!(if measured["partial"] == true {
                    "partial"
                } else {
                    "measured"
                });
                row["measurement"] = measured.clone();
            }
        }
    }

    pub fn measure(&self, id: &str, path: &Path) -> Result<Value, String> {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut active = self
                .active
                .lock()
                .map_err(|_| "Storage scan unavailable.")?;
            if active.is_some() {
                return Err("A folder scan is already running.".into());
            }
            *active = Some(Arc::clone(&cancel));
        }
        let result = measure(path, &cancel);
        if let Ok(data) = &result
            && data["reason"] != "Cancelled"
            && let Ok(mut saved) = self.saved.lock()
        {
            saved.retain(|(existing, _)| existing != id);
            if saved.len() >= 256 {
                saved.pop_front();
            }
            saved.push_back((id.to_owned(), data.clone()));
        }
        if let Ok(mut active) = self.active.lock() {
            *active = None;
        }
        result
    }
}

fn linked(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & 0x400 != 0 || meta.is_symlink()
}

fn broad_directory(path: &Path) -> bool {
    path.parent().is_none()
        || ["ProgramFiles", "ProgramFiles(x86)", "WINDIR", "USERPROFILE"]
            .into_iter()
            .filter_map(std::env::var_os)
            .any(|root| {
                path.to_string_lossy()
                    .trim_end_matches(['/', '\\'])
                    .eq_ignore_ascii_case(
                        PathBuf::from(root)
                            .to_string_lossy()
                            .trim_end_matches(['/', '\\']),
                    )
            })
}

fn measure(root: &Path, cancel: &AtomicBool) -> Result<Value, String> {
    if broad_directory(root) {
        return Err("Choose a game-specific folder before measuring.".into());
    }
    let root_metadata =
        fs::symlink_metadata(root).map_err(|_| "The game folder is unavailable.")?;
    if linked(&root_metadata) || !root_metadata.is_dir() {
        return Err("The game folder is unavailable or is a link.".into());
    }
    let mut folders = vec![root.to_owned()];
    let (mut bytes, mut files, mut directories) = (0u64, 0u64, 1usize);
    let mut reason = "";
    let start = Instant::now();
    'scan: while let Some(folder) = folders.pop() {
        if cancel.load(Ordering::Relaxed) {
            reason = "Cancelled";
            break;
        }
        let Ok(entries) = fs::read_dir(folder) else {
            reason = "Some folders could not be read";
            continue;
        };
        for entry in entries {
            if cancel.load(Ordering::Relaxed) {
                reason = "Cancelled";
                break 'scan;
            }
            if files >= 100_000 || start.elapsed() >= Duration::from_secs(15) {
                reason = "Scan limit reached";
                break 'scan;
            }
            let Ok(meta) = entry
                .and_then(|entry| fs::symlink_metadata(entry.path()).map(|meta| (entry, meta)))
            else {
                reason = "Some files could not be read";
                continue;
            };
            let (entry, metadata) = meta;
            if linked(&metadata) {
                continue;
            }
            if metadata.is_dir() {
                if directories >= 10_000 {
                    reason = "Scan limit reached";
                    break 'scan;
                }
                directories += 1;
                folders.push(entry.path());
            } else if metadata.is_file() {
                bytes = bytes.saturating_add(metadata.len());
                files += 1;
            }
        }
    }
    Ok(
        json!({"bytes":bytes,"files":files,"partial":!reason.is_empty(),"reason":reason,
        "checkedAt":orbit_core::history::now_millis()}),
    )
}

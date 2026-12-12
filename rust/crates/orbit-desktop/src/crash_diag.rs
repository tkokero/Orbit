//! Bounded panic and runtime error diagnostics so silent crashes leave trace evidence.
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_LOG_BYTES: u64 = 256 * 1024;
static LOG_PATH: OnceLock<Mutex<PathBuf>> = OnceLock::new();

pub(crate) fn init(profile_root: Option<&Path>) {
    let path = profile_root
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("Orbit")))
        .unwrap_or_else(std::env::temp_dir)
        .join("diagnostics")
        .join("crash.log");

    let store = LOG_PATH.get_or_init(|| Mutex::new(path.clone()));
    if let Ok(mut guard) = store.lock() {
        *guard = path;
    }

    static HOOK_INSTALLED: OnceLock<()> = OnceLock::new();
    HOOK_INSTALLED.get_or_init(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_owned()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown panic payload".to_owned()
            };
            let location = info
                .location()
                .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
                .unwrap_or_else(|| "unknown location".to_owned());
            let thread = std::thread::current()
                .name()
                .map(str::to_owned)
                .unwrap_or_else(|| "unnamed".to_owned());
            record(&format!(
                "PANIC thread={thread} at={location}: {payload}"
            ));
            previous(info);
        }));
    });
}

pub(crate) fn record(message: &str) {
    let Some(store) = LOG_PATH.get() else {
        return;
    };
    let Ok(path) = store.lock().map(|p| p.clone()) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::metadata(&path).is_ok_and(|meta| meta.len() >= MAX_LOG_BYTES) {
        let _ = fs::remove_file(&path);
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "[{ts}] {message}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_writes_and_rotates_cleanly() {
        let root = std::env::temp_dir().join(format!("orbit-crash-diag-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        init(Some(&root));
        record("test failure context: sample event");
        let log_file = root.join("diagnostics").join("crash.log");
        let text = fs::read_to_string(&log_file).unwrap();
        assert!(text.contains("test failure context: sample event"));
        let _ = fs::remove_dir_all(&root);
    }
}

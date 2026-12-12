use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::Mutex,
};
use tauri::http::{Request, Response};
#[derive(Default)]
pub struct ClipMedia(Mutex<HashMap<String, PathBuf>>);
impl ClipMedia {
    pub fn register(&self, path: PathBuf) -> Result<String, String> {
        use sha2::{Digest, Sha256};
        let key = format!("{:x}", Sha256::digest(path.to_string_lossy().as_bytes()));
        let mut files = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if files.len() >= 256 && !files.contains_key(&key) {
            if let Some(evict) = files.keys().find(|existing| *existing != &key).cloned() {
                files.remove(&evict);
            }
        }
        files.insert(key.clone(), path);
        Ok(format!("http://orbit-clips.localhost/{key}"))
    }
    pub fn respond(&self, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
        let empty = |status| {
            Response::builder()
                .status(status)
                .body(Vec::new())
                .unwrap_or_else(|_| Response::new(Vec::new()))
        };
        if request.method() != "GET" && request.method() != "HEAD" {
            return empty(405);
        }
        let path = self.0.lock().ok().and_then(|files| {
            files
                .get(request.uri().path().trim_start_matches('/'))
                .cloned()
        });
        let Some(path) = path else { return empty(404) };
        let Some(folder) = path.parent() else {
            return empty(404);
        };
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return empty(404);
        };
        if orbit_core::clips::file(folder, name).is_err() {
            return empty(404);
        }
        let Ok(mut file) = File::open(&path) else {
            return empty(404);
        };
        let Ok(meta) = file.metadata() else {
            return empty(404);
        };
        let length = meta.len();
        if length == 0 {
            return empty(404);
        }
        let range = request.headers().get("range").and_then(|v| v.to_str().ok());
        let parsed = range
            .and_then(|range| range.strip_prefix("bytes="))
            .and_then(|value| value.split_once('-'))
            .and_then(|(a, b)| {
                let start = a.parse::<u64>().ok()?;
                let end = if b.is_empty() {
                    length - 1
                } else {
                    b.parse::<u64>().ok()?.min(length - 1)
                };
                (start <= end && start < length).then_some((start, end))
            });
        if range.is_some() && parsed.is_none() {
            return Response::builder()
                .status(416)
                .header("Content-Range", format!("bytes */{length}"))
                .body(Vec::new())
                .unwrap();
        }
        let (start, end) = parsed.unwrap_or((0, length - 1));
        let end = end.min(start.saturating_add(2 * 1024 * 1024 - 1));
        let count = end - start + 1;
        let mut bytes = Vec::new();
        if request.method() == "GET" {
            bytes.resize(count as usize, 0);
            if file
                .seek(SeekFrom::Start(start))
                .and_then(|_| file.read_exact(&mut bytes))
                .is_err()
            {
                return empty(404);
            }
        }
        Response::builder()
            .status(206)
            .header("Content-Type", "video/mp4")
            .header("Accept-Ranges", "bytes")
            .header("Content-Range", format!("bytes {start}-{end}/{length}"))
            .header("Content-Length", count)
            .header("Cache-Control", "no-store")
            .body(bytes)
            .unwrap()
    }
}

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};
use tauri::http::{Method, Request, Response, StatusCode, header};

const MAX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_INDEX_BYTES: u64 = 4096;
const MAX_RANGE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
struct Video {
    file: String,
    name: String,
}

pub struct StartupMedia {
    root: PathBuf,
    staged: Option<Video>,
}

fn format(file: &str) -> Option<&'static str> {
    let (id, ext) = file.split_once('.')?;
    if id.len() != 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    match ext {
        "mp4" => Some("video/mp4"),
        "webm" => Some("video/webm"),
        _ => None,
    }
}

fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reject junctions and other reparse points as well as symbolic links.
        if metadata.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    metadata.is_symlink()
}

fn open_regular(path: &Path) -> io::Result<File> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || linked(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Expected a regular file",
        ));
    }
    File::open(path)
}

fn token() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        unsafe extern "system" {
            fn BCryptGenRandom(
                algorithm: *mut std::ffi::c_void,
                buffer: *mut u8,
                length: u32,
                flags: u32,
            ) -> i32;
        }
        // BCRYPT_USE_SYSTEM_PREFERRED_RNG
        if unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), 16, 2) } != 0 {
            return Err(io::Error::other("Could not generate a startup video token"));
        }
    }
    #[cfg(not(windows))]
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn url(file: &str) -> String {
    if cfg!(windows) {
        format!("http://orbit-intro.localhost/{file}")
    } else {
        format!("orbit-intro://localhost/{file}")
    }
}

fn range_offsets(range: &str, length: u64) -> Option<(u64, u64)> {
    let (first, last) = range.strip_prefix("bytes=")?.split_once('-')?;
    let (start, end) = if first.is_empty() {
        let suffix: u64 = last.parse().ok()?;
        (length.saturating_sub(suffix), length - 1)
    } else {
        let start: u64 = first.parse().ok()?;
        let end = if last.is_empty() {
            length - 1
        } else {
            last.parse::<u64>().ok()?.min(length - 1)
        };
        (start, end)
    };
    (start <= end && start < length)
        .then(|| (start, end.min(start.saturating_add(MAX_RANGE_BYTES - 1))))
}

impl StartupMedia {
    pub fn new(profile_root: &Path) -> Self {
        Self {
            root: profile_root.join("startup-videos"),
            staged: None,
        }
    }

    fn check_root(&self) -> io::Result<()> {
        let metadata = fs::symlink_metadata(&self.root)?;
        if !metadata.is_dir() || linked(&metadata) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Startup video folder is linked or invalid",
            ));
        }
        Ok(())
    }

    fn open_video(&self, file: &str) -> Option<(File, u64)> {
        format(file)?;
        let stream = open_regular(&self.root.join(file)).ok()?;
        let length = stream.metadata().ok()?.len();
        (length > 0 && length <= MAX_BYTES).then_some((stream, length))
    }

    fn current(&self) -> Option<Video> {
        self.check_root().ok()?;
        let mut bytes = Vec::new();
        open_regular(&self.root.join("index.json"))
            .ok()?
            .take(MAX_INDEX_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > MAX_INDEX_BYTES {
            return None;
        }
        let video: Video = serde_json::from_slice(&bytes).ok()?;
        if video.name.encode_utf16().count() > 120 {
            return None;
        }
        self.open_video(&video.file)?;
        Some(video)
    }

    pub fn get(&self) -> Result<Value, String> {
        Ok(self.current().map_or(
            Value::Null,
            |video| json!({"file": video.file, "name": video.name, "url": url(&video.file)}),
        ))
    }

    pub fn stage(&mut self, path: &Path) -> Result<Value, String> {
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !matches!(extension.as_str(), "mp4" | "webm") {
            return Err("Choose an MP4 or WebM video.".into());
        }
        let mut source = File::open(path).map_err(|error| error.to_string())?;
        let metadata = source.metadata().map_err(|error| error.to_string())?;
        if !metadata.is_file() || !(12..=MAX_BYTES).contains(&metadata.len()) {
            return Err("Choose a video under 64 MB.".into());
        }
        let mut header = [0; 12];
        source
            .read_exact(&mut header)
            .map_err(|error| error.to_string())?;
        let supported = if extension == "mp4" {
            &header[4..8] == b"ftyp"
        } else {
            header.starts_with(&[0x1a, 0x45, 0xdf, 0xa3])
        };
        if !supported {
            return Err("This file is not a supported video container.".into());
        }

        let id = token().map_err(|error| error.to_string())?;
        let file = format!("{id}.{extension}");
        let mut units = 0;
        let name: String = path
            .file_name()
            .ok_or("Invalid video name.")?
            .to_string_lossy()
            .chars()
            .filter(|ch| *ch >= ' ')
            .take_while(|ch| {
                units += ch.len_utf16();
                units <= 120
            })
            .collect();
        match fs::create_dir(&self.root) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string()),
        }
        self.check_root().map_err(|error| error.to_string())?;
        let target = self.root.join(&file);
        let mut output = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&target)
            .map_err(|error| error.to_string())?;
        let copied = (|| -> io::Result<()> {
            output.write_all(&header)?;
            let remaining = io::copy(
                &mut source.take(MAX_BYTES + 1 - header.len() as u64),
                &mut output,
            )?;
            if remaining + header.len() as u64 > MAX_BYTES {
                return Err(io::Error::other("Choose a video under 64 MB."));
            }
            output.sync_all()
        })();
        drop(output);
        if let Err(error) = copied {
            let _ = fs::remove_file(target);
            return Err(error.to_string());
        }
        if let Some(old) = self.staged.replace(Video {
            file: file.clone(),
            name: name.clone(),
        }) {
            let _ = fs::remove_file(self.root.join(old.file));
        }
        Ok(json!({"token": id, "name": name, "url": url(&file)}))
    }

    pub fn commit(&mut self, input: &Value) -> Result<Value, String> {
        self.check_root().map_err(|error| error.to_string())?;
        let staged = self
            .staged
            .as_ref()
            .filter(|video| video.file.split_once('.').map(|(id, _)| id) == input["token"].as_str())
            .ok_or("Choose the video again.")?;
        self.open_video(&staged.file)
            .ok_or("Choose the video again.")?;
        let name = input["name"]
            .as_str()
            .filter(|name| name.encode_utf16().count() <= 120)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .ok_or("Invalid video name.")?;
        let video = Video {
            file: staged.file.clone(),
            name: name.to_owned(),
        };
        let old = self.current();
        let temporary = self.root.join(format!(".{}.index", video.file));
        let bytes = serde_json::to_vec(&video).map_err(|error| error.to_string())?;
        let mut output = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)
            .map_err(|error| error.to_string())?;
        let written = output.write_all(&bytes).and_then(|_| output.sync_all());
        drop(output);
        if let Err(error) =
            written.and_then(|_| fs::rename(&temporary, self.root.join("index.json")))
        {
            let _ = fs::remove_file(temporary);
            return Err(error.to_string());
        }
        self.staged = None;
        if let Some(old) = old.filter(|old| old.file != video.file) {
            let _ = fs::remove_file(self.root.join(old.file));
        }
        Ok(json!({"file": video.file, "name": video.name, "url": url(&video.file)}))
    }

    pub fn discard(&mut self, token: &Value) -> Result<Value, String> {
        if self
            .staged
            .as_ref()
            .is_some_and(|video| video.file.split_once('.').map(|(id, _)| id) == token.as_str())
        {
            self.check_root().map_err(|error| error.to_string())?;
            let staged = self.staged.as_ref().unwrap();
            remove_file(&self.root.join(&staged.file)).map_err(|error| error.to_string())?;
            self.staged = None;
        }
        Ok(Value::Bool(true))
    }

    pub fn remove(&mut self) -> Result<Value, String> {
        match self.check_root() {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Value::Bool(true)),
            Err(error) => return Err(error.to_string()),
        }
        let old = self.current();
        remove_file(&self.root.join("index.json")).map_err(|error| error.to_string())?;
        if let Some(old) = old {
            let _ = fs::remove_file(self.root.join(old.file));
        }
        Ok(Value::Bool(true))
    }

    pub fn respond(&self, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
        let empty = |status| Response::builder().status(status).body(Vec::new()).unwrap();
        if request.method() != Method::GET && request.method() != Method::HEAD {
            return empty(StatusCode::METHOD_NOT_ALLOWED);
        }
        let file = request.uri().path().trim_start_matches('/');
        let Some(mime) = format(file) else {
            return empty(StatusCode::NOT_FOUND);
        };
        let authorized = self.staged.as_ref().is_some_and(|video| video.file == file)
            || self.current().is_some_and(|video| video.file == file);
        if !authorized || self.check_root().is_err() {
            return empty(StatusCode::NOT_FOUND);
        }
        let Some((mut stream, length)) = self.open_video(file) else {
            return empty(StatusCode::NOT_FOUND);
        };
        let mut response = Response::builder()
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CACHE_CONTROL, "no-store")
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
        let (start, end) = if let Some(range) = request.headers().get(header::RANGE) {
            let Some((start, end)) = range
                .to_str()
                .ok()
                .and_then(|range| range_offsets(range, length))
            else {
                return response
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{length}"))
                    .body(Vec::new())
                    .unwrap();
            };
            response = response.status(StatusCode::PARTIAL_CONTENT).header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{length}"),
            );
            (start, end)
        } else {
            (0, length - 1)
        };
        let count = end - start + 1;
        let mut bytes = Vec::new();
        if request.method() == Method::GET {
            bytes.resize(count as usize, 0);
            if stream
                .seek(SeekFrom::Start(start))
                .and_then(|_| stream.read_exact(&mut bytes))
                .is_err()
            {
                return empty(StatusCode::NOT_FOUND);
            }
        }
        response
            .header(header::CONTENT_LENGTH, count)
            .body(bytes)
            .unwrap()
    }
}

impl Drop for StartupMedia {
    fn drop(&mut self) {
        if self.check_root().is_ok() {
            if let Some(video) = &self.staged {
                let _ = fs::remove_file(self.root.join(&video.file));
            }
        }
    }
}

fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_index_staging_ranges_and_removal() {
        let dir = std::env::temp_dir().join(format!("orbit-startup-{}", token().unwrap()));
        fs::create_dir_all(dir.join("startup-videos")).unwrap();
        let old_file = "0123456789abcdef0123456789abcdef.webm";
        fs::write(
            dir.join("startup-videos/index.json"),
            json!({"file": old_file, "name": "Existing video.webm"}).to_string(),
        )
        .unwrap();
        fs::write(
            dir.join("startup-videos").join(old_file),
            [0x1a, 0x45, 0xdf, 0xa3, 0, 0, 0, 0, 0, 0, 0, 0],
        )
        .unwrap();
        let source = dir.join("New video.MP4");
        let content = b"\0\0\0\x0cftypmp42test";
        fs::write(&source, content).unwrap();
        let mut media = StartupMedia::new(&dir);
        assert_eq!(media.get().unwrap()["file"], old_file);
        assert!(
            media
                .commit(&json!({"token": "fake", "name": "Unknown"}))
                .is_err()
        );

        let staged = media.stage(&source).unwrap();
        assert_eq!(media.get().unwrap()["file"], old_file);
        let response = media.respond(
            Request::builder()
                .uri(staged["url"].as_str().unwrap())
                .header(header::RANGE, "bytes=4-7")
                .body(Vec::new())
                .unwrap(),
        );
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "video/mp4");
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 4-7/16");
        assert_eq!(response.body(), b"ftyp");

        media.discard(&staged["token"]).unwrap();
        assert_eq!(
            media
                .respond(
                    Request::get(staged["url"].as_str().unwrap())
                        .body(Vec::new())
                        .unwrap()
                )
                .status(),
            StatusCode::NOT_FOUND
        );

        let staged = media.stage(&source).unwrap();
        let saved = media.commit(&staged).unwrap();
        assert_eq!(saved["name"], "New video.MP4");
        assert!(!dir.join("startup-videos").join(old_file).exists());
        drop(media);
        let mut reopened = StartupMedia::new(&dir);
        assert_eq!(reopened.get().unwrap(), saved);
        assert_eq!(
            reopened
                .respond(
                    Request::get(saved["url"].as_str().unwrap())
                        .header(header::RANGE, "bytes=100-")
                        .body(Vec::new())
                        .unwrap()
                )
                .status(),
            StatusCode::RANGE_NOT_SATISFIABLE
        );

        let untracked = dir.join("startup-videos/11111111111111111111111111111111.mp4");
        fs::write(&untracked, content).unwrap();
        assert_eq!(
            reopened
                .respond(
                    Request::get(url(untracked.file_name().unwrap().to_str().unwrap()))
                        .body(Vec::new())
                        .unwrap()
                )
                .status(),
            StatusCode::NOT_FOUND
        );
        reopened.remove().unwrap();
        assert!(reopened.get().unwrap().is_null());
        assert!(untracked.is_file());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn file_and_range_limits_are_enforced() {
        assert!(format("../0123456789abcdef0123456789abcdef.mp4").is_none());
        assert!(format("0123456789abcdef0123456789abcdef.mp4.exe").is_none());
        assert_eq!(range_offsets("bytes=-12", 16), Some((4, 15)));
        assert_eq!(
            range_offsets("bytes=0-", MAX_BYTES),
            Some((0, MAX_RANGE_BYTES - 1))
        );
        assert_eq!(range_offsets("bytes=3-1", 16), None);
        assert_eq!(range_offsets("bytes=0-6,7-8", 16), None);
    }
}

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::WebviewWindow;

const READ_LIMIT: u64 = 4 * 1024 * 1024;
const WRITE_LIMIT: usize = 1024 * 1024;
const EXPORT_LIMIT: u64 = 100 * 1024 * 1024 * 1024;
const DRAFT_LIMIT: u64 = 128 * 1024;
static SERIAL: AtomicU64 = AtomicU64::new(0);

fn token() -> String {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "{:x}-{time:x}-{:x}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    )
}

fn regular(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !metadata.file_type().is_symlink()
}

fn identity(meta: &Metadata) -> Result<(u64, f64), String> {
    let modified = meta
        .modified()
        .map_err(|_| "Could not read the recording timestamp.")?;
    let duration = modified
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "Invalid recording timestamp.")?;
    let ms = duration.as_secs() as f64 * 1000.0 + f64::from(duration.subsec_nanos()) / 1_000_000.0;
    Ok((meta.len(), ms))
}

fn matches_source(source: &str, (length, modified): (u64, f64)) -> bool {
    source.split_once(':').is_some_and(|(size, ms)| {
        size.parse::<u64>() == Ok(length)
            && ms
                .parse::<f64>()
                .is_ok_and(|time| (time - modified).abs() <= 0.001)
    })
}

struct Reader {
    input: File,
    stat: (u64, f64),
}

impl Reader {
    fn new(path: &Path) -> Result<Self, String> {
        let input = File::open(path).map_err(|_| "Could not open the recording.")?;
        let metadata = input
            .metadata()
            .map_err(|_| "Could not read the recording.")?;
        if !metadata.is_file() || !regular(&metadata) {
            return Err("Choose a completed recording.".into());
        }
        Ok(Self {
            input,
            stat: identity(&metadata)?,
        })
    }

    fn source(&self) -> String {
        format!("{}:{}", self.stat.0, self.stat.1)
    }

    fn read(&mut self, start: u64, end: u64) -> Result<Vec<u8>, String> {
        if end <= start || end > self.stat.0 || end - start > READ_LIMIT {
            return Err("Invalid export read.".into());
        }
        let mut bytes = vec![0; (end - start) as usize];
        let result = self
            .input
            .seek(SeekFrom::Start(start))
            .and_then(|_| self.input.read_exact(&mut bytes));
        if result.is_err()
            || identity(
                &self
                    .input
                    .metadata()
                    .map_err(|_| "Could not read the recording.")?,
            )? != self.stat
        {
            return Err("The recording changed during editing.".into());
        }
        Ok(bytes)
    }
}

struct StagingFile(PathBuf);

impl Drop for StagingFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

struct Export {
    reader: Reader,
    output: File,
    temporary: StagingFile,
    destination: PathBuf,
    length: u64,
    failed: bool,
}

#[cfg(windows)]
fn commit_new(staging: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let from = staging
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let to = destination
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    // No replacement flag: a file created after choosing the destination is kept.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn commit_new(staging: &Path, destination: &Path) -> io::Result<()> {
    fs::hard_link(staging, destination)
}

fn temporary_for(destination: &Path, suffix: &str) -> Result<(File, StagingFile), String> {
    let parent = destination
        .parent()
        .ok_or("Choose a file in an existing folder.")?;
    let path = parent.join(format!(".orbit-{}{suffix}", token()));
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|_| "Could not create the temporary file.")?;
    Ok((file, StagingFile(path)))
}

#[derive(Default)]
struct State {
    readers: HashMap<String, Reader>,
    export: Option<(String, Export)>,
}

#[derive(Default)]
pub struct ClipEditor(Mutex<State>);

impl ClipEditor {
    pub fn read(&self, id: &str, start: u64, end: u64) -> Result<Vec<u8>, String> {
        let mut state = self.0.lock().map_err(|_| "Clip editor unavailable.")?;
        if let Some(reader) = state.readers.get_mut(id) {
            return reader.read(start, end);
        }
        Self::export(&mut state, id)?.reader.read(start, end)
    }

    fn export<'a>(state: &'a mut State, id: &str) -> Result<&'a mut Export, String> {
        state
            .export
            .as_mut()
            .filter(|(token, _)| token == id)
            .map(|(_, job)| job)
            .ok_or_else(|| "This export is no longer active.".into())
    }

    fn begin(&self, source: &Path, destination: PathBuf) -> Result<Value, String> {
        let mut state = self.0.lock().map_err(|_| "Clip editor unavailable.")?;
        if state.export.is_some() {
            return Err("Finish or cancel the current export first.".into());
        }
        if !destination.is_absolute()
            || !destination
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
        {
            return Err("Choose a separate MP4 file.".into());
        }
        match fs::symlink_metadata(&destination) {
            Ok(_) => return Err("That file already exists. Choose a new filename.".into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(_) => return Err("Could not access the chosen file.".into()),
        }
        let reader = Reader::new(source)?;
        let size = reader.stat.0;
        let (output, temporary) = temporary_for(&destination, ".partial")?;
        let id = token();
        state.export = Some((
            id.clone(),
            Export {
                reader,
                output,
                temporary,
                destination,
                length: 0,
                failed: false,
            },
        ));
        Ok(json!({"id":id,"size":size}))
    }

    fn write(&self, id: &str, bytes: &[u8], position: u64) -> Result<Value, String> {
        let end = position
            .checked_add(bytes.len() as u64)
            .filter(|&end| end <= EXPORT_LIMIT)
            .ok_or("The export exceeds the 100 GB limit.")?;
        if bytes.is_empty() || bytes.len() > WRITE_LIMIT {
            return Err("Invalid export data.".into());
        }
        let mut state = self.0.lock().map_err(|_| "Clip editor unavailable.")?;
        let job = Self::export(&mut state, id)?;
        if job.failed || position > job.length {
            return Err("Invalid export write position.".into());
        }
        if job
            .output
            .seek(SeekFrom::Start(position))
            .and_then(|_| job.output.write_all(bytes))
            .is_err()
        {
            job.failed = true;
            return Err("Could not write the exported video.".into());
        }
        job.length = job.length.max(end);
        Ok(Value::Null)
    }

    fn finish(&self, id: &str, success: bool) -> Result<Value, String> {
        let mut state = self.0.lock().map_err(|_| "Clip editor unavailable.")?;
        Self::export(&mut state, id)?;
        let (
            _,
            Export {
                mut output,
                temporary,
                destination,
                failed,
                ..
            },
        ) = state.export.take().unwrap();
        let validate = (|| {
            if success {
                if failed {
                    return Err("The exported video could not be completed.");
                }
                let mut header = [0; 8];
                output
                    .rewind()
                    .and_then(|_| output.read_exact(&mut header))
                    .map_err(|_| "The export did not contain a completed video.")?;
                if &header[4..] != b"ftyp" {
                    return Err("The export did not contain a completed video.");
                }
                output
                    .sync_all()
                    .map_err(|_| "Could not flush the exported video.")?;
            }
            Ok(())
        })();
        drop(output);
        validate?;
        if success {
            commit_new(&temporary.0, &destination).map_err(
                |_| "Could not save the exported video. Choose a new filename and try again.",
            )?;
        }
        Ok(if success {
            json!({"saved":true})
        } else {
            json!({"cancelled":true})
        })
    }

    pub fn command(
        &self,
        method: &str,
        args: &[Value],
        folder: &Path,
        window: &WebviewWindow,
        smoke: bool,
    ) -> Result<Value, String> {
        let text = |i| {
            args.get(i)
                .and_then(Value::as_str)
                .ok_or("Missing clip editor input.")
        };
        match method {
            "clips:inspect" => {
                let mut state = self.0.lock().map_err(|_| "Clip editor unavailable.")?;
                if state.readers.len() >= 2 {
                    return Err("Close the other clip editor first.".into());
                }
                let reader = Reader::new(&orbit_core::clips::file(folder, text(0)?)?)?;
                let id = token();
                let info = json!({"id":id,"size":reader.stat.0,"source":reader.source()});
                state.readers.insert(id, reader);
                Ok(info)
            }
            "clips:inspect-close" => {
                self.0
                    .lock()
                    .map_err(|_| "Clip editor unavailable.")?
                    .readers
                    .remove(text(0)?);
                Ok(Value::Null)
            }
            "clips:draft-read" | "clips:draft-write" => {
                let _state = self.0.lock().map_err(|_| "Clip editor unavailable.")?;
                let clip = orbit_core::clips::file(folder, text(0)?)?;
                let source = text(1)?;
                let edit = if method == "clips:draft-write" {
                    Some(args.get(2).ok_or("Invalid clip draft.")?)
                } else {
                    None
                };
                draft(&clip, source, edit)
            }
            "clips:export-begin" => {
                let clip = orbit_core::clips::file(folder, text(0)?)?;
                if smoke {
                    return Ok(Value::Null);
                }
                let time = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                let destination = super::library_exports::file_dialog(
                    window,
                    "Export video",
                    &format!("Orbit cut {time}.mp4"),
                    "mp4",
                    true,
                )?;
                match destination {
                    Some(path) => self.begin(&clip, path),
                    None => Ok(Value::Null),
                }
            }
            "clips:export-write" => {
                let encoded = text(1)?;
                if encoded.len() > WRITE_LIMIT.div_ceil(3) * 4 {
                    return Err("Invalid export data.".into());
                }
                let bytes = STANDARD
                    .decode(encoded)
                    .map_err(|_| "Invalid export data.")?;
                self.write(
                    text(0)?,
                    &bytes,
                    args.get(2)
                        .and_then(Value::as_u64)
                        .ok_or("Invalid export write position.")?,
                )
            }
            "clips:export-finish" => {
                self.finish(text(0)?, args.get(1).and_then(Value::as_bool) == Some(true))
            }
            _ => Err("Unknown clip editor action.".into()),
        }
    }
}

fn normalize_draft(edit: &Value) -> Result<Value, String> {
    const EPSILON: f64 = 0.000001;
    let ratio = edit["ratio"]
        .as_str()
        .filter(|ratio| matches!(*ratio, "original" | "landscape" | "vertical" | "square"))
        .ok_or("Invalid clip draft.")?;
    let fit = edit["fit"]
        .as_str()
        .filter(|fit| matches!(*fit, "contain" | "cover"))
        .ok_or("Invalid clip draft.")?;
    let mute = edit["mute"].as_bool().ok_or("Invalid clip draft.")?;
    let duration = edit["duration"]
        .as_f64()
        .filter(|value| *value > 0.0 && value.is_finite());
    let ranges = edit["ranges"]
        .as_array()
        .filter(|ranges| (1..=64).contains(&ranges.len()));
    let (Some(duration), Some(ranges)) = (duration, ranges) else {
        return Err("Keep between 1 and 64 sections.".into());
    };
    let mut previous = 0.0;
    let mut normalized = Vec::with_capacity(ranges.len());
    for range in ranges {
        let (Some(start), Some(end)) = (range["start"].as_f64(), range["end"].as_f64()) else {
            return Err("Invalid clip draft section.".into());
        };
        if !start.is_finite()
            || !end.is_finite()
            || start < previous - EPSILON
            || start < 0.0
            || end > duration + EPSILON
            || end - start < EPSILON
        {
            return Err("Sections must stay within the recording and cannot overlap.".into());
        }
        normalized.push(json!({"start":start,"end":end}));
        previous = end;
    }
    let mut out = json!({
        "duration": duration,
        "ranges": normalized,
        "ratio": ratio,
        "fit": if ratio == "original" { "contain" } else { fit },
        "mute": mute,
    });
    if let Some(map) = out.as_object_mut() {
        if let Some(volume) = edit.get("volume").and_then(Value::as_f64) {
            if !volume.is_finite() || !(0.0..=2.0).contains(&volume) {
                return Err("Invalid clip volume.".into());
            }
            map.insert("volume".into(), json!(volume));
        }
        if let Some(fade_in) = edit.get("fadeIn").and_then(Value::as_f64) {
            if !fade_in.is_finite() || !(0.0..=5.0).contains(&fade_in) {
                return Err("Invalid clip fade-in.".into());
            }
            map.insert("fadeIn".into(), json!(fade_in));
        }
        if let Some(fade_out) = edit.get("fadeOut").and_then(Value::as_f64) {
            if !fade_out.is_finite() || !(0.0..=5.0).contains(&fade_out) {
                return Err("Invalid clip fade-out.".into());
            }
            map.insert("fadeOut".into(), json!(fade_out));
        }
        if let Some(quality) = edit.get("quality").and_then(Value::as_str) {
            if !matches!(quality, "high" | "medium" | "low") {
                return Err("Invalid clip quality.".into());
            }
            map.insert("quality".into(), json!(quality));
        }
    }
    Ok(out)
}

fn metadata_optional(path: &Path) -> Result<Option<Metadata>, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if regular(&metadata) => Ok(Some(metadata)),
        Ok(_) => Err("The clip details location changed.".into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("Could not access the clip details.".into()),
    }
}

pub fn has_draft(folder: &Path, name: &str) -> bool {
    let Ok(clip) = orbit_core::clips::file(folder, name) else {
        return false;
    };
    let Ok(reader) = Reader::new(&clip) else {
        return false;
    };
    draft(&clip, &reader.source(), None).is_ok_and(|edit| edit.is_object())
}

fn draft(clip: &Path, source: &str, edit: Option<&Value>) -> Result<Value, String> {
    let original = Reader::new(clip)?.stat;
    if !matches_source(source, original) {
        return Err("The recording changed. Reopen the editor.".into());
    }
    let save = edit
        .filter(|&edit| !edit.is_null())
        .map(normalize_draft)
        .transpose()?;
    let folder = clip.parent().ok_or("Invalid clips folder.")?.join(".orbit");
    if metadata_optional(&folder)?.is_none() {
        if save.is_none() {
            return Ok(Value::Null);
        }
        match fs::create_dir(&folder) {
            Ok(()) => hide_details(&folder),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(_) => return Err("Could not create the clip details folder.".into()),
        }
    }
    if !metadata_optional(&folder)?.is_some_and(|metadata| metadata.is_dir()) {
        return Err("The clip details folder changed.".into());
    }
    let mut name: OsString = clip.file_name().ok_or("Invalid recording name.")?.into();
    name.push(".draft.json");
    let path = folder.join(name);
    let current = read_draft(&path)?;
    let matches = current["source"]
        .as_str()
        .is_some_and(|saved| matches_source(saved, original));
    match (edit, save) {
        (None, _) if matches => normalize_draft(&current["edit"]),
        (None, _) => Ok(Value::Null),
        (Some(_), None) => {
            if matches {
                fs::remove_file(path).map_err(|_| "Could not delete the clip draft.")?;
            }
            Ok(Value::Null)
        }
        (Some(_), Some(next)) => {
            let data = json!({"version":1,"source":source,"edit":next});
            let bytes = serde_json::to_vec(&data).map_err(|_| "Could not save the clip draft.")?;
            let (mut file, temporary) = temporary_for(&path, ".tmp")?;
            let result = file.write_all(&bytes).and_then(|_| file.sync_all());
            drop(file);
            result
                .and_then(|_| fs::rename(&temporary.0, &path))
                .map_err(|_| "Could not save the clip draft.")?;
            Ok(Value::Null)
        }
    }
}

fn read_draft(path: &Path) -> Result<Value, String> {
    let Some(metadata) = metadata_optional(path)? else {
        return Ok(Value::Null);
    };
    if !metadata.is_file() || metadata.len() > DRAFT_LIMIT {
        return Err("Invalid clip draft file.".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(DRAFT_LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| "Could not read the clip draft.")?;
    if bytes.len() as u64 > DRAFT_LIMIT {
        return Err("The clip draft is too large.".into());
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| "Invalid clip draft.")?;
    if value["version"] != 1 || !value["source"].is_string() {
        return Err("This clip draft uses an unsupported format.".into());
    }
    Ok(value)
}

#[cfg(windows)]
fn hide_details(folder: &Path) {
    use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, SetFileAttributesW};
    if let Ok(metadata) = fs::symlink_metadata(folder)
        && regular(&metadata)
    {
        let path = folder
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>();
        unsafe {
            SetFileAttributesW(
                path.as_ptr(),
                metadata.file_attributes() | FILE_ATTRIBUTE_HIDDEN,
            )
        };
    }
}

#[cfg(not(windows))]
fn hide_details(_folder: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_clip_draft_and_export_preserve_the_source() {
        let root = std::env::temp_dir().join(format!("orbit-clip-editor-{}", token()));
        fs::create_dir(&root).unwrap();
        let clip = root.join("Orbit Sample.mp4");
        let original = b"\x00\x00\x00\x18ftypmp42original source";
        fs::write(&clip, original).unwrap();
        let reader = Reader::new(&clip).unwrap();
        let identity = reader.source();
        drop(reader);

        let edit = json!({"duration":10,"ranges":[{"start":1,"end":3},{"start":4,"end":9}],
            "ratio":"original","fit":"cover","mute":false});
        draft(&clip, &identity, Some(&edit)).unwrap();
        assert!(has_draft(&root, "Orbit Sample.mp4"));
        let saved = draft(&clip, &identity, None).unwrap();
        assert_eq!(saved["fit"], "contain");
        assert_eq!(saved["ranges"].as_array().unwrap().len(), 2);

        let rich_edit = json!({"duration":10,"ranges":[{"start":1,"end":5}],
            "ratio":"landscape","fit":"cover","mute":false,"volume":1.4,"fadeIn":0.5,"fadeOut":1.0,"quality":"medium"});
        draft(&clip, &identity, Some(&rich_edit)).unwrap();
        let saved_rich = draft(&clip, &identity, None).unwrap();
        assert_eq!(saved_rich["volume"], 1.4);
        assert_eq!(saved_rich["fadeIn"], 0.5);
        assert_eq!(saved_rich["fadeOut"], 1.0);
        assert_eq!(saved_rich["quality"], "medium");
        let mut bad_volume = rich_edit.clone();
        bad_volume["volume"] = json!(5.0);
        assert!(draft(&clip, &identity, Some(&bad_volume)).is_err());

        draft(&clip, &identity, Some(&edit)).unwrap();
        assert!(draft(&clip, "0:0", None).is_err());
        let mut invalid = edit.clone();
        invalid["ranges"][1]["start"] = json!(2);
        assert!(draft(&clip, &identity, Some(&invalid)).is_err());
        assert_eq!(draft(&clip, &identity, None).unwrap(), saved);
        draft(&clip, &identity, Some(&Value::Null)).unwrap();
        assert!(draft(&clip, &identity, None).unwrap().is_null());
        assert!(!has_draft(&root, "Orbit Sample.mp4"));

        let editor = ClipEditor::default();
        let destination = root.join("Cut.mp4");
        let info = editor.begin(&clip, destination.clone()).unwrap();
        let id = info["id"].as_str().unwrap();
        assert_eq!(editor.read(id, 4, 8).unwrap(), b"ftyp");
        assert!(editor.read(id, 0, original.len() as u64 + 1).is_err());
        assert!(editor.write(id, b"sparse", 4).is_err());
        assert!(editor.begin(&clip, root.join("Second.mp4")).is_err());
        editor.write(id, original, 0).unwrap();
        editor.write(id, b"edited", 12).unwrap();
        assert!(!destination.exists());
        assert_eq!(editor.finish(id, true).unwrap()["saved"], true);
        assert_eq!(&fs::read(&destination).unwrap()[12..18], b"edited");
        assert_eq!(fs::read(&clip).unwrap(), original);

        let target = root.join("Race.mp4");
        let info = editor.begin(&clip, target.clone()).unwrap();
        let id = info["id"].as_str().unwrap();
        editor.write(id, original, 0).unwrap();
        fs::write(&target, b"newly appeared").unwrap();
        assert!(editor.finish(id, true).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"newly appeared");

        let target = root.join("Cancelled.mp4");
        let info = editor.begin(&clip, target.clone()).unwrap();
        let id = info["id"].as_str().unwrap();
        editor.write(id, original, 0).unwrap();
        assert_eq!(editor.finish(id, false).unwrap()["cancelled"], true);
        assert!(!target.exists());
        assert!(
            !fs::read_dir(&root)
                .unwrap()
                .flatten()
                .any(|entry| entry.path().extension().is_some_and(|ext| ext == "partial"))
        );
        fs::remove_file(root.join("Race.mp4")).unwrap();
        fs::remove_file(destination).unwrap();
        fs::remove_file(clip).unwrap();
        fs::remove_dir(root.join(".orbit")).unwrap();
        fs::remove_dir(root).unwrap();
    }
}

use base64::{Engine as _, engine::general_purpose::STANDARD};
use orbit_core::profile::Profile;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

const MAX_BYTES: usize = 4 * 1024 * 1024;
const PREFIX: &str = "/__orbit_imported_art/";
const FOLDER: &str = "custom-artwork";
const UNAVAILABLE: &str = "Custom artwork is unavailable.";

fn artwork_folder(root: &Path) -> Result<PathBuf, String> {
    let path = root.join(FOLDER);
    let real = path.canonicalize().map_err(|_| UNAVAILABLE)?;
    if real != path || !real.is_dir() {
        return Err(UNAVAILABLE.into());
    }
    Ok(real)
}

pub(super) fn asset(root: &Path, filename: &str) -> Result<Vec<u8>, String> {
    let hash = filename.strip_suffix(".jpg").ok_or(UNAVAILABLE)?;
    if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(UNAVAILABLE.into());
    }
    let path = artwork_folder(root)?.join(filename);
    if path.canonicalize().ok().as_ref() != Some(&path) || !path.is_file() {
        return Err(UNAVAILABLE.into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| UNAVAILABLE)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNAVAILABLE)?;
    if !valid_jpeg(&bytes) {
        return Err(UNAVAILABLE.into());
    }
    Ok(bytes)
}

fn valid_jpeg(bytes: &[u8]) -> bool {
    bytes.len() <= MAX_BYTES
        && bytes.starts_with(&[0xff, 0xd8, 0xff])
        && bytes.ends_with(&[0xff, 0xd9])
}

fn decode(input: &Value) -> Result<Vec<u8>, String> {
    let encoded = input
        .as_str()
        .filter(|encoded| encoded.len() <= MAX_BYTES.div_ceil(3) * 4)
        .ok_or("The processed image is too large.")?;
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| "Invalid processed image.")?;
    if !valid_jpeg(&bytes) {
        return Err("Invalid processed image.".into());
    }
    Ok(bytes)
}

fn store(root: &Path, bytes: &[u8], created: &mut Vec<PathBuf>) -> Result<String, String> {
    let filename = format!("{:x}.jpg", Sha256::digest(bytes));
    match fs::create_dir(root.join(FOLDER)) {
        Ok(()) => (),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => (),
        Err(_) => return Err("Could not create the artwork folder.".into()),
    }
    let path = artwork_folder(root)?.join(&filename);
    match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut file) => {
            created.push(path);
            file.write_all(bytes)
                .and_then(|_| file.sync_all())
                .map_err(|_| "Could not save the image.")?;
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            if asset(root, &filename)? != bytes {
                return Err("Could not save the image.".into());
            }
        }
        Err(_) => return Err("Could not save the image.".into()),
    }
    Ok(format!("{PREFIX}{filename}"))
}

pub(super) fn apply(profile: &Profile, id: &str, game: &mut Value) {
    for kind in ["cover", "hero"] {
        if let Some(url) = profile.library["customArtwork"][id][kind]["url"].as_str() {
            game[kind] = json!(url);
        }
    }
}

fn info(profile: &Profile, id: &str) -> Value {
    profile.library["customArtwork"][id]
        .as_object()
        .map_or_else(|| json!({}), |entry| json!(entry))
}

pub(super) fn command(name: &str, input: &Value, profile: &mut Profile) -> Result<Value, String> {
    if name == "artwork:get" {
        return Ok(info(profile, input.as_str().ok_or("Choose a game.")?));
    }
    let id = input["id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 1024)
        .ok_or("Choose a game.")?;
    let kind = input["kind"]
        .as_str()
        .filter(|kind| matches!(*kind, "cover" | "hero"))
        .ok_or("Choose cover or banner artwork.")?;
    let old = profile.library["customArtwork"][id][kind].clone();
    let mut next = profile.library.clone();
    if !next["customArtwork"].is_null() && !next["customArtwork"].is_object()
        || !next["customArtwork"][id].is_null() && !next["customArtwork"][id].is_object()
    {
        return Err("Saved custom artwork needs repair. Existing images were kept.".into());
    }
    if name == "artwork:reset" {
        if let Some(current) = next["customArtwork"][id].as_object_mut() {
            current.remove(kind);
            if current.is_empty() {
                if let Some(custom) = next["customArtwork"].as_object_mut() {
                    custom.remove(id);
                }
            }
            profile.save_library(next)?;
        }
        return Ok(info(profile, id));
    }

    let crop = &input["crop"];
    let fit = crop["fit"]
        .as_str()
        .filter(|fit| matches!(*fit, "cover" | "contain"));
    let position = |axis: &str| crop[axis].as_u64().filter(|&value| value <= 100);
    let (Some(fit), Some(x), Some(y)) = (fit, position("x"), position("y")) else {
        return Err("Choose a valid crop position.".into());
    };
    let normalized = if input["source"].is_null() {
        let source = old["source"]
            .as_str()
            .ok_or("Choose custom artwork first.")?;
        if input["expectedSource"] != source {
            return Err("The image changed. Reopen the artwork editor to crop it.".into());
        }
        None
    } else {
        Some(decode(&input["source"])?)
    };
    let rendered = decode(&input["render"])?;
    let mut created = Vec::new();
    let result = (|| {
        let source = match normalized {
            Some(bytes) => store(&profile.root, &bytes, &mut created)?,
            None => old["source"]
                .as_str()
                .ok_or("Choose custom artwork first.")?
                .to_owned(),
        };
        let url = store(&profile.root, &rendered, &mut created)?;
        next["customArtwork"][id][kind] = json!({"fit":fit,"x":x,"y":y,"source":source,"url":url});
        profile.save_library(next)?;
        Ok(info(profile, id))
    })();
    if result.is_err() {
        for path in created {
            let _ = fs::remove_file(path);
        }
    }
    result
}

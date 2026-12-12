use std::{
    ffi::c_void,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::atomic::{AtomicU64, Ordering},
};

const SECRET_LIMIT: u64 = 16 * 1024;
static SERIAL: AtomicU64 = AtomicU64::new(0);

#[repr(C)]
struct Blob {
    len: u32,
    data: *mut u8,
}

#[link(name = "crypt32")]
unsafe extern "system" {
    fn CryptProtectData(
        input: *const Blob,
        description: *const u16,
        entropy: *const Blob,
        reserved: *mut c_void,
        prompt: *mut c_void,
        flags: u32,
        output: *mut Blob,
    ) -> i32;
    fn CryptUnprotectData(
        input: *const Blob,
        description: *mut *mut u16,
        entropy: *const Blob,
        reserved: *mut c_void,
        prompt: *mut c_void,
        flags: u32,
        output: *mut Blob,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(data: *mut c_void) -> *mut c_void;
}

/// Encrypts or decrypts bytes scoped to the current Windows user via DPAPI.
pub fn transform(input: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
    const UI_FORBIDDEN: u32 = 0x1;
    let blob = Blob {
        len: input.len() as u32,
        data: input.as_ptr().cast_mut(),
    };
    let mut output = Blob {
        len: 0,
        data: null_mut(),
    };
    // DPAPI is scoped to the current Windows user. No prompt or machine-scope flag is used.
    let success = unsafe {
        if encrypt {
            CryptProtectData(
                &blob,
                null(),
                null(),
                null_mut(),
                null_mut(),
                UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &blob,
                null_mut(),
                null(),
                null_mut(),
                null_mut(),
                UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if success == 0 || output.data.is_null() {
        return Err("Windows could not access the remembered Steam credentials.".into());
    }
    // DPAPI owns the allocation until LocalFree.
    let bytes = unsafe {
        let data = std::slice::from_raw_parts_mut(output.data, output.len as usize);
        let bytes = data.to_vec();
        if !encrypt {
            data.fill(0);
        }
        LocalFree(output.data.cast());
        bytes
    };
    Ok(bytes)
}

fn regular_vault_file(root: &Path, filename: &str) -> Result<(PathBuf, u64), String> {
    let path = root.join(filename);
    let metadata = fs::symlink_metadata(&path)
        .map_err(|_| "The remembered Steam connection is unavailable. Enter its details again.")?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(
            "The remembered Steam connection is unavailable. Enter its details again.".into(),
        );
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(
                "The remembered Steam connection is unavailable. Enter its details again.".into(),
            );
        }
    }
    if metadata.len() == 0 || metadata.len() > SECRET_LIMIT {
        return Err(
            "The remembered Steam connection is unavailable. Enter its details again.".into(),
        );
    }
    let expected = root.canonicalize().ok().map(|r| r.join(filename));
    let actual = path.canonicalize().ok();
    if expected.is_none() || expected != actual {
        return Err(
            "The remembered Steam connection is unavailable. Enter its details again.".into(),
        );
    }
    Ok((path, metadata.len()))
}

pub fn has_vault(root: &Path, filename: &str) -> bool {
    regular_vault_file(root, filename).is_ok()
}

pub fn encode_steam_pair(id: &str, key: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(49);
    bytes.extend_from_slice(id.as_bytes());
    bytes.extend_from_slice(key.as_bytes());
    let secured = transform(&bytes, true);
    bytes.fill(0);
    secured
}

pub fn save_vault(root: &Path, filename: &str, bytes: &[u8]) -> Result<(), String> {
    let dest = root.join(filename);
    let tag = SERIAL.fetch_add(1, Ordering::Relaxed);
    let temporary = root.join(format!("{filename}.tmp-{}-{tag}", std::process::id()));
    let result = (|| {
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        output.write_all(bytes)?;
        output.sync_all()?;
        drop(output);
        fs::rename(&temporary, dest)
    })();
    let _ = fs::remove_file(temporary);
    result.map_err(|e| format!("Windows could not save the remembered credentials: {e}"))
}

pub fn load_steam_pair(root: &Path, filename: &str) -> Result<(String, String), String> {
    let (path, _len) = regular_vault_file(root, filename)?;
    let mut encrypted = Vec::new();
    File::open(path)
        .and_then(|file| file.take(SECRET_LIMIT + 1).read_to_end(&mut encrypted))
        .map_err(|_| "The remembered Steam connection is unavailable. Enter its details again.")?;
    if encrypted.len() as u64 > SECRET_LIMIT {
        return Err(
            "The remembered Steam connection is unavailable. Enter its details again.".into(),
        );
    }
    let mut decoded = transform(&encrypted, false)?;
    let pair = std::str::from_utf8(&decoded)
        .ok()
        .filter(|value| value.is_ascii() && value.len() == 49)
        .map(|value| (value[..17].to_owned(), value[17..].to_owned()))
        .ok_or_else(|| "Enter a 17-digit SteamID64 and a 32-character Steam Web API key.".to_owned());
    decoded.fill(0);
    pair
}

pub fn forget_vault(root: &Path, filename: &str) -> Result<(), String> {
    match fs::remove_file(root.join(filename)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("Could not remove the remembered Steam connection.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "orbit-dpapi-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn dpapi_steam_pair_roundtrip_and_forget() {
        let dir = Temp::new();
        let id = "76561198000000001";
        let key = "0123456789abcdef0123456789abcdef";
        let bytes = encode_steam_pair(id, key).unwrap();
        save_vault(&dir.0, "test-secret.dpapi", &bytes).unwrap();
        assert!(has_vault(&dir.0, "test-secret.dpapi"));
        let loaded = load_steam_pair(&dir.0, "test-secret.dpapi").unwrap();
        assert_eq!(loaded, (id.to_owned(), key.to_owned()));
        forget_vault(&dir.0, "test-secret.dpapi").unwrap();
        assert!(!has_vault(&dir.0, "test-secret.dpapi"));
    }
}

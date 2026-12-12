use std::{os::windows::ffi::OsStrExt, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    },
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_APPROVED_RUN: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const ENTRY: &str = "Orbit";
const LEGACY_ENTRIES: &[&str] = &["OrbitRust040", "io.github.tkokero.orbit", "electron.app.Orbit"];

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn command() -> Option<Vec<u16>> {
    if std::env::args_os()
        .any(|arg| arg == "--smoke" || arg == "--profile" || arg == "--check-import")
    {
        return None;
    }
    let installed = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join(r"Programs\Orbit\Orbit.exe");
    let exe = std::env::current_exe().ok()?;
    if !exe.to_str()?.eq_ignore_ascii_case(installed.to_str()?) {
        return None;
    }
    Some(
        ['"' as u16]
            .into_iter()
            .chain(exe.as_os_str().encode_wide())
            .chain("\" --login".encode_utf16())
            .chain([0])
            .collect(),
    )
}

pub fn enabled() -> Result<Option<bool>, String> {
    let Some(command) = command() else {
        return Ok(None);
    };
    let mut value = [0u16; 1024];
    let mut size = size_of_val(&value) as u32;
    // Read only Orbit Rust's own per-user startup entry.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN).as_ptr(),
            wide(ENTRY).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            value.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match status {
        ERROR_SUCCESS => Ok(Some(value[..size as usize / 2] == command)),
        ERROR_FILE_NOT_FOUND => Ok(Some(false)),
        _ => Err(format!(
            "Could not read Windows startup settings ({status})."
        )),
    }
}

pub fn set(enable: bool) -> Result<(), String> {
    let command =
        command().ok_or("Launch at login is available in the installed Orbit app.")?;
    // Windows copies this command before the buffer is released.
    let status = unsafe {
        if enable {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(RUN).as_ptr(),
                wide(ENTRY).as_ptr(),
                REG_SZ,
                command.as_ptr().cast(),
                size_of_val(command.as_slice()) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(ENTRY).as_ptr())
        }
    };
    if status == ERROR_SUCCESS || (!enable && status == ERROR_FILE_NOT_FOUND) {
        if enable {
            retire_active_legacy_run_keys();
        }
        return Ok(());
    }
    Err(format!(
        "Could not change Windows startup settings ({status})."
    ))
}

fn startup_approved_disabled(name: &str) -> bool {
    let mut bytes = [0u8; 32];
    let mut size = size_of_val(&bytes) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(STARTUP_APPROVED_RUN).as_ptr(),
            wide(name).as_ptr(),
            0x0000_0008, // RRF_RT_REG_BINARY
            null_mut(),
            bytes.as_mut_ptr().cast(),
            &mut size,
        )
    };
    // Windows marks disabled Startup Apps entries with byte 0 == 0x03 (or >= 0x03).
    status == ERROR_SUCCESS && size >= 4 && bytes[0] >= 0x03
}

fn has_run_entry(name: &str) -> bool {
    let mut value = [0u16; 1024];
    let mut size = size_of_val(&value) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            value.as_mut_ptr().cast(),
            &mut size,
        )
    };
    status == ERROR_SUCCESS && size > 2
}

fn retire_active_legacy_run_keys() {
    for name in LEGACY_ENTRIES {
        if has_run_entry(name) && !startup_approved_disabled(name) {
            unsafe {
                RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(name).as_ptr());
            }
        }
    }
}

/// Migrates an enabled legacy Run key into Orbit once after upgrade,
/// without ever enabling a disabled Windows Startup Apps entry, and retires
/// superseded active legacy entries so Windows does not dual-launch Orbit.
pub fn migrate_from_electron_run_key() -> bool {
    let Ok(Some(already_enabled)) = enabled() else {
        return false;
    };
    if already_enabled {
        retire_active_legacy_run_keys();
        return false;
    }
    if startup_approved_disabled(ENTRY) {
        return false;
    }
    let legacy_active = LEGACY_ENTRIES
        .iter()
        .any(|name| has_run_entry(name) && !startup_approved_disabled(name));
    if !legacy_active {
        return false;
    }
    set(true).is_ok()
}

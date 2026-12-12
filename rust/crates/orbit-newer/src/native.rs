//! Native Windows operations, deliberately separate from pure launch planning and tests.
use serde_json::Value;
use std::path::PathBuf;
#[derive(Clone, Debug)]
pub struct Process {
    pub pid: u32,
    pub path: Option<PathBuf>,
    pub started: Option<u64>,
}
#[derive(Debug, PartialEq)]
pub enum Target {
    Uri(String),
    Executable(PathBuf),
}
pub fn launch_target(record: &Value) -> Result<Target, String> {
    if record["installed"] != true {
        return Err("This copy is not installed".into());
    }
    let source = record["source"].as_str().unwrap_or("");
    let id = record["appId"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| record["appId"].as_u64().map(|n| n.to_string()))
        .unwrap_or_default();
    if source == "Steam" && crate::discovery::digits(&id) {
        return Ok(Target::Uri(format!("steam://rungameid/{id}")));
    }
    if source == "Epic Games"
        && !id.is_empty()
        && id.len() < 300
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-:".contains(&c))
    {
        return Ok(Target::Uri(format!(
            "com.epicgames.launcher://apps/{}?action=launch&silent=true",
            id.replace(':', "%3A")
        )));
    }
    let exe = record["executable"]
        .as_str()
        .or_else(|| record["launch"].as_str())
        .unwrap_or("");
    let path = PathBuf::from(exe);
    if !path.is_absolute()
        || path
            .extension()
            .is_none_or(|s| !s.eq_ignore_ascii_case("exe"))
    {
        return Err("Choose this game's executable before playing".into());
    }
    if !path.is_file() {
        return Err("The game executable is missing. Reconnect its drive or add it again".into());
    }
    Ok(Target::Executable(path))
}
#[cfg(windows)]
mod win {
    use super::*;
    use std::{
        mem::size_of,
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW},
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::{
            Controls::Dialogs::{
                GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
                OPENFILENAMEW,
            },
            Shell::ShellExecuteW,
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    };
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }
    pub fn steam_root() -> Option<PathBuf> {
        unsafe {
            let mut buffer = vec![0u16; 32768];
            let mut bytes = (buffer.len() * 2) as u32;
            let key = wide("Software\\Valve\\Steam");
            let value = wide("SteamPath");
            if RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut bytes,
            ) != 0
            {
                return None;
            }
            let end = buffer.iter().position(|c| *c == 0)?;
            Some(PathBuf::from(String::from_utf16_lossy(&buffer[..end])))
        }
    }
    pub fn processes() -> Result<Vec<Process>, String> {
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return Err("Windows process list is unavailable".into());
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            let mut out = Vec::new();
            let mut found = Process32FirstW(snapshot, &mut entry);
            while found != 0 {
                let mut process = Process {
                    pid: entry.th32ProcessID,
                    path: None,
                    started: None,
                };
                let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                if !handle.is_null() {
                    let mut buffer = vec![0u16; 32768];
                    let mut length = buffer.len() as u32;
                    if QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut length) != 0
                    {
                        process.path = Some(PathBuf::from(String::from_utf16_lossy(
                            &buffer[..length as usize],
                        )))
                    }
                    let mut created: FILETIME = std::mem::zeroed();
                    let mut a: FILETIME = std::mem::zeroed();
                    let mut b = a;
                    let mut c = a;
                    if GetProcessTimes(handle, &mut created, &mut a, &mut b, &mut c) != 0 {
                        let time =
                            ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64;
                        process.started = (time / 10_000).checked_sub(11_644_473_600_000);
                    }
                    CloseHandle(handle);
                }
                out.push(process);
                found = Process32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
            Ok(out)
        }
    }
    pub fn open(target: &Target) -> Result<(), String> {
        let value = match target {
            Target::Uri(s) => s.clone(),
            Target::Executable(p) => p.to_string_lossy().into_owned(),
        };
        let directory = if let Target::Executable(p) = target {
            p.parent().map(|p| wide(&p.to_string_lossy()))
        } else {
            None
        };
        let verb = wide("open");
        let value = wide(&value);
        let result = unsafe {
            ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                value.as_ptr(),
                null(),
                directory.as_ref().map_or(null(), |d| d.as_ptr()),
                SW_SHOWNORMAL,
            )
        };
        if result as isize <= 32 {
            return Err("Windows could not open the game. Check its launcher or executable".into());
        }
        Ok(())
    }
    pub fn folder(path: &std::path::Path) -> Result<(), String> {
        if !path.is_absolute() || !path.is_dir() {
            return Err("The game folder is unavailable".into());
        }
        let value = wide(&path.to_string_lossy());
        let verb = wide("open");
        let result = unsafe {
            ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                value.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        if result as isize <= 32 {
            return Err("Could not open the folder".into());
        }
        Ok(())
    }
    pub fn choose_executable() -> Result<Option<PathBuf>, String> {
        let mut buffer = vec![0u16; 32768];
        let filter = wide("Game executable (*.exe)\0*.exe\0\0");
        let title = wide("Add a game to Orbit Newer");
        let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
        dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        dialog.lpstrFile = buffer.as_mut_ptr();
        dialog.nMaxFile = buffer.len() as u32;
        dialog.lpstrFilter = filter.as_ptr();
        dialog.lpstrTitle = title.as_ptr();
        dialog.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        let selected = unsafe { GetOpenFileNameW(&mut dialog) };
        if selected == 0 {
            return Ok(None);
        }
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        let p = PathBuf::from(String::from_utf16_lossy(&buffer[..end]));
        if p.extension().is_none_or(|s| !s.eq_ignore_ascii_case("exe")) {
            return Err("Choose a Windows executable".into());
        }
        Ok(Some(p))
    }
}
#[cfg(windows)]
pub use win::*;
#[cfg(not(windows))]
pub fn steam_root() -> Option<PathBuf> {
    None
}
#[cfg(not(windows))]
pub fn processes() -> Result<Vec<Process>, String> {
    Ok(Vec::new())
}
#[cfg(not(windows))]
pub fn open(_: &Target) -> Result<(), String> {
    Err("Windows is required".into())
}
#[cfg(not(windows))]
pub fn folder(_: &std::path::Path) -> Result<(), String> {
    Err("Windows is required".into())
}
#[cfg(not(windows))]
pub fn choose_executable() -> Result<Option<PathBuf>, String> {
    Err("Windows is required".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn launcher_plans_do_not_execute_and_reject_untrusted_shell_routes() {
        assert_eq!(
            launch_target(&json!({"source":"Steam","appId":"379720","installed":true})).unwrap(),
            Target::Uri("steam://rungameid/379720".into())
        );
        for r in [
            json!({"source":"Steam","appId":"123&run=cmd","installed":true}),
            json!({"source":"Other","launch":"cmd.exe /c erase","installed":true}),
            json!({"source":"Steam","appId":"379720","installed":false}),
        ] {
            assert!(launch_target(&r).is_err())
        }
    }
}

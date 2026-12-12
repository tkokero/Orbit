use std::path::PathBuf;
use tauri::WebviewWindow;

pub fn choose(window: &WebviewWindow, title: &str) -> Result<Option<PathBuf>, String> {
    use std::{ffi::c_void, os::windows::ffi::OsStringExt};
    #[repr(C)]
    struct BrowseInfo {
        owner: *mut c_void,
        root: *const c_void,
        display: *mut u16,
        title: *const u16,
        flags: u32,
        callback: *const c_void,
        parameter: isize,
        image: i32,
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHBrowseForFolderW(options: *const BrowseInfo) -> *mut c_void;
        fn SHGetPathFromIDListEx(item: *const c_void, path: *mut u16, size: u32, flags: u32)
        -> i32;
    }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
        fn CoUninitialize();
        fn CoTaskMemFree(memory: *const c_void);
    }
    let owner = window
        .hwnd()
        .map_err(|_| "The Orbit window is unavailable.")?
        .0 as usize;
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    std::thread::spawn(move || unsafe {
        const RPC_E_CHANGED_MODE: i32 = -2147417850; // 0x80010106
        let initialized = CoInitializeEx(std::ptr::null_mut(), 2);
        if initialized < 0 && initialized != RPC_E_CHANGED_MODE {
            return Err("Windows could not open the folder picker.".into());
        }
        struct Apartment(bool);
        impl Drop for Apartment {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let _apartment = Apartment(initialized == 0 || initialized == 1);
        let mut display = vec![0u16; 260];
        let options = BrowseInfo {
            owner: owner as *mut c_void,
            root: std::ptr::null(),
            display: display.as_mut_ptr(),
            title: title.as_ptr(),
            flags: 0x41,
            callback: std::ptr::null(),
            parameter: 0,
            image: 0,
        };
        let selected = SHBrowseForFolderW(&options);
        if selected.is_null() {
            return Ok(None);
        }
        let mut path = vec![0u16; 32768];
        let ok = SHGetPathFromIDListEx(selected, path.as_mut_ptr(), path.len() as u32, 0);
        CoTaskMemFree(selected);
        if ok == 0 {
            return Err("Choose an existing Windows folder.".into());
        }
        let end = path.iter().position(|v| *v == 0).unwrap_or(path.len());
        Ok(Some(PathBuf::from(std::ffi::OsString::from_wide(
            &path[..end],
        ))))
    })
    .join()
    .map_err(|_| "The folder picker closed unexpectedly.".to_string())?
}

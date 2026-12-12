use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc};

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        fs::OpenOptions,
        io::Write,
        os::windows::ffi::OsStrExt,
        ptr::null_mut,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE},
        UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow},
    };

    const PIPE_ACCESS_INBOUND: u32 = 0x0000_0001;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const ERROR_PIPE_CONNECTED: u32 = 535;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(
            lpmutexattributes: *mut core::ffi::c_void,
            binitialowner: i32,
            lpname: *const u16,
        ) -> HANDLE;
        fn CreateNamedPipeW(
            lpname: *const u16,
            dwopenmode: u32,
            dwpipemode: u32,
            nmaxinstances: u32,
            noutbuffersize: u32,
            ninbuffersize: u32,
            ndefaulttimeout: u32,
            lpsecurityattributes: *mut core::ffi::c_void,
        ) -> HANDLE;
        fn ConnectNamedPipe(
            hnamedpipe: HANDLE,
            lpoverlapped: *mut core::ffi::c_void,
        ) -> i32;
        fn DisconnectNamedPipe(hnamedpipe: HANDLE) -> i32;
        fn WaitNamedPipeW(lpnamedpipename: *const u16, ntimeout: u32) -> i32;
    }

    pub(crate) struct InstanceLock(HANDLE);

    unsafe impl Send for InstanceLock {}
    unsafe impl Sync for InstanceLock {}

    impl Drop for InstanceLock {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    fn wide(value: &str) -> Vec<u16> {
        std::ffi::OsStr::new(value)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn key_for(profile_root: &Path) -> String {
        let canonical = profile_root
            .canonicalize()
            .unwrap_or_else(|_| profile_root.to_path_buf());
        let text = canonical.to_string_lossy().to_ascii_lowercase();
        let clean = text.strip_prefix(r"\\?\").unwrap_or(&text);
        let hex = format!("{:x}", Sha256::digest(clean.as_bytes()));
        hex[..16].to_owned()
    }

    fn pipe_path(profile_root: &Path) -> String {
        format!(r"\\.\pipe\orbit-activate-{}", key_for(profile_root))
    }

    fn mutex_name(profile_root: &Path) -> String {
        format!(r"Local\Orbit-Instance-{}", key_for(profile_root))
    }

    pub(crate) fn acquire_or_activate(profile_root: &Path, is_restart: bool) -> Option<InstanceLock> {
        let mutex_w = wide(&mutex_name(profile_root));
        let deadline = if is_restart {
            Instant::now() + Duration::from_millis(8000)
        } else {
            Instant::now()
        };
        loop {
            let handle = unsafe { CreateMutexW(null_mut(), 0, mutex_w.as_ptr()) };
            let err = unsafe { GetLastError() };
            if handle.is_null() {
                return None;
            }
            if err != ERROR_ALREADY_EXISTS {
                return Some(InstanceLock(handle));
            }
            unsafe { CloseHandle(handle) };
            if is_restart && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            break;
        }

        // Another instance for this profile is active: ask it to unminimize/focus and exit.
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        let pipe = pipe_path(profile_root);
        let pipe_w = wide(&pipe);
        let notify_deadline = Instant::now() + Duration::from_millis(1600);
        while Instant::now() < notify_deadline {
            match OpenOptions::new().write(true).open(&pipe) {
                Ok(mut client) => {
                    let _ = client.write_all(b"ACTIVATE\n");
                    let _ = client.flush();
                    break;
                }
                Err(_) => {
                    unsafe { WaitNamedPipeW(pipe_w.as_ptr(), 150) };
                    std::thread::sleep(Duration::from_millis(40));
                }
            }
        }
        None
    }

    pub(crate) fn start_server(
        profile_root: &Path,
        is_stopped: impl Fn() -> bool + Send + Sync + 'static,
        on_activate: impl Fn() + Send + Sync + 'static,
    ) {
        let pipe = pipe_path(profile_root);
        let on_activate = Arc::new(on_activate);
        let _ = std::thread::Builder::new()
            .name("orbit-single-instance".into())
            .spawn(move || {
                let pipe_w = wide(&pipe);
                while !is_stopped() {
                    let handle = unsafe {
                        CreateNamedPipeW(
                            pipe_w.as_ptr(),
                            PIPE_ACCESS_INBOUND,
                            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                            4,
                            256,
                            256,
                            0,
                            null_mut(),
                        )
                    };
                    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                    let connected = unsafe { ConnectNamedPipe(handle, null_mut()) } != 0
                        || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
                    if connected && !is_stopped() {
                        on_activate();
                    }
                    unsafe {
                        DisconnectNamedPipe(handle);
                        CloseHandle(handle);
                    }
                }
            });
    }

    pub(crate) fn signal_stop(profile_root: &Path) {
        let pipe = pipe_path(profile_root);
        let _ = OpenOptions::new().write(true).open(&pipe);
    }
}

#[cfg(not(windows))]
mod native {
    use super::*;
    pub(crate) struct InstanceLock;
    pub(crate) fn acquire_or_activate(_: &Path, _: bool) -> Option<InstanceLock> {
        Some(InstanceLock)
    }
    pub(crate) fn start_server(
        _: &Path,
        _: impl Fn() -> bool + Send + Sync + 'static,
        _: impl Fn() + Send + Sync + 'static,
    ) {
    }
    pub(crate) fn signal_stop(_: &Path) {}
}

#[allow(unused_imports)]
pub(crate) use native::{InstanceLock, acquire_or_activate, signal_stop, start_server};

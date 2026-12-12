//! Native Windows image clipboard copy (GDI+ bitmap -> CF_BITMAP) and balloon notifications.
use std::ffi::c_void;
use std::ptr::null_mut;

#[cfg(windows)]
pub fn copy_image_bytes_to_clipboard(bytes: &[u8]) -> Result<(), String> {
    if crate::news_service::detect_image_mime(bytes).is_none() {
        return Err("Choose a PNG, JPEG, GIF, or WebP image to copy.".into());
    }

    #[repr(C)]
    struct GdiplusStartupInput {
        gdiplus_version: u32,
        debug_event_callback: *mut c_void,
        suppress_background_thread: i32,
        suppress_external_codecs: i32,
    }

    #[link(name = "shlwapi")]
    unsafe extern "system" {
        fn SHCreateMemStream(p_init: *const u8, cb_init: u32) -> *mut c_void;
    }

    #[link(name = "gdiplus")]
    unsafe extern "system" {
        fn GdiplusStartup(
            token: *mut usize,
            input: *const GdiplusStartupInput,
            output: *mut c_void,
        ) -> i32;
        fn GdiplusShutdown(token: usize);
        fn GdipCreateBitmapFromStream(stream: *mut c_void, bitmap: *mut *mut c_void) -> i32;
        fn GdipCreateHBITMAPFromBitmap(
            bitmap: *mut c_void,
            hbm_return: *mut *mut c_void,
            background: u32,
        ) -> i32;
        fn GdipDisposeImage(image: *mut c_void) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(u_format: u32, h_mem: usize) -> usize;
        fn CloseClipboard() -> i32;
    }

    use windows_sys::Win32::Graphics::Gdi::DeleteObject;

    let stream = unsafe { SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32) };
    if stream.is_null() {
        return Err("Could not prepare the image stream.".into());
    }
    struct ComStream(*mut c_void);
    impl Drop for ComStream {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let vtable = *(self.0 as *const *const usize);
                    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*vtable.add(2));
                    release(self.0);
                }
            }
        }
    }
    let _stream_guard = ComStream(stream);

    let mut token = 0usize;
    let input = GdiplusStartupInput {
        gdiplus_version: 1,
        debug_event_callback: null_mut(),
        suppress_background_thread: 0,
        suppress_external_codecs: 0,
    };
    if unsafe { GdiplusStartup(&mut token, &input, null_mut()) } != 0 {
        return Err("Windows image encoder is unavailable.".into());
    }
    struct GdipToken(usize);
    impl Drop for GdipToken {
        fn drop(&mut self) {
            unsafe { GdiplusShutdown(self.0) };
        }
    }
    let _gdip = GdipToken(token);

    let mut gp_bitmap: *mut c_void = null_mut();
    if unsafe { GdipCreateBitmapFromStream(stream, &mut gp_bitmap) } != 0 || gp_bitmap.is_null() {
        return Err("Could not decode the selected image.".into());
    }
    let mut hbitmap: *mut c_void = null_mut();
    let status = unsafe { GdipCreateHBITMAPFromBitmap(gp_bitmap, &mut hbitmap, 0xFFFF_FFFF) };
    unsafe { GdipDisposeImage(gp_bitmap) };
    if status != 0 || hbitmap.is_null() {
        return Err("Could not prepare the image bitmap.".into());
    }

    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            DeleteObject(hbitmap);
            return Err("Clipboard is busy. Try copying again.".into());
        }
        EmptyClipboard();
        let set_res = SetClipboardData(2 /* CF_BITMAP */, hbitmap as usize);
        CloseClipboard();
        if set_res == 0 {
            DeleteObject(hbitmap);
            return Err("Could not copy image to the Windows clipboard.".into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn copy_image_bytes_to_clipboard(_bytes: &[u8]) -> Result<(), String> {
    Err("Image clipboard copy is available on Windows.".into())
}

#[cfg(windows)]
pub fn show_install_notification(title: &str, body: &str) {
    let title = title.to_owned();
    let body = body.to_owned();
    std::thread::spawn(move || {
        use std::mem::size_of;
        use windows_sys::Win32::UI::Shell::{
            NIF_INFO, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
            Shell_NotifyIconW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WNDCLASSW,
        };

        let class_name: Vec<u16> = "OrbitInstallNoticeWindow\0".encode_utf16().collect();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            lpszClassName: class_name.as_ptr(),
            ..unsafe { std::mem::zeroed() }
        };
        unsafe { RegisterClassW(&wc) };
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if hwnd.is_null() {
            return;
        }
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 0x4F52;
        nid.uFlags = NIF_INFO | NIF_TIP;
        nid.dwInfoFlags = NIIF_INFO;
        for (i, u) in "Orbit\0".encode_utf16().take(127).enumerate() {
            nid.szTip[i] = u;
        }
        for (i, u) in title.encode_utf16().take(63).enumerate() {
            nid.szInfoTitle[i] = u;
        }
        for (i, u) in body.encode_utf16().take(255).enumerate() {
            nid.szInfo[i] = u;
        }
        unsafe {
            if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                std::thread::sleep(std::time::Duration::from_secs(6));
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            DestroyWindow(hwnd);
        }
    });
}

#[cfg(not(windows))]
pub fn show_install_notification(_title: &str, _body: &str) {}

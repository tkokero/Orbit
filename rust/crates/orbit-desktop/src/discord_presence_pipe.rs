use super::APPLICATION_ID;
use serde_json::{Value, json};
use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

type Handle = *mut c_void;
const FRAME_MAX: usize = 1024 * 1024;
const FILE_FLAG_OVERLAPPED: u32 = 0x40000000;
const SECURITY_SQOS_PRESENT: u32 = 0x00100000;
const SECURITY_IDENTIFICATION: u32 = 0x00010000;
const ERROR_IO_PENDING: i32 = 997;
const WAIT_OBJECT_0: u32 = 0;
static NONCE: AtomicU64 = AtomicU64::new(0);

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: Handle,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(attributes: Handle, manual: i32, initial: i32, name: *const u16) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn ReadFile(
        file: Handle,
        buffer: *mut u8,
        size: u32,
        transferred: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WriteFile(
        file: Handle,
        buffer: *const u8,
        size: u32,
        transferred: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn GetOverlappedResult(
        file: Handle,
        overlapped: *mut Overlapped,
        transferred: *mut u32,
        wait: i32,
    ) -> i32;
    fn CancelIoEx(file: Handle, overlapped: *mut Overlapped) -> i32;
    fn WaitForSingleObject(handle: Handle, millis: u32) -> u32;
}

struct Event(Handle);

impl Event {
    fn new() -> io::Result<Self> {
        // An unnamed manual-reset event belongs only to this operation.
        let event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(event))
        }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

enum Buffer<'a> {
    Input(&'a mut [u8]),
    Output(&'a [u8]),
}

pub struct Pipe(File);

impl Pipe {
    pub fn connect() -> Result<Self, &'static str> {
        let end = Instant::now() + Duration::from_millis(1500);
        for index in 0..10 {
            if Instant::now() >= end {
                break;
            }
            let path = format!(r"\\.\pipe\discord-ipc-{index}");
            let Ok(file) = OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                )
                .open(path)
            else {
                continue;
            };
            let mut pipe = Self(file);
            if pipe
                .handshake(end.min(Instant::now() + Duration::from_millis(350)))
                .is_ok()
            {
                return Ok(pipe);
            }
        }
        Err("Open the Discord desktop app to connect.")
    }

    fn transfer(&self, buffer: Buffer<'_>, deadline: Instant) -> io::Result<usize> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let file = self.0.as_raw_handle();
        let event = Event::new()?;
        let mut overlapped = Overlapped {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            event: event.0,
        };
        let mut transferred = 0;
        // The file, caller's buffer and OVERLAPPED remain live until I/O completes.
        let immediate = unsafe {
            match buffer {
                Buffer::Input(bytes) => ReadFile(
                    file,
                    bytes.as_mut_ptr(),
                    bytes.len() as u32,
                    &mut transferred,
                    &mut overlapped,
                ),
                Buffer::Output(bytes) => WriteFile(
                    file,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                    &mut transferred,
                    &mut overlapped,
                ),
            }
        };
        if immediate == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_IO_PENDING) {
                return Err(error);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let millis = remaining.as_millis().min(u32::MAX as u128 - 1) as u32;
            // Windows must finish canceling before Rust releases the buffer on timeout.
            if unsafe { WaitForSingleObject(event.0, millis) } != WAIT_OBJECT_0 {
                unsafe {
                    CancelIoEx(file, &mut overlapped);
                    GetOverlappedResult(file, &mut overlapped, &mut transferred, 1);
                }
                return Err(io::ErrorKind::TimedOut.into());
            }
            if unsafe { GetOverlappedResult(file, &mut overlapped, &mut transferred, 0) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        if transferred == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(transferred as usize)
    }

    fn read_exact(&self, mut bytes: &mut [u8], deadline: Instant) -> io::Result<()> {
        while !bytes.is_empty() {
            let count = self.transfer(Buffer::Input(bytes), deadline)?;
            bytes = &mut bytes[count..];
        }
        Ok(())
    }

    fn write(&self, op: u32, payload: &[u8], deadline: Instant) -> io::Result<()> {
        let mut bytes = Vec::with_capacity(payload.len() + 8);
        bytes.extend_from_slice(&op.to_le_bytes());
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(payload);
        let mut pending = bytes.as_slice();
        while !pending.is_empty() {
            let count = self.transfer(Buffer::Output(pending), deadline)?;
            pending = &pending[count..];
        }
        Ok(())
    }

    fn frame(&self, deadline: Instant) -> Result<Value, &'static str> {
        let io_error = |error: io::Error| match error.kind() {
            io::ErrorKind::TimedOut => "Discord did not respond.",
            _ => "Discord disconnected.",
        };
        loop {
            let mut header = [0u8; 8];
            self.read_exact(&mut header, deadline).map_err(io_error)?;
            let op = u32::from_le_bytes(header[..4].try_into().unwrap());
            let len = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
            if len > FRAME_MAX || op > 4 {
                return Err("Discord sent an invalid response.");
            }
            let mut body = vec![0; len];
            self.read_exact(&mut body, deadline).map_err(io_error)?;
            match op {
                1 => {
                    return serde_json::from_slice(&body)
                        .map_err(|_| "Discord sent an invalid response.");
                }
                2 => return Err("Discord disconnected."),
                3 => self.write(4, &body, deadline).map_err(io_error)?,
                _ => (),
            }
        }
    }

    fn handshake(&mut self, deadline: Instant) -> Result<(), &'static str> {
        let payload = json!({"v":1,"client_id":APPLICATION_ID}).to_string();
        self.write(0, payload.as_bytes(), deadline)
            .map_err(|_| "Discord did not respond.")?;
        loop {
            let message = self.frame(deadline)?;
            if message["cmd"] == "DISPATCH" && message["evt"] == "READY" {
                return Ok(());
            }
            if message["evt"] == "ERROR" {
                return Err("Discord rejected the connection.");
            }
        }
    }

    pub fn set_activity(
        &mut self,
        activity: &Value,
        timeout: Duration,
    ) -> Result<(), &'static str> {
        let deadline = Instant::now() + timeout;
        let pid = std::process::id();
        let id = NONCE.fetch_add(1, Ordering::Relaxed);
        let nonce = format!("{pid:x}-{id:x}");
        let body =
            json!({"cmd":"SET_ACTIVITY","args":{"pid":pid,"activity":activity},"nonce":nonce})
                .to_string();
        self.write(1, body.as_bytes(), deadline)
            .map_err(|_| "Discord did not accept the activity.")?;
        loop {
            let message = self.frame(deadline)?;
            if message["nonce"] != nonce {
                continue;
            }
            if message["evt"] == "ERROR" {
                return Err(
                    "Discord rejected Rich Presence. Check Discord activity sharing settings.",
                );
            }
            if message["cmd"] == "SET_ACTIVITY" {
                return Ok(());
            }
            return Err("Discord sent an invalid activity response.");
        }
    }
}

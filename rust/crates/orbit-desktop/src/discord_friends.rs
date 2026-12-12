//! The verified Discord SDK child owns DPAPI and account consent.
//! The desktop pipe only authenticates the same account and reads accepted friends.
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_RESPONSE: usize = 8 * 1024 * 1024;
const CONNECTION_CLOSED: &str = "Discord connection closed. Try connecting again.";
const CANCELLED: &str = "Discord connection was cancelled.";
const BUSY: &str = "Discord is busy. Try again shortly.";
const SCOPE_ERROR: &str = "Discord returned broader or incomplete permissions. Connect again.";
const INVALID_REPLY: &str = "Discord returned an invalid friends response.";
const CLIENT_UNAVAILABLE: &str = "Open the Discord desktop app to load your friends.";

#[derive(Clone, Copy)]
enum Request {
    Connect,
    Resume,
    Token,
    Forget,
    Disconnect,
}

impl Request {
    fn name(self) -> &'static str {
        match self {
            Self::Connect => "connect",
            Self::Resume => "resume",
            Self::Token => "token",
            Self::Forget => "forget",
            Self::Disconnect => "disconnect",
        }
    }

    fn timeout(self) -> Duration {
        Duration::from_secs(if matches!(self, Self::Connect) {
            180
        } else {
            15
        })
    }
}

struct ReplyError {
    message: &'static str,
    expired: bool,
}

impl ReplyError {
    fn new(message: &'static str) -> Self {
        Self {
            message,
            expired: false,
        }
    }
}

fn response(id: u32, message: &[u8]) -> Result<Value, ReplyError> {
    let mut row: Value =
        serde_json::from_slice(message).map_err(|_| ReplyError::new(INVALID_REPLY))?;
    if row["id"].as_u64() != Some(u64::from(id)) {
        return Err(ReplyError::new(INVALID_REPLY));
    }
    match row["ok"].as_bool() {
        Some(true) if row["data"].is_object() => Ok(row["data"].take()),
        Some(false) => {
            let code = row["code"].as_str().unwrap_or_default();
            let message = match code {
                "permissions" => SCOPE_ERROR,
                "authorization" => {
                    "Discord sign-in was cancelled or access was denied. Try connecting again."
                }
                "connection" => {
                    "Could not connect to Discord. Check your connection and try again."
                }
                "secure-storage" => {
                    "Windows could not save this connection securely. Try without Remember."
                }
                "busy" => "Discord sign-in is already open.",
                "cancelled" => CANCELLED,
                _ => "Discord could not finish this request. Try again.",
            };
            Err(ReplyError {
                message,
                expired: code == "authorization",
            })
        }
        _ => Err(ReplyError::new(INVALID_REPLY)),
    }
}

fn read_line(reader: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let size = reader
        .take((MAX_RESPONSE + 1) as u64)
        .read_until(b'\n', &mut line)?;
    if size == 0 {
        return Ok(None);
    }
    if size > MAX_RESPONSE || line.last() != Some(&b'\n') {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Some(line))
}

struct HelperIo {
    input: ChildStdin,
    replies: Receiver<io::Result<Vec<u8>>>,
    sequence: u32,
}

struct Helper {
    child: Mutex<Child>,
    io: Mutex<HelperIo>,
}

impl Helper {
    fn start(directory: &Path, vault: &Path) -> Option<Arc<Self>> {
        let mut command = Command::new(directory.join("orbit-discord.exe"));
        command
            .current_dir(directory)
            .arg(vault)
            .arg(std::process::id().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = command.spawn().ok()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return None;
        };
        let (sender, replies) = mpsc::sync_channel(1);
        if thread::Builder::new()
            .name("orbit-discord-sdk-output".into())
            .spawn(move || {
                let mut reader = BufReader::new(output);
                loop {
                    match read_line(&mut reader) {
                        Ok(Some(line)) => {
                            if sender.try_send(Ok(line)).is_err() {
                                break;
                            }
                        }
                        Ok(None) => break,
                        Err(error) => {
                            let _ = sender.try_send(Err(error));
                            break;
                        }
                    }
                }
            })
            .is_err()
        {
            let _ = child.kill();
            return None;
        }
        Some(Arc::new(Self {
            child: Mutex::new(child),
            io: Mutex::new(HelperIo {
                input,
                replies,
                sequence: 0,
            }),
        }))
    }

    fn request(&self, method: Request, remember: bool) -> Result<Value, ReplyError> {
        let mut io = self
            .io
            .lock()
            .map_err(|_| ReplyError::new(CONNECTION_CLOSED))?;
        io.sequence = (io.sequence % 2_147_483_646) + 1;
        let id = io.sequence;
        let line = format!(
            "{}\n",
            json!({"id": id, "method": method.name(), "remember": remember})
        );
        if io.input.write_all(line.as_bytes()).is_err() {
            self.stop();
            return Err(ReplyError::new(CONNECTION_CLOSED));
        }
        match io.replies.recv_timeout(method.timeout()) {
            Ok(Ok(line)) => {
                let result = response(id, &line);
                if result
                    .as_ref()
                    .is_err_and(|error| error.message == INVALID_REPLY)
                {
                    self.stop();
                }
                result
            }
            Ok(Err(_)) => {
                self.stop();
                Err(ReplyError::new(INVALID_REPLY))
            }
            Err(error) => {
                self.stop();
                Err(ReplyError::new(match (error, method) {
                    (RecvTimeoutError::Timeout, Request::Connect) => {
                        "Discord sign-in timed out. Try connecting again."
                    }
                    (RecvTimeoutError::Timeout, _) => "Discord did not respond. Try again.",
                    _ => CONNECTION_CLOSED,
                }))
            }
        }
    }

    fn alive(&self) -> bool {
        self.child
            .lock()
            .ok()
            .is_some_and(|mut child| matches!(child.try_wait(), Ok(None)))
    }

    fn stop(&self) {
        if let Ok(mut child) = self.child.lock()
            && child.kill().is_ok()
        {
            let _ = child.wait();
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.stop();
    }
}

fn regular_file(path: &Path, limit: u64) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x0400 != 0 {
                return false;
            }
        }
        metadata.is_file() && metadata.len() <= limit
    })
}

fn verified_helper(directory: &Path) -> bool {
    if !cfg!(windows)
        || !directory.is_absolute()
        || !regular_file(&directory.join("orbit-discord.exe"), 16 * 1024 * 1024)
        || !regular_file(&directory.join("discord_partner_sdk.dll"), 64 * 1024 * 1024)
        || !regular_file(&directory.join("integration.json"), 16 * 1024)
    {
        return false;
    }
    let metadata = fs::read(directory.join("integration.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .unwrap_or_default();
    let scopes = &metadata["requestedScopes"];
    metadata["friendsReadOnlyVerified"] == true
        && metadata["transport"] == "authenticated-desktop-ipc"
        && scopes.as_array().is_some_and(|scopes| {
            scopes.len() == 2
                && scopes.contains(&json!("identify"))
                && scopes.contains(&json!("relationships.read"))
        })
}

fn known_scopes(scopes: impl IntoIterator<Item = impl AsRef<str>>) -> bool {
    let mut identity = false;
    let mut friends = false;
    for scope in scopes {
        match scope.as_ref() {
            "openid" => {}
            "identify" => identity = true,
            "relationships.read" => friends = true,
            _ => return false,
        }
    }
    identity && friends
}

fn discord_id(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|id| (17..=20).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_digit()))
}

fn normalize_person(user: &Value, presence: &Value, now: u64) -> Option<Value> {
    let id = discord_id(&user["id"])?;
    let username: String = user["username"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(120)
        .collect();
    let name: String = user["global_name"]
        .as_str()
        .filter(|text| !text.is_empty())
        .or(Some(username.as_str()).filter(|text| !text.is_empty()))
        .unwrap_or("Discord user")
        .chars()
        .take(120)
        .collect();
    let (state, label) = match presence["status"].as_str() {
        Some("online") => ("online", "Online"),
        Some("idle") => ("away", "Away"),
        Some("dnd") => ("busy", "Do not disturb"),
        Some("offline" | "invisible") => ("offline", "Offline or hidden"),
        _ => ("unknown", "Unavailable"),
    };
    let avatar = user["avatar"]
        .as_str()
        .filter(|value| {
            let hash = value.strip_prefix("a_").unwrap_or(value);
            (16..=64).contains(&hash.len())
                && hash
                    .bytes()
                    .all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'))
        })
        .map(|value| format!("https://cdn.discordapp.com/avatars/{id}/{value}.png?size=128"));
    Some(
        json!({"id":format!("discord:{id}"),"platform":"Discord","platformId":id,
        "name":name,"username":username,"state":state,"stateLabel":label,
        "activity":null,"gameId":null,"avatar":avatar,"checkedAt":now}),
    )
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Default)]
struct State {
    friends: Vec<Value>,
    identity: Option<Value>,
    checked_at: u64,
    error: String,
    connecting: bool,
    resume_after: Option<Instant>,
    resume_blocked: bool,
}

pub(crate) struct DiscordFriends {
    directory: PathBuf,
    profile: PathBuf,
    helper: Mutex<Option<Arc<Helper>>>,
    operation: Mutex<()>,
    state: Mutex<State>,
    generation: AtomicU64,
}

impl DiscordFriends {
    pub(crate) fn new(directory: PathBuf, profile_root: PathBuf) -> Self {
        Self {
            directory,
            profile: profile_root,
            helper: Mutex::new(None),
            operation: Mutex::new(()),
            state: Mutex::new(State::default()),
            generation: AtomicU64::new(0),
        }
    }

    fn vault(&self) -> PathBuf {
        self.profile.join("discord-friends.dpapi")
    }
    fn temp_vault(&self) -> PathBuf {
        self.profile.join("discord-friends.dpapi.tmp")
    }

    pub(crate) fn available(&self) -> bool {
        verified_helper(&self.directory)
    }

    pub(crate) fn snapshot(&self, allow_remember: bool) -> Value {
        let saved = allow_remember && regular_file(&self.vault(), 32_768);
        let state = self.state.lock().ok();
        let state = state.as_deref();
        let checked_at = state.map_or(0, |state| state.checked_at);
        let connected = checked_at != 0;
        let error = state.map_or("", |state| state.error.as_str());
        json!({"friends":state.map(|state| state.friends.as_slice()).unwrap_or(&[]),
            "self":state.and_then(|state| state.identity.as_ref()),"connected":connected,
            "saved":saved,"checkedAt":checked_at,"error":error,
            "connecting":state.is_some_and(|state| state.connecting),"available":self.available(),
            "experimental":false,"stale":!error.is_empty() || !connected || now_ms().saturating_sub(checked_at)>120_000})
    }

    fn open_helper(&self, generation: u64) -> Result<Arc<Helper>, ReplyError> {
        let mut helper = self.helper.lock().map_err(|_| ReplyError::new(BUSY))?;
        if generation != self.generation.load(Ordering::SeqCst) {
            return Err(ReplyError::new(CANCELLED));
        }
        if let Some(running) = helper.as_ref().filter(|helper| helper.alive()) {
            return Ok(running.clone());
        }
        if !self.available() {
            return Err(ReplyError::new(
                "Discord friends support is not included in this build.",
            ));
        }
        if !self.profile.is_absolute() || !self.profile.is_dir() {
            return Err(ReplyError::new(
                "Discord requires a separate local Orbit profile.",
            ));
        }
        for file in [self.vault(), self.temp_vault()] {
            match fs::symlink_metadata(&file) {
                Ok(_) if regular_file(&file, 32_768) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                _ => {
                    return Err(ReplyError::new(
                        "The Discord secure-storage file is unavailable.",
                    ));
                }
            }
        }
        let running = Helper::start(&self.directory, &self.vault())
            .ok_or(ReplyError::new(CONNECTION_CLOSED))?;
        *helper = Some(running.clone());
        Ok(running)
    }

    fn close_helper(&self) {
        if let Ok(mut helper) = self.helper.lock()
            && let Some(running) = helper.take()
        {
            running.stop();
        }
    }

    fn clear_vault(&self) -> Result<(), String> {
        if !self.profile.is_absolute() {
            return Err("Discord requires a separate local Orbit profile.".into());
        }
        for file in [self.vault(), self.temp_vault()] {
            if let Err(error) = fs::remove_file(file)
                && error.kind() != io::ErrorKind::NotFound
            {
                return Err("Windows could not remove the local Discord sign-in.".into());
            }
        }
        Ok(())
    }

    fn list(&self, raw: &Value) -> Result<Option<(Vec<Value>, Value)>, ReplyError> {
        if raw["connected"] == false {
            return Ok(None);
        }
        if raw["connected"] != true {
            return Err(ReplyError::new(INVALID_REPLY));
        }
        let token = raw["token"]
            .as_str()
            .filter(|value| !value.is_empty() && value.len() <= 16_384)
            .ok_or(ReplyError::new(INVALID_REPLY))?;
        if !known_scopes(raw["scope"].as_str().unwrap_or_default().split_whitespace()) {
            return Err(ReplyError::new(SCOPE_ERROR));
        }
        rpc::friends(token).map(Some).map_err(ReplyError::new)
    }

    fn apply(
        &self,
        generation: u64,
        result: &Result<Option<(Vec<Value>, Value)>, ReplyError>,
        method: Request,
    ) -> Result<(), String> {
        let mut state = self.state.lock().map_err(|_| BUSY)?;
        if generation != self.generation.load(Ordering::SeqCst) {
            return Err(CANCELLED.into());
        }
        state.connecting = false;
        match result {
            Ok(Some((friends, identity))) => {
                state.friends = friends.clone();
                state.identity = Some(identity.clone());
                state.checked_at = now_ms();
                state.error.clear();
                state.resume_after = None;
            }
            Ok(None) => {
                state.friends.clear();
                state.identity = None;
                state.checked_at = 0;
                state.error.clear();
                if matches!(method, Request::Resume) {
                    state.resume_after = Some(Instant::now() + Duration::from_secs(30));
                }
            }
            Err(error) => {
                if !matches!(method, Request::Token) {
                    state.friends.clear();
                    state.identity = None;
                    state.checked_at = 0;
                }
                state.error = error.message.into();
                if matches!(method, Request::Resume) {
                    state.resume_after = Some(Instant::now() + Duration::from_secs(30));
                    if error.expired {
                        state.resume_blocked = true;
                        state.error = "Your saved Discord sign-in expired. Connect again.".into();
                    }
                }
            }
        }
        Ok(())
    }

    fn update(&self, method: Request, remember: bool) -> Result<Value, String> {
        let _operation = self.operation.try_lock().map_err(|_| BUSY)?;
        let generation = self.generation.load(Ordering::SeqCst);
        {
            let mut state = self.state.lock().map_err(|_| BUSY)?;
            if generation != self.generation.load(Ordering::SeqCst) {
                return Err(CANCELLED.into());
            }
            if matches!(method, Request::Resume)
                && (state.checked_at != 0
                    || state.resume_blocked
                    || state.resume_after.is_some_and(|time| time > Instant::now()))
            {
                drop(state);
                return Ok(self.snapshot(remember));
            }
            if matches!(method, Request::Connect) {
                *state = State::default();
            }
            state.connecting = matches!(method, Request::Connect | Request::Resume);
        }
        let result = (|| {
            let helper = self.open_helper(generation)?;
            let raw = helper.request(method, remember)?;
            let normalized = self.list(&raw);
            if normalized.is_err() && matches!(method, Request::Connect) {
                // The child can save before the desktop account check. Undo this connection on failure.
                let _ = helper.request(Request::Disconnect, false);
                self.close_helper();
                let _ = self.clear_vault();
            }
            normalized
        })();
        self.apply(generation, &result, method)?;
        if matches!(method, Request::Connect) {
            result.map_err(|error| error.message.to_owned())?;
        }
        Ok(self.snapshot(remember))
    }

    pub(crate) fn connect(&self, remember: bool) -> Result<Value, String> {
        self.update(Request::Connect, remember)
    }

    pub(crate) fn resume(&self, allow_remember: bool) -> Value {
        if allow_remember && regular_file(&self.vault(), 32_768) && self.available() {
            return self
                .update(Request::Resume, true)
                .unwrap_or_else(|_| self.snapshot(true));
        }
        self.snapshot(allow_remember)
    }

    pub(crate) fn refresh(&self, allow_remember: bool) -> Value {
        if self.state.lock().is_ok_and(|state| state.checked_at != 0) {
            let refreshed = self
                .update(Request::Token, allow_remember)
                .unwrap_or_else(|_| self.snapshot(allow_remember));
            let failed = refreshed["connected"] != true
                || !refreshed["error"].as_str().unwrap_or("").is_empty();
            if failed && allow_remember {
                self.resume(true)
            } else {
                refreshed
            }
        } else {
            self.resume(allow_remember)
        }
    }

    pub(crate) fn disconnect(&self) -> Result<Value, String> {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let active = self.helper.lock().ok().and_then(|helper| helper.clone());
        let operation = self.operation.try_lock();
        let revoked = active.as_ref().is_none_or(|helper| {
            operation.is_ok() && helper.request(Request::Disconnect, false).is_ok()
        });
        self.close_helper();
        let mut state = self.state.lock().map_err(|_| BUSY)?;
        *state = State::default();
        if !revoked {
            state.error = "Disconnected on this computer. You can also remove Orbit from Discord’s Authorized Apps.".into();
        }
        drop(state);
        self.clear_vault()?;
        Ok(self.snapshot(false))
    }

    pub(crate) fn forget(&self) -> Result<(), String> {
        let operation = self.operation.try_lock();
        if operation.is_ok() {
            let active = self.helper.lock().ok().and_then(|helper| helper.clone());
            if active.is_some_and(|child| child.request(Request::Forget, false).is_err()) {
                self.stop();
            }
        } else {
            self.stop();
        }
        self.clear_vault()
    }

    pub(crate) fn pause(&self) {
        self.stop();
        if let Ok(mut state) = self.state.lock() {
            state.error = "Discord friends are paused in Offline mode.".into();
        }
    }

    pub(crate) fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.close_helper();
        if let Ok(mut state) = self.state.lock() {
            *state = State::default();
        }
    }
}

#[cfg(not(windows))]
mod rpc {
    use super::*;
    pub(super) fn friends(_: &str) -> Result<(Vec<Value>, Value), &'static str> {
        Err(CLIENT_UNAVAILABLE)
    }
}

#[cfg(windows)]
mod rpc {
    use super::*;
    use std::{
        ffi::c_void,
        fs::{File, OpenOptions},
        os::windows::{
            fs::OpenOptionsExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
        },
        ptr::{null, null_mut},
    };

    const APPLICATION_ID: &str = "1562367343601123348";
    const IO_PENDING: i32 = 997;
    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_TIMEOUT: u32 = 258;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
    const SECURITY_SQOS_PRESENT: u32 = 0x0010_0000;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        event: RawHandle,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateEventW(
            attributes: *mut c_void,
            manual: i32,
            initial: i32,
            name: *const u16,
        ) -> RawHandle;
        fn ReadFile(
            file: RawHandle,
            buffer: *mut u8,
            size: u32,
            count: *mut u32,
            overlap: *mut Overlapped,
        ) -> i32;
        fn WriteFile(
            file: RawHandle,
            buffer: *const u8,
            size: u32,
            count: *mut u32,
            overlap: *mut Overlapped,
        ) -> i32;
        fn GetOverlappedResult(
            file: RawHandle,
            overlap: *mut Overlapped,
            count: *mut u32,
            wait: i32,
        ) -> i32;
        fn CancelIoEx(file: RawHandle, overlap: *mut Overlapped) -> i32;
        fn WaitForSingleObject(handle: RawHandle, milliseconds: u32) -> u32;
        fn GetNamedPipeServerProcessId(pipe: RawHandle, process: *mut u32) -> i32;
        fn OpenProcess(access: u32, inherit: i32, process: u32) -> RawHandle;
        fn QueryFullProcessImageNameW(
            process: RawHandle,
            flags: u32,
            name: *mut u16,
            size: *mut u32,
        ) -> i32;
    }

    /// Check the pipe server's Windows process image before forwarding an authorization token.
    fn discord_process(pipe: &File) -> bool {
        let mut pid = 0;
        // SAFETY: the pipe handle is live and each pointer addresses initialized writable storage.
        unsafe {
            if GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) == 0 {
                return false;
            }
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return false;
            }
            let process = OwnedHandle::from_raw_handle(process);
            let mut image = vec![0u16; 32_768];
            let mut count = image.len() as u32;
            if QueryFullProcessImageNameW(
                process.as_raw_handle(),
                0,
                image.as_mut_ptr(),
                &mut count,
            ) == 0
            {
                return false;
            }
            let image = String::from_utf16_lossy(&image[..count as usize]);
            let name = image
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            matches!(
                name.as_str(),
                "discord.exe" | "discordptb.exe" | "discordcanary.exe" | "discorddevelopment.exe"
            )
        }
    }

    fn transfer(
        file: &File,
        until: Instant,
        start: impl FnOnce(RawHandle, *mut u32, *mut Overlapped) -> i32,
    ) -> io::Result<usize> {
        let now = Instant::now();
        if now >= until {
            return Err(io::ErrorKind::TimedOut.into());
        }
        // SAFETY: the event has no external pointers and is owned by this call.
        let event = unsafe { CreateEventW(null_mut(), 1, 0, null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a successful CreateEventW returns an owned event handle.
        let event = unsafe { OwnedHandle::from_raw_handle(event) };
        let mut overlap = Overlapped {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            event: event.as_raw_handle(),
        };
        let handle = file.as_raw_handle();
        let mut count = 0;
        if start(handle, &mut count, &mut overlap) != 0 {
            return Ok(count as usize);
        }
        let failure = io::Error::last_os_error();
        if failure.raw_os_error() != Some(IO_PENDING) {
            return Err(failure);
        }
        let timeout = until
            .saturating_duration_since(Instant::now())
            .as_millis()
            .max(1) as u32;
        // SAFETY: on timeout, cancel and wait for completion before returning stack storage or the caller's buffer.
        unsafe {
            match WaitForSingleObject(event.as_raw_handle(), timeout) {
                WAIT_OBJECT_0 => {
                    if GetOverlappedResult(handle, &mut overlap, &mut count, 0) == 0 {
                        Err(io::Error::last_os_error())
                    } else {
                        Ok(count as usize)
                    }
                }
                status => {
                    let failure = if status == WAIT_TIMEOUT {
                        io::ErrorKind::TimedOut.into()
                    } else {
                        io::Error::last_os_error()
                    };
                    let _ = CancelIoEx(handle, &mut overlap);
                    let _ = GetOverlappedResult(handle, &mut overlap, &mut count, 1);
                    Err(failure)
                }
            }
        }
    }

    fn read_exact(file: &File, mut bytes: &mut [u8], until: Instant) -> io::Result<()> {
        while !bytes.is_empty() {
            // SAFETY: transfer keeps the buffer live until the overlapped request completes.
            let count = transfer(file, until, |handle, count, overlap| unsafe {
                ReadFile(
                    handle,
                    bytes.as_mut_ptr(),
                    bytes.len() as u32,
                    count,
                    overlap,
                )
            })?;
            if count == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            bytes = &mut bytes[count..];
        }
        Ok(())
    }

    fn send(file: &File, op: u32, payload: &[u8], until: Instant) -> Result<(), &'static str> {
        if payload.len() > MAX_RESPONSE {
            return Err(INVALID_REPLY);
        }
        let mut packet = Vec::with_capacity(8 + payload.len());
        packet.extend(op.to_le_bytes());
        packet.extend((payload.len() as u32).to_le_bytes());
        packet.extend(payload);
        let mut bytes = packet.as_slice();
        while !bytes.is_empty() {
            // SAFETY: transfer keeps the packet live until the overlapped request completes.
            let count = transfer(file, until, |handle, count, overlap| unsafe {
                WriteFile(handle, bytes.as_ptr(), bytes.len() as u32, count, overlap)
            })
            .map_err(|_| CONNECTION_CLOSED)?;
            if count == 0 {
                return Err(CONNECTION_CLOSED);
            }
            bytes = &bytes[count..];
        }
        Ok(())
    }

    fn receive(
        file: &File,
        until: Instant,
        matches: impl Fn(&Value) -> bool,
    ) -> Result<Value, &'static str> {
        for _ in 0..64 {
            let mut header = [0u8; 8];
            read_exact(file, &mut header, until).map_err(|error| {
                if error.kind() == io::ErrorKind::TimedOut {
                    "Discord did not respond. Try again."
                } else {
                    CONNECTION_CLOSED
                }
            })?;
            let op = u32::from_le_bytes(header[..4].try_into().unwrap());
            let size = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
            if op > 4 || size > MAX_RESPONSE {
                return Err(INVALID_REPLY);
            }
            let mut payload = vec![0u8; size];
            read_exact(file, &mut payload, until).map_err(|_| CONNECTION_CLOSED)?;
            match op {
                1 => {
                    let value =
                        serde_json::from_slice::<Value>(&payload).map_err(|_| INVALID_REPLY)?;
                    if matches(&value) {
                        return Ok(value);
                    }
                }
                2 => return Err(CONNECTION_CLOSED),
                3 => send(file, 4, &payload, until)?,
                _ => {}
            }
        }
        Err(INVALID_REPLY)
    }

    fn open() -> Result<(File, String), &'static str> {
        let mut reached = false;
        for index in 0..10 {
            let server = format!(r"\\.\pipe\discord-ipc-{index}");
            let Ok(file) = OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                )
                .open(server)
            else {
                continue;
            };
            if !discord_process(&file) {
                continue;
            }
            reached = true;
            let until = Instant::now() + Duration::from_millis(1200);
            let hello = json!({"v":1,"client_id":APPLICATION_ID}).to_string();
            if send(&file, 0, hello.as_bytes(), until).is_err() {
                continue;
            }
            if let Ok(ready) = receive(&file, until, |message| message["evt"] == "READY")
                && let Some(user) = discord_id(&ready["data"]["user"]["id"])
            {
                return Ok((file, user.to_owned()));
            }
        }
        Err(if reached {
            "Discord’s desktop connection is not ready. Keep Discord open and try again shortly."
        } else {
            CLIENT_UNAVAILABLE
        })
    }

    fn request(file: &File, command: &'static str, args: Value) -> Result<Value, &'static str> {
        static NONCE: AtomicU64 = AtomicU64::new(1);
        let sequence = NONCE.fetch_add(1, Ordering::Relaxed) & 0xffff_ffff_ffff;
        let nonce = format!("{:08x}-0000-4000-8000-{sequence:012x}", std::process::id());
        let input = json!({"cmd":command,"args":args,"nonce":nonce}).to_string();
        let until = Instant::now() + Duration::from_secs(5);
        send(file, 1, input.as_bytes(), until)?;
        let mut reply = receive(file, until, |message| message["nonce"] == nonce)?;
        if reply["evt"] == "ERROR" {
            return Err(if command == "AUTHENTICATE" {
                "Discord did not accept the friends-only sign-in."
            } else {
                "Discord did not allow read-only friends access for Orbit."
            });
        }
        Ok(reply["data"].take())
    }

    pub(super) fn friends(token: &str) -> Result<(Vec<Value>, Value), &'static str> {
        let (file, client_user) = open()?;
        let auth = request(&file, "AUTHENTICATE", json!({"access_token":token}))?;
        if let Some(scopes) = auth["scopes"].as_array()
            && (!scopes.iter().all(Value::is_string)
                || !known_scopes(
                    scopes
                        .iter()
                        .map(|scope| scope.as_str().unwrap_or_default()),
                ))
        {
            return Err(SCOPE_ERROR);
        }
        if discord_id(&auth["user"]["id"]) != Some(client_user.as_str()) {
            return Err("Switch Discord to the account you connected, then try again.");
        }
        let now = now_ms();
        let identity = normalize_person(&auth["user"], &Value::Null, now).ok_or(INVALID_REPLY)?;
        let result = request(&file, "GET_RELATIONSHIPS", json!({}))?;
        let relationships = result["relationships"]
            .as_array()
            .filter(|rows| rows.len() <= 10_000)
            .ok_or(INVALID_REPLY)?;
        let people = relationships
            .iter()
            .filter(|row| row["type"] == 1)
            .filter_map(|row| normalize_person(&row["user"], &row["presence"], now))
            .map(|person| (person["id"].as_str().unwrap_or_default().to_owned(), person))
            .collect::<BTreeMap<_, _>>();
        Ok((people.into_values().collect(), identity))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_replies_are_bounded_and_match_the_request() {
        let mut lines =
            io::Cursor::new(b"{\"id\":1,\"ok\":true,\"data\":{\"connected\":false}}\n".to_vec());
        let line = read_line(&mut lines).unwrap().unwrap();
        assert_eq!(response(1, &line).ok(), Some(json!({"connected":false})));
        assert_eq!(response(2, &line).err().unwrap().message, INVALID_REPLY);
        assert!(read_line(&mut lines).unwrap().is_none());
        assert!(read_line(&mut io::Cursor::new(b"unterminated")).is_err());
        let mut oversized = io::Cursor::new(vec![b'a'; MAX_RESPONSE + 2]);
        assert_eq!(
            read_line(&mut oversized).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(oversized.position(), (MAX_RESPONSE + 1) as u64);
    }

    #[test]
    fn scope_and_presence_accept_only_expected_data() {
        assert!(known_scopes(["openid", "identify", "relationships.read"]));
        assert!(!known_scopes([
            "identify",
            "relationships.read",
            "activity.read"
        ]));
        assert!(!known_scopes(["relationships.read"]));
        let person = normalize_person(
            &json!({"id":"123456789012345678","username":"friend","avatar":"1234567890abcdef","token":"must-not-leak"}),
            &json!({"status":"dnd","activities":[{"name":"private"}]}), 100
        ).unwrap();
        assert_eq!(person["state"], "busy");
        assert_eq!(person["activity"], Value::Null);
        assert!(person.get("token").is_none());
        assert!(
            person["avatar"]
                .as_str()
                .unwrap()
                .starts_with("https://cdn.discordapp.com/avatars/")
        );
    }
}

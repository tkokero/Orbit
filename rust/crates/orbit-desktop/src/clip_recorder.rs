use serde_json::{Value, json};
use std::path::Path;

pub struct GameCapture {
    pub id: String,
    pub title: String,
    pub source_id: String,
}

#[cfg(windows)]
pub use native::{Recorder, SourceItem, resolve};

#[cfg(not(windows))]
#[derive(Default)]
pub struct Recorder;

#[cfg(not(windows))]
impl Recorder {
    pub fn status(&self, folder: &Path, settings: &Value, _: bool) -> Value {
        json!({"supported":false,"sourceDiscovery":false,"phase":"off","armed":false,"settings":settings,"folder":folder})
    }
    pub fn tick(
        &self,
        folder: &Path,
        settings: &Value,
        _: Option<&GameCapture>,
        smoke: bool,
    ) -> Value {
        self.status(folder, settings, smoke)
    }
    pub fn arm(&self, _: &Path, _: &Value, _: bool) -> Result<Value, String> {
        Err("Recording is available on Windows.".into())
    }
    pub fn start(&self, _: &Path, _: &Value, _: &str, _: bool) -> Result<Value, String> {
        Err("Recording is available on Windows.".into())
    }
    pub fn save(&self, _: &Path, _: &Value, _: bool) -> Result<Value, String> {
        Err("Recording is available on Windows.".into())
    }
    pub fn stop(&self, folder: &Path, settings: &Value, smoke: bool) -> Result<Value, String> {
        Ok(self.status(folder, settings, smoke))
    }
    pub fn shutdown(&self) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::{capture_audio::NativeAudio, capture_encoder::Encoder, clip_capture};
    use std::{
        collections::VecDeque,
        fs::{self, File, OpenOptions},
        io::Write,
        os::windows::{ffi::OsStrExt, fs::MetadataExt},
        path::PathBuf,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicU64, Ordering},
        },
        thread,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };
    use windows::{
        Foundation::TimeSpan,
        Media::{
            Editing::{MediaClip, MediaComposition, MediaTrimmingPreference},
            Transcoding::TranscodeFailureReason,
        },
        Storage::StorageFile,
        Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        core::HSTRING,
    };
    use windows_capture::{
        capture::{CaptureControl, Context, GraphicsCaptureApiHandler},
        frame::Frame,
        graphics_capture_api::{GraphicsCaptureApi, InternalCaptureControl},
        monitor::Monitor,
        settings::{
            ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
            GraphicsCaptureItemType, MinimumUpdateIntervalSettings, SecondaryWindowSettings,
            Settings,
        },
        window::Window,
    };
    use windows_sys::Win32::{
        Graphics::Gdi::{GetMonitorInfoW, MONITORINFO},
        Storage::FileSystem::MoveFileW,
        UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindowVisible,
            WS_EX_TOOLWINDOW,
        },
    };

    const SEGMENT_SECONDS: u64 = 8;
    const GIB: u64 = 1_073_741_824;
    const MIN_FREE: u64 = 128 * 1024 * 1024;
    static UNIQUE: AtomicU64 = AtomicU64::new(0);
    type CaptureResult<T> = Result<T, String>;

    pub enum SourceItem {
        Display(Monitor),
        Window(Window),
    }

    pub fn resolve(id: &str) -> CaptureResult<(SourceItem, String, Option<u32>)> {
        let parts: Vec<_> = id.split(':').collect();
        let missing =
            "The selected capture source is unavailable. Refresh the list and choose it again.";
        match parts.as_slice() {
            ["window", handle, pid] => {
                let handle = usize::from_str_radix(handle, 16)
                    .ok()
                    .filter(|value| *value != 0)
                    .ok_or(missing)? as *mut _;
                let pid = pid
                    .parse::<u32>()
                    .ok()
                    .filter(|pid| *pid != 0 && *pid != std::process::id())
                    .ok_or(missing)?;
                let mut actual = 0;
                if unsafe { GetWindowThreadProcessId(handle, &mut actual) } == 0
                    || actual != pid
                    || unsafe { IsWindowVisible(handle) } == 0
                    || unsafe { GetWindowLongPtrW(handle, GWL_EXSTYLE) } & WS_EX_TOOLWINDOW as isize
                        != 0
                {
                    return Err(missing.into());
                }
                let window = Window::from_raw_hwnd(handle);
                let title = window.title().map_err(|_| missing)?;
                if title.trim().is_empty() {
                    return Err(missing.into());
                }
                Ok((
                    SourceItem::Window(window),
                    title.trim().chars().take(200).collect(),
                    Some(pid),
                ))
            }
            ["screen", index, x, y] => {
                let index = index.parse::<usize>().map_err(|_| missing)?;
                let x = x.parse::<i32>().map_err(|_| missing)?;
                let y = y.parse::<i32>().map_err(|_| missing)?;
                // Tauri and Windows Graphics Capture can enumerate displays in different orders.
                let mut matching = Monitor::enumerate()
                    .map_err(|_| missing)?
                    .into_iter()
                    .filter(|monitor| {
                        let mut info = MONITORINFO {
                            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                            ..Default::default()
                        };
                        (unsafe { GetMonitorInfoW(monitor.as_raw_hmonitor(), &mut info) != 0 })
                            && info.rcMonitor.left == x
                            && info.rcMonitor.top == y
                    });
                let monitor = matching.next().ok_or(missing)?;
                if matching.next().is_some() {
                    return Err(missing.into());
                }
                Ok((
                    SourceItem::Display(monitor),
                    format!("Display {}", index.saturating_add(1)),
                    None,
                ))
            }
            _ => Err("Choose a capture source first.".into()),
        }
    }

    fn io(error: std::io::Error) -> String {
        format!("Could not write the recording: {error}")
    }

    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    }

    fn nonce() -> String {
        format!(
            "{}-{}-{}",
            now_ms(),
            std::process::id(),
            UNIQUE.fetch_add(1, Ordering::Relaxed)
        )
    }

    fn check_dir(path: &Path) -> CaptureResult<()> {
        let meta = fs::symlink_metadata(path).map_err(io)?;
        if meta.is_dir() && meta.file_attributes() & 0x400 == 0 {
            Ok(())
        } else {
            Err("Choose a recordings folder without a link or reparse point.".into())
        }
    }

    fn ensure_dir(path: &Path) -> CaptureResult<()> {
        match fs::create_dir(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => check_dir(path),
            Err(error) => Err(io(error)),
        }
    }

    struct Workspace {
        path: PathBuf,
        seq: AtomicU64,
    }

    impl Workspace {
        fn new(folder: &Path) -> CaptureResult<Arc<Self>> {
            if !folder.is_absolute() {
                return Err("Choose an absolute recordings folder.".into());
            }
            ensure_dir(folder)?;
            let details = folder.join(".orbit");
            ensure_dir(&details)?;
            let path = details.join(format!("rust-capture-{}", nonce()));
            fs::create_dir(&path).map_err(io)?;
            Ok(Arc::new(Self {
                path,
                seq: AtomicU64::new(0),
            }))
        }

        fn video(self: &Arc<Self>) -> Temp {
            let index = self.seq.fetch_add(1, Ordering::Relaxed);
            Temp {
                path: self.path.join(format!("{index}.mp4")),
                _dir: Arc::clone(self),
                keep: AtomicBool::new(false),
            }
        }
    }

    impl Drop for Workspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir(&self.path);
        }
    }

    struct Temp {
        path: PathBuf,
        _dir: Arc<Workspace>,
        keep: AtomicBool,
    }

    impl Temp {
        fn bytes(&self) -> u64 {
            fs::metadata(&self.path).map_or(0, |meta| meta.len())
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            if !self.keep.load(Ordering::Relaxed) {
                let _ = fs::remove_file(&self.path);
            }
        }
    }

    struct Segment {
        video: Temp,
        seconds: f64,
        bytes: u64,
        width: u32,
        height: u32,
    }

    struct Part {
        video: Temp,
        encoder: Encoder,
        started: Instant,
        width: u32,
        height: u32,
    }

    struct Frames {
        settings: Value,
        audio: Arc<Mutex<NativeAudio>>,
        work: Arc<Workspace>,
        part: Option<Part>,
        error: Option<String>,
        closed: bool,
        paused: bool,
    }

    impl Frames {
        fn start_part(&mut self, width: u32, height: u32) -> CaptureResult<&Encoder> {
            let video = self.work.video();
            let encoder = Encoder::start(
                &video.path,
                width,
                height,
                &self.settings,
                Arc::clone(&self.audio),
            )?;
            self.part = Some(Part {
                video,
                encoder,
                started: Instant::now(),
                width,
                height,
            });
            self.part
                .as_ref()
                .map(|part| &part.encoder)
                .ok_or_else(|| "The recording encoder did not initialize.".into())
        }
    }

    struct Handler(Arc<Mutex<Frames>>);

    impl GraphicsCaptureApiHandler for Handler {
        type Flags = Arc<Mutex<Frames>>;
        type Error = String;

        fn new(context: Context<Self::Flags>) -> CaptureResult<Self> {
            Ok(Self(context.flags))
        }

        fn on_frame_arrived(
            &mut self,
            frame: &mut Frame<'_>,
            control: InternalCaptureControl,
        ) -> CaptureResult<()> {
            let mut frames = self
                .0
                .lock()
                .map_err(|_| "The recorder became unavailable.")?;
            if frames.paused || frames.error.is_some() {
                return Ok(());
            }
            let (width, height) = (frame.width(), frame.height());
            if width < 2 || height < 2 {
                return Ok(());
            }
            let result = (|| {
                if frames.part.is_none() {
                    frames.start_part(width, height)?;
                }
                let Some(part) = frames.part.as_ref() else {
                    return Err("The recording encoder became unavailable.".into());
                };
                if (part.width, part.height) != (width, height) {
                    return Err(
                        "The source changed size. Start a new recording to use its new size."
                            .into(),
                    );
                }
                part.encoder.push_frame(frame)
            })();
            if let Err(error) = result {
                frames.error = Some(error);
                control.stop();
            }
            Ok(())
        }

        fn on_closed(&mut self) -> CaptureResult<()> {
            self.0
                .lock()
                .map_err(|_| "The recorder became unavailable.")?
                .closed = true;
            Ok(())
        }
    }

    fn capture<T>(
        item: T,
        frames: Arc<Mutex<Frames>>,
    ) -> CaptureResult<CaptureControl<Handler, String>>
    where
        T: TryInto<GraphicsCaptureItemType> + Send + 'static,
    {
        let border = if GraphicsCaptureApi::is_border_settings_supported().unwrap_or(false) {
            DrawBorderSettings::WithoutBorder
        } else {
            DrawBorderSettings::Default
        };
        Handler::start_free_threaded(Settings::new(
            item,
            CursorCaptureSettings::Default,
            border,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Default,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            frames,
        ))
        .map_err(|error| format!("Windows could not start capture: {error}"))
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Mode {
        Replay,
        Session,
    }

    impl Mode {
        fn default_for(settings: &Value) -> Self {
            if settings["recordingMode"] == "session" {
                Self::Session
            } else {
                Self::Replay
            }
        }

        fn name(self) -> &'static str {
            match self {
                Self::Replay => "replay",
                Self::Session => "session",
            }
        }
    }

    fn replay_span(settings: &Value) -> f64 {
        settings["seconds"].as_u64().unwrap_or(30).clamp(15, 120) as f64
    }

    fn game_mode(settings: &Value, id: &str) -> Option<Mode> {
        match settings["gameRules"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|rule| rule["id"] == id)
            .and_then(|rule| rule["mode"].as_str())
        {
            Some("skip") => None,
            Some("session") => Some(Mode::Session),
            Some("replay") => Some(Mode::Replay),
            _ => Some(Mode::default_for(settings)),
        }
    }

    fn check_quota(
        folder: &Path,
        settings: &Value,
        active: u64,
        write: u64,
        mode: Mode,
    ) -> CaptureResult<()> {
        let storage = clip_capture::storage(folder)?;
        let existing = storage["bytes"].as_u64().unwrap_or(0);
        let free = storage["free"].as_u64().unwrap_or(0);
        let limit = settings["libraryLimitGB"]
            .as_u64()
            .unwrap_or(0)
            .saturating_mul(GIB);
        let session_limit = settings["maxSessionGB"]
            .as_u64()
            .unwrap_or(20)
            .saturating_mul(GIB);
        if (limit > 0 && existing.saturating_add(active).saturating_add(write) >= limit)
            || (mode == Mode::Session && active >= session_limit)
        {
            return Err("The recording reached its storage limit.".into());
        }
        if free < MIN_FREE.saturating_add(write) {
            return Err("The recordings drive is low on free space.".into());
        }
        Ok(())
    }

    struct Run {
        folder: PathBuf,
        source_id: String,
        source: String,
        game: Option<(String, String)>,
        mode: Mode,
        settings: Value,
        frames: Arc<Mutex<Frames>>,
        capture: Option<CaptureControl<Handler, String>>,
        segments: VecDeque<Arc<Segment>>,
        bookmarks: Vec<Value>,
        began: Instant,
        quota: Instant,
    }

    impl Run {
        fn start(
            folder: &Path,
            settings: &Value,
            source_id: &str,
            game: Option<&GameCapture>,
            mode: Mode,
        ) -> CaptureResult<Self> {
            let (item, source, pid) = resolve(source_id)?;
            let mut settings = settings.clone();
            settings["recordingMode"] = json!(mode.name());
            check_quota(folder, &settings, 0, 0, mode)?;
            let work = Workspace::new(folder)?;
            let audio = Arc::new(Mutex::new(NativeAudio::start(&settings, pid)?));
            let frames = Arc::new(Mutex::new(Frames {
                settings: settings.clone(),
                work,
                audio,
                part: None,
                error: None,
                closed: false,
                paused: false,
            }));
            let handle = match item {
                SourceItem::Display(item) => capture(item, Arc::clone(&frames))?,
                SourceItem::Window(item) => capture(item, Arc::clone(&frames))?,
            };
            let began = Instant::now();
            Ok(Self {
                folder: folder.to_path_buf(),
                source_id: source_id.into(),
                source,
                game: game.map(|game| (game.id.clone(), game.title.clone())),
                mode,
                settings,
                frames,
                capture: Some(handle),
                segments: VecDeque::new(),
                bookmarks: Vec::new(),
                began,
                quota: began + Duration::from_secs(5),
            })
        }

        fn metrics(&self) -> (f64, u64) {
            let (mut seconds, mut bytes) =
                self.segments
                    .iter()
                    .fold((0.0, 0u64), |(seconds, bytes), segment| {
                        (
                            seconds + segment.seconds,
                            bytes.saturating_add(segment.bytes),
                        )
                    });
            if let Some(part) = self.frames.lock().unwrap_or_else(|p| p.into_inner()).part.as_ref() {
                seconds += part.started.elapsed().as_secs_f64();
                bytes = bytes.saturating_add(part.video.bytes());
            }
            (seconds, bytes)
        }

        fn warnings(&self) -> Vec<String> {
            let frames = self.frames.lock().unwrap_or_else(|p| p.into_inner());
            let mut warnings = frames.audio.lock().unwrap_or_else(|p| p.into_inner()).warnings();
            if let Some(part) = &frames.part {
                for warning in part.encoder.warnings() {
                    if !warnings.contains(&warning) {
                        warnings.push(warning);
                    }
                }
            }
            warnings
        }

        fn finish_part(&mut self) -> CaptureResult<()> {
            let Some(part) = self.frames.lock().unwrap_or_else(|p| p.into_inner()).part.take() else {
                return Ok(());
            };
            self.seal_part(part)
        }

        fn seal_part(&mut self, part: Part) -> CaptureResult<()> {
            let seconds = part.started.elapsed().as_secs_f64();
            if let Err(error) = part.encoder.finish() {
                if self.mode == Mode::Session && part.video.bytes() > 0 {
                    part.video.keep.store(true, Ordering::Relaxed);
                    return Err(format!(
                        "{error} Interrupted session data was retained in {}.",
                        part.video.path.display()
                    ));
                }
                return Err(error);
            }
            let bytes = part.video.bytes();
            if bytes == 0 {
                return Err("The source did not produce a playable recording.".into());
            }
            self.segments.push_back(Arc::new(Segment {
                seconds,
                bytes,
                video: part.video,
                width: part.width,
                height: part.height,
            }));
            Ok(())
        }

        fn rotate(&mut self, force: bool) -> CaptureResult<()> {
            let (part, restarted) =
                {
                    let mut frames = self.frames.lock().unwrap_or_else(|p| p.into_inner());
                    let Some(old) = frames.part.as_ref().filter(|part| {
                        force || part.started.elapsed().as_secs() >= SEGMENT_SECONDS
                    }) else {
                        return Ok(());
                    };
                    let Some(image) = old.encoder.snapshot() else {
                        return Ok(());
                    };
                    let (width, height) = (old.width, old.height);
                    let Some(part) = frames.part.take() else {
                        return Ok(());
                    };
                    let restarted = if frames.closed {
                        Ok(())
                    } else {
                        frames
                            .start_part(width, height)
                            .map(|encoder| encoder.seed(image))
                    };
                    // Start the next encoder before waiting for the old MP4 footer.
                    // WGC callbacks continue to feed the new part while it finalizes.
                    part.encoder.request_stop();
                    (part, restarted)
                };
            self.seal_part(part)?;
            restarted?;
            let mut seconds: f64 = self.segments.iter().map(|segment| segment.seconds).sum();
            while let Some(first) = self.segments.front() {
                if seconds - first.seconds < replay_span(&self.settings) {
                    break;
                }
                seconds -= first.seconds;
                self.segments.pop_front();
            }
            Ok(())
        }

        fn check(&mut self, pending: &[Arc<Segment>]) -> CaptureResult<bool> {
            {
                let frames = self.frames.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(error) = &frames.error {
                    return Err(error.clone());
                }
                if let Some(part) = &frames.part {
                    if let Some(error) = part.encoder.has_failed() {
                        return Err(error);
                    }
                } else if self.segments.is_empty() && self.began.elapsed().as_secs() > 8 {
                    return Err("The source has not produced a frame. Restore the selected window or choose another source.".into());
                }
                if frames.closed
                    || self
                        .capture
                        .as_ref()
                        .is_some_and(CaptureControl::is_finished)
                {
                    return Ok(false);
                }
            }
            if self.mode == Mode::Replay {
                self.rotate(false)?;
            }
            if Instant::now() >= self.quota {
                self.quota = Instant::now() + Duration::from_secs(5);
                let (retained, reserve) =
                    pending
                        .iter()
                        .fold((0u64, 0u64), |(retained, reserve), segment| {
                            let outside_buffer =
                                !self.segments.iter().any(|item| Arc::ptr_eq(item, segment));
                            let retained = if outside_buffer {
                                retained.saturating_add(segment.bytes)
                            } else {
                                retained
                            };
                            (retained, reserve.saturating_add(segment.bytes))
                        });
                check_quota(
                    &self.folder,
                    &self.settings,
                    self.metrics().1.saturating_add(retained),
                    reserve,
                    self.mode,
                )?;
            }
            Ok(true)
        }

        fn finish_capture(&mut self) -> CaptureResult<()> {
            self.frames.lock().unwrap_or_else(|p| p.into_inner()).paused = true;
            let capture_result = self.capture.take().map_or(Ok(()), |capture| {
                let result = if capture.is_finished() {
                    capture.wait()
                } else {
                    capture.stop()
                };
                result.map_err(|error| format!("Windows ended capture unexpectedly: {error}"))
            });
            let result = self.finish_part();
            self.frames.lock().unwrap_or_else(|p| p.into_inner()).audio.lock().unwrap_or_else(|p| p.into_inner()).stop();
            result.and(capture_result)
        }

        fn job(&self) -> Publish {
            Publish {
                folder: self.folder.clone(),
                mode: self.mode,
                segments: self.segments.iter().cloned().collect(),
                settings: self.settings.clone(),
                source: self.source.clone(),
                game: self.game.clone(),
                bookmarks: self.bookmarks.clone(),
                work: Arc::clone(&self.frames.lock().unwrap_or_else(|p| p.into_inner()).work),
            }
        }
    }

    impl Drop for Run {
        fn drop(&mut self) {
            if self.capture.is_some() {
                let _ = self.finish_capture();
                // Orderly app shutdown still preserves a completed full session.
                if self.mode == Mode::Session && !self.segments.is_empty() {
                    let _ = self.job().save();
                }
            }
        }
    }

    struct Publish {
        folder: PathBuf,
        mode: Mode,
        settings: Value,
        segments: Vec<Arc<Segment>>,
        source: String,
        game: Option<(String, String)>,
        bookmarks: Vec<Value>,
        work: Arc<Workspace>,
    }

    fn file_name(title: &str) -> String {
        title
            .chars()
            .filter(|character| {
                !character.is_control()
                    && !matches!(
                        *character,
                        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                    )
            })
            .take(70)
            .collect::<String>()
            .trim_matches(|character: char| character == '.' || character.is_whitespace())
            .to_owned()
    }

    fn move_new(source: &Path, destination: &Path) -> CaptureResult<()> {
        // std::fs supports long Windows paths. Use the same verbatim form
        // for MoveFileW, which we need for atomic publication without replacing a clip.
        let source = fs::canonicalize(source).map_err(io)?;
        let parent = destination.parent().ok_or("The recording folder is missing.")?;
        let name = destination.file_name().ok_or("The recording filename is missing.")?;
        let destination = fs::canonicalize(parent).map_err(io)?.join(name);
        let wide = |path: &Path| {
            path.as_os_str()
                .encode_wide()
                .chain([0])
                .collect::<Vec<_>>()
        };
        if unsafe { MoveFileW(wide(&source).as_ptr(), wide(&destination).as_ptr()) } == 0 {
            return Err(io(std::io::Error::last_os_error()));
        }
        Ok(())
    }

    fn clip_file(path: &Path) -> windows::core::Result<StorageFile> {
        StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()
    }

    struct WinRt {
        uninitialize: bool,
    }

    impl WinRt {
        fn init() -> windows::core::Result<Self> {
            match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
                Ok(()) => Ok(Self { uninitialize: true }),
                Err(error) if error.code() == windows::core::HRESULT(0x80010106_u32 as i32) => {
                    Ok(Self { uninitialize: false })
                }
                Err(error) => Err(error),
            }
        }
    }

    impl Drop for WinRt {
        fn drop(&mut self) {
            if self.uninitialize {
                unsafe { RoUninitialize() };
            }
        }
    }

    fn compose(
        segments: &[Arc<Segment>],
        output: &Path,
        settings: &Value,
        span: f64,
    ) -> CaptureResult<f64> {
        let render = || -> windows::core::Result<f64> {
            let _apartment = WinRt::init()?;
            let composition = MediaComposition::new()?;
            let clips = composition.Clips()?;
            let requested = (span * 10_000_000.0).round() as i64;
            let mut left = requested;
            let mut selected = Vec::new();
            for segment in segments.iter().rev() {
                let clip =
                    MediaClip::CreateFromFileAsync(&clip_file(&segment.video.path)?)?.join()?;
                let duration = clip.OriginalDuration()?.Duration;
                if duration <= 0 {
                    continue;
                }
                if duration > left {
                    clip.SetTrimTimeFromStart(TimeSpan {
                        Duration: duration - left,
                    })?;
                }
                selected.push(clip);
                left -= duration.min(left);
                if left == 0 {
                    break;
                }
            }
            for clip in selected.iter().rev() {
                clips.Append(clip)?;
            }
            let Some(last) = segments.last() else {
                return Err(windows::core::Error::new(
                    windows::core::HRESULT(0x80004005_u32 as i32),
                    "No clip segments to compose.",
                ));
            };
            let profile = crate::capture_encoder::profile(last.width, last.height, settings)
                .map_err(|error| {
                    windows::core::Error::new(windows::core::HRESULT(0x80004005_u32 as _), error)
                })?;
            let render = composition.RenderToFileWithProfileAsync(
                &clip_file(output)?,
                MediaTrimmingPreference::Precise,
                &profile,
            )?;
            let deadline = Instant::now() + Duration::from_secs(180);
            while render.Status()?.0 == 0 {
                if Instant::now() >= deadline {
                    let _ = render.Cancel();
                    return Err(windows::core::Error::new(
                        windows::core::HRESULT(0x800705b4_u32 as _),
                        "The replay render did not finish in time.",
                    ));
                }
                thread::sleep(Duration::from_millis(50));
            }
            let result = render.GetResults()?;
            if result != TranscodeFailureReason::None {
                return Err(windows::core::Error::new(
                    windows::core::HRESULT(0x80004005_u32 as _),
                    format!("Media Foundation returned {}", result.0),
                ));
            }
            Ok((requested - left) as f64 / 10_000_000.0)
        };
        render().map_err(|error| format!("Windows could not assemble the replay: {error}"))
    }

    fn assemble_replay(
        segments: &[Arc<Segment>],
        output: &Path,
        work: &Arc<Workspace>,
        settings: &Value,
    ) -> CaptureResult<f64> {
        let span = replay_span(settings);
        let head = work.video();
        let stitched = crate::replay_mp4::assemble(
            segments.iter().map(|segment| segment.video.path.as_path()),
            output,
            span,
            |index, seconds| {
                File::create(&head.path).ok()?;
                compose(&segments[index..=index], &head.path, settings, seconds).ok()?;
                Some(head.path.clone())
            },
        );
        if let Some(seconds) = stitched {
            return Ok(seconds);
        }
        File::create(output).map_err(io)?;
        compose(segments, output, settings, span)
    }

    impl Publish {
        fn save(self) -> CaptureResult<Value> {
            if self.mode == Mode::Session {
                let video = &self
                    .segments
                    .first()
                    .ok_or("There is no recorded video to save yet.")?
                    .video;
                video.keep.store(true, Ordering::Relaxed);
                return self.save_inner().map_err(|error| {
                    format!(
                        "{error} The session was retained in {}.",
                        video.path.display()
                    )
                });
            }
            self.save_inner()
        }

        fn save_inner(&self) -> CaptureResult<Value> {
            if self.segments.is_empty() {
                return Err("There is no recorded video to save yet.".into());
            }
            let bytes = self
                .segments
                .iter()
                .fold(0u64, |sum, segment| sum.saturating_add(segment.bytes));
            let mut seconds: f64 = self.segments.iter().map(|segment| segment.seconds).sum();
            let composed;
            let media = if self.mode == Mode::Replay
                && (self.segments.len() > 1 || seconds > replay_span(&self.settings))
            {
                check_quota(&self.folder, &self.settings, bytes, bytes, self.mode)?;
                composed = self.work.video();
                seconds = assemble_replay(&self.segments, &composed.path, &self.work, &self.settings)?;
                &composed
            } else if self.mode == Mode::Replay {
                // A saved replay must not move the original segment out of the rolling buffer.
                check_quota(&self.folder, &self.settings, bytes, bytes, self.mode)?;
                composed = self.work.video();
                fs::copy(&self.segments[0].video.path, &composed.path).map_err(io)?;
                &composed
            } else {
                &self.segments[0].video
            };
            if media.bytes() == 0 {
                return Err("Windows did not write a playable recording.".into());
            }
            if self.mode == Mode::Replay {
                check_quota(
                    &self.folder,
                    &self.settings,
                    bytes.saturating_add(media.bytes()),
                    0,
                    self.mode,
                )?;
            }
            let label = self.game.as_ref().map_or(&self.source, |(_, title)| title);
            let title = file_name(label);
            let title = if title.is_empty() {
                "Recording"
            } else {
                &title
            };
            let filename = format!("Orbit {title} {}.mp4", nonce());
            let details = self.folder.join(".orbit");
            check_dir(&self.folder)?;
            check_dir(&details)?;
            let destination = self.folder.join(&filename);
            let sidecar = details.join(format!("{filename}.json"));
            let temporary = self.work.path.join(format!("{filename}.json"));
            let mut metadata = json!({
                "name":filename,"createdAt":now_ms(),"kind":self.mode.name(),"gameId":self.game.as_ref().map(|(id, _)| id),
                "gameTitle":self.game.as_ref().map(|(_, title)| title),"source":self.source,"seconds":seconds,
                "bytes":media.bytes(),"bookmarks":self.bookmarks
            });
            {
                let mut file = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&temporary)
                    .map_err(io)?;
                if let Err(error) = file
                    .write_all(metadata.to_string().as_bytes())
                    .and_then(|_| file.sync_all())
                {
                    drop(file);
                    let _ = fs::remove_file(&temporary);
                    return Err(io(error));
                }
            }
            if let Err(error) = move_new(&temporary, &sidecar) {
                let _ = fs::remove_file(&temporary);
                return Err(error);
            }
            if let Err(error) = move_new(&media.path, &destination) {
                let _ = fs::remove_file(sidecar);
                return Err(error);
            }
            metadata["path"] = json!(destination);
            Ok(metadata)
        }
    }

    #[derive(Default)]
    struct State {
        armed: bool,
        active: Option<Run>,
        writing: u32,
        error: Option<String>,
        message: Option<String>,
        last_saved: Option<Value>,
        retry: Option<(String, Instant)>,
        pending_replay: Vec<Arc<Segment>>,
    }

    #[derive(Default)]
    pub struct Recorder(Mutex<State>);

    impl Recorder {
        pub fn wait_for_saves(&self) -> CaptureResult<()> {
            let deadline = Instant::now() + Duration::from_secs(190);
            while self.0.lock().unwrap_or_else(|p| p.into_inner()).writing > 0 {
                if Instant::now() >= deadline {
                    return Err("A clip is still being saved. Its staged files are retained in the recordings folder.".into());
                }
                thread::sleep(Duration::from_millis(20));
            }
            Ok(())
        }
        pub fn update_hotkeys(&self, save: &str, stop: &str) {
            if let Some(run) = self.0.lock().unwrap_or_else(|p| p.into_inner()).active.as_mut() {
                run.settings["saveHotkey"] = json!(save);
                run.settings["stopHotkey"] = json!(stop);
            }
        }
        fn allowed(smoke: bool) -> CaptureResult<()> {
            if smoke {
                Err("Recording is disabled in test runs.".into())
            } else {
                Ok(())
            }
        }

        fn snapshot(state: &State, folder: &Path, settings: &Value, smoke: bool) -> Value {
            let mut status = json!({
                "supported":!smoke,"sourceDiscovery":true,"phase":"off","armed":state.armed,
                "saving":state.writing>0,"folder":folder,"settings":settings,"seconds":0.0,"bytes":0,
                "message":"Clipping is off","saveHotkey":settings["saveHotkey"],
                "stopHotkey":settings["stopHotkey"],"lastSaved":state.last_saved
            });
            if let Some(run) = &state.active {
                let (seconds, bytes) = run.metrics();
                let warnings = run.warnings();
                let ready = run.frames.lock().unwrap_or_else(|p| p.into_inner()).part.is_some() || !run.segments.is_empty();
                status["phase"] = json!(if ready { "recording" } else { "starting" });
                status["options"] = json!({"recordingMode":run.mode.name()});
                status["source"] = json!(run.source);
                status["sourceId"] = json!(run.source_id);
                status["gameId"] = json!(run.game.as_ref().map(|(id, _)| id));
                status["gameTitle"] = json!(run.game.as_ref().map(|(_, title)| title));
                status["settings"] = run.settings.clone();
                status["seconds"] = json!(if run.mode == Mode::Replay {
                    seconds.min(replay_span(&run.settings))
                } else {
                    seconds
                });
                status["bytes"] = json!(bytes);
                status["bookmarks"] = json!(run.bookmarks.len());
                status["audioWarnings"] = json!(warnings);
                status["message"] = if state.writing != 0 {
                    json!("Saving clip…")
                } else if let Some(warning) = warnings.first() {
                    json!(warning)
                } else if let Some(message) = &state.message {
                    json!(message)
                } else if !ready {
                    json!("Waiting for the first capture frame…")
                } else if run.mode == Mode::Session {
                    json!("Recording session")
                } else {
                    json!(format!(
                        "Ready to save the last {:.0} seconds",
                        seconds.min(replay_span(&run.settings))
                    ))
                };
            } else if state.writing > 0 {
                status["phase"] = json!("stopping");
                status["message"] = json!("Saving recording…");
            } else if let Some(error) = &state.error {
                status["phase"] = json!("error");
                status["message"] = json!(error);
            } else if state.armed {
                status["phase"] = json!("waiting");
                status["message"] = json!("Waiting for a detected game window.");
            } else if let Some(message) = &state.message {
                status["message"] = json!(message);
            }
            status
        }

        pub fn status(&self, folder: &Path, settings: &Value, smoke: bool) -> Value {
            Self::snapshot(&self.0.lock().unwrap_or_else(|p| p.into_inner()), folder, settings, smoke)
        }

        pub fn arm(&self, folder: &Path, settings: &Value, smoke: bool) -> CaptureResult<Value> {
            Self::allowed(smoke)?;
            if settings["mode"] != "games" {
                return Err("Choose automatic game capture in recording settings.".into());
            }
            let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
            if state.active.is_some() || state.writing > 0 {
                return Err("Stop the current recording before arming game capture.".into());
            }
            check_quota(folder, settings, 0, 0, Mode::default_for(settings))?;
            state.armed = true;
            state.error = None;
            state.message = None;
            state.retry = None;
            Ok(Self::snapshot(&state, folder, settings, smoke))
        }

        pub fn start(
            &self,
            folder: &Path,
            settings: &Value,
            source_id: &str,
            smoke: bool,
        ) -> CaptureResult<Value> {
            Self::allowed(smoke)?;
            let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
            if state.active.is_some() || state.armed || state.writing > 0 {
                return Err("Stop the current recording before choosing a new source.".into());
            }
            if settings["mode"] != "source" {
                return Err("Choose manual source capture in recording settings.".into());
            }
            state.error = None;
            state.message = None;
            match Run::start(
                folder,
                settings,
                source_id,
                None,
                Mode::default_for(settings),
            ) {
                Ok(run) => state.active = Some(run),
                Err(error) => {
                    state.error = Some(error.clone());
                    return Err(error);
                }
            }
            Ok(Self::snapshot(&state, folder, settings, smoke))
        }

        pub fn save(&self, _: &Path, _: &Value, smoke: bool) -> CaptureResult<Value> {
            Self::allowed(smoke)?;
            let job = {
                let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
                if state.writing > 0 {
                    return Err("A clip is already being saved.".into());
                }
                let run = state
                    .active
                    .as_mut()
                    .ok_or("No game or source is being captured yet.")?;
                if run.mode == Mode::Session {
                    let (seconds, _) = run.metrics();
                    if seconds <= 0.0 {
                        return Err("Wait for the first frame before marking a moment.".into());
                    }
                    if run.bookmarks.len() >= 1000 {
                        return Err("This session already has 1,000 marked moments.".into());
                    }
                    run.bookmarks.push(json!({"seconds":seconds}));
                    let count = run.bookmarks.len();
                    state.message = Some(format!(
                        "Moment marked at {}:{:02}",
                        seconds as u64 / 60,
                        seconds as u64 % 60
                    ));
                    return Ok(json!({"bookmark":true,"seconds":seconds,"count":count}));
                }
                run.rotate(true)?;
                if run.segments.is_empty() {
                    return Err("Wait for the first frame before saving a replay.".into());
                }
                let job = run.job();
                state.pending_replay = job.segments.clone();
                state.writing += 1;
                state.message = None;
                job
            };
            self.publish(job)
        }

        fn publish(&self, job: Publish) -> CaptureResult<Value> {
            let mode = job.mode;
            let result = thread::spawn(move || job.save())
                .join()
                .map_err(|_| "Saving the recording stopped unexpectedly.".to_owned())
                .and_then(|value| value);
            let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
            state.writing -= 1;
            if mode == Mode::Replay {
                state.pending_replay.clear();
            }
            match result {
                Ok(item) => {
                    state.message = Some(
                        if item["kind"] == "session" {
                            "Session saved"
                        } else {
                            "Clip saved"
                        }
                        .into(),
                    );
                    state.last_saved = Some(item.clone());
                    Ok(item)
                }
                Err(error) => {
                    state.message = Some(error.clone());
                    if state.active.is_none() {
                        state.error = Some(error.clone());
                    }
                    Err(error)
                }
            }
        }

        fn finish_run(state: &mut State) -> CaptureResult<Option<Publish>> {
            let Some(mut run) = state.active.take() else {
                return Ok(None);
            };
            let result = run.finish_capture();
            if run.mode == Mode::Session && !run.segments.is_empty() {
                if let Err(error) = result {
                    state.error = Some(error);
                }
                state.writing += 1;
                return Ok(Some(run.job()));
            }
            result.map(|()| None)
        }

        pub fn stop(&self, folder: &Path, settings: &Value, smoke: bool) -> CaptureResult<Value> {
            if !smoke {
                self.shutdown()?;
            }
            Ok(self.status(folder, settings, smoke))
        }

        pub fn shutdown(&self) -> CaptureResult<()> {
            let job = {
                let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
                state.armed = false;
                state.retry = None;
                state.error = None;
                state.message = None;
                match Self::finish_run(&mut state) {
                    Ok(job) => job,
                    Err(error) => {
                        state.error = Some(error.clone());
                        return Err(error);
                    }
                }
            };
            if let Some(job) = job {
                self.publish(job)?;
            }
            Ok(())
        }

        pub fn tick(
            &self,
            folder: &Path,
            settings: &Value,
            game: Option<&GameCapture>,
            smoke: bool,
        ) -> Value {
            if smoke {
                return self.status(folder, settings, smoke);
            }
            let job = {
                let mut state = self.0.lock().unwrap_or_else(|p| p.into_inner());
                let next = if state.armed {
                    game.and_then(|game| game_mode(settings, &game.id).map(|mode| (game, mode)))
                } else {
                    None
                };
                let mut end = false;
                let State {
                    active,
                    pending_replay,
                    ..
                } = &mut *state;
                if let Some(run) = active {
                    let same_game = run.game.as_ref().is_none_or(|(id, _)| {
                        next.is_some_and(|(game, _)| {
                            game.id == *id && game.source_id == run.source_id
                        })
                    });
                    match run.check(pending_replay) {
                        Ok(live) => end = !live || !same_game,
                        Err(error) => {
                            end = true;
                            state.armed = false;
                            state.error = Some(error);
                        }
                    }
                }
                let job = if end {
                    match Self::finish_run(&mut state) {
                        Ok(job) => job,
                        Err(error) => {
                            state.error = Some(error);
                            None
                        }
                    }
                } else {
                    None
                };
                if state.armed && state.active.is_none() && state.writing == 0 {
                    if let Some((game, mode)) = next {
                        let retry = state.retry.as_ref().is_none_or(|(source, when)| {
                            source != &game.source_id || Instant::now() >= *when
                        });
                        if retry {
                            match Run::start(folder, settings, &game.source_id, Some(game), mode) {
                                Ok(run) => {
                                    state.active = Some(run);
                                    state.error = None;
                                    state.message = None;
                                    state.retry = None;
                                }
                                Err(error) => {
                                    state.error = Some(error);
                                    state.retry = Some((
                                        game.source_id.clone(),
                                        Instant::now() + Duration::from_secs(5),
                                    ));
                                }
                            }
                        }
                    } else {
                        state.retry = None;
                        state.error = None;
                    }
                }
                job
            };
            if let Some(job) = job {
                let _ = self.publish(job);
            }
            self.status(folder, settings, smoke)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn applies_per_game_recording_preferences() {
            let settings = json!({"recordingMode":"replay","gameRules":[
                {"id":"one","mode":"skip"},{"id":"two","mode":"session"}
            ]});
            assert_eq!(game_mode(&settings, "one"), None);
            assert_eq!(game_mode(&settings, "two"), Some(Mode::Session));
            assert_eq!(game_mode(&settings, "other"), Some(Mode::Replay));
        }

        #[test]
        fn fixture_cannot_record_a_real_monitor() {
            let recorder = Recorder::default();
            let folder = Path::new("unused");
            let settings = json!({"mode":"source"});
            assert!(
                recorder
                    .start(folder, &settings, "screen:0:0:0", true)
                    .is_err()
            );
            assert_eq!(recorder.tick(folder, &settings, None, true)["phase"], "off");
        }

        #[test]
        fn recording_titles_remove_windows_path_components() {
            assert_eq!(file_name(" ../Alien: Isolation? "), "Alien Isolation");
            assert_eq!(file_name(" ?* "), "");
        }

        #[test]
        #[ignore = "Runs generated Media Foundation encode/render steps without a capture source"]
        fn generated_replay_publishes_playable_media_and_metadata() {
            let root = std::env::temp_dir().join(format!("orbit-generated-replay-{}", nonce()));
            fs::create_dir(&root).unwrap();
            let work = Workspace::new(&root).unwrap();
            let segments = (0..2)
                .map(|_| {
                    let video = work.video();
                    crate::capture_encoder::fixture(&video.path).unwrap();
                    Arc::new(Segment {
                        bytes: video.bytes(),
                        video,
                        seconds: 1.5,
                        width: 320,
                        height: 180,
                    })
                })
                .collect();
            let settings = json!({"height":720,"fps":30,"seconds":15,"audio":true});
            let segments: Vec<Arc<Segment>> = segments;
            let paths = || segments.iter().map(|segment| segment.video.path.as_path());
            let fast = work.video();
            let slow = work.video();
            File::create(&slow.path).unwrap();
            let start = Instant::now();
            let precise = compose(&segments, &slow.path, &settings, 15.0).unwrap();
            let slow_time = start.elapsed();
            let start = Instant::now();
            let copied = crate::replay_mp4::assemble(paths(), &fast.path, 15.0, |_, _| {
                panic!("whole segments must not need an encode")
            }).expect("Windows capture fixtures should use stream copying");
            eprintln!("Whole-segment save: {:?} copied, {:?} Windows renderer", start.elapsed(), slow_time);
            assert!((copied - precise).abs() < 0.04);
            let trimmed = work.video();
            let precise_trimmed = work.video();
            let head = work.video();
            File::create(&precise_trimmed.path).unwrap();
            let start = Instant::now();
            let baseline_trim = compose(&segments, &precise_trimmed.path, &settings, 2.4).unwrap();
            let baseline_time = start.elapsed();
            let start = Instant::now();
            let copied_trim = crate::replay_mp4::assemble(paths(), &trimmed.path, 2.4, |index, seconds| {
                File::create(&head.path).ok()?;
                compose(&segments[index..=index], &head.path, &settings, seconds).ok()?;
                Some(head.path.clone())
            });
            eprintln!("Trimmed save: {:?} opening cut only, {:?} Windows renderer", start.elapsed(), baseline_time);
            if let Some(directory) = std::env::var_os("ORBIT_REPLAY_TEST_OUTPUT") {
                let directory = PathBuf::from(directory);
                for (source, filename) in [
                    (&segments[0].video.path, "input.mp4"),
                    (&head.path, "head.mp4"),
                    (&fast.path, "stitched.mp4"),
                    (&trimmed.path, "trimmed.mp4"),
                    (&slow.path, "baseline.mp4"),
                    (&precise_trimmed.path, "baseline-trimmed.mp4"),
                ] {
                    if source.is_file() {
                        fs::copy(source, directory.join(filename)).unwrap();
                    }
                }
            }
            assert_eq!(copied_trim, Some(baseline_trim));
            let _apartment = WinRt::init().unwrap();
            let duration = |path: &Path| {
                MediaClip::CreateFromFileAsync(&clip_file(path).unwrap()).unwrap().join().unwrap()
                    .OriginalDuration().unwrap().Duration as f64 / 10_000_000.0
            };
            assert!((duration(&trimmed.path) - 2.4).abs() < 0.04);
            assert!((duration(&fast.path) - copied).abs() < 0.04);
            drop((fast, slow, trimmed, head, precise_trimmed));
            let item = Publish {
                folder: root.clone(),
                mode: Mode::Replay,
                settings,
                segments,
                source: "Generated frames".into(),
                game: None,
                bookmarks: Vec::new(),
                work,
            }
            .save()
            .unwrap();
            let path = PathBuf::from(item["path"].as_str().unwrap());
            let _apartment = WinRt::init().unwrap();
            let duration = MediaClip::CreateFromFileAsync(&clip_file(&path).unwrap())
                .unwrap()
                .join()
                .unwrap()
                .OriginalDuration()
                .unwrap()
                .Duration;
            assert!(duration >= 20_000_000);
            let sidecar = root
                .join(".orbit")
                .join(format!("{}.json", item["name"].as_str().unwrap()));
            let metadata: Value = serde_json::from_slice(&fs::read(&sidecar).unwrap()).unwrap();
            assert_eq!(metadata["source"], "Generated frames");
            fs::remove_file(sidecar).unwrap();
            fs::remove_file(path).unwrap();
            fs::remove_dir(root.join(".orbit")).unwrap();
            fs::remove_dir(root).unwrap();
        }
    }
}

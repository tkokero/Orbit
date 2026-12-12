use serde_json::Value;

#[cfg(windows)]
pub use native::{AUDIO_BLOCK_LATENCY, AudioBlock, NativeAudio, catalog};

#[cfg(not(windows))]
pub fn catalog() -> Result<Value, String> {
    Err("Audio device discovery is available on Windows.".into())
}

#[cfg(windows)]
mod native {
    use super::Value;
    use serde_json::json;
    use std::{
        collections::{BTreeMap, BTreeSet, VecDeque},
        mem::ManuallyDrop,
        path::Path,
        ptr::null_mut,
        sync::{
            Arc, Mutex, OnceLock,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread::{self, JoinHandle},
        time::{Duration, Instant},
    };
    use windows::{
        Win32::{
            Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
            Media::Audio::*,
            System::{
                Com::{
                    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                    CoTaskMemFree, CoUninitialize, STGM_READ,
                    StructuredStorage::{
                        PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
                        PropVariantClear, PropVariantToStringAlloc,
                    },
                },
                Variant::VT_BLOB,
            },
        },
        core::{HRESULT, IUnknown, Interface, PWSTR, Ref, implement, w},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                GetExitCodeProcess, GetProcessTimes, OpenProcess,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, WaitForSingleObject,
            },
        },
        UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible},
    };

    const SAMPLE_RATE: u32 = 48_000;
    const BLOCK_MS: u64 = 20;
    const BLOCK: Duration = Duration::from_millis(BLOCK_MS);
    const BLOCK_SAMPLES: usize = 1_920;
    const JITTER_BLOCKS: usize = 3;
    const BUFFER_TARGET: usize = BLOCK_SAMPLES * JITTER_BLOCKS;
    const BLOCK_ALIGNMENT_TOLERANCE: Duration = Duration::from_millis(2);
    // Mix completed packets after the source jitter buffer has caught up.
    pub const AUDIO_BLOCK_LATENCY: Duration =
        Duration::from_millis(BLOCK_MS * (JITTER_BLOCKS as u64 + 1));
    const BUFFER_LIMIT: usize = BLOCK_SAMPLES * 8;
    const QUEUE_BLOCKS: usize = 100;
    const RETRY: Duration = Duration::from_secs(2);
    type AudioResult<T> = Result<T, String>;

    struct Apartment(bool);

    impl Apartment {
        fn new() -> AudioResult<Self> {
            const RPC_E_CHANGED_MODE: i32 = -2147417850; // 0x80010106
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_ok() {
                Ok(Self(true))
            } else if hr.0 == RPC_E_CHANGED_MODE {
                Ok(Self(false))
            } else {
                Err(audio_error(hr.into()))
            }
        }
    }

    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn audio_error(error: windows::core::Error) -> String {
        match error.code().0 as u32 {
            0x80070005 => {
                "Windows denied audio access. Check Windows microphone privacy settings.".into()
            }
            0x88890004 => "The selected audio device disconnected.".into(),
            code => {
                format!("Windows could not open or read the selected audio source (0x{code:08X}).")
            }
        }
    }

    fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
    }

    fn take_wide(value: PWSTR) -> windows::core::Result<String> {
        let result = unsafe { value.to_string() };
        unsafe { CoTaskMemFree(Some(value.0.cast())) };
        Ok(result?)
    }

    fn devices(
        enumerator: &IMMDeviceEnumerator,
        flow: EDataFlow,
    ) -> windows::core::Result<Vec<IMMDevice>> {
        let devices = unsafe { enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)? };
        let count = unsafe { devices.GetCount()? };
        Ok((0..count.min(80))
            .filter_map(|i| unsafe { devices.Item(i).ok() })
            .collect())
    }

    fn device_name(device: &IMMDevice) -> windows::core::Result<String> {
        let store = unsafe { device.OpenPropertyStore(STGM_READ)? };
        let mut value = unsafe { store.GetValue(&PKEY_Device_FriendlyName)? };
        let name = unsafe { PropVariantToStringAlloc(&value) }.and_then(take_wide);
        let _ = unsafe { PropVariantClear(&mut value) };
        name
    }

    fn device_rows(devices: &[IMMDevice]) -> Vec<Value> {
        devices
            .iter()
            .filter_map(|device| {
                let id = take_wide(unsafe { device.GetId().ok()? }).ok()?;
                let name = device_name(device).unwrap_or_else(|_| "Audio device".into());
                Some(json!({ "id": id, "name": name }))
            })
            .collect()
    }

    // Read audio session metadata without creating an IAudioClient or opening a capture stream.
    fn audio_pids(outputs: &[IMMDevice]) -> BTreeSet<u32> {
        let mut pids = BTreeSet::new();
        for device in outputs {
            let Ok(manager): windows::core::Result<IAudioSessionManager2> =
                (unsafe { device.Activate(CLSCTX_ALL, None) })
            else {
                continue;
            };
            let Ok(sessions) = (unsafe { manager.GetSessionEnumerator() }) else {
                continue;
            };
            let count = unsafe { sessions.GetCount() }.unwrap_or(0);
            for i in 0..count.min(256) {
                if let Ok(session) = unsafe { sessions.GetSession(i) } {
                    if unsafe { session.GetState() }.ok() != Some(AudioSessionStateExpired) {
                        if let Ok(session) = session.cast::<IAudioSessionControl2>() {
                            if let Ok(pid) = unsafe { session.GetProcessId() } {
                                pids.insert(pid);
                            }
                        }
                    }
                }
            }
        }
        pids
    }

    unsafe extern "system" fn window_pid(handle: HWND, state: LPARAM) -> i32 {
        if unsafe { IsWindowVisible(handle) } != 0 {
            let mut pid = 0;
            if unsafe { GetWindowThreadProcessId(handle, &mut pid) } != 0 {
                // EnumWindows calls synchronously, with our set live for its full duration.
                unsafe { &mut *(state as *mut BTreeSet<u32>) }.insert(pid);
            }
        }
        1
    }

    pub fn catalog() -> AudioResult<Value> {
        // The UI thread can already be in an STA. Keep catalog COM work in its own MTA.
        thread::spawn(|| {
            let _apartment = Apartment::new()?;
            let enumerator = enumerator().map_err(audio_error)?;
            let outputs = devices(&enumerator, eRender).map_err(audio_error)?;
            let microphones = devices(&enumerator, eCapture).map_err(audio_error)?;
            let mut pids = audio_pids(&outputs);
            unsafe {
                EnumWindows(
                    Some(window_pid),
                    (&mut pids as *mut BTreeSet<u32>) as LPARAM,
                )
            };
            let mut apps = BTreeMap::new();
            for pid in pids {
                if let Some(process) = Process::open(pid) {
                    if let Some(path) = process.path() {
                        if let Some(name) =
                            Path::new(&path).file_stem().and_then(|name| name.to_str())
                        {
                            apps.entry(path.to_lowercase())
                                .or_insert(json!({"id": path, "name": name}));
                        }
                    }
                }
            }
            Ok(json!({
                "outputs": device_rows(&outputs),
                "microphones": device_rows(&microphones),
                "apps": apps.into_values().take(80).collect::<Vec<_>>()
            }))
        })
        .join()
        .map_err(|_| "Windows audio discovery stopped unexpectedly.".to_owned())?
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn ProcessIdToSessionId(pid: u32, session_id: *mut u32) -> i32;
        fn QueryPerformanceCounter(value: *mut i64) -> i32;
        fn QueryPerformanceFrequency(value: *mut i64) -> i32;
        fn CreateEventW(
            attributes: *mut core::ffi::c_void,
            manual_reset: i32,
            initial_state: i32,
            name: *const u16,
        ) -> HANDLE;
    }

    // WASAPI reports performance counter values converted to 100 ns units.
    fn packet_time(qpc: u64) -> Option<Instant> {
        static FREQUENCY: OnceLock<Option<u64>> = OnceLock::new();
        let frequency = (*FREQUENCY.get_or_init(|| {
            let mut value = 0;
            (unsafe { QueryPerformanceFrequency(&mut value) } != 0 && value > 0)
                .then_some(value as u64)
        }))?;
        let mut counter = 0;
        if unsafe { QueryPerformanceCounter(&mut counter) } == 0 || counter < 0 || qpc == 0 {
            return None;
        }
        let now = Instant::now();
        let counter_100ns = counter as u128 * 10_000_000 / frequency as u128;
        let age = counter_100ns.checked_sub(qpc as u128)?;
        // A driver timestamp far outside the capture buffer cannot align this packet.
        if age > 20_000_000 {
            return None;
        }
        now.checked_sub(Duration::from_nanos(age as u64 * 100))
    }

    fn frame_duration(frames: u64) -> Duration {
        Duration::from_secs_f64(frames as f64 / SAMPLE_RATE as f64)
    }

    fn session_id(pid: u32) -> Option<u32> {
        let mut id = 0;
        (unsafe { ProcessIdToSessionId(pid, &mut id) } != 0).then_some(id)
    }

    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    struct Process {
        pid: u32,
        handle: Handle,
        started: u64,
    }

    impl Process {
        fn open(pid: u32) -> Option<Self> {
            let own_pid = std::process::id();
            let session = session_id(own_pid)?;
            if pid == 0 || pid == own_pid || session_id(pid) != Some(session) {
                return None;
            }
            let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if handle.is_null() {
                return None;
            }
            let handle = Handle(handle);
            let mut times = [FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            }; 4];
            let [created, exited, kernel, user] = &mut times;
            if unsafe { GetProcessTimes(handle.0, created, exited, kernel, user) } == 0 {
                return None;
            }
            let started =
                (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
            let process = Self {
                pid,
                handle,
                started,
            };
            process.alive().then_some(process)
        }

        fn alive(&self) -> bool {
            let mut code = 0;
            unsafe { GetExitCodeProcess(self.handle.0, &mut code) != 0 && code == 259 }
        }

        fn path(&self) -> Option<String> {
            let mut buffer = vec![0u16; 32_768];
            let mut size = buffer.len() as u32;
            if unsafe {
                QueryFullProcessImageNameW(self.handle.0, 0, buffer.as_mut_ptr(), &mut size)
            } == 0
            {
                return None;
            }
            String::from_utf16(&buffer[..size as usize]).ok()
        }
    }

    fn app_process(path: &str) -> Option<Process> {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let snapshot = Handle(snapshot);
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut valid = unsafe { Process32FirstW(snapshot.0, &mut entry) };
        let requested = path.to_lowercase();
        let exe_name = Path::new(&requested).file_name()?.to_str()?;
        let mut earliest: Option<Process> = None;
        while valid != 0 {
            let end = entry
                .szExeFile
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(entry.szExeFile.len());
            let same_name =
                String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase() == exe_name;
            if let Some(process) = same_name
                .then(|| Process::open(entry.th32ProcessID))
                .flatten()
            {
                if earliest
                    .as_ref()
                    .is_none_or(|other| process.started < other.started)
                    && process
                        .path()
                        .is_some_and(|actual| actual.to_lowercase() == requested)
                {
                    earliest = Some(process);
                }
            }
            valid = unsafe { Process32NextW(snapshot.0, &mut entry) };
        }
        earliest
    }

    #[implement(IActivateAudioInterfaceCompletionHandler)]
    struct Activation(mpsc::SyncSender<()>);

    impl IActivateAudioInterfaceCompletionHandler_Impl for Activation_Impl {
        fn ActivateCompleted(
            &self,
            _: Ref<IActivateAudioInterfaceAsyncOperation>,
        ) -> windows::core::Result<()> {
            let _ = self.0.try_send(());
            Ok(())
        }
    }

    fn process_client(process: &Process, stop: &AtomicBool) -> AudioResult<IAudioClient> {
        let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: process.pid,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        };
        let variant = PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_BLOB,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: PROPVARIANT_0_0_0 {
                        blob: BLOB {
                            cbSize: std::mem::size_of_val(&params) as u32,
                            pBlobData: (&mut params as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast(),
                        },
                    },
                }),
            },
        };
        let (send, ready) = mpsc::sync_channel(1);
        let callback: IActivateAudioInterfaceCompletionHandler = Activation(send).into();
        // The virtual loopback endpoint applies the selected PID and its child tree only.
        let operation = unsafe {
            ActivateAudioInterfaceAsync(w!("VAD\\Process_Loopback"), &IAudioClient::IID, Some(&variant), &callback)
        }.map_err(|_| "Windows could not activate isolated app audio. This requires Windows build 20348 or newer.".to_owned())?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if ready.recv_timeout(Duration::from_millis(50)).is_ok() {
                break;
            }
            if stop.load(Ordering::Relaxed) || Instant::now() >= deadline {
                return Err("Windows did not respond to the isolated audio request.".into());
            }
        }
        let mut status = HRESULT(0);
        let mut interface: Option<IUnknown> = None;
        unsafe { operation.GetActivateResult(&mut status, &mut interface) }.map_err(audio_error)?;
        status.ok().map_err(audio_error)?;
        if !process.alive() {
            return Err("The selected app or game has exited.".into());
        }
        interface
            .ok_or_else(|| "Windows did not return an isolated audio interface.".to_owned())?
            .cast()
            .map_err(audio_error)
    }

    enum Source {
        Output(String),
        Microphone(String),
        App(String),
        Game(u32),
    }

    impl Source {
        fn label(&self) -> &str {
            match self {
                Self::Output(_) => "Selected output",
                Self::Microphone(_) => "Selected microphone",
                Self::App(path) => Path::new(path)
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Selected app"),
                Self::Game(_) => "Game audio",
            }
        }

        fn open(&self, stop: &AtomicBool, game_started: &mut Option<u64>) -> AudioResult<Input> {
            let mut bound_process = None;
            let client = match self {
                Self::Output(id) | Self::Microphone(id) => {
                    let flow = if matches!(self, Self::Microphone(_)) {
                        eCapture
                    } else {
                        eRender
                    };
                    let enumerator = enumerator().map_err(audio_error)?;
                    let selected = if id == "default" {
                        unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }
                            .map_err(audio_error)?
                    } else {
                        // An endpoint that belongs to the other audio direction is not selectable.
                        devices(&enumerator, flow)
                            .map_err(audio_error)?
                            .into_iter()
                            .find(|device| {
                                unsafe { device.GetId() }
                                    .and_then(take_wide)
                                    .is_ok_and(|value| &value == id)
                            })
                            .ok_or_else(|| "The selected device is unavailable.".to_owned())?
                    };
                    unsafe { selected.Activate(CLSCTX_ALL, None) }.map_err(audio_error)?
                }
                Self::App(path) => {
                    let process = app_process(path)
                        .ok_or_else(|| "The selected app is not running.".to_owned())?;
                    let client = process_client(&process, stop)?;
                    bound_process = Some(process);
                    client
                }
                Self::Game(pid) => {
                    let process = Process::open(*pid)
                        .ok_or_else(|| "The selected game process is unavailable.".to_owned())?;
                    if game_started.is_some_and(|started| process.started != started) {
                        return Err("The selected game process has exited.".into());
                    }
                    *game_started = Some(process.started);
                    let client = process_client(&process, stop)?;
                    bound_process = Some(process);
                    client
                }
            };
            if stop.load(Ordering::Relaxed) {
                return Err("Audio capture stopped.".into());
            }
            let loopback = !matches!(self, Self::Microphone(_));
            Input::open(client, loopback, bound_process)
        }
    }

    struct Input {
        client: IAudioClient,
        capture: IAudioCaptureClient,
        process: Option<Process>,
        ready: Handle,
    }

    impl Input {
        fn open(
            client: IAudioClient,
            loopback: bool,
            process: Option<Process>,
        ) -> AudioResult<Self> {
            let format = WAVEFORMATEX {
                wFormatTag: 1, // WAVE_FORMAT_PCM
                nChannels: 2,
                nSamplesPerSec: SAMPLE_RATE,
                nAvgBytesPerSec: SAMPLE_RATE * 4,
                nBlockAlign: 4,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let ready = unsafe { CreateEventW(null_mut(), 0, 0, core::ptr::null()) };
            if ready.is_null() {
                return Err("Could not create a Windows audio buffer event.".into());
            }
            let ready = Handle(ready);
            let mut flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                | AUDCLNT_STREAMFLAGS_NOPERSIST;
            if loopback {
                flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
            }
            let duration = 0;
            unsafe {
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, duration, 0, &format, None)
            }
            .map_err(audio_error)?;
            let capture = unsafe { client.GetService() }.map_err(audio_error)?;
            unsafe { client.SetEventHandle(windows::Win32::Foundation::HANDLE(ready.0)) }
                .map_err(audio_error)?;
            unsafe { client.Start() }.map_err(audio_error)?;
            Ok(Self {
                client,
                capture,
                process,
                ready,
            })
        }

        fn pull(&self, state: &Mutex<SourceState>) -> AudioResult<()> {
            if self
                .process
                .as_ref()
                .is_some_and(|process| !process.alive())
            {
                return Err("The selected app or game has exited.".into());
            }
            for _ in 0..32 {
                if unsafe { self.capture.GetNextPacketSize() }.map_err(audio_error)? == 0 {
                    break;
                }
                let (mut data, mut frames, mut flags, mut qpc) = (null_mut(), 0, 0, 0);
                unsafe {
                    self.capture
                        .GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc))
                }
                .map_err(audio_error)?;
                let samples = frames as usize * 2;
                let keep = samples.min(BUFFER_LIMIT);
                {
                    let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
                    let discontinuous =
                        flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0;
                    let timestamp_valid = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0;
                    if discontinuous {
                        state.discontinuity |= state.buffer.primed;
                        state.buffer.clear();
                    }
                    let overflow = (state.buffer.samples.len() + keep).saturating_sub(BUFFER_LIMIT);
                    if overflow != 0 {
                        state.discontinuity = true;
                        state.buffer.discard(overflow / 2);
                    }
                    let packet_at = if timestamp_valid {
                        packet_time(qpc)
                    } else {
                        None
                    };
                    let retained_tail = frame_duration(((samples - keep) / 2) as u64);
                    if let Some(at) = packet_at {
                        // Refresh the sample clock from each valid hardware packet so nominal
                        // PCM sample-rate drift cannot slowly separate it from the video clock.
                        let queued = frame_duration((state.buffer.samples.len() / 2) as u64);
                        state.buffer.front = (at + retained_tail)
                            .checked_sub(queued)
                            .map(|front| (front, 0));
                    } else if state.buffer.samples.is_empty() {
                        state.buffer.front = Instant::now()
                            .checked_sub(frame_duration(u64::from(frames)))
                            .map(|at| (at + retained_tail, 0));
                    }
                    if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                        state.buffer.samples.extend(std::iter::repeat_n(0, keep));
                    } else {
                        // The stream was initialized as interleaved stereo PCM16.
                        let tail = unsafe {
                            std::slice::from_raw_parts(data.add((samples - keep) * 2), keep * 2)
                        };
                        state.buffer.samples.extend(
                            tail.chunks_exact(2)
                                .map(|sample| i16::from_le_bytes([sample[0], sample[1]])),
                        );
                    }
                }
                unsafe { self.capture.ReleaseBuffer(frames) }.map_err(audio_error)?;
            }
            Ok(())
        }
    }

    impl Drop for Input {
        fn drop(&mut self) {
            let _ = unsafe { self.client.Stop() };
        }
    }

    #[derive(Default)]
    struct SourceState {
        buffer: SampleBuffer,
        warning: Option<String>,
        discontinuity: bool,
    }

    struct SampleBuffer {
        samples: VecDeque<i16>,
        front: Option<(Instant, u64)>,
        primed: bool,
        phase: f32,
        rate: f32,
    }

    impl Default for SampleBuffer {
        fn default() -> Self {
            Self {
                samples: VecDeque::with_capacity(BUFFER_LIMIT),
                front: None,
                primed: false,
                phase: 0.0,
                rate: 1.0,
            }
        }
    }

    impl SampleBuffer {
        fn clear(&mut self) {
            self.samples.clear();
            self.front = None;
            self.primed = false;
            self.phase = 0.0;
            self.rate = 1.0;
        }

        fn discard(&mut self, frames: usize) {
            let frames = frames.min(self.samples.len() / 2);
            self.samples.drain(..frames * 2);
            if let Some((_, index)) = &mut self.front {
                *index += frames as u64;
            }
        }

        fn front_at(&self) -> Option<Instant> {
            self.front
                .map(|(start, frames)| start + frame_duration(frames))
        }

        fn align(&mut self, at: Instant) -> usize {
            let Some(front) = self.front_at() else {
                return 0;
            };
            if let Some(late) = at.checked_duration_since(front)
                && late > BLOCK_ALIGNMENT_TOLERANCE
            {
                let stale = (late.as_secs_f64() * SAMPLE_RATE as f64).round() as usize;
                self.discard(stale);
                self.phase = 0.0;
            }
            self.front_at()
                .and_then(|front| front.checked_duration_since(at))
                .filter(|ahead| *ahead > BLOCK_ALIGNMENT_TOLERANCE)
                .map(|ahead| (ahead.as_secs_f64() * SAMPLE_RATE as f64).round() as usize)
                .unwrap_or(0)
        }

        fn mix(&mut self, destination: &mut [f32], gain: f32, at: Option<Instant>) {
            let silence = at.map_or(0, |at| self.align(at));
            if silence >= destination.len() / 2 {
                return;
            }
            // Allow for packet bursts and compensate small differences between device clocks.
            if !self.primed {
                if self.samples.len() < BUFFER_TARGET {
                    return;
                }
                self.primed = true;
                self.phase = 0.0;
                self.rate = 1.0;
            }
            let delta = (self.samples.len() as f32 - BUFFER_TARGET as f32) / 960_000.0;
            let target_rate = (1.0 + delta).clamp(0.998, 1.002);
            self.rate += (target_rate - self.rate) * 0.05;
            let mut previous = [0.0; 2];
            let mut frames = destination[silence * 2..].chunks_exact_mut(2);
            while let Some(frame) = frames.next() {
                if self.samples.len() < 4 {
                    self.clear();
                    // Fade the last frame over a short tail when a stream runs out of data.
                    for (index, output) in
                        std::iter::once(frame).chain(frames).take(128).enumerate()
                    {
                        let fade = 1.0 - index as f32 / 128.0;
                        for channel in 0..2 {
                            output[channel] += previous[channel] * fade;
                        }
                    }
                    return;
                }
                for channel in 0..2 {
                    let first = f32::from(self.samples[channel]);
                    let next = f32::from(self.samples[channel + 2]);
                    previous[channel] = (first + (next - first) * self.phase) * gain;
                    frame[channel] += previous[channel];
                }
                self.phase += self.rate;
                let advance = self.phase as usize;
                self.phase -= advance as f32;
                self.discard(advance);
            }
        }
    }

    struct Slot {
        state: Arc<Mutex<SourceState>>,
        gain: f32,
    }

    fn capture_source(source: Source, state: Arc<Mutex<SourceState>>, stop: Arc<AtomicBool>) {
        let _apartment = match Apartment::new() {
            Ok(apartment) => apartment,
            Err(error) => {
                state.lock().unwrap_or_else(|p| p.into_inner()).warning = Some(format!("{}: {error}", source.label()));
                return;
            }
        };
        let mut game_started = None;
        while !stop.load(Ordering::Relaxed) {
            let error = match source.open(&stop, &mut game_started) {
                Ok(input) => {
                    state.lock().unwrap_or_else(|p| p.into_inner()).warning = None;
                    loop {
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        if let Err(error) = input.pull(&state) {
                            break error;
                        }
                        unsafe { WaitForSingleObject(input.ready.0, 20) };
                    }
                }
                Err(error) => error,
            };
            {
                let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
                state.warning = Some(format!("{}: {error}", source.label()));
                state.buffer.clear();
            }
            if !stop.load(Ordering::Relaxed) {
                thread::park_timeout(RETRY);
            }
        }
    }

    fn mix(slots: &[Slot], at: Option<Instant>) -> Vec<i16> {
        let mut mixed = [0.0f32; BLOCK_SAMPLES];
        for slot in slots {
            slot.state
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .buffer
                .mix(&mut mixed, slot.gain, at);
        }
        mixed
            .iter()
            .map(|sample| sample.round().clamp(-32768.0, 32767.0) as i16)
            .collect()
    }

    fn gain(settings: &Value, key: &str) -> f32 {
        (settings[key].as_f64().unwrap_or(100.0).clamp(0.0, 100.0) / 100.0) as f32
    }

    fn ids(settings: &Value, key: &str) -> Vec<String> {
        let mut seen = BTreeSet::new();
        settings[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|id| !id.is_empty() && id.len() <= 2048 && !id.contains('\0'))
            .filter(|id| seen.insert(id.to_lowercase()))
            .take(4)
            .map(str::to_owned)
            .collect()
    }

    fn selection(settings: &Value, game_pid: Option<u32>) -> AudioResult<Vec<(Source, f32)>> {
        let mic = settings["microphone"].as_bool() == Some(true);
        let mut selected = Vec::new();
        if settings["audio"].as_bool() == Some(true) {
            let volume = gain(settings, "audioVolume");
            match settings["audioMode"].as_str().unwrap_or("system") {
                "system" => selected.push((Source::Output("default".into()), volume)),
                "devices" => {
                    let devices = ids(settings, "audioDevices");
                    if devices.is_empty() && !mic {
                        return Err("Choose at least one audio device.".into());
                    }
                    selected.extend(devices.into_iter().map(|id| (Source::Output(id), volume)));
                }
                "apps" => {
                    let apps = ids(settings, "audioApps");
                    if apps.is_empty() && !mic {
                        return Err("Choose at least one running app.".into());
                    }
                    selected.extend(apps.into_iter().map(|id| (Source::App(id), volume)));
                }
                "game" => selected.push((
                    Source::Game(game_pid.filter(|pid| *pid != 0).ok_or_else(|| {
                        "Game-only audio needs a detected game window.".to_owned()
                    })?),
                    volume,
                )),
                _ => return Err("Choose a supported recording audio mode.".into()),
            }
        }
        if mic {
            let device = settings["micDevice"]
                .as_str()
                .filter(|id| !id.is_empty())
                .unwrap_or("default");
            selected.push((
                Source::Microphone(device.to_owned()),
                gain(settings, "micVolume"),
            ));
        }
        Ok(selected)
    }

    #[derive(Clone)]
    pub struct AudioBlock {
        pub at: Instant,
        pub samples: Vec<i16>,
    }

    #[derive(Default)]
    struct AudioQueue {
        blocks: VecDeque<AudioBlock>,
        overrun: bool,
        last_read: Option<Instant>,
    }

    impl AudioQueue {
        fn push(&mut self, block: AudioBlock) {
            if self.blocks.len() == QUEUE_BLOCKS {
                if let Some(old) = self.blocks.pop_front() {
                    self.overrun |= self.last_read.is_none_or(|read| old.at > read);
                }
            }
            self.blocks.push_back(block);
        }
    }

    pub struct NativeAudio {
        samples: Arc<Mutex<AudioQueue>>,
        sources: Vec<Arc<Mutex<SourceState>>>,
        stopping: Arc<AtomicBool>,
        workers: Vec<JoinHandle<()>>,
    }

    impl NativeAudio {
        pub fn start(settings: &Value, game_pid: Option<u32>) -> AudioResult<Self> {
            let sources = selection(settings, game_pid)?;
            let mut audio = Self {
                samples: Arc::new(Mutex::new(AudioQueue::default())),
                sources: Vec::new(),
                stopping: Arc::new(AtomicBool::new(false)),
                workers: Vec::new(),
            };
            if sources.is_empty() {
                return Ok(audio);
            }
            let mut slots = Vec::new();
            for (source, gain) in sources {
                let state = Arc::new(Mutex::new(SourceState::default()));
                audio.sources.push(Arc::clone(&state));
                slots.push(Slot {
                    state: Arc::clone(&state),
                    gain,
                });
                let stop = Arc::clone(&audio.stopping);
                audio.workers.push(
                    thread::Builder::new()
                        .name("orbit-audio-input".into())
                        .spawn(move || capture_source(source, state, stop))
                        .map_err(|error| {
                            format!("Could not start Windows audio capture: {error}")
                        })?,
                );
            }
            let stop = Arc::clone(&audio.stopping);
            let samples = Arc::clone(&audio.samples);
            audio.workers.push(
                thread::Builder::new()
                    .name("orbit-audio-mixer".into())
                    .spawn(move || {
                        let mut next = Instant::now() + BLOCK;
                        while !stop.load(Ordering::Relaxed) {
                            if let Some(delay) = next.checked_duration_since(Instant::now()) {
                                thread::park_timeout(delay);
                                continue;
                            }
                            // Avoid replaying a burst of obsolete blocks after a system stall.
                            let now = Instant::now();
                            let missed =
                                now.saturating_duration_since(next).as_millis() / BLOCK.as_millis();
                            if missed != 0 {
                                let skipped =
                                    Duration::from_millis((missed * BLOCK.as_millis()) as u64);
                                next += skipped;
                            }
                            let at = next.checked_sub(AUDIO_BLOCK_LATENCY).unwrap_or(next);
                            let block = AudioBlock {
                                at,
                                samples: mix(&slots, Some(at)),
                            };
                            let mut queue = samples.lock().unwrap_or_else(|p| p.into_inner());
                            queue.overrun |= missed != 0;
                            queue.push(block);
                            next += BLOCK;
                        }
                    })
                    .map_err(|error| format!("Could not start the audio mixer: {error}"))?,
            );
            Ok(audio)
        }

        /// Generated tone for the explicit encoder fixture. Opens no Windows input.
        pub(crate) fn synthetic_tone() -> AudioResult<Self> {
            let samples = Arc::new(Mutex::new(AudioQueue::default()));
            let stop = Arc::new(AtomicBool::new(false));
            let queue = Arc::clone(&samples);
            let stopping = Arc::clone(&stop);
            let worker = thread::Builder::new()
                .name("orbit-generated-audio".into())
                .spawn(move || {
                    let mut next = Instant::now();
                    let mut frame = 0u64;
                    while !stopping.load(Ordering::Relaxed) {
                        if let Some(delay) = next.checked_duration_since(Instant::now()) {
                            thread::park_timeout(delay);
                            continue;
                        }
                        let at = next;
                        let mut pcm = Vec::with_capacity(BLOCK_SAMPLES);
                        for _ in 0..BLOCK_SAMPLES / 2 {
                            let sample = ((frame as f64 * 440.0 * std::f64::consts::TAU
                                / SAMPLE_RATE as f64)
                                .sin()
                                * 6000.0) as i16;
                            pcm.extend_from_slice(&[sample, sample]);
                            frame += 1;
                        }
                        queue.lock().unwrap_or_else(|p| p.into_inner()).push(AudioBlock { at, samples: pcm });
                        next += BLOCK;
                    }
                })
                .map_err(|e| e.to_string())?;
            Ok(Self {
                samples,
                sources: Vec::new(),
                stopping: stop,
                workers: vec![worker],
            })
        }

        // Each segment has its own cursor. Finishing one encoder cannot consume
        // audio which the next encoder still needs at the replay boundary.
        pub fn read_after(&self, after: Option<Instant>) -> Vec<AudioBlock> {
            let mut queue = self.samples.lock().unwrap_or_else(|p| p.into_inner());
            let blocks = queue
                .blocks
                .iter()
                .filter(|b| after.is_none_or(|at| b.at > at))
                .cloned()
                .collect::<Vec<_>>();
            if let Some(last) = blocks.last() {
                queue.last_read = Some(queue.last_read.map_or(last.at, |old| old.max(last.at)));
            }
            blocks
        }

        pub fn warnings(&self) -> Vec<String> {
            let mut warnings: Vec<_> = self
                .sources
                .iter()
                .filter_map(|state| state.lock().unwrap_or_else(|p| p.into_inner()).warning.clone())
                .collect();
            if self.samples.lock().unwrap_or_else(|p| p.into_inner()).overrun {
                warnings
                    .push("Audio delivery fell behind. The recording may contain a gap.".into());
            }
            if self
                .sources
                .iter()
                .any(|source| source.lock().unwrap_or_else(|p| p.into_inner()).discontinuity)
            {
                warnings
                    .push("An audio input lost samples. The recording may contain a gap.".into());
            }
            warnings
        }

        pub fn stop(&mut self) {
            self.stopping.store(true, Ordering::Relaxed);
            for worker in &self.workers {
                worker.thread().unpark();
            }
            for worker in self.workers.drain(..) {
                let _ = worker.join();
            }
        }
    }

    impl Drop for NativeAudio {
        fn drop(&mut self) {
            self.stop();
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn slot(samples: &[i16], gain: f32) -> Slot {
            let mut buffer = SampleBuffer::default();
            buffer.samples.extend(samples);
            buffer.samples.resize(BUFFER_TARGET, 0);
            Slot {
                gain,
                state: Arc::new(Mutex::new(SourceState {
                    buffer,
                    warning: None,
                    discontinuity: false,
                })),
            }
        }

        #[test]
        fn mixer_preserves_channels_gain_and_a_silent_tail() {
            let output = mix(
                &[
                    slot(&[30000, -30000, 360, -720], 1.0),
                    slot(&[30000, -30000, 720, 360], 0.5),
                ],
                None,
            );
            assert_eq!(&output[..4], &[32767, -32768, 720, -540]);
            assert_eq!(output.len(), BLOCK_SAMPLES);
            assert!(output[4..].iter().all(|value| *value == 0));
        }

        #[test]
        fn mixer_absorbs_packet_jitter_and_device_clock_drift() {
            for ratio in [0.9997, 1.0003] {
                let mut buffer = SampleBuffer::default();
                let mut generated = 0;
                let jitter_ms = [0, 12, 4, 18, 0, 8, 20, 2];
                let mut previous = 0.0f32;
                let mut maximum_step = 0.0f32;
                for block in 0usize..2_000 {
                    let elapsed = (block * 20).saturating_sub(jitter_ms[block % jitter_ms.len()]);
                    let available = (elapsed as f64 * 48.0 * ratio) as usize;
                    while generated < available {
                        let value = ((generated as f64 * std::f64::consts::TAU * 880.0 / 48_000.0)
                            .sin()
                            * 6000.0) as i16;
                        buffer.samples.extend([value, -value]);
                        generated += 1;
                    }
                    let mut output = [0.0; BLOCK_SAMPLES];
                    buffer.mix(&mut output, 1.0, None);
                    if block > 20 {
                        assert!(buffer.primed);
                        if block == 21 {
                            previous = output[0];
                        }
                        for frame in output.chunks_exact(2) {
                            assert_eq!(frame[0], -frame[1]);
                            maximum_step = maximum_step.max((frame[0] - previous).abs());
                            previous = frame[0];
                        }
                    }
                }
                assert!(maximum_step < 725.0, "{ratio}: {maximum_step}");
            }
        }

        #[test]
        fn mixer_aligns_late_and_early_input_by_capture_time() {
            let at = Instant::now();
            let mut late = SampleBuffer::default();
            late.front = Some((at + Duration::from_millis(5), 0));
            late.samples.resize(BUFFER_TARGET, 1400);
            let mut output = [0.0; BLOCK_SAMPLES];
            late.mix(&mut output, 1.0, Some(at));
            assert!(output[..480].iter().all(|&sample| sample == 0.0));
            assert_eq!(&output[480..482], &[1400.0, 1400.0]);

            let mut early = SampleBuffer::default();
            early.front = Some((at - Duration::from_millis(5), 0));
            early.samples.resize(480, -1400);
            early.samples.resize(BUFFER_TARGET + 480, 1400);
            output.fill(0.0);
            early.mix(&mut output, 1.0, Some(at));
            assert_eq!(&output[..2], &[1400.0, 1400.0]);
        }

        #[test]
        fn segment_readers_do_not_consume_each_others_audio() {
            let at = Instant::now();
            let mut audio = NativeAudio::start(&serde_json::json!({}), None).unwrap();
            audio.samples.lock().unwrap().push(AudioBlock {
                at,
                samples: vec![7, 8],
            });
            assert_eq!(audio.read_after(None)[0].samples, vec![7, 8]);
            assert_eq!(audio.read_after(None)[0].samples, vec![7, 8]);
            assert!(audio.read_after(Some(at)).is_empty());
            audio.stop();
        }

        #[test]
        fn audio_delivery_retains_newest_blocks_after_overrun() {
            let start = Instant::now();
            let mut queue = AudioQueue::default();
            for index in 0..(QUEUE_BLOCKS + 4) {
                queue.push(AudioBlock {
                    at: start + BLOCK * index as u32,
                    samples: vec![index as i16; BLOCK_SAMPLES],
                });
            }
            assert!(queue.overrun);
            assert_eq!(queue.blocks.len(), QUEUE_BLOCKS);
            let first = queue.blocks.pop_front().unwrap();
            assert_eq!(first.at, start + BLOCK * 4);
            assert_eq!(first.samples[0], 4);
            assert_eq!(
                queue.blocks.back().unwrap().samples[0],
                (QUEUE_BLOCKS + 3) as i16
            );
        }

        #[test]
        fn preferences_do_not_expand_audio_scope() {
            assert!(selection(&json!({}), None).unwrap().is_empty());
            assert!(selection(&json!({"audio": true, "audioMode": "game"}), None).is_err());
            assert!(selection(&json!({"audio": true, "audioMode": "apps"}), None).is_err());
            let sources = selection(
                &json!({
                    "audio": true, "audioMode": "devices", "audioDevices": ["exact-output"],
                    "audioVolume": 55, "microphone": true, "micDevice": "exact-mic", "micVolume": 25
                }),
                None,
            )
            .unwrap();
            assert!(
                matches!(&sources[..], [(Source::Output(output), 0.55), (Source::Microphone(mic), 0.25)]
                if output == "exact-output" && mic == "exact-mic")
            );
        }
    }
}

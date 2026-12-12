//! Live MP4 writer. The capture callback retains a bounded immutable frame history;
//! the encoder requests paced samples, so a slow encoder cannot accumulate frames.
use crate::capture_audio::{AUDIO_BLOCK_LATENCY, AudioBlock, NativeAudio};
use serde_json::Value;
use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Graphics::DirectX::Direct3D11::IDirect3DSurface,
    Media::{
        Core::{
            AudioStreamDescriptor, MediaStreamSample, MediaStreamSource,
            MediaStreamSourceSampleRequestedEventArgs, MediaStreamSourceStartingEventArgs,
            VideoStreamDescriptor,
        },
        MediaProperties::{
            AudioEncodingProperties, MediaEncodingProfile, MediaEncodingSubtypes,
            VideoEncodingProperties, VideoEncodingQuality,
        },
        Transcoding::MediaTranscoder,
    },
    Storage::{FileAccessMode, StorageFile, Streams::DataWriter},
    Win32::{
        Graphics::{
            Direct3D11::{
                D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_USAGE_DEFAULT,
            },
            Dxgi::IDXGISurface,
        },
        System::WinRT::{
            Direct3D11::CreateDirect3D11SurfaceFromDXGISurface, RO_INIT_MULTITHREADED,
            RoInitialize, RoUninitialize,
        },
    },
    core::{HSTRING, Interface},
};
use windows_capture::frame::Frame;

pub(crate) struct Apartment(bool);
impl Apartment {
    pub(crate) fn new() -> Result<Self, String> {
        const RPC_E_CHANGED_MODE: i32 = -2147417850; // 0x80010106
        match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            Ok(()) => Ok(Self(true)),
            Err(e) if e.code().0 == RPC_E_CHANGED_MODE => Ok(Self(false)),
            Err(e) => Err(err(e)),
        }
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { RoUninitialize() }
        }
    }
}
fn err(e: windows::core::Error) -> String {
    format!("Windows could not encode the recording: {e}")
}

#[derive(Clone)]
enum Video {
    Surface(IDirect3DSurface),
    Bytes(Arc<Vec<u8>>),
}
// IDirect3DSurface is a WinRT interface backed by an immutable private D3D texture.
// Each texture is only written by the capture thread before publication. Media
// Foundation consumes the shared reference; no D3D immediate context crosses threads.
unsafe impl Send for Video {}
unsafe impl Sync for Video {}
#[derive(Clone)]
pub(crate) struct Snapshot(Video);
struct FrameSlot {
    latest: Option<Video>,
    presented: Option<Video>,
    frames: VecDeque<(Instant, Video)>,
    origin: Option<Instant>,
    next_copy: Option<Instant>,
}
struct Shared {
    slot: Mutex<FrameSlot>,
    changed: Condvar,
    stop: AtomicBool,
    stopped_at: Mutex<Option<Instant>>,
    error: Mutex<Option<String>>,
    audio: Arc<Mutex<NativeAudio>>,
    fps: u32,
    latency: Duration,
}
pub(crate) struct Encoder {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<Result<(), String>>>,
}

pub(crate) fn dimensions(width: u32, height: u32, requested: u32) -> (u32, u32) {
    let scale = (requested as f64 / height.max(1) as f64).min(1.0);
    (
        ((width as f64 * scale).round() as u32 / 2 * 2).max(2),
        ((height as f64 * scale).round() as u32 / 2 * 2).max(2),
    )
}

impl Encoder {
    pub(crate) fn start(
        path: &Path,
        width: u32,
        height: u32,
        settings: &Value,
        audio: Arc<Mutex<NativeAudio>>,
    ) -> Result<Self, String> {
        if width < 2 || height < 2 || width > 16384 || height > 16384 {
            return Err("The selected recording source has an unsupported size.".into());
        }
        // The short timestamped frame history aligns video with WASAPI's bounded
        // jitter buffer. Reject pathological surfaces before allocating a ring.
        if width as u64 * height as u64 > 33_177_600 {
            return Err("Choose a source no larger than 8K for recording.".into());
        }
        let latency = if settings["audio"] == true || settings["microphone"] == true {
            AUDIO_BLOCK_LATENCY + Duration::from_millis(20)
        } else {
            Duration::ZERO
        };
        let fps = if settings["fps"] == 60 { 60 } else { 30 };
        let history = if latency.is_zero() {
            2
        } else {
            (fps as f64 * latency.as_secs_f64()).ceil() as u64 + 3
        };
        if width as u64 * height as u64 * 4 * history > 384 * 1024 * 1024 {
            return Err(
                "This source needs too much recording memory. Choose a smaller window or 30 FPS."
                    .into(),
            );
        }
        let shared = Arc::new(Shared {
            slot: Mutex::new(FrameSlot {
                latest: None,
                presented: None,
                frames: VecDeque::new(),
                origin: None,
                next_copy: None,
            }),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
            stopped_at: Mutex::new(None),
            error: Mutex::new(None),
            audio,
            fps: if settings["fps"] == 60 { 60 } else { 30 },
            latency: if settings["audio"] == true || settings["microphone"] == true {
                AUDIO_BLOCK_LATENCY + Duration::from_millis(20)
            } else {
                Duration::ZERO
            },
        });
        let path = path.to_path_buf();
        let settings = settings.clone();
        let state = shared.clone();
        let worker = thread::Builder::new()
            .name("orbit-video-encoder".into())
            .spawn(move || {
                let result = encode(&path, width, height, &settings, &state);
                if let Err(e) = &result {
                    *state.error.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.clone());
                    state.stop.store(true, Ordering::Release);
                    state.changed.notify_all();
                }
                result
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }
    pub(crate) fn push_frame(&self, frame: &Frame<'_>) -> Result<(), String> {
        if let Some(e) = self.has_failed() {
            return Err(e);
        }
        let now = Instant::now();
        {
            let mut slot = self.shared.slot.lock().unwrap_or_else(|p| p.into_inner());
            let period = Duration::from_secs_f64(1.0 / self.shared.fps as f64);
            if let Some(next) = slot.next_copy {
                if now + Duration::from_millis(1) < next {
                    return Ok(());
                }
                let skipped = now.saturating_duration_since(next).as_nanos() / period.as_nanos();
                slot.next_copy =
                    Some(next + period.saturating_mul((skipped + 1).min(u32::MAX as u128) as u32));
            } else {
                slot.next_copy = Some(now + period)
            }
        }
        let mut desc = *frame.desc();
        desc.Usage = D3D11_USAGE_DEFAULT;
        desc.CPUAccessFlags = 0;
        desc.MiscFlags = 0;
        desc.BindFlags = (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32;
        let mut texture = None;
        unsafe {
            frame
                .device()
                .CreateTexture2D(&desc, None, Some(&mut texture))
        }
        .map_err(err)?;
        let texture = texture.ok_or("Windows did not create a recording texture.")?;
        unsafe {
            frame
                .device_context()
                .CopyResource(&texture, frame.as_raw_texture());
        }
        let surface: IDirect3DSurface = unsafe {
            CreateDirect3D11SurfaceFromDXGISurface(&texture.cast::<IDXGISurface>().map_err(err)?)
        }
        .map_err(err)?
        .cast()
        .map_err(err)?;
        self.publish(Video::Surface(surface), now);
        Ok(())
    }
    fn publish(&self, video: Video, now: Instant) {
        let mut slot = self.shared.slot.lock().unwrap_or_else(|p| p.into_inner());
        slot.origin.get_or_insert(now);
        slot.latest = Some(video.clone());
        slot.frames.push_back((now, video));
        let capacity = if self.shared.latency.is_zero() {
            2
        } else {
            (self.shared.fps as f64 * self.shared.latency.as_secs_f64()).ceil() as usize + 2
        };
        while slot.frames.len() > capacity {
            slot.frames.pop_front();
        }
        self.shared.changed.notify_all();
    }
    pub(crate) fn snapshot(&self) -> Option<Snapshot> {
        self.shared
            .slot
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .latest
            .clone()
            .map(Snapshot)
    }
    pub(crate) fn seed(&self, snapshot: Snapshot) {
        self.publish(snapshot.0, Instant::now());
    }
    pub(crate) fn warnings(&self) -> Vec<String> {
        self.shared
            .audio
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .warnings()
    }
    pub(crate) fn has_failed(&self) -> Option<String> {
        self.shared
            .error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
    pub(crate) fn finish(mut self) -> Result<(), String> {
        self.close()
    }
    pub(crate) fn request_stop(&self) {
        self.shared
            .stopped_at
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get_or_insert(Instant::now());
        self.shared.stop.store(true, Ordering::Release);
        self.shared.changed.notify_all();
    }
    fn close(&mut self) -> Result<(), String> {
        self.request_stop();
        match self.worker.take() {
            Some(worker) => worker
                .join()
                .map_err(|_| "The recording encoder stopped unexpectedly.".to_string())?,
            None => Ok(()),
        }
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

fn ticks(seconds: f64) -> TimeSpan {
    TimeSpan {
        Duration: (seconds * 10_000_000.0).round() as i64,
    }
}
fn buffer(bytes: &[u8]) -> windows::core::Result<windows::Storage::Streams::IBuffer> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(bytes)?;
    writer.DetachBuffer()
}
fn pace(shared: &Shared, seconds: f64, video_request: bool) -> Option<(Video, Instant)> {
    let mut slot = shared.slot.lock().unwrap_or_else(|p| p.into_inner());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(origin) = slot.origin {
            if shared.stop.load(Ordering::Acquire)
                && shared
                    .stopped_at
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .is_none_or(|at| seconds >= at.saturating_duration_since(origin).as_secs_f64())
            {
                return None;
            }
            let target = origin + Duration::from_secs_f64(seconds);
            let due = target + shared.latency;
            if let Some(delay) = due.checked_duration_since(Instant::now()) {
                slot = shared
                    .changed
                    .wait_timeout(slot, delay.min(Duration::from_millis(100)))
                    .unwrap_or_else(|p| p.into_inner())
                    .0;
                continue;
            }
            let chosen = slot
                .frames
                .iter()
                .rev()
                .find(|(at, _)| *at <= target)
                .map(|(_, v)| v.clone())
                .or_else(|| slot.presented.clone())
                .or_else(|| slot.frames.front().map(|(_, v)| v.clone()));
            if video_request {
                slot.presented = chosen.clone();
            }
            return chosen.map(|video| (video, origin));
        }
        if shared.stop.load(Ordering::Acquire) {
            return None;
        }
        if Instant::now() >= deadline {
            *shared.error.lock().unwrap_or_else(|p| p.into_inner()) = Some(
                "No frames arrived from the selected source. Check that its window is visible."
                    .into(),
            );
            shared.stop.store(true, Ordering::Release);
            return None;
        }
        slot = shared
            .changed
            .wait_timeout(slot, Duration::from_millis(100))
            .unwrap_or_else(|p| p.into_inner())
            .0;
    }
}

fn encode(
    path: &Path,
    width: u32,
    height: u32,
    settings: &Value,
    shared: &Arc<Shared>,
) -> Result<(), String> {
    let _apartment = Apartment::new()?;
    let video = VideoEncodingProperties::CreateUncompressed(
        &MediaEncodingSubtypes::Bgra8().map_err(err)?,
        width,
        height,
    )
    .map_err(err)?;
    video
        .FrameRate()
        .map_err(err)?
        .SetNumerator(shared.fps)
        .map_err(err)?;
    video
        .FrameRate()
        .map_err(err)?
        .SetDenominator(1)
        .map_err(err)?;
    let vd = VideoStreamDescriptor::Create(&video).map_err(err)?;
    let audio_on = settings["audio"] == true || settings["microphone"] == true;
    let source = if audio_on {
        let ad = AudioStreamDescriptor::Create(
            &AudioEncodingProperties::CreatePcm(48_000, 2, 16).map_err(err)?,
        )
        .map_err(err)?;
        MediaStreamSource::CreateFromDescriptors(&vd, &ad).map_err(err)?
    } else {
        MediaStreamSource::CreateFromDescriptor(&vd).map_err(err)?
    };
    source.SetBufferTime(ticks(0.03)).map_err(err)?;
    source.SetCanSeek(false).map_err(err)?;
    let start = source
        .Starting(&TypedEventHandler::<
            MediaStreamSource,
            MediaStreamSourceStartingEventArgs,
        >::new(|_, args| {
            if let Some(args) = args.as_ref() {
                args.Request()?.SetActualStartPosition(ticks(0.0))?;
            }
            Ok(())
        }))
        .map_err(err)?;
    let state = shared.clone();
    let count = Mutex::new((0u64, 0u64, VecDeque::<AudioBlock>::new(), None::<Instant>));
    let sample = source
        .SampleRequested(&TypedEventHandler::<
            MediaStreamSource,
            MediaStreamSourceSampleRequestedEventArgs,
        >::new(move |_, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            let request = args.Request()?;
            let mut count = count.lock().unwrap_or_else(|p| p.into_inner());
            if request
                .StreamDescriptor()?
                .cast::<VideoStreamDescriptor>()
                .is_ok()
            {
                let seconds = count.0 as f64 / state.fps as f64;
                let Some((video, _)) = pace(&state, seconds, true) else {
                    return request.SetSample(None);
                };
                let item = match video {
                    Video::Surface(surface) => {
                        MediaStreamSample::CreateFromDirect3D11Surface(&surface, ticks(seconds))?
                    }
                    Video::Bytes(bytes) => {
                        MediaStreamSample::CreateFromBuffer(&buffer(&bytes)?, ticks(seconds))?
                    }
                };
                item.SetDuration(ticks(1.0 / state.fps as f64))?;
                count.0 += 1;
                request.SetSample(&item)?;
            } else {
                let seconds = count.1 as f64 / 48_000.0;
                let Some((_, origin)) = pace(&state, seconds, false) else {
                    return request.SetSample(None);
                };
                let audio = state.audio.lock().unwrap_or_else(|p| p.into_inner());
                let blocks = audio.read_after(count.3);
                if let Some(last) = blocks.last() {
                    count.3 = Some(last.at);
                }
                count.2.extend(blocks);
                while count.2.len() > 100 {
                    count.2.pop_front();
                }
                let pcm =
                    aligned_audio(&mut count.2, origin + Duration::from_secs_f64(seconds), 960);
                let mut bytes = Vec::with_capacity(3_840);
                for value in pcm {
                    bytes.extend_from_slice(&value.to_le_bytes());
                }
                let item = MediaStreamSample::CreateFromBuffer(&buffer(&bytes)?, ticks(seconds))?;
                item.SetDuration(ticks(0.02))?;
                count.1 += 960;
                request.SetSample(&item)?;
            }
            Ok(())
        }))
        .map_err(err)?;
    let output = profile(width, height, settings)?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    let full = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    let full = full.to_string_lossy();
    let full = full.strip_prefix(r"\\?\").unwrap_or(&full);
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(full))
        .map_err(err)?
        .join()
        .map_err(err)?;
    let stream = file
        .OpenAsync(FileAccessMode::ReadWrite)
        .map_err(err)?
        .join()
        .map_err(err)?;
    let transcoder = MediaTranscoder::new().map_err(err)?;
    transcoder
        .SetHardwareAccelerationEnabled(true)
        .map_err(err)?;
    let result = (|| {
        let prepare = transcoder
            .PrepareMediaStreamSourceTranscodeAsync(&source, &stream, &output)
            .map_err(err)?;
        let deadline = Instant::now() + Duration::from_secs(15);
        while prepare.Status().map_err(err)?.0 == 0 {
            if Instant::now() >= deadline {
                let _ = prepare.Cancel();
                return Err("Windows took too long to prepare the recording encoder.".into());
            }
            thread::sleep(Duration::from_millis(10));
        }
        let prepared = prepare.GetResults().map_err(err)?;
        if !prepared.CanTranscode().map_err(err)? {
            return Err(format!(
                "Windows cannot encode the selected video format: {:?}",
                prepared.FailureReason().map_err(err)?
            ));
        }
        let action = prepared.TranscodeAsync().map_err(err)?;
        while action.Status().map_err(err)?.0 == 0 {
            if shared
                .stopped_at
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .is_some_and(|at| at.elapsed() > Duration::from_secs(15))
            {
                let _ = action.Cancel();
                return Err("Windows took too long to finish the recording. Its staged file has been retained.".into());
            }
            thread::sleep(Duration::from_millis(10));
        }
        action.GetResults().map_err(err)
    })();
    let _ = source.RemoveStarting(start);
    let _ = source.RemoveSampleRequested(sample);
    let _ = stream.Close();
    result?;
    if let Some(error) = shared.error.lock().unwrap_or_else(|p| p.into_inner()).clone() {
        return Err(error);
    }
    Ok(())
}

pub(crate) fn profile(
    width: u32,
    height: u32,
    settings: &Value,
) -> Result<MediaEncodingProfile, String> {
    let output = MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD1080p).map_err(err)?;
    let requested = settings["height"].as_u64().unwrap_or(1080) as u32;
    let (w, h) = dimensions(width, height, requested);
    let video = output.Video().map_err(err)?;
    video.SetWidth(w).map_err(err)?;
    video.SetHeight(h).map_err(err)?;
    video
        .FrameRate()
        .map_err(err)?
        .SetNumerator(if settings["fps"] == 60 { 60 } else { 30 })
        .map_err(err)?;
    video
        .FrameRate()
        .map_err(err)?
        .SetDenominator(1)
        .map_err(err)?;
    video
        .SetBitrate(match requested {
            0..=720 => 5_000_000,
            721..=1080 => 10_000_000,
            _ => 18_000_000,
        })
        .map_err(err)?;
    if settings["audio"] != true && settings["microphone"] != true {
        output.SetAudio(None).map_err(err)?;
    }
    Ok(output)
}

fn aligned_audio(blocks: &mut VecDeque<AudioBlock>, at: Instant, frames: usize) -> Vec<i16> {
    let end = at + Duration::from_secs_f64(frames as f64 / 48_000.0);
    let mut result = vec![0; frames * 2];
    while blocks
        .front()
        .is_some_and(|b| b.at + Duration::from_secs_f64(b.samples.len() as f64 / 96_000.0) <= at)
    {
        blocks.pop_front();
    }
    for block in blocks.iter() {
        if block.at >= end {
            break;
        }
        let offset = if block.at >= at {
            (block.at.duration_since(at).as_secs_f64() * 48_000.0).round() as i64
        } else {
            -((at.duration_since(block.at).as_secs_f64() * 48_000.0).round() as i64)
        };
        let source = (-offset).max(0) as usize;
        let target = offset.max(0) as usize;
        let count = (block.samples.len() / 2)
            .saturating_sub(source)
            .min(frames.saturating_sub(target));
        if count > 0 {
            result[target * 2..(target + count) * 2]
                .copy_from_slice(&block.samples[source * 2..(source + count) * 2]);
        }
    }
    result
}

/// Opt-in generated-media fixture; never opens a screen, window or audio input.
pub(crate) fn fixture(path: &Path) -> Result<(), String> {
    let settings = serde_json::json!({"height":720,"fps":30,"audio":true});
    let audio = Arc::new(Mutex::new(NativeAudio::synthetic_tone()?));
    let encoder = Encoder::start(path, 320, 180, &settings, audio)?;
    for n in 0..45 {
        let mut bytes = vec![0u8; 320 * 180 * 4];
        for pixel in bytes.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[n * 4, 70, 160, 255]);
        }
        encoder.publish(Video::Bytes(Arc::new(bytes)), Instant::now());
        thread::sleep(Duration::from_millis(34));
    }
    encoder.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn output_preserves_aspect_without_upscale() {
        assert_eq!(dimensions(3840, 2160, 720), (1280, 720));
        assert_eq!(dimensions(1920, 1080, 1440), (1920, 1080));
        assert_eq!(dimensions(1080, 1920, 720), (404, 720));
        assert_eq!(dimensions(1, 1, 720), (2, 2));
    }
    #[test]
    fn timestamped_audio_spans_blocks_without_reordering_stereo() {
        let at = Instant::now();
        let mut blocks = VecDeque::from([
            AudioBlock {
                at,
                samples: [11, 12].repeat(960),
            },
            AudioBlock {
                at: at + Duration::from_millis(20),
                samples: [21, 22].repeat(960),
            },
        ]);
        let pcm = aligned_audio(&mut blocks, at + Duration::from_millis(10), 960);
        assert_eq!(&pcm[..960], &[11, 12].repeat(480));
        assert_eq!(&pcm[960..], &[21, 22].repeat(480));
    }
    #[test]
    fn audio_gaps_are_silent_and_future_blocks_survive() {
        let at = Instant::now();
        let mut blocks = VecDeque::from([AudioBlock {
            at: at + Duration::from_millis(20),
            samples: [9, 10].repeat(960),
        }]);
        assert!(aligned_audio(&mut blocks, at, 960).iter().all(|v| *v == 0));
        assert_eq!(blocks.len(), 1);
        assert_eq!(
            aligned_audio(&mut blocks, at + Duration::from_millis(20), 960),
            [9, 10].repeat(960)
        );
    }
    #[test]
    #[ignore = "Generates two overlapping native encodes without recording a screen or audio input"]
    fn generated_segment_handoff_keeps_video_and_audio_clocks() {
        let root =
            std::env::temp_dir().join(format!("orbit-encoder-handoff-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let settings = serde_json::json!({"height":720,"fps":30,"audio":true});
        let audio = Arc::new(Mutex::new(NativeAudio::synthetic_tone().unwrap()));
        let mut encoder =
            Encoder::start(&root.join("one.mp4"), 320, 180, &settings, audio.clone()).unwrap();
        let began = Instant::now();
        let mut previous = None;
        for n in 0..60 {
            if n == 30 {
                let snapshot = encoder.snapshot().unwrap();
                let next =
                    Encoder::start(&root.join("two.mp4"), 320, 180, &settings, audio.clone())
                        .unwrap();
                next.seed(snapshot);
                encoder.request_stop();
                let old = std::mem::replace(&mut encoder, next);
                previous = Some(thread::spawn(move || old.finish()));
            }
            encoder.publish(
                Video::Bytes(Arc::new([20u8, 80, 130, 255].repeat(320 * 180))),
                Instant::now(),
            );
            thread::sleep(Duration::from_millis(34));
        }
        let elapsed = began.elapsed().as_secs_f64();
        encoder.finish().unwrap();
        previous.unwrap().join().unwrap().unwrap();
        audio.lock().unwrap().stop();
        let _apartment = Apartment::new().unwrap();
        let mut sum = 0.0;
        for name in ["one.mp4", "two.mp4"] {
            let path = root.join(name);
            let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.to_str().unwrap()))
                .unwrap()
                .join()
                .unwrap();
            let clip = windows::Media::Editing::MediaClip::CreateFromFileAsync(&file)
                .unwrap()
                .join()
                .unwrap();
            sum += clip.OriginalDuration().unwrap().Duration as f64 / 10_000_000.0;
            drop(clip);
            drop(file);
            std::fs::remove_file(path).unwrap();
        }
        assert!(
            (sum - elapsed).abs() < 0.12,
            "segment duration {sum} vs wall clock {elapsed}"
        );
        std::fs::remove_dir(root).unwrap();
    }
}

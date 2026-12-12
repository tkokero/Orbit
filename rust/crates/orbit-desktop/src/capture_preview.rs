//! One ephemeral, user-requested source thumbnail. No files or audio are opened.
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    sync::{
        Mutex,
        mpsc::{self, SyncSender},
    },
    time::Duration,
};
use windows_capture::{
    capture::{Context, GraphicsCaptureApiHandler},
    encoder::{ImageEncoder, ImageEncoderPixelFormat, ImageFormat},
    frame::Frame,
    graphics_capture_api::{GraphicsCaptureApi, InternalCaptureControl},
    settings::*,
};
static PREVIEW: Mutex<()> = Mutex::new(());
type Error = Box<dyn std::error::Error + Send + Sync>;
struct Preview {
    reply: SyncSender<Result<String, String>>,
}
impl GraphicsCaptureApiHandler for Preview {
    type Flags = SyncSender<Result<String, String>>;
    type Error = Error;
    fn new(ctx: Context<Self::Flags>) -> Result<Self, Error> {
        Ok(Self { reply: ctx.flags })
    }
    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame<'_>,
        control: InternalCaptureControl,
    ) -> Result<(), Error> {
        let result = (|| -> Result<String, String> {
            let (w, h) = (frame.width(), frame.height());
            if w == 0 || h == 0 || w > 16384 || h > 16384 {
                return Err("Source preview size is unavailable.".into());
            }
            let scale = (480.0 / w as f64).min(270.0 / h as f64).min(1.0);
            let (tw, th) = (
                (w as f64 * scale).max(1.0) as u32,
                (h as f64 * scale).max(1.0) as u32,
            );
            let mut compact = Vec::new();
            let pixels = frame.buffer().map_err(|e| e.to_string())?;
            let pixels = pixels.as_nopadding_buffer(&mut compact);
            let needed = (w as usize).saturating_mul(h as usize).saturating_mul(4);
            if w == 0 || h == 0 || tw == 0 || th == 0 || pixels.len() < needed {
                return Err("Preview image dimensions were incomplete.".into());
            }
            let mut thumb = vec![0; tw as usize * th as usize * 4];
            for y in 0..th {
                for x in 0..tw {
                    let source = (((y as u64 * h as u64 / th as u64) * w as u64
                        + x as u64 * w as u64 / tw as u64)
                        * 4) as usize;
                    let target = ((y * tw + x) * 4) as usize;
                    if let (Some(src), Some(dst)) =
                        (pixels.get(source..source + 4), thumb.get_mut(target..target + 4))
                    {
                        dst.copy_from_slice(src);
                    }
                }
            }
            let image = ImageEncoder::new(ImageFormat::Jpeg, ImageEncoderPixelFormat::Bgra8)
                .map_err(|e| e.to_string())?
                .encode(&thumb, tw, th)
                .map_err(|e| e.to_string())?;
            Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(image)))
        })();
        let _ = self.reply.try_send(result);
        control.stop();
        Ok(())
    }
    fn on_closed(&mut self) -> Result<(), Error> {
        let _ = self.reply.try_send(Err("The source window closed.".into()));
        Ok(())
    }
}
pub(crate) fn preview(id: &str, smoke: bool) -> Result<String, String> {
    if smoke {
        return Err("Source previews are disabled in test runs.".into());
    }
    let _single = PREVIEW
        .try_lock()
        .map_err(|_| "A source preview is already loading.")?;
    let (source, _, _) = crate::clip_recorder::resolve(id)?;
    let (send, receive) = mpsc::sync_channel(1);
    fn settings<T: TryInto<GraphicsCaptureItemType>>(
        item: T,
        send: SyncSender<Result<String, String>>,
    ) -> Settings<SyncSender<Result<String, String>>, T> {
        let border = if GraphicsCaptureApi::is_border_settings_supported().unwrap_or(false) {
            DrawBorderSettings::WithoutBorder
        } else {
            DrawBorderSettings::Default
        };
        Settings::new(
            item,
            CursorCaptureSettings::Default,
            border,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Default,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            send,
        )
    }
    let capture = match source {
        crate::clip_recorder::SourceItem::Display(monitor) => {
            Preview::start_free_threaded(settings(monitor, send))
        }
        crate::clip_recorder::SourceItem::Window(window) => {
            Preview::start_free_threaded(settings(window, send))
        }
    }
    .map_err(|e| e.to_string())?;
    let result = receive
        .recv_timeout(Duration::from_secs(2))
        .map_err(|_| "The source did not provide a preview. Keep its window visible.".to_string())
        .and_then(|v| v);
    if capture.is_finished() {
        let _ = capture.wait();
    } else {
        let _ = capture.stop();
    }
    result
}

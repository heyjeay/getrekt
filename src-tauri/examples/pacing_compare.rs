//! Records the same window twice at once, old pacing vs new, so the two files show identical content
//! and differ only in how frames were chosen. Compare them with `smoothness_probe`.
//! Run: `cargo run --release --example pacing_compare -- <exe-name-part> [seconds]`

use std::time::Duration;

use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::encoder::{AudioSettingsBuilder, ContainerSettingsBuilder, VideoEncoder, VideoSettingsBuilder, VideoSettingsSubType};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::settings::*;
use windows_capture::window::Window;

type BoxError = Box<dyn std::error::Error + Send + Sync>;
const TICKS: i64 = 10_000_000;

struct Flags {
    path: &'static str,
    paced: bool,
}

struct Recorder {
    flags: Flags,
    encoder: Option<VideoEncoder>,
    origin: Option<i64>,
    last_slot: Option<i64>,
    sent: u32,
}

impl GraphicsCaptureApiHandler for Recorder {
    type Flags = Flags;
    type Error = BoxError;
    fn new(ctx: Context<Flags>) -> Result<Self, BoxError> {
        Ok(Self { flags: ctx.flags, encoder: None, origin: None, last_slot: None, sent: 0 })
    }
    fn on_frame_arrived(&mut self, frame: &mut Frame, _: InternalCaptureControl) -> Result<(), BoxError> {
        if self.encoder.is_none() {
            let (w, h) = (frame.width() & !1, frame.height() & !1);
            self.encoder = Some(VideoEncoder::new(
                VideoSettingsBuilder::new(w, h).sub_type(VideoSettingsSubType::H264).frame_rate(60).bitrate(30_000_000),
                AudioSettingsBuilder::default().disabled(true),
                ContainerSettingsBuilder::default(),
                self.flags.path,
            )?);
        }
        let encoder = self.encoder.as_mut().unwrap();
        let ts = frame.timestamp()?.Duration;
        if self.flags.paced {
            // Same rule as src/pacing.rs.
            let interval = TICKS / 60;
            let origin = *self.origin.get_or_insert(ts);
            let slot = (ts - origin + interval / 2).div_euclid(interval);
            if self.last_slot.is_some_and(|l| slot <= l) {
                return Ok(());
            }
            self.last_slot = Some(slot);
            encoder.send_frame_at(frame, slot * interval)?;
        } else {
            encoder.send_frame(frame)?;
        }
        self.sent += 1;
        Ok(())
    }
}

fn start(window: Window, path: &'static str, paced: bool) -> Result<windows_capture::capture::CaptureControl<Recorder, BoxError>, BoxError> {
    let interval = if paced { Duration::from_micros(5_555) } else { Duration::from_micros(16_666) };
    Ok(Recorder::start_free_threaded(Settings::new(
        window,
        CursorCaptureSettings::Default,
        DrawBorderSettings::Default,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Custom(interval),
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        Flags { path, paced },
    ))?)
}

fn main() -> Result<(), BoxError> {
    let mut args = std::env::args().skip(1);
    let needle = args.next().expect("exe name part").to_lowercase();
    let seconds: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(10);
    let window = Window::enumerate()?
        .into_iter()
        .find(|w| w.process_name().map(|n| n.to_lowercase().contains(&needle)).unwrap_or(false) && w.title().map(|t| !t.is_empty()).unwrap_or(false))
        .ok_or("window not found")?;

    let old = start(window, "pacing_old.mp4", false)?;
    let new = start(window, "pacing_new.mp4", true)?;
    std::thread::sleep(Duration::from_secs(seconds));
    for (label, control) in [("old", old), ("new", new)] {
        let callback = control.callback();
        control.stop()?;
        let mut handler = callback.lock();
        println!("{label}: {} frames sent to the encoder in {seconds}s", handler.sent);
        if let Some(encoder) = handler.encoder.take() {
            encoder.finish()?;
        }
    }
    Ok(())
}

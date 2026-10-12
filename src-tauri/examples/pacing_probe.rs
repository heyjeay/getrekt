//! Measures how many frames Windows Graphics Capture actually delivers for a window, at a given
//! minimum update interval. Run: `cargo run --release --example pacing_probe -- <exe-name-part> <interval-ms> [seconds]`

use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::*;
use windows_capture::window::Window;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

struct Probe {
    stamps: Arc<Mutex<Vec<i64>>>,
}

impl GraphicsCaptureApiHandler for Probe {
    type Flags = Arc<Mutex<Vec<i64>>>;
    type Error = BoxError;
    fn new(ctx: Context<Self::Flags>) -> Result<Self, BoxError> {
        Ok(Self { stamps: ctx.flags })
    }
    fn on_frame_arrived(&mut self, frame: &mut Frame, _: InternalCaptureControl) -> Result<(), BoxError> {
        self.stamps.lock().unwrap().push(frame.timestamp()?.Duration);
        Ok(())
    }
}

fn main() -> Result<(), BoxError> {
    let mut args = std::env::args().skip(1);
    let needle = args.next().expect("exe name part").to_lowercase();
    let interval_ms: f64 = args.next().and_then(|s| s.parse().ok()).expect("interval ms (0 = Windows default)");
    let seconds: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(4);

    let window = Window::enumerate()?
        .into_iter()
        .find(|w| w.process_name().map(|n| n.to_lowercase().contains(&needle)).unwrap_or(false) && w.title().map(|t| !t.is_empty()).unwrap_or(false))
        .ok_or("window not found")?;
    let refresh = window.monitor().and_then(|m: Monitor| m.refresh_rate().ok()).unwrap_or(0);

    let stamps = Arc::new(Mutex::new(Vec::new()));
    let interval = if interval_ms <= 0.0 {
        MinimumUpdateIntervalSettings::Default
    } else {
        MinimumUpdateIntervalSettings::Custom(Duration::from_micros((interval_ms * 1000.0) as u64))
    };
    let control = Probe::start_free_threaded(Settings::new(
        window,
        CursorCaptureSettings::Default,
        DrawBorderSettings::Default,
        SecondaryWindowSettings::Default,
        interval,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        stamps.clone(),
    ))?;
    std::thread::sleep(Duration::from_secs(seconds));
    control.stop()?;

    let stamps = stamps.lock().unwrap();
    let mut deltas: Vec<f64> = stamps.windows(2).map(|w| (w[1] - w[0]) as f64 / 1e4).collect();
    let span = (stamps.last().unwrap_or(&0) - stamps.first().unwrap_or(&0)) as f64 / 1e7;
    deltas.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |p: f64| deltas.get(((deltas.len().max(1) - 1) as f64 * p) as usize).copied().unwrap_or(0.0);
    println!(
        "{} @ {refresh}Hz, interval {interval_ms}ms: {:.1} fps delivered | frame ms p10 {:.1} p50 {:.1} p90 {:.1} max {:.1}",
        window.title()?,
        (stamps.len().max(1) - 1) as f64 / span.max(0.001),
        pct(0.1),
        pct(0.5),
        pct(0.9),
        pct(1.0)
    );
    Ok(())
}

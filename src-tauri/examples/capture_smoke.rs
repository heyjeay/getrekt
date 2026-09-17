//! Headless check of the capture -> encoder pipeline: source detection, pause gap collapsing,
//! GPU downscaling and system audio. Run: `cargo run --example capture_smoke`
//! (writes capture_smoke.mp4; play some sound while it runs to check the audio level).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use getrekt_lib::audio::{self, AudioCapture};
use getrekt_lib::sources;
use std::time::{Duration, Instant};

use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::encoder::{
    AudioSettingsBuilder, ContainerSettingsBuilder, VideoEncoder, VideoSettingsBuilder, VideoSettingsSubType,
};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::*;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

struct Flags {
    size: (u32, u32),
    out: (u32, u32),
    paused: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
}

struct Smoke {
    encoder: Option<VideoEncoder>,
    ready: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    gap_open: bool,
    last_ts: i64,
    frames: u64,
}

impl GraphicsCaptureApiHandler for Smoke {
    type Flags = Flags;
    type Error = BoxError;

    fn new(ctx: Context<Flags>) -> Result<Self, BoxError> {
        let f = ctx.flags;
        let encoder = VideoEncoder::new(
            VideoSettingsBuilder::new(f.size.0, f.size.1)
                .sub_type(VideoSettingsSubType::H264)
                .output_size(f.out.0, f.out.1)
                .frame_rate(60)
                .bitrate(20_000_000),
            AudioSettingsBuilder::default().sample_rate(audio::SAMPLE_RATE).channel_count(audio::CHANNELS),
            ContainerSettingsBuilder::default(),
            "capture_smoke.mp4",
        )?;
        Ok(Self { encoder: Some(encoder), ready: f.ready, paused: f.paused, gap_open: false, last_ts: 0, frames: 0 })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, _: InternalCaptureControl) -> Result<(), BoxError> {
        if self.paused.load(Ordering::Relaxed) {
            self.gap_open = true;
            return Ok(());
        }
        let ts = frame.timestamp()?.Duration;
        let enc = self.encoder.as_mut().unwrap();
        if self.gap_open {
            self.gap_open = false;
            let gap = ts - self.last_ts - 166_666;
            if gap > 0 {
                enc.skip_time(gap);
                println!("collapsed {}ms pause", gap / 10_000);
            }
        }
        enc.send_frame(frame)?;
        self.ready.store(true, Ordering::Relaxed);
        self.last_ts = ts;
        self.frames += 1;
        Ok(())
    }
}

fn main() -> Result<(), BoxError> {
    let all = sources::list();
    println!("sources: {} ({} games)", all.len(), all.iter().filter(|s| s.is_game).count());
    for s in all.iter().filter(|s| s.is_game || s.kind == "display") {
        println!("  [{}] {} ({}){}", s.kind, s.title, s.process, if s.is_game { " GAME" } else { "" });
    }
    println!("auto would record: {:?}", sources::detect().map(|s| s.title));

    let monitor = Monitor::primary()?;
    let size = (monitor.width()? & !1, monitor.height()? & !1);
    let scale = f64::min(4096.0 / size.0 as f64, 2304.0 / size.1 as f64).min(1.0);
    let out = (((size.0 as f64 * scale) as u32) & !1, ((size.1 as f64 * scale) as u32) & !1);
    println!("capture {size:?} -> encode {out:?}");

    let paused = Arc::new(AtomicBool::new(false));
    let ready = Arc::new(AtomicBool::new(false));
    let control = Smoke::start_free_threaded(Settings::new(
        monitor,
        CursorCaptureSettings::WithCursor,
        DrawBorderSettings::Default,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Custom(Duration::from_micros(16_666)),
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        Flags { size, out, paused: paused.clone(), ready: ready.clone() },
    ))?;

    let peak = Arc::new(AtomicU64::new(0));
    let bytes_sent = Arc::new(AtomicU64::new(0));
    let callback = control.callback();
    let (peak_w, sent_w) = (peak.clone(), bytes_sent.clone());
    let sink: audio::Sink = Box::new(move |pcm| {
        let loudest = pcm.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs() as u64).max();
        peak_w.fetch_max(loudest.unwrap_or(0), Ordering::Relaxed);
        sent_w.fetch_add(pcm.len() as u64, Ordering::Relaxed);
        callback.lock().encoder.as_mut().is_some_and(|e| e.send_audio_buffer(pcm, 0).is_ok())
    });
    let outputs = audio::resolve_outputs(None);
    println!("audio outputs: {outputs:?}");
    let audio = AudioCapture::start(&outputs, paused.clone(), ready, false, sink);

    let started = Instant::now();
    std::thread::sleep(Duration::from_secs(2));
    paused.store(true, Ordering::Relaxed);
    std::thread::sleep(Duration::from_secs(3));
    paused.store(false, Ordering::Relaxed);
    std::thread::sleep(Duration::from_secs(2));

    audio.stop();
    println!(
        "audio: {:.2}s sent, peak level {:.1}%",
        bytes_sent.load(Ordering::Relaxed) as f64 / (audio::SAMPLE_RATE as f64 * audio::CHANNELS as f64 * 2.0),
        peak.load(Ordering::Relaxed) as f64 / i16::MAX as f64 * 100.0
    );
    let callback = control.callback();
    control.stop()?;
    let mut handler = callback.lock();
    println!("frames sent: {}", handler.frames);
    handler.encoder.take().unwrap().finish()?;
    println!("done in {:?}; expect ~4s of video", started.elapsed());
    Ok(())
}

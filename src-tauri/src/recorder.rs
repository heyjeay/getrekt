use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::encoder::{
    AudioSettingsBuilder, ContainerSettingsBuilder, ImageEncoder, ImageEncoderPixelFormat, ImageFormat, VideoEncoder,
    VideoSettingsBuilder, VideoSettingsSubType,
};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::{GraphicsCaptureApi, InternalCaptureControl};
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings, GraphicsCaptureItemType,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};

use crate::audio::{self, AudioCapture, Input};
use crate::config::{self, debug_log};
use crate::island;
use crate::library::{self, RecordingMeta};
use crate::pacing::{self, Pacer};
use crate::stats::{CaptureFormat, FrameCounters, LiveCapture};
use crate::settings::{AppSettings, SystemAudio};
use crate::sounds::{self, Sound};
use crate::sources::{self, Item};

type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub const STATUS_EVENT: &str = "recorder://status";

/// 100ns ticks, the unit Windows capture timestamps use.
const TICKS_PER_SECOND: i64 = 10_000_000;
/// Refresh the thumbnail once the recording has settled past the first frame.
const THUMB_REFRESH_TICKS: i64 = 2 * TICKS_PER_SECOND;

#[derive(Clone, Copy, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Idle,
    Recording,
    Paused,
    Finished,
}

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub phase: Phase,
    pub elapsed_ms: u64,
    pub recording_id: Option<String>,
    /// What is being recorded, e.g. "Fortnite" or "Display 1".
    pub source: Option<String>,
    pub error: Option<String>,
}

impl Status {
    fn idle() -> Self {
        Self { phase: Phase::Idle, elapsed_ms: 0, recording_id: None, source: None, error: None }
    }
}

// ---------------------------------------------------------------------------
// Capture handler (runs on the capture thread)
// ---------------------------------------------------------------------------

pub struct CaptureFlags {
    app: AppHandle,
    video_path: PathBuf,
    thumb_path: PathBuf,
    with_audio: bool,
    fps: u32,
    bitrate_scale: f64,
    full_range: bool,
    paused: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    counters: Arc<FrameCounters>,
}

pub struct Capture {
    app: AppHandle,
    encoder: Option<VideoEncoder>,
    /// Encoded (possibly downscaled) size, known once the first frame arrives.
    encoded_size: Option<(u32, u32)>,
    video_path: PathBuf,
    with_audio: bool,
    fps: u32,
    bitrate_scale: f64,
    full_range: bool,
    paused: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    /// Set while frames are being dropped for a pause, so the next frame can close the gap.
    gap_open: bool,
    pacer: Pacer,
    first_ts: Option<i64>,
    thumb_path: PathBuf,
    thumbs_written: u8,
    failed: bool,
    counters: Arc<FrameCounters>,
}

impl GraphicsCaptureApiHandler for Capture {
    type Flags = CaptureFlags;
    type Error = BoxError;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let flags = ctx.flags;
        Ok(Self {
            app: flags.app,
            encoder: None,
            encoded_size: None,
            video_path: flags.video_path,
            with_audio: flags.with_audio,
            fps: flags.fps,
            bitrate_scale: flags.bitrate_scale,
            full_range: flags.full_range,
            paused: flags.paused,
            ready: flags.ready,
            gap_open: false,
            pacer: Pacer::new(flags.fps),
            first_ts: None,
            thumb_path: flags.thumb_path,
            thumbs_written: 0,
            failed: false,
            counters: flags.counters,
        })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, _control: InternalCaptureControl) -> Result<(), Self::Error> {
        if self.failed {
            return Ok(());
        }
        if let Err(error) = self.handle_frame(frame) {
            // Finalise what we have instead of leaving the island stuck on "recording".
            self.failed = true;
            crate::logs::warn(format!("capture failed: {error}"));
            stop_in_background(&self.app, Some(error.to_string()));
        }
        Ok(())
    }

    /// The recorded window closed (game exited): save the clip.
    fn on_closed(&mut self) -> Result<(), Self::Error> {
        debug_log!("capture item closed");
        stop_in_background(&self.app, None);
        Ok(())
    }
}

/// Everything needed to make an encoder, so the replay buffer can build identical ones off-thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EncoderSpec {
    /// Capture size (even).
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_scale: f64,
    pub with_audio: bool,
    /// Leave the picture at 0-255 rather than squeezing it into what players expect.
    pub full_range: bool,
}

/// H.264 + AAC MP4 writer for one capture. Returns the encoded (possibly downscaled) size.
pub fn build_encoder(spec: &EncoderSpec, path: &std::path::Path) -> Result<(VideoEncoder, (u32, u32)), BoxError> {
    let (out_width, out_height) = config::encode_size(spec.width, spec.height);
    let audio_settings = if spec.with_audio {
        AudioSettingsBuilder::default().sample_rate(audio::SAMPLE_RATE).channel_count(audio::CHANNELS).bit_per_sample(16)
    } else {
        AudioSettingsBuilder::default().disabled(true)
    };
    let encoder = VideoEncoder::new(
        VideoSettingsBuilder::new(spec.width, spec.height)
            // H.264 plays everywhere (WebView2, Discord, phones) without the HEVC extension.
            .sub_type(VideoSettingsSubType::H264)
            // Scaled on the GPU by Media Foundation when the capture exceeds H.264 limits.
            .output_size(out_width, out_height)
            .frame_rate(spec.fps)
            .bitrate(config::bitrate_for(out_width, out_height, spec.fps, spec.bitrate_scale))
            // Squeezed into the range players expect, unless somebody wants the raw thing.
            .studio_range(!spec.full_range),
        audio_settings,
        ContainerSettingsBuilder::default(),
        path,
    )?;
    debug_log!("encoder ready {}x{} -> {out_width}x{out_height}, audio: {}", spec.width, spec.height, spec.with_audio);
    Ok((encoder, (out_width, out_height)))
}

/// The audio sources a capture should mix, from settings and what's being recorded.
pub fn audio_inputs(settings: &AppSettings, pid: Option<u32>) -> Vec<Input> {
    let mut inputs = Vec::new();
    match (settings.system_audio, pid) {
        (SystemAudio::App, Some(pid)) => inputs.push(Input::Process(pid)),
        (SystemAudio::App, None) | (SystemAudio::All, _) => inputs.extend(audio::resolve_outputs(settings.audio_output.as_deref())),
        (SystemAudio::Off, _) => {}
    }
    if settings.microphone {
        inputs.push(Input::Microphone);
    }
    inputs
}

fn stop_in_background(app: &AppHandle, error: Option<String>) {
    let app = app.clone();
    std::thread::spawn(move || {
        let _ = app.state::<Recorder>().stop_with_error(&app, error);
    });
}

impl Capture {
    /// Built from the first frame so window captures use their real size (DWM bounds differ from
    /// GetWindowRect, and games can change resolution before recording starts).
    fn create_encoder(&mut self, frame: &Frame) -> Result<(), BoxError> {
        let (width, height) = (frame.width() & !1, frame.height() & !1);
        let spec =
            EncoderSpec { width, height, fps: self.fps, bitrate_scale: self.bitrate_scale, with_audio: self.with_audio, full_range: self.full_range };
        let (encoder, size) = build_encoder(&spec, &self.video_path)?;
        self.encoder = Some(encoder);
        self.encoded_size = Some(size);
        *self.counters.format.lock().unwrap() = Some(CaptureFormat::of(&spec, size));
        self.ready.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn handle_frame(&mut self, frame: &mut Frame) -> Result<(), BoxError> {
        if self.paused.load(Ordering::Relaxed) {
            self.gap_open = true;
            return Ok(());
        }
        if self.encoder.is_none() {
            self.create_encoder(frame)?;
        }

        let ts = frame.timestamp()?.Duration;
        let Some(encoder) = self.encoder.as_mut() else { return Ok(()) };
        self.counters.delivered.fetch_add(1, Ordering::Relaxed);

        if self.gap_open {
            self.gap_open = false;
            self.pacer.close_gap(ts);
        }
        // Frames beyond the output rate just don't get a slot; that's what keeps motion even.
        let Some(at) = self.pacer.place(ts) else { return Ok(()) };
        encoder.send_frame_at(frame, at)?;
        self.counters.encoded.fetch_add(1, Ordering::Relaxed);

        let first = *self.first_ts.get_or_insert(ts);
        let due = match self.thumbs_written {
            0 => true,
            1 => ts - first >= THUMB_REFRESH_TICKS,
            _ => false,
        };
        if due {
            self.thumbs_written += 1;
            if let Err(error) = write_thumbnail(frame, &self.thumb_path) {
                crate::logs::warn(format!("thumbnail failed: {error}"));
            }
        }
        Ok(())
    }
}

/// Nearest-neighbour downscale then JPEG encode; a few ms at 640px, done at most twice per clip.
pub fn write_thumbnail(frame: &mut Frame, path: &PathBuf) -> Result<(), BoxError> {
    let buffer = frame.buffer()?;
    let (width, height) = (buffer.width(), buffer.height());
    let mut scratch = Vec::new();
    let pixels = buffer.as_nopadding_buffer(&mut scratch);

    let step = (width / config::THUMB_WIDTH).max(1);
    let (tw, th) = (width / step, height / step);
    let mut small = Vec::with_capacity((tw * th * 4) as usize);
    for y in 0..th {
        let row = (y * step * width) as usize;
        for x in 0..tw {
            let i = (row + (x * step) as usize) * 4;
            small.extend_from_slice(&pixels[i..i + 4]);
        }
    }

    let bytes = ImageEncoder::new(ImageFormat::Jpeg, ImageEncoderPixelFormat::Bgra8)?.encode(&small, tw, th)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Starts Windows Graphics Capture on a window or display with any handler (recorder or replay buffer).
pub fn start_capture<H, T>(item: T, cursor: bool, fps: u32, flags: H::Flags) -> Result<CaptureControl<H, BoxError>, String>
where
    H: GraphicsCaptureApiHandler<Error = BoxError> + Send + 'static,
    H::Flags: Send,
    T: TryInto<GraphicsCaptureItemType> + Send + 'static,
{
    start_capture_as(item, cursor, fps, flags, ColorFormat::Bgra8)
}

/// As above, in a chosen pixel format: screenshots ask for half-float so HDR frames arrive whole.
pub fn start_capture_as<H, T>(
    item: T,
    cursor: bool,
    fps: u32,
    flags: H::Flags,
    format: ColorFormat,
) -> Result<CaptureControl<H, BoxError>, String>
where
    H: GraphicsCaptureApiHandler<Error = BoxError> + Send + 'static,
    H::Flags: Send,
    T: TryInto<GraphicsCaptureItemType> + Send + 'static,
{
    let border = if GraphicsCaptureApi::is_border_settings_supported().unwrap_or(false) {
        DrawBorderSettings::WithoutBorder
    } else {
        DrawBorderSettings::Default
    };
    // Each of these is newer than Windows Graphics Capture itself; asking for one Windows doesn't
    // have fails the whole capture ("not supported on this platform"), so only ask where it exists.
    let cursor = if GraphicsCaptureApi::is_cursor_settings_supported().unwrap_or(false) {
        if cursor { CursorCaptureSettings::WithCursor } else { CursorCaptureSettings::WithoutCursor }
    } else {
        CursorCaptureSettings::Default
    };
    // Windows 11 24H2+. Older Windows delivers at its own pace (up to the display's refresh), which
    // the pacer turns into an even clip just the same.
    let interval = if GraphicsCaptureApi::is_minimum_update_interval_supported().unwrap_or(false) {
        MinimumUpdateIntervalSettings::Custom(pacing::capture_interval(fps))
    } else {
        MinimumUpdateIntervalSettings::Default
    };
    let settings = Settings::new(
        item,
        cursor,
        border,
        SecondaryWindowSettings::Default,
        interval,
        DirtyRegionSettings::Default,
        format,
        flags,
    );
    H::start_free_threaded(settings).map_err(|e| e.to_string())
}

/// Which optional capture features this Windows has, for the support log.
pub fn capture_support() -> String {
    let yes = |supported: Result<bool, _>| if supported.unwrap_or(false) { "yes" } else { "no" };
    format!(
        "capture support: frame-rate interval {} · cursor toggle {} · border toggle {}",
        yes(GraphicsCaptureApi::is_minimum_update_interval_supported()),
        yes(GraphicsCaptureApi::is_cursor_settings_supported()),
        yes(GraphicsCaptureApi::is_border_settings_supported()),
    )
}

// ---------------------------------------------------------------------------
// Recorder state (owned by Tauri)
// ---------------------------------------------------------------------------

struct Session {
    control: CaptureControl<Capture, BoxError>,
    audio: Option<AudioCapture>,
    paused: Arc<AtomicBool>,
    meta: RecordingMeta,
    started: Instant,
    paused_total: Duration,
    paused_since: Option<Instant>,
    counters: Arc<FrameCounters>,
}

impl Session {
    fn elapsed(&self) -> Duration {
        let paused_now = self.paused_since.map(|p| p.elapsed()).unwrap_or_default();
        self.started.elapsed().saturating_sub(self.paused_total + paused_now)
    }

    fn status(&self) -> Status {
        Status {
            phase: if self.paused_since.is_some() { Phase::Paused } else { Phase::Recording },
            elapsed_ms: self.elapsed().as_millis() as u64,
            recording_id: Some(self.meta.id.clone()),
            source: Some(self.meta.source.clone()),
            error: None,
        }
    }
}

#[derive(Default)]
pub struct Recorder {
    session: Mutex<Option<Session>>,
}

impl Recorder {
    pub fn status(&self) -> Status {
        self.session.lock().unwrap().as_ref().map(Session::status).unwrap_or_else(Status::idle)
    }

    /// What's being recorded and whether it's a game, for Discord presence.
    pub fn source(&self) -> Option<(String, bool)> {
        let session = self.session.lock().unwrap();
        session.as_ref().map(|s| (s.meta.source.clone(), s.meta.is_game))
    }

    /// Frame rates and format of the recording in progress, for the Advanced panel.
    pub fn live_stats(&self) -> Option<LiveCapture> {
        let session = self.session.lock().unwrap();
        let session = session.as_ref()?;
        Some(session.counters.sample(&session.meta.source))
    }

    pub fn is_active(&self) -> bool {
        self.session.lock().unwrap().is_some()
    }

    pub fn start(&self, app: &AppHandle, settings: &AppSettings) -> Result<Status, String> {
        // The master switch. Checked here rather than at each caller so a hotkey, the button, the
        // tray and anything added later all obey it without having to remember to.
        if !settings.recording_enabled {
            return Err("Recording is switched off".into());
        }
        let mut guard = self.session.lock().unwrap();
        if guard.is_some() {
            return Err("Already recording".into());
        }

        let target = sources::resolve(&settings.target)?;

        let inputs = audio_inputs(settings, target.pid);

        let meta = library::new_recording(app, &target.label, target.is_game)?;
        let paused = Arc::new(AtomicBool::new(false));
        let ready = Arc::new(AtomicBool::new(false));
        let counters = Arc::new(FrameCounters::default());
        let flags = CaptureFlags {
            app: app.clone(),
            video_path: PathBuf::from(&meta.video_path),
            thumb_path: library::thumb_path(&library::recordings_dir(app)?, &meta.id),
            with_audio: !inputs.is_empty(),
            fps: settings.fps,
            bitrate_scale: settings.quality.bitrate_scale(),
            full_range: settings.clip_full_range,
            paused: paused.clone(),
            ready: ready.clone(),
            counters: counters.clone(),
        };

        let control = match target.item {
            Item::Window(window) => start_capture::<Capture, _>(window, settings.show_cursor, settings.fps, flags),
            Item::Display(monitor) => start_capture::<Capture, _>(monitor, settings.show_cursor, settings.fps, flags),
        }?;

        let audio = (!inputs.is_empty()).then(|| {
            let callback = control.callback();
            let sink: audio::Sink = Box::new(move |pcm| match callback.lock().encoder.as_mut() {
                Some(encoder) => encoder.send_audio_buffer(pcm, 0).is_ok(),
                None => false,
            });
            AudioCapture::start(&inputs, paused.clone(), ready, settings.sound_effects, sink)
        });
        debug_log!("recording started: {} ({}) audio inputs: {inputs:?}", meta.id, target.label);
        crate::logs::info(format!("recording started: {} ({} audio inputs)", meta.id, inputs.len()));

        let session = Session {
            control,
            audio,
            paused,
            meta,
            started: Instant::now(),
            paused_total: Duration::ZERO,
            paused_since: None,
            counters,
        };
        let status = session.status();
        *guard = Some(session);
        drop(guard);

        sounds::play(app, Sound::Start);
        island::peek_status(app, Some(target.anchor));
        emit(app, &status);
        Ok(status)
    }

    pub fn set_paused(&self, app: &AppHandle, pause: bool) -> Result<Status, String> {
        let mut guard = self.session.lock().unwrap();
        let session = guard.as_mut().ok_or("Not recording")?;

        match (pause, session.paused_since) {
            (true, None) => {
                session.paused.store(true, Ordering::Relaxed);
                session.paused_since = Some(Instant::now());
            }
            (false, Some(since)) => {
                session.paused_total += since.elapsed();
                session.paused_since = None;
                session.paused.store(false, Ordering::Relaxed);
            }
            _ => {}
        }

        let status = session.status();
        drop(guard);
        // Pausing stops capture before the chime plays; resuming is covered by the mixer's guard.
        sounds::play(app, if pause { Sound::End } else { Sound::Start });
        emit(app, &status);
        island::peek_status(app, None);
        Ok(status)
    }

    pub fn toggle_pause(&self, app: &AppHandle) -> Result<Status, String> {
        let paused = self.status().phase == Phase::Paused;
        self.set_paused(app, !paused)
    }

    pub fn stop(&self, app: &AppHandle) -> Result<Status, String> {
        self.stop_with_error(app, None)
    }

    fn stop_with_error(&self, app: &AppHandle, error: Option<String>) -> Result<Status, String> {
        // Take the session out first so the lock is not held while the encoder flushes.
        let session = self.session.lock().unwrap().take().ok_or("Not recording")?;
        let elapsed = session.elapsed();

        // Audio first: its sink holds the capture handler and must stop feeding the encoder.
        if let Some(audio) = session.audio {
            audio.stop();
        }

        let callback = session.control.callback();
        if let Err(e) = session.control.stop() {
            debug_log!("capture thread stop: {e}");
        }
        // Capture thread has joined; finish the MP4 so the moov atom is written.
        let (encoder, size) = {
            let mut handler = callback.lock();
            (handler.encoder.take(), handler.encoded_size)
        };
        drop(callback);

        let delivered = session.counters.delivered.load(Ordering::Relaxed);
        let mut meta = session.meta;
        let mut error = error;
        match encoder {
            Some(encoder) => {
                // Still save metadata and notify the island if finalising fails.
                if let Err(e) = encoder.finish() {
                    error = Some(e.to_string());
                }
                meta.duration_ms = elapsed.as_millis() as u64;
                if meta.duration_ms > 0 {
                    meta.source_fps = Some((delivered as f64 * 1000.0 / meta.duration_ms as f64) as f32);
                }
                (meta.width, meta.height) = size.unwrap_or_default();
                library::save(app, &meta)?;
                crate::logs::info(format!("recording saved: {} ({}ms, game at {:.0} fps)", meta.id, meta.duration_ms, meta.source_fps.unwrap_or(0.0)));
                // Long recordings get their best moments found in the background.
                if error.is_none() && meta.duration_ms >= crate::highlights::AUTO_MIN_MS {
                    crate::highlights::scan_in_background(app, meta.id.clone());
                }
            }
            // e.g. the window stayed minimised the whole time: nothing was written.
            None => error = Some(error.unwrap_or_else(|| format!("No frames were captured from {}", meta.source))),
        }

        let status = Status {
            phase: Phase::Finished,
            elapsed_ms: meta.duration_ms,
            recording_id: size.map(|_| meta.id),
            source: Some(meta.source),
            error,
        };
        sounds::play(app, Sound::End);
        emit(app, &status);
        island::peek_result(app, None);
        Ok(status)
    }
}

/// Flashes a failed start on the island (used when recording was triggered by hotkey or tray).
pub fn report_failure(app: &AppHandle, message: &str) {
    let status = Status {
        phase: Phase::Finished,
        elapsed_ms: 0,
        recording_id: None,
        source: None,
        error: Some(message.to_string()),
    };
    sounds::play(app, Sound::End);
    emit(app, &status);
    island::peek_result(app, None);
}

fn emit(app: &AppHandle, status: &Status) {
    if let Err(e) = app.emit(STATUS_EVENT, status) {
        debug_log!("emit failed: {e}");
    }
}

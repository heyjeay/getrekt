//! Instant replay: a background capture that always holds the last N seconds, saved on a hotkey.
//!
//! Encoded (hardware H.264) into short MP4 segments on disk rather than raw frames in memory, so a
//! 5 minute buffer costs disk, not gigabytes of RAM. Saving finishes the live segment and joins the
//! newest segments without re-encoding (see `remux`).
//!
//! Threads per running buffer:
//! - capture thread: encodes frames into the live segment, swapping in a pre-built encoder on rotation
//! - preparer: builds the next segment's encoder ahead of time, so rotating doesn't stall capture
//! - finisher: finalises old segments and deletes ones older than the replay length
//! - watcher (one for the app): follows settings and Auto game detection, restarting the buffer

pub(crate) mod remux;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::encoder::VideoEncoder;
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;

use crate::audio::{self, AudioCapture};
use crate::config::debug_log;
use crate::island;
use crate::library;
use crate::pacing::Pacer;
use crate::stats::{CaptureFormat, FrameCounters, LiveCapture};
use crate::recorder::{self, EncoderSpec};
use crate::settings::{self, AppSettings, SettingsStore};
use crate::sounds::{self, Sound};
use crate::sources::{self, Item};

type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub const STATUS_EVENT: &str = "replay://status";
pub const SAVED_EVENT: &str = "replay://saved";

const TICKS_PER_SECOND: i64 = 10_000_000;
/// Shortest and longest a segment may be. See `segment_ticks`.
const MIN_SEGMENT_SECONDS: i64 = 5;
const MAX_SEGMENT_SECONDS: i64 = 15;
/// Ask for the next encoder this long before the swap; building one takes a moment.
const PREPARE_LEAD_TICKS: i64 = 3 * TICKS_PER_SECOND / 2;

/// How long one segment runs, for a Reclip window of `keep_seconds`.
///
/// Every swap builds a whole hardware H.264 encoder, and for the lead above two are alive at once,
/// so the swap is what the idle buffer actually costs in memory: at a five-second segment it spent
/// nearly a third of its life holding two encoders, sawing commit every few seconds for as long as
/// the app was open. Longer segments spend less of their life there — a 1.5s lead is 10% of fifteen
/// seconds against 30% of five.
///
/// They cost disk instead, because the buffer keeps one segment beyond the window so a save is
/// never short. A segment is therefore never longer than a third of the window: the disk overhead
/// stays around a third whatever length is chosen, rather than tripling a buffer somebody set to
/// fifteen seconds precisely to keep it small. The encoder emits a keyframe about every second, so
/// the saved clip lands within ~1s of the chosen length either way.
fn segment_ticks(keep_seconds: u32) -> i64 {
    (keep_seconds as i64 / 3).clamp(MIN_SEGMENT_SECONDS, MAX_SEGMENT_SECONDS) * TICKS_PER_SECOND
}
/// How often the watcher re-checks settings and which game Auto should follow.
const WATCH_EVERY: Duration = Duration::from_secs(5);
const SAVE_WAIT: Duration = Duration::from_secs(8);
/// A save normally takes about a second. Past this it's logged, with the step it's in, and a
/// thread snapshot is taken while it's still stuck.
const SLOW_SAVE: Duration = Duration::from_secs(15);
/// After that, a line this often until it finishes.
const SLOW_SAVE_REPEAT: Duration = Duration::from_secs(30);

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReplayStatus {
    pub enabled: bool,
    pub running: bool,
    pub seconds: u32,
    pub source: Option<String>,
    /// How much is actually saveable right now (grows to the replay length after starting).
    pub buffered_ms: u64,
    pub disk_bytes: u64,
    pub saving: bool,
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub recording_id: Option<String>,
    pub source: Option<String>,
    pub duration_ms: u64,
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------
// Shared between the capture handler, helper threads and the service
// ---------------------------------------------------------------------------

struct Segment {
    path: PathBuf,
    ticks: i64,
    bytes: u64,
    /// Frames the game delivered while this segment was written.
    delivered: u64,
}

struct FinishJob {
    encoder: VideoEncoder,
    seq: u64,
    path: PathBuf,
    ticks: i64,
    delivered: u64,
}

struct Prepared {
    encoder: VideoEncoder,
    seq: u64,
    path: PathBuf,
}

struct Buffer {
    dir: PathBuf,
    keep_ticks: AtomicI64,
    /// Read by the capture callback at each frame, so changing the Reclip length in Settings
    /// re-sizes segments without dropping the buffer.
    segment_ticks: AtomicI64,
    segments: Mutex<VecDeque<Segment>>,
    /// Highest segment sequence number the finisher has finalised, for `save` to wait on.
    finished: (Mutex<u64>, Condvar),
    next_seq: AtomicU64,
    /// Set while a save decides which segments it needs: nothing is deleted meanwhile.
    pinned: AtomicBool,
    /// The segments a save is reading. Recording carries on meanwhile, and without this a slow save
    /// kept every new segment too: 47 files and counting in one four-minute save.
    protected: Mutex<Vec<PathBuf>>,
    /// Protected segments that aged out of the buffer mid-save, deleted once it's done.
    held: Mutex<Vec<PathBuf>>,
    /// The capture item went away (game closed); the watcher restarts on its next tick.
    closed: AtomicBool,
    encoded_size: Mutex<Option<(u32, u32)>>,
}

impl Buffer {
    fn segment_path(&self, seq: u64) -> PathBuf {
        self.dir.join(format!("segment-{seq:06}.mp4"))
    }

    fn prune(&self) {
        if self.pinned.load(Ordering::SeqCst) {
            return;
        }
        let keep = self.keep_ticks.load(Ordering::Relaxed);
        let protected = self.protected.lock().unwrap();
        let mut segments = self.segments.lock().unwrap();
        // Keep one segment beyond the replay length so the saved clip is never short.
        while segments.len() > 1 && segments.iter().skip(1).map(|s| s.ticks).sum::<i64>() >= keep {
            if let Some(old) = segments.pop_front() {
                if protected.contains(&old.path) {
                    self.held.lock().unwrap().push(old.path);
                } else {
                    let _ = std::fs::remove_file(&old.path);
                }
            }
        }
    }

    /// A save is done with its segments: drop the ones that aged out while it read them.
    fn release(&self) {
        self.protected.lock().unwrap().clear();
        for path in self.held.lock().unwrap().drain(..) {
            let _ = std::fs::remove_file(path);
        }
        self.pinned.store(false, Ordering::SeqCst);
        self.prune();
    }
}

// ---------------------------------------------------------------------------
// Capture handler
// ---------------------------------------------------------------------------

struct Live {
    encoder: VideoEncoder,
    seq: u64,
    path: PathBuf,
    first_ts: Option<i64>,
    pacer: Pacer,
    /// Frames the game delivered during this segment, for the clip's source fps.
    delivered: u64,
}

pub struct ReplayFlags {
    buffer: Arc<Buffer>,
    fps: u32,
    bitrate_scale: f64,
    full_range: bool,
    with_audio: bool,
    ready: Arc<AtomicBool>,
    finish_tx: Sender<FinishJob>,
    prepare_tx: Sender<(EncoderSpec, u64, PathBuf)>,
    prepared_rx: Receiver<Result<Prepared, String>>,
    counters: Arc<FrameCounters>,
}

pub struct ReplayCapture {
    flags: ReplayFlags,
    spec: Option<EncoderSpec>,
    live: Option<Live>,
    preparing: bool,
    failed: bool,
}

impl GraphicsCaptureApiHandler for ReplayCapture {
    type Flags = ReplayFlags;
    type Error = BoxError;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self { flags: ctx.flags, spec: None, live: None, preparing: false, failed: false })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, _control: InternalCaptureControl) -> Result<(), Self::Error> {
        if self.failed {
            return Ok(());
        }
        if let Err(e) = self.handle_frame(frame) {
            // Don't take the app down over a background buffer; the watcher restarts it.
            crate::logs::warn(format!("replay capture failed: {e}"));
            self.failed = true;
            self.flags.buffer.closed.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        self.flags.buffer.closed.store(true, Ordering::SeqCst);
        Ok(())
    }
}

impl ReplayCapture {
    fn new_live(&mut self, spec: &EncoderSpec) -> Result<Live, BoxError> {
        let seq = self.flags.buffer.next_seq.fetch_add(1, Ordering::SeqCst);
        let path = self.flags.buffer.segment_path(seq);
        let (encoder, size) = recorder::build_encoder(spec, &path)?;
        *self.flags.buffer.encoded_size.lock().unwrap() = Some(size);
        *self.flags.counters.format.lock().unwrap() = Some(CaptureFormat::of(spec, size));
        Ok(Live { encoder, seq, path, first_ts: None, pacer: Pacer::new(self.flags.fps), delivered: 0 })
    }

    /// Hands the live segment to the finisher. Used on rotation and when a save needs it now.
    fn retire_live(&mut self) -> Option<u64> {
        let live = self.live.take()?;
        let seq = live.seq;
        let ticks = live.pacer.duration_ticks();
        let job = FinishJob { encoder: live.encoder, seq, path: live.path, ticks, delivered: live.delivered };
        let _ = self.flags.finish_tx.send(job);
        Some(seq)
    }

    fn handle_frame(&mut self, frame: &mut Frame) -> Result<(), BoxError> {
        let ts = frame.timestamp()?.Duration;
        let spec = *self.spec.get_or_insert(EncoderSpec {
            width: frame.width() & !1,
            height: frame.height() & !1,
            fps: self.flags.fps,
            bitrate_scale: self.flags.bitrate_scale,
            with_audio: self.flags.with_audio,
            full_range: self.flags.full_range,
        });

        if self.live.is_none() {
            // First segment, or the one right after a save took the live segment. If an encoder is
            // already being prepared, wait for it: building a second one here would finish segments
            // out of order.
            let prepared = if self.preparing {
                Some(self.flags.prepared_rx.recv_timeout(Duration::from_secs(3)).map_err(|_| "replay encoder didn't start")??)
            } else {
                None
            };
            self.live = Some(match prepared {
                Some(p) => Live {
                    encoder: p.encoder,
                    seq: p.seq,
                    path: p.path,
                    first_ts: None,
                    pacer: Pacer::new(self.flags.fps),
                    delivered: 0,
                },
                None => self.new_live(&spec)?,
            });
            self.preparing = false;
            self.flags.ready.store(true, Ordering::Relaxed);
        }

        let elapsed = {
            let live = self.live.as_mut().expect("live segment");
            ts - *live.first_ts.get_or_insert(ts)
        };

        let segment = self.flags.buffer.segment_ticks.load(Ordering::Relaxed);
        if !self.preparing && elapsed >= segment - PREPARE_LEAD_TICKS {
            let seq = self.flags.buffer.next_seq.fetch_add(1, Ordering::SeqCst);
            let _ = self.flags.prepare_tx.send((spec, seq, self.flags.buffer.segment_path(seq)));
            self.preparing = true;
        }

        if elapsed >= segment {
            match self.flags.prepared_rx.try_recv() {
                Ok(Ok(next)) => {
                    self.retire_live();
                    self.live = Some(Live {
                        encoder: next.encoder,
                        seq: next.seq,
                        path: next.path,
                        first_ts: Some(ts),
                        pacer: Pacer::new(self.flags.fps),
                        delivered: 0,
                    });
                    self.preparing = false;
                }
                Ok(Err(e)) => return Err(e.into()),
                // Not ready yet: keep writing to this segment a little longer rather than stall.
                Err(_) => {}
            }
        }

        self.flags.counters.delivered.fetch_add(1, Ordering::Relaxed);
        let live = self.live.as_mut().expect("live segment");
        live.delivered += 1;
        if let Some(at) = live.pacer.place(ts) {
            live.encoder.send_frame_at(frame, at)?;
            self.flags.counters.encoded.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// A running buffer
// ---------------------------------------------------------------------------

/// What the buffer was started with. Any change means a restart (segments can't mix formats).
#[derive(PartialEq, Clone, Debug)]
struct Signature {
    target: String,
    fps: u32,
    quality: String,
    cursor: bool,
    audio: String,
}

impl Signature {
    fn of(settings: &AppSettings, target_key: &str) -> Self {
        Self {
            target: target_key.to_string(),
            fps: settings.fps,
            quality: format!("{:?}", settings.quality),
            cursor: settings.show_cursor,
            audio: format!("{:?}/{:?}/{}", settings.system_audio, settings.audio_output, settings.microphone),
        }
    }
}

struct Running {
    signature: Signature,
    source: String,
    is_game: bool,
    buffer: Arc<Buffer>,
    control: CaptureControl<ReplayCapture, BoxError>,
    audio: Option<AudioCapture>,
    finisher: JoinHandle<()>,
    preparer: JoinHandle<()>,
    counters: Arc<FrameCounters>,
}

fn start(app: &AppHandle, settings: &AppSettings) -> Result<Running, String> {
    let target = sources::resolve(&settings.target)?;
    let dir = app.path().app_cache_dir().map_err(|e| e.to_string())?.join("replay");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let buffer = Arc::new(Buffer {
        dir,
        keep_ticks: AtomicI64::new(settings.replay_seconds as i64 * TICKS_PER_SECOND),
        segment_ticks: AtomicI64::new(segment_ticks(settings.replay_seconds)),
        segments: Mutex::default(),
        finished: (Mutex::new(0), Condvar::new()),
        next_seq: AtomicU64::new(1),
        pinned: AtomicBool::new(false),
        protected: Mutex::default(),
        held: Mutex::default(),
        closed: AtomicBool::new(false),
        encoded_size: Mutex::default(),
    });

    let (finish_tx, finish_rx) = mpsc::channel::<FinishJob>();
    let finisher = {
        let buffer = buffer.clone();
        std::thread::Builder::new()
            .name("replay-finisher".into())
            .spawn(move || {
                while let Ok(job) = finish_rx.recv() {
                    let ok = job.encoder.finish().is_ok() && job.ticks > 0;
                    let bytes = std::fs::metadata(&job.path).map(|m| m.len()).unwrap_or(0);
                    if ok {
                        let segment = Segment { path: job.path, ticks: job.ticks, bytes, delivered: job.delivered };
                        buffer.segments.lock().unwrap().push_back(segment);
                        buffer.prune();
                    } else {
                        let _ = std::fs::remove_file(&job.path);
                    }
                    let (lock, ready) = &buffer.finished;
                    let mut finished = lock.lock().unwrap();
                    *finished = (*finished).max(job.seq);
                    ready.notify_all();
                }
            })
            .map_err(|e| e.to_string())?
    };

    let (prepare_tx, prepare_rx) = mpsc::channel::<(EncoderSpec, u64, PathBuf)>();
    let (prepared_tx, prepared_rx) = mpsc::channel::<Result<Prepared, String>>();
    let preparer = std::thread::Builder::new()
        .name("replay-preparer".into())
        .spawn(move || {
            let _ = wasapi::initialize_mta();
            while let Ok((spec, seq, path)) = prepare_rx.recv() {
                let result = recorder::build_encoder(&spec, &path)
                    .map(|(encoder, _)| Prepared { encoder, seq, path })
                    .map_err(|e| e.to_string());
                if prepared_tx.send(result).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;

    let inputs = recorder::audio_inputs(settings, target.pid);
    let ready = Arc::new(AtomicBool::new(false));
    let counters = Arc::new(FrameCounters::default());
    let flags = ReplayFlags {
        buffer: buffer.clone(),
        fps: settings.fps,
        bitrate_scale: settings.quality.bitrate_scale(),
        full_range: settings.clip_full_range,
        with_audio: !inputs.is_empty(),
        ready: ready.clone(),
        finish_tx,
        prepare_tx,
        prepared_rx,
        counters: counters.clone(),
    };
    let control = match target.item {
        Item::Window(window) => recorder::start_capture::<ReplayCapture, _>(window, settings.show_cursor, settings.fps, flags),
        Item::Display(monitor) => recorder::start_capture::<ReplayCapture, _>(monitor, settings.show_cursor, settings.fps, flags),
    }?;

    let audio = (!inputs.is_empty()).then(|| {
        let callback = control.callback();
        let sink: audio::Sink = Box::new(move |pcm| {
            // Between a save and the next frame there is briefly no live segment; drop that audio.
            if let Some(live) = callback.lock().live.as_mut() {
                let _ = live.encoder.send_audio_buffer(pcm, 0);
            }
            true
        });
        AudioCapture::start(&inputs, Arc::new(AtomicBool::new(false)), ready, false, sink)
    });

    // Game names are useful; other window titles can be personal (browser tabs, chats).
    let what = if target.is_game { target.label.clone() } else { key_label(&target.key).to_string() };
    crate::logs::info(format!("reclip buffer started on {what} ({}s, {} fps)", settings.replay_seconds, settings.fps));
    Ok(Running {
        signature: Signature::of(settings, &target.key),
        source: target.label,
        is_game: target.is_game,
        buffer,
        control,
        audio,
        finisher,
        preparer,
        counters,
    })
}

/// How long stopping the old buffer may take before we give up waiting and carry on.
const STOP_LIMIT: Duration = Duration::from_secs(5);

/// Stops a buffer, but never waits forever: if a capture or encoder shutdown hangs (a closed window,
/// a stuck driver), it's left to finish on its own thread and the app moves on.
fn stop_bounded(running: Running) {
    let (done_tx, done_rx) = mpsc::channel();
    let spawned = std::thread::Builder::new().name("replay-stop".into()).spawn(move || {
        stop(running);
        let _ = done_tx.send(());
    });
    match spawned {
        Ok(_) => {
            if done_rx.recv_timeout(STOP_LIMIT).is_err() {
                crate::logs::warn("reclip buffer took over 5s to stop; carrying on without waiting");
            }
        }
        Err(e) => crate::logs::error(format!("couldn't stop the reclip buffer: {e}")),
    }
}

/// A source key for the log, without window titles (they can be personal).
fn key_label(key: &str) -> &str {
    key.split(':').next().unwrap_or("source")
}

fn stop(running: Running) {
    if let Some(audio) = running.audio {
        audio.stop();
    }
    let callback = running.control.callback();
    let _ = running.control.stop();
    // Dropping the handler closes both channels, which ends the helper threads once they drain.
    {
        let mut handler = callback.lock();
        handler.retire_live();
        let (dead_tx, _) = mpsc::channel();
        let (dead_prepare, _) = mpsc::channel();
        handler.flags.finish_tx = dead_tx;
        handler.flags.prepare_tx = dead_prepare;
    }
    drop(callback);
    let _ = running.preparer.join();
    let _ = running.finisher.join();
    let _ = std::fs::remove_dir_all(&running.buffer.dir);
    debug_log!("replay buffer stopped");
}

// ---------------------------------------------------------------------------
// Service
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct ReplayService {
    running: Mutex<Option<Running>>,
    status: Mutex<ReplayStatus>,
    saving: AtomicBool,
    wake: Mutex<Option<Sender<()>>>,
}

/// Where a save is up to, for the watchdog.
#[derive(Default)]
struct SaveProgress {
    step: Mutex<&'static str>,
    /// Segments joined so far, of `segments`.
    joined: Arc<AtomicUsize>,
    segments: AtomicUsize,
}

impl SaveProgress {
    fn step(&self, step: &'static str) {
        *self.step.lock().unwrap() = step;
    }

    fn describe(&self) -> String {
        let step = *self.step.lock().unwrap();
        let total = self.segments.load(Ordering::Relaxed);
        if step == "joining segments" && total > 0 {
            let at = (self.joined.load(Ordering::Relaxed) + 1).min(total);
            format!("{step} ({at} of {total})")
        } else {
            step.to_string()
        }
    }
}

/// Watches a save until the returned sender is dropped. A slow one gets a log line naming the
/// step it's in, then one every half minute, and a thread snapshot the first time, taken while
/// it's still stuck rather than after it has sorted itself out.
fn watch_save(progress: Arc<SaveProgress>) -> mpsc::Sender<()> {
    let (done, finished) = mpsc::channel::<()>();
    let _ = std::thread::Builder::new().name("reclip-watchdog".into()).spawn(move || {
        let started = Instant::now();
        let mut wait = SLOW_SAVE;
        let mut snapped = false;
        while let Err(mpsc::RecvTimeoutError::Timeout) = finished.recv_timeout(wait) {
            crate::logs::warn(format!("reclip save is slow: {}s in, {}", started.elapsed().as_secs(), progress.describe()));
            if !snapped {
                snapped = true;
                if let Some(path) = crate::logs::snapshot("slow-reclip") {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    crate::logs::warn(format!("took a thread snapshot of the slow save: {name}"));
                }
            }
            wait = SLOW_SAVE_REPEAT;
        }
    });
    done
}

/// Whether the buffer would be capturing a desktop nobody asked for.
///
/// Auto means "follow whatever game is running". With none running it resolves to the primary
/// display, and buffering that is thirty seconds of somebody's desktop that will never be
/// reclipped — paid for with a hardware H.264 encoder rebuilt every segment, two alive at once
/// across each swap. A display chosen by hand in the Record menu is a different thing: that was
/// asked for, so it buffers.
fn idle_desktop(target: &settings::CaptureTarget, is_game: Option<bool>) -> bool {
    matches!(target, settings::CaptureTarget::Auto) && is_game != Some(true)
}

impl ReplayService {
    pub fn status(&self) -> ReplayStatus {
        self.status.lock().unwrap().clone()
    }

    fn publish(&self, app: &AppHandle) {
        let settings = app.state::<SettingsStore>().get(app);
        let status = {
            let running = self.running.lock().unwrap();
            let (buffered, bytes) = running
                .as_ref()
                .map(|r| {
                    let segments = r.buffer.segments.lock().unwrap();
                    let ticks: i64 = segments.iter().map(|s| s.ticks).sum();
                    let keep = settings.replay_seconds as i64 * TICKS_PER_SECOND;
                    ((ticks.min(keep) / 10_000) as u64, segments.iter().map(|s| s.bytes).sum())
                })
                .unwrap_or_default();
            let mut status = self.status.lock().unwrap();
            status.enabled = settings.replay_enabled;
            status.running = running.is_some();
            status.seconds = settings.replay_seconds;
            status.source = running.as_ref().map(|r| r.source.clone());
            status.buffered_ms = buffered;
            status.disk_bytes = bytes;
            status.saving = self.saving.load(Ordering::SeqCst);
            status.clone()
        };
        let _ = app.emit(STATUS_EVENT, status);
    }

    /// Re-check settings now instead of on the next tick (after Settings changes).
    pub fn poke(&self) {
        if let Some(wake) = self.wake.lock().unwrap().as_ref() {
            let _ = wake.send(());
        }
    }

    /// Starts the watcher that keeps the buffer matching settings and following Auto game detection.
    pub fn start_watcher(app: &AppHandle) {
        let (wake_tx, wake_rx) = mpsc::channel();
        *app.state::<ReplayService>().wake.lock().unwrap() = Some(wake_tx);
        let app = app.clone();
        let _ = std::thread::Builder::new().name("replay-watcher".into()).spawn(move || loop {
            app.state::<ReplayService>().reconcile(&app);
            // The voice command only has something to do while the buffer is up, so it follows it
            // on the same tick — after reconcile, which is what notices a game opening or closing.
            app.state::<crate::voice::VoiceService>().apply(&app);
            match wake_rx.recv_timeout(WATCH_EVERY) {
                Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        });
    }

    fn reconcile(&self, app: &AppHandle) {
        if self.saving.load(Ordering::SeqCst) {
            return;
        }
        let settings = app.state::<SettingsStore>().get(app);

        // The master switch stops the buffer too: one that kept capturing thirty seconds of the
        // screen in the background would not be off in the way anybody means it.
        if !settings.replay_enabled || !settings.recording_enabled {
            // Taken out first: stopping can take a while, and nothing else may wait on this lock meanwhile.
            let old = self.running.lock().unwrap().take();
            if let Some(running) = old {
                stop_bounded(running);
            }
            self.status.lock().unwrap().error = None;
            self.publish(app);
            return;
        }

        // Resolving is what notices a game launching or closing in Auto mode.
        let resolved = sources::resolve(&settings.target).ok();

        // Auto with no game running means the fallback: the primary display. Buffering that is
        // thirty seconds of somebody's desktop nobody will ever reclip, and it is not free —
        // every segment builds a hardware H.264 encoder, and for the swap's lead two of them
        // exist at once. Measured: ~600 MB to 1.4 GB of commit sawing every few seconds while
        // idle, against ~100 MB with the buffer stopped.
        //
        // So Auto waits for something worth keeping. Picking a display in the Record menu is an
        // explicit answer and still buffers, because then it was asked for.
        if idle_desktop(&settings.target, resolved.as_ref().map(|r| r.is_game)) {
            let old = self.running.lock().unwrap().take();
            if let Some(running) = old {
                crate::logs::info("reclip buffer stopped: no game to follow");
                stop_bounded(running);
            }
            self.status.lock().unwrap().error = None;
            self.publish(app);
            return;
        }

        let key = resolved.map(|t| t.key).unwrap_or_default();
        let wanted = Signature::of(&settings, &key);
        let restart = {
            let running = self.running.lock().unwrap();
            match running.as_ref() {
                Some(r) => {
                    r.buffer.keep_ticks.store(settings.replay_seconds as i64 * TICKS_PER_SECOND, Ordering::Relaxed);
                    r.buffer.segment_ticks.store(segment_ticks(settings.replay_seconds), Ordering::Relaxed);
                    r.buffer.prune();
                    r.signature != wanted || r.buffer.closed.load(Ordering::SeqCst) || r.control.is_finished()
                }
                None => true,
            }
        };

        if restart {
            let old = self.running.lock().unwrap().take();
            if let Some(old) = old {
                crate::logs::info(format!("reclip buffer restarting on {}", key_label(&key)));
                stop_bounded(old);
            }
            match start(app, &settings) {
                Ok(running) => {
                    self.status.lock().unwrap().error = None;
                    *self.running.lock().unwrap() = Some(running);
                }
                Err(e) => {
                    let mut status = self.status.lock().unwrap();
                    // Retried every few seconds; only log when the reason changes.
                    if status.error.as_deref() != Some(e.as_str()) {
                        crate::logs::warn(format!("reclip buffer can't start: {e}"));
                    }
                    status.error = Some(e);
                }
            }
        }
        self.publish(app);
    }

    /// What the buffer is capturing and whether it's a game, for Discord presence.
    pub fn source(&self) -> Option<(String, bool)> {
        let running = self.running.lock().unwrap();
        running.as_ref().map(|r| (r.source.clone(), r.is_game))
    }

    /// The buffer's capture and encode size and encoder, for support logs.
    pub fn capture_format(&self) -> Option<String> {
        let running = self.running.lock().unwrap();
        let running = running.as_ref()?;
        let format = running.counters.format.lock().unwrap().map(|f| format!("{f:?}")).unwrap_or_else(|| "starting".into());
        Some(format)
    }

    /// Frame rates and format of the buffer's capture, for the Advanced panel.
    pub fn live_stats(&self) -> Option<LiveCapture> {
        let running = self.running.lock().unwrap();
        let running = running.as_ref()?;
        Some(running.counters.sample(&running.source))
    }

    pub fn shutdown(&self) {
        *self.wake.lock().unwrap() = None;
        let old = self.running.lock().unwrap().take();
        if let Some(running) = old {
            stop_bounded(running);
        }
    }

    /// Saves the last `replay_seconds` as a clip in the library.
    pub fn save(&self, app: &AppHandle) -> Result<Saved, String> {
        if self.saving.swap(true, Ordering::SeqCst) {
            return Err("Already saving a reclip".into());
        }
        self.publish(app);
        let started = Instant::now();
        let progress = Arc::new(SaveProgress::default());
        let watching = watch_save(progress.clone());
        let result = self.save_inner(app, &progress);
        drop(watching);
        self.saving.store(false, Ordering::SeqCst);
        if let Err(e) = &result {
            crate::logs::warn(format!("reclip failed after {:.1}s: {e}", started.elapsed().as_secs_f32()));
        }

        let saved = match &result {
            Ok(saved) => saved.clone(),
            Err(e) => Saved { recording_id: None, source: None, duration_ms: 0, error: Some(e.clone()) },
        };
        if saved.error.is_none() {
            sounds::play(app, Sound::Reclip);
        }
        let _ = app.emit(SAVED_EVENT, &saved);
        // Drop the island on the game's monitor, not wherever the last recording happened to be.
        let settings = app.state::<SettingsStore>().get(app);
        island::peek_result(app, sources::resolve(&settings.target).ok().map(|t| t.anchor));
        self.publish(app);
        self.poke();
        result
    }

    fn save_inner(&self, app: &AppHandle, progress: &SaveProgress) -> Result<Saved, String> {
        let started = Instant::now();
        let settings = app.state::<SettingsStore>().get(app);
        let (buffer, callback, source, is_game) = {
            let running = self.running.lock().unwrap();
            let r = running.as_ref().ok_or(if !settings.recording_enabled {
                "Recording is switched off"
            } else if settings.replay_enabled {
                "Reclip is still starting"
            } else {
                "Reclip is off. Turn it on in Settings."
            })?;
            (r.buffer.clone(), r.control.callback(), r.source.clone(), r.is_game)
        };

        buffer.pinned.store(true, Ordering::SeqCst);
        let unpin = scopeguard(|| buffer.release());

        // Finish the segment being written so the save includes the last few seconds too.
        progress.step("finishing the segment being recorded");
        let wait_for = callback.lock().retire_live();
        drop(callback);
        if let Some(seq) = wait_for {
            let (lock, ready) = &buffer.finished;
            let finished = lock.lock().unwrap();
            let (finished, timeout) = ready.wait_timeout_while(finished, SAVE_WAIT, |done| *done < seq).unwrap();
            if timeout.timed_out() && *finished < seq {
                return Err("Timed out finishing the reclip".into());
            }
        }

        let waited = started.elapsed();
        progress.step("choosing segments");
        let keep = settings.replay_seconds as i64 * TICKS_PER_SECOND;
        let (paths, skip, source_fps) = {
            let segments = buffer.segments.lock().unwrap();
            let mut chosen = Vec::new();
            let mut total = 0i64;
            let mut delivered = 0u64;
            for segment in segments.iter().rev() {
                chosen.push(segment.path.clone());
                total += segment.ticks;
                delivered += segment.delivered;
                if total >= keep {
                    break;
                }
            }
            chosen.reverse();
            let seconds = total as f64 / TICKS_PER_SECOND as f64;
            let source_fps = (seconds > 0.0).then(|| (delivered as f64 / seconds) as f32);
            (chosen, (total - keep).max(0), source_fps)
        };
        if paths.is_empty() {
            return Err("Nothing recorded yet. Give it a few seconds.".into());
        }
        // From here only these files matter; recording can carry on pruning around them.
        *buffer.protected.lock().unwrap() = paths.clone();
        buffer.pinned.store(false, Ordering::SeqCst);
        progress.segments.store(paths.len(), Ordering::Relaxed);

        let mut meta = library::new_recording(app, &source, is_game)?;
        meta.title = format!("{source} - Reclip {}", chrono::Local::now().format("%H:%M"));
        let out = PathBuf::from(&meta.video_path);
        progress.step("joining segments");
        let join_started = Instant::now();
        let ticks = remux::join_counted(paths, skip, out.clone(), Some(progress.joined.clone())).map_err(|e| {
            let _ = std::fs::remove_file(&out);
            format!("Couldn't save the reclip: {e}")
        })?;
        drop(unpin);
        let joined = join_started.elapsed();

        progress.step("making the thumbnail");
        let thumb_started = Instant::now();
        let thumb = library::thumb_path(&library::recordings_dir(app)?, &meta.id);
        if let Err(e) = remux::thumbnail(out, thumb) {
            crate::logs::warn(format!("replay thumbnail failed: {e}"));
        }
        meta.duration_ms = (ticks / 10_000) as u64;
        meta.source_fps = source_fps;
        (meta.width, meta.height) = buffer.encoded_size.lock().unwrap().unwrap_or_default();
        let thumbed = thumb_started.elapsed();
        progress.step("adding it to the library");
        library::save(app, &meta)?;
        crate::logs::info(format!(
            "reclip saved: {} ({}ms, game at {:.0} fps) in {:.1}s: segment {:.1}s, join {:.1}s, thumbnail {:.1}s",
            meta.id,
            meta.duration_ms,
            meta.source_fps.unwrap_or(0.0),
            started.elapsed().as_secs_f32(),
            waited.as_secs_f32(),
            joined.as_secs_f32(),
            thumbed.as_secs_f32()
        ));

        Ok(Saved { recording_id: Some(meta.id), source: Some(source), duration_ms: meta.duration_ms, error: None })
    }
}

/// Runs a closure when dropped, so early returns still unpin the buffer.
fn scopeguard<F: FnOnce()>(f: F) -> impl Drop {
    struct Guard<F: FnOnce()>(Option<F>);
    impl<F: FnOnce()> Drop for Guard<F> {
        fn drop(&mut self) {
            if let Some(f) = self.0.take() {
                f();
            }
        }
    }
    Guard(Some(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIVE_SECONDS: i64 = 5 * TICKS_PER_SECOND;

    fn buffer_with(count: usize, name: &str) -> (Arc<Buffer>, Vec<PathBuf>) {
        let dir = std::env::temp_dir().join(format!("getrekt-buffer-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let buffer = Arc::new(Buffer {
            dir: dir.clone(),
            keep_ticks: AtomicI64::new(30 * TICKS_PER_SECOND),
            segment_ticks: AtomicI64::new(segment_ticks(30)),
            segments: Mutex::default(),
            finished: (Mutex::new(0), Condvar::new()),
            next_seq: AtomicU64::new(1),
            pinned: AtomicBool::new(false),
            protected: Mutex::default(),
            held: Mutex::default(),
            closed: AtomicBool::new(false),
            encoded_size: Mutex::default(),
        });
        let mut paths = Vec::new();
        for seq in 0..count as u64 {
            let path = buffer.segment_path(seq);
            std::fs::write(&path, b"segment").unwrap();
            buffer.segments.lock().unwrap().push_back(Segment { path: path.clone(), ticks: FIVE_SECONDS, bytes: 7, delivered: 300 });
            paths.push(path);
        }
        (buffer, paths)
    }

    fn record_more(buffer: &Buffer, from: u64, count: u64) {
        for seq in from..from + count {
            let path = buffer.segment_path(seq);
            std::fs::write(&path, b"segment").unwrap();
            buffer.segments.lock().unwrap().push_back(Segment { path, ticks: FIVE_SECONDS, bytes: 7, delivered: 300 });
            buffer.prune();
        }
    }

    fn files(buffer: &Buffer) -> usize {
        std::fs::read_dir(&buffer.dir).unwrap().count()
    }

    #[test]
    fn a_slow_save_keeps_its_segments_but_not_everything_after_them() {
        let (buffer, paths) = buffer_with(8, "slow");
        // The save has chosen its segments and is reading them; recording carries on for two minutes.
        *buffer.protected.lock().unwrap() = paths.clone();
        record_more(&buffer, 8, 24);

        assert!(paths.iter().all(|p| p.exists()), "the save's segments must survive until it's done");
        // Its 8, plus the live 30 seconds (7 segments) and the one kept beyond it. Before, all 32.
        assert!(files(&buffer) <= 8 + 8, "{} files piled up", files(&buffer));

        buffer.release();
        assert!(paths.iter().all(|p| !p.exists()), "aged-out segments go once the save is done");
        assert_eq!(files(&buffer), buffer.segments.lock().unwrap().len());
        let _ = std::fs::remove_dir_all(&buffer.dir);
    }

    #[test]
    fn while_a_save_is_still_choosing_nothing_is_deleted() {
        let (buffer, paths) = buffer_with(8, "choosing");
        buffer.pinned.store(true, Ordering::SeqCst);
        record_more(&buffer, 8, 4);
        assert!(paths.iter().all(|p| p.exists()));
        assert_eq!(files(&buffer), 12);
        buffer.release();
        assert!(files(&buffer) < 12, "pruned as soon as the save lets go");
        let _ = std::fs::remove_dir_all(&buffer.dir);
    }

    /// Segments stay short enough that the one kept beyond the window isn't most of the buffer,
    /// and long enough that the encoder isn't rebuilt every few seconds.
    #[test]
    fn a_segment_is_never_more_than_a_third_of_the_window() {
        for seconds in settings::REPLAY_LENGTHS {
            let segment = segment_ticks(seconds) / TICKS_PER_SECOND;
            assert!(
                segment >= MIN_SEGMENT_SECONDS && segment <= MAX_SEGMENT_SECONDS,
                "{seconds}s window gave a {segment}s segment"
            );
            // The buffer keeps one segment past the window, so this bounds the disk overhead.
            let longest = seconds as i64 + segment;
            assert!(longest <= seconds as i64 * 2, "a {seconds}s Reclip would hold {longest}s on disk");
        }
        assert_eq!(segment_ticks(15) / TICKS_PER_SECOND, MIN_SEGMENT_SECONDS, "the shortest window takes the floor");
        assert_eq!(segment_ticks(30) / TICKS_PER_SECOND, 10, "the default splits into three");
        assert_eq!(segment_ticks(300) / TICKS_PER_SECOND, MAX_SEGMENT_SECONDS, "and a long one is capped");
    }

    /// The rule that keeps GetRekt from encoding a desktop nobody asked it to.
    #[test]
    fn auto_buffers_a_game_but_not_an_idle_desktop() {
        let auto = settings::CaptureTarget::Auto;
        let display = settings::CaptureTarget::Display { index: 1 };

        assert!(!idle_desktop(&auto, Some(true)), "a game is what Auto is waiting for");
        assert!(idle_desktop(&auto, Some(false)), "Auto falling back to a display means no game is running");
        assert!(idle_desktop(&auto, None), "nothing resolved is not worth buffering either");
        assert!(!idle_desktop(&display, Some(false)), "a display picked by hand was asked for");
        assert!(!idle_desktop(&settings::CaptureTarget::Window { process: "x.exe".into(), title: "X".into() }, Some(false)),
            "so was a window");
    }

    #[test]
    fn the_watchdog_says_where_a_save_is() {
        let progress = SaveProgress::default();
        progress.step("finishing the segment being recorded");
        assert_eq!(progress.describe(), "finishing the segment being recorded");
        progress.step("joining segments");
        progress.segments.store(7, Ordering::Relaxed);
        progress.joined.store(2, Ordering::Relaxed);
        assert_eq!(progress.describe(), "joining segments (3 of 7)");
        progress.joined.store(7, Ordering::Relaxed);
        assert_eq!(progress.describe(), "joining segments (7 of 7)");
    }
}

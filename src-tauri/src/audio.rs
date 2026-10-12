//! System/app loopback + microphone capture, mixed into the encoder's PCM stream.
//!
//! WASAPI loopback delivers nothing while the system is silent, and the encoder stamps audio by
//! sample count, so the mixer runs on a wall clock and pads with silence. That keeps audio locked to
//! the video no matter what is (or isn't) playing.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;
use wasapi::{initialize_mta, AudioClient, DeviceEnumerator, DeviceState, Direction, SampleType, StreamMode, WaveFormat};

use crate::config::debug_log;

type BoxError = Box<dyn std::error::Error + Send + Sync>;
type Buffer = Arc<Mutex<VecDeque<f32>>>;

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u32 = 2;

const TICK: Duration = Duration::from_millis(10);
/// Mixer trails real time slightly so device packets have arrived before we pull them.
const LATENCY: Duration = Duration::from_millis(60);
/// Cap per-source buffering; anything beyond this is clock drift and gets dropped.
const MAX_BUFFERED: usize = (SAMPLE_RATE * CHANNELS / 4) as usize;
const MIC_GAIN: f32 = 1.0;
/// How long to wait before opening a source again after it drops out.
const SOURCE_RETRY: Duration = Duration::from_secs(3);
/// Device loopback hears our own start chime (~0.5s after trimming), so it's muted briefly after start/resume.
const CHIME_GUARD: Duration = Duration::from_millis(700);

/// Names of virtual mixers (Sonar, Voicemeeter, VB-Cable, Wave Link...). Apps are routed across
/// several of these, so looping back just one misses audio; the physical device gets the final mix.
const VIRTUAL_MARKERS: &[&str] =
    &["virtual", "sonar", "voicemeeter", "vb-audio", "cable input", "wave link", "nvidia broadcast", "steam streaming"];

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OutputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_virtual: bool,
}

#[derive(Clone, Debug)]
pub enum Input {
    /// Loopback of one output device, by endpoint id.
    Output(String),
    /// Loopback of one process tree, e.g. just the game.
    Process(u32),
    /// Default microphone.
    Microphone,
}

/// Where the mixed PCM goes. Returns false once the destination is gone.
pub type Sink = Box<dyn FnMut(&[u8]) -> bool + Send>;

pub struct AudioCapture {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl AudioCapture {
    /// `ready` flips once the encoder exists; the audio clock starts at that moment.
    /// `guard_chime` mutes device loopback right after start/resume so the start sound isn't recorded.
    pub fn start(
        inputs: &[Input],
        paused: Arc<AtomicBool>,
        ready: Arc<AtomicBool>,
        guard_chime: bool,
        sink: Sink,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::new();
        let mut sources = Sources::default();

        for input in inputs.iter().cloned() {
            let buffer: Buffer = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_BUFFERED)));
            match input {
                Input::Microphone => sources.mic.push(buffer.clone()),
                // Process loopback never includes GetRekt itself, so it needs no chime guard.
                Input::Process(_) => sources.apps.push(buffer.clone()),
                Input::Output(_) if guard_chime => sources.guarded.push(buffer.clone()),
                Input::Output(_) => sources.apps.push(buffer.clone()),
            }
            let stop = stop.clone();
            let spawned = std::thread::Builder::new().name("audio-source".into()).spawn(move || {
                // A source drops out when its device is taken exclusively, reset or unplugged. The
                // recording carries on in silence, so keep reopening it instead of giving up for
                // good: the reclip buffer runs for hours and would lose the mic for all of them.
                let mut failures = 0u32;
                while !stop.load(Ordering::Relaxed) {
                    let recovered = failures > 0;
                    let started = || {
                        if recovered {
                            crate::logs::info(format!("audio source {input:?} is back"));
                        }
                    };
                    match capture(&input, &buffer, &stop, &started) {
                        Ok(()) => break,
                        Err(e) => {
                            failures += 1;
                            if failures == 1 || failures % 20 == 0 {
                                crate::logs::warn(format!("audio source {input:?} failed ({failures}): {e}"));
                            }
                            std::thread::sleep(SOURCE_RETRY);
                        }
                    }
                }
            });
            if let Ok(handle) = spawned {
                threads.push(handle);
            }
        }

        let mixer_stop = stop.clone();
        if let Ok(handle) = std::thread::Builder::new()
            .name("audio-mixer".into())
            .spawn(move || mix(sources, paused, ready, mixer_stop, sink))
        {
            threads.push(handle);
        }

        Self { stop, threads }
    }

    pub fn stop(self) {
        self.stop.store(true, Ordering::Relaxed);
        for handle in self.threads {
            let _ = handle.join();
        }
    }
}

fn capture(input: &Input, buffer: &Buffer, stop: &AtomicBool, on_start: &dyn Fn()) -> Result<(), BoxError> {
    initialize_mta().ok()?;

    let format = WaveFormat::new(32, 32, &SampleType::Float, SAMPLE_RATE as usize, CHANNELS as usize, None);
    let (mut client, mode) = match input {
        Input::Output(id) => (
            DeviceEnumerator::new()?.get_device(id)?.get_iaudioclient()?,
            StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: 2_000_000 },
        ),
        Input::Microphone => (
            DeviceEnumerator::new()?.get_default_device(&Direction::Capture)?.get_iaudioclient()?,
            StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: 2_000_000 },
        ),
        // Process loopback only supports event-driven streams.
        Input::Process(pid) => (
            AudioClient::new_application_loopback_client(*pid, true)?,
            StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 },
        ),
    };
    client.initialize_client(&format, &Direction::Capture, &mode)?;
    let event = match mode {
        StreamMode::EventsShared { .. } => Some(client.set_get_eventhandle()?),
        _ => None,
    };
    let reader = client.get_audiocaptureclient()?;
    client.start_stream()?;
    debug_log!("audio source {input:?} started");
    on_start();

    let block = format.get_blockalign() as usize;
    let mut bytes = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        while let Some(frames) = reader.get_next_packet_size()? {
            if frames == 0 {
                break;
            }
            bytes.resize(frames as usize * block, 0);
            let (read, info) = reader.read_from_device(&mut bytes)?;
            let len = read as usize * block;

            let mut samples = buffer.lock().unwrap();
            if info.flags.silent {
                // Silent packets may contain garbage; the flag is authoritative.
                samples.extend(std::iter::repeat_n(0.0, len / 4));
            } else {
                samples.extend(bytes[..len].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
            }
            let excess = samples.len().saturating_sub(MAX_BUFFERED);
            samples.drain(..excess);
        }

        match &event {
            Some(handle) => {
                let _ = handle.wait_for_event(TICK.as_millis() as u32);
            }
            None => std::thread::sleep(TICK),
        }
    }

    let _ = client.stop_stream();
    Ok(())
}

/// COM enumeration needs an MTA thread; command handlers don't guarantee one.
fn on_mta_thread<T: Send + 'static>(job: impl FnOnce() -> Result<T, BoxError> + Send + 'static) -> Result<T, String> {
    std::thread::spawn(move || {
        initialize_mta().ok().map_err(|e| e.to_string())?;
        job().map_err(|e| e.to_string())
    })
    .join()
    .map_err(|_| "audio device thread panicked".to_string())?
}

/// Microphones Windows can record from, for the voice command's picker.
pub fn input_devices() -> Result<Vec<OutputDevice>, String> {
    on_mta_thread(|| {
        let enumerator = DeviceEnumerator::new()?;
        let default_id = enumerator.get_default_device(&Direction::Capture)?.get_id()?;
        let mut devices = Vec::new();
        for device in &enumerator.get_device_collection(&Direction::Capture)? {
            let device = device?;
            if !matches!(device.get_state()?, DeviceState::Active) {
                continue;
            }
            let id = device.get_id()?;
            let name = device.get_friendlyname()?;
            let lower = name.to_lowercase();
            devices.push(OutputDevice {
                is_default: id == default_id,
                is_virtual: VIRTUAL_MARKERS.iter().any(|m| lower.contains(m)),
                id,
                name,
            });
        }
        Ok(devices)
    })
}

pub fn output_devices() -> Result<Vec<OutputDevice>, String> {
    on_mta_thread(|| {
        let enumerator = DeviceEnumerator::new()?;
        let default_id = enumerator.get_default_device(&Direction::Render)?.get_id()?;
        let mut devices = Vec::new();
        for device in &enumerator.get_device_collection(&Direction::Render)? {
            let device = device?;
            if !matches!(device.get_state()?, DeviceState::Active) {
                continue;
            }
            let id = device.get_id()?;
            let name = device.get_friendlyname()?;
            let lower = name.to_lowercase();
            devices.push(OutputDevice {
                is_default: id == default_id,
                is_virtual: VIRTUAL_MARKERS.iter().any(|m| lower.contains(m)),
                id,
                name,
            });
        }
        Ok(devices)
    })
}

/// Which outputs to loop back for "everything you hear".
///
/// A chosen device wins. Otherwise the default device, unless it's a virtual mixer channel, in which
/// case every physical output is captured, since that's where the mixer sends its final mix.
pub fn resolve_outputs(preferred: Option<&str>) -> Vec<Input> {
    let devices = match output_devices() {
        Ok(devices) => devices,
        Err(e) => {
            crate::logs::warn(format!("listing audio devices failed: {e}"));
            return Vec::new();
        }
    };

    if let Some(chosen) = preferred.and_then(|id| devices.iter().find(|d| d.id == id)) {
        return vec![Input::Output(chosen.id.clone())];
    }
    let Some(default) = devices.iter().find(|d| d.is_default) else { return Vec::new() };
    if !default.is_virtual {
        return vec![Input::Output(default.id.clone())];
    }

    let physical: Vec<Input> = devices.iter().filter(|d| !d.is_virtual).map(|d| Input::Output(d.id.clone())).collect();
    debug_log!("default output {} is virtual; capturing {} physical outputs", default.name, physical.len());
    if physical.is_empty() { vec![Input::Output(default.id.clone())] } else { physical }
}

fn pull(buffers: &[Buffer], out: &mut [f32], gain: f32) {
    for buffer in buffers {
        let mut samples = buffer.lock().unwrap();
        let take = out.len().min(samples.len());
        for (slot, sample) in out.iter_mut().zip(samples.drain(..take)) {
            *slot += sample * gain;
        }
    }
}

#[derive(Default)]
struct Sources {
    /// Device loopback that can hear the start chime.
    guarded: Vec<Buffer>,
    /// Loopback that can't (per-app, or chimes disabled).
    apps: Vec<Buffer>,
    mic: Vec<Buffer>,
}

impl Sources {
    fn clear(&self) {
        for buffer in self.guarded.iter().chain(&self.apps).chain(&self.mic) {
            buffer.lock().unwrap().clear();
        }
    }
}

fn mix(sources: Sources, paused: Arc<AtomicBool>, ready: Arc<AtomicBool>, stop: Arc<AtomicBool>, mut sink: Sink) {
    let guard_frames = (CHIME_GUARD.as_secs_f64() * SAMPLE_RATE as f64) as u64;
    let mut last = Instant::now();
    let mut active = Duration::ZERO;
    let mut written: u64 = 0;
    let mut was_live = false;
    let mut guard_left: u64 = 0;
    let mut floats: Vec<f32> = Vec::new();
    let mut pcm: Vec<u8> = Vec::new();

    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(TICK);
        let now = Instant::now();
        let elapsed = now - last;
        last = now;

        // Before the first frame and while paused, time doesn't exist for the recording.
        if !ready.load(Ordering::Relaxed) || paused.load(Ordering::Relaxed) {
            sources.clear();
            was_live = false;
            continue;
        }
        if !was_live {
            was_live = true;
            guard_left = guard_frames;
        }
        active += elapsed;

        let due = (active.saturating_sub(LATENCY).as_secs_f64() * SAMPLE_RATE as f64) as u64;
        let frames = due.saturating_sub(written) as usize;
        if frames == 0 {
            continue;
        }

        floats.clear();
        floats.resize(frames * CHANNELS as usize, 0.0);
        pull(&sources.guarded, &mut floats, 1.0);
        let muted = guard_left.min(frames as u64);
        if muted > 0 {
            floats[..muted as usize * CHANNELS as usize].fill(0.0);
            guard_left -= muted;
        }
        pull(&sources.apps, &mut floats, 1.0);
        pull(&sources.mic, &mut floats, MIC_GAIN);

        pcm.clear();
        pcm.reserve(floats.len() * 2);
        for sample in &floats {
            pcm.extend_from_slice(&((sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
        }

        if !sink(&pcm) {
            debug_log!("audio sink closed");
            break;
        }
        written += frames as u64;
    }
}

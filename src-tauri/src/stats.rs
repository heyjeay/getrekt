//! Numbers for the Advanced panel: what's inside a clip, how smooth it really is, and how a live
//! capture is keeping up.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use serde::Serialize;
use windows::core::{GUID, HSTRING};
use windows::Win32::Media::MediaFoundation::*;

use crate::config;
use crate::recorder::EncoderSpec;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Decoding a whole long clip would take a while; the first 20s tells the story.
const SMOOTHNESS_SECONDS: i64 = 20;
/// Mean per-sample difference below which a decoded frame counts as a repeat of the previous one.
/// H.264 never decodes a duplicated input frame bit-exactly, so exact equality would miss them.
const REPEAT_THRESHOLD: f64 = 0.05;

// ---------------------------------------------------------------------------
// Live capture counters
// ---------------------------------------------------------------------------

/// Shared with a capture handler, which bumps these from its thread.
#[derive(Default)]
pub struct FrameCounters {
    /// Frames Windows Graphics Capture handed us (the game's rate, up to the capture interval).
    pub delivered: AtomicU64,
    /// Frames that went into the file (at most the output fps).
    pub encoded: AtomicU64,
    /// Capture size, encoded size, bitrate (bps), target fps; known after the first frame.
    pub format: Mutex<Option<CaptureFormat>>,
    rate: Mutex<Option<(Instant, u64, u64)>>,
}

#[derive(Serialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CaptureFormat {
    pub capture_width: u32,
    pub capture_height: u32,
    pub width: u32,
    pub height: u32,
    pub bitrate_kbps: u32,
    pub fps: u32,
}

impl CaptureFormat {
    pub fn of(spec: &EncoderSpec, (width, height): (u32, u32)) -> Self {
        Self {
            capture_width: spec.width,
            capture_height: spec.height,
            width,
            height,
            bitrate_kbps: config::bitrate_for(width, height, spec.fps, spec.bitrate_scale) / 1000,
            fps: spec.fps,
        }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LiveCapture {
    pub source: String,
    /// Frames per second arriving from the game/window since the last reading.
    pub delivered_fps: f64,
    /// Frames per second written.
    pub encoded_fps: f64,
    pub format: Option<CaptureFormat>,
    pub encoder: &'static str,
}

impl FrameCounters {
    /// Rates since the previous call (first call: since nothing, so it reads 0 until the next poll).
    pub fn sample(&self, source: &str) -> LiveCapture {
        let now = Instant::now();
        let delivered = self.delivered.load(Ordering::Relaxed);
        let encoded = self.encoded.load(Ordering::Relaxed);
        let mut rate = self.rate.lock().unwrap();
        let (delivered_fps, encoded_fps) = match *rate {
            Some((at, d, e)) if now > at => {
                let secs = (now - at).as_secs_f64();
                ((delivered - d) as f64 / secs, (encoded - e) as f64 / secs)
            }
            _ => (0.0, 0.0),
        };
        *rate = Some((now, delivered, encoded));
        LiveCapture {
            source: source.to_string(),
            delivered_fps,
            encoded_fps,
            format: *self.format.lock().unwrap(),
            encoder: "H.264 · GPU (Media Foundation)",
        }
    }
}

// ---------------------------------------------------------------------------
// Clip analysis
// ---------------------------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct VideoInfo {
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub fps: f64,
    pub bitrate_kbps: u32,
    pub keyframe_interval_ms: u32,
    pub longest_frame_ms: u32,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AudioInfo {
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub bitrate_kbps: u32,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Smoothness {
    pub analyzed_seconds: f64,
    /// Frames that actually differ from the one before, per second: what the eye sees as smoothness.
    pub unique_fps: f64,
    /// Share of frames that look the same as the one before: still moments plus duplicates.
    pub repeated_percent: f64,
    /// Share of frames that are bit-for-bit copies of the one before. A game never draws the exact
    /// same picture twice while anything moves, so these are frames the capture had to fill in.
    pub duplicated_percent: f64,
    pub longest_freeze_ms: u32,
    /// Unique frames in each second, for the chart.
    pub per_second: Vec<u32>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ClipStats {
    pub file_bytes: u64,
    pub duration_ms: u64,
    pub total_bitrate_kbps: u32,
    pub video: VideoInfo,
    pub audio: Option<AudioInfo>,
}

/// Clips never change after they're written, so each is analysed once per run.
pub struct Cache<T>(Mutex<HashMap<String, T>>);

impl<T> Default for Cache<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Clone> Cache<T> {
    pub fn get(&self, id: &str) -> Option<T> {
        self.0.lock().unwrap().get(id).cloned()
    }

    pub fn put(&self, id: &str, value: T) {
        let mut cache = self.0.lock().unwrap();
        // Bounded; the panel only ever looks at a handful of clips.
        if cache.len() >= 32 {
            cache.clear();
        }
        cache.insert(id.to_string(), value);
    }
}

pub type StatsCache = Cache<ClipStats>;
pub type SmoothnessCache = Cache<Smoothness>;

fn codec_name(subtype: GUID) -> String {
    match subtype {
        s if s == MFVideoFormat_H264 => "H.264".into(),
        s if s == MFVideoFormat_HEVC => "HEVC".into(),
        s if s == MFAudioFormat_AAC => "AAC".into(),
        s if s == MFAudioFormat_PCM => "PCM".into(),
        other => format!("{other:?}"),
    }
}

/// Runs `job` on a fresh thread with COM and Media Foundation started.
fn with_media_foundation<T: Send + 'static>(job: impl FnOnce() -> Result<T, BoxError> + Send + 'static) -> Result<T, BoxError> {
    std::thread::spawn(move || unsafe {
        let _ = wasapi::initialize_mta();
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let result = job();
        let _ = MFShutdown();
        result
    })
    .join()
    .map_err(|_| "analysis thread panicked")?
}

/// Formats, bitrate, frame timing and keyframes, from compressed samples only (no decoding).
pub fn analyze(path: PathBuf) -> Result<ClipStats, BoxError> {
    with_media_foundation(move || unsafe { analyze_inner(&path) })
}

/// Decodes the first 20s and counts frames that actually changed.
pub fn smoothness(path: PathBuf) -> Result<Smoothness, BoxError> {
    with_media_foundation(move || unsafe { measure_smoothness(&HSTRING::from(path.as_os_str())) })
}

unsafe fn analyze_inner(path: &PathBuf) -> Result<ClipStats, BoxError> {
    let file_bytes = std::fs::metadata(path)?.len();
    let url = HSTRING::from(path.as_os_str());

    // Pass 1: compressed samples only (fast): formats, frame timing, keyframes.
    let reader = unsafe { MFCreateSourceReaderFromURL(&url, None)? };
    let video_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let audio_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let video_type = unsafe { reader.GetNativeMediaType(video_stream, 0)? };
    let size = unsafe { video_type.GetUINT64(&MF_MT_FRAME_SIZE)? };
    let (width, height) = ((size >> 32) as u32, size as u32);
    let video_codec = codec_name(unsafe { video_type.GetGUID(&MF_MT_SUBTYPE)? });
    let video_bitrate = unsafe { video_type.GetUINT32(&MF_MT_AVG_BITRATE) }.unwrap_or(0);

    let audio = unsafe { reader.GetNativeMediaType(audio_stream, 0) }.ok().map(|kind| unsafe {
        AudioInfo {
            codec: kind.GetGUID(&MF_MT_SUBTYPE).map(codec_name).unwrap_or_else(|_| "unknown".into()),
            sample_rate: kind.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(0),
            channels: kind.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(0),
            bitrate_kbps: kind.GetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND).unwrap_or(0) * 8 / 1000,
        }
    });

    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(video_stream, true)?;
    }
    let (mut frames, mut keyframes, mut last, mut longest, mut end) = (0u32, 0u32, None::<i64>, 0i64, 0i64);
    loop {
        let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
        unsafe { reader.ReadSample(video_stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))? };
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        let Some(sample) = sample else { continue };
        frames += 1;
        if unsafe { sample.GetUINT32(&MFSampleExtension_CleanPoint) }.unwrap_or(0) != 0 {
            keyframes += 1;
        }
        if let Some(prev) = last {
            longest = longest.max(time - prev);
        }
        last = Some(time);
        end = end.max(time + unsafe { sample.GetSampleDuration() }.unwrap_or(0));
    }
    let seconds = end as f64 / 1e7;
    let fps = if seconds > 0.0 { frames as f64 / seconds } else { 0.0 };
    let total_kbps = if seconds > 0.0 { (file_bytes as f64 * 8.0 / seconds / 1000.0) as u32 } else { 0 };

    Ok(ClipStats {
        file_bytes,
        duration_ms: (end / 10_000) as u64,
        total_bitrate_kbps: total_kbps,
        video: VideoInfo {
            codec: video_codec,
            width,
            height,
            frames,
            fps,
            bitrate_kbps: if video_bitrate > 0 {
                video_bitrate / 1000
            } else {
                total_kbps.saturating_sub(audio.as_ref().map_or(0, |a| a.bitrate_kbps))
            },
            keyframe_interval_ms: if keyframes > 0 { (seconds * 1000.0 / keyframes as f64) as u32 } else { 0 },
            longest_frame_ms: (longest / 10_000) as u32,
        },
        audio,
    })
}

unsafe fn measure_smoothness(url: &HSTRING) -> Result<Smoothness, BoxError> {
    let mut attributes = None;
    unsafe { MFCreateAttributes(&mut attributes, 2)? };
    let attributes = attributes.ok_or("no attributes")?;
    unsafe { attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)? };
    let reader = unsafe { MFCreateSourceReaderFromURL(url, &attributes)? };
    let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let nv12 = unsafe { MFCreateMediaType()? };
    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(stream, true)?;
        nv12.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        // The decoder's own output: no colour conversion, and brightness alone shows any motion.
        nv12.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        reader.SetCurrentMediaType(stream, None, &nv12)?;
    }
    let size = unsafe { reader.GetCurrentMediaType(stream)?.GetUINT64(&MF_MT_FRAME_SIZE)? };
    let luma_bytes = ((size >> 32) * (size & 0xffff_ffff)) as usize;

    let limit = SMOOTHNESS_SECONDS * 10_000_000;
    let mut previous: Option<Vec<u8>> = None;
    let mut per_second: Vec<u32> = Vec::new();
    let (mut frames, mut repeats, mut duplicates) = (0u32, 0u32, 0u32);
    let (mut shown_at, mut longest_freeze, mut first, mut last) = (None::<i64>, 0i64, None::<i64>, 0i64);

    loop {
        let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
        unsafe { reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))? };
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || time > limit {
            break;
        }
        let Some(sample) = sample else { continue };
        let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
        unsafe { buffer.Lock(&mut ptr, None, Some(&mut len))? };
        // A sparse grid over the brightness plane: any real motion shows up, and it's cheap even at 1440p.
        let luma = &unsafe { std::slice::from_raw_parts(ptr, len as usize) }[..luma_bytes.min(len as usize)];
        let grid: Vec<u8> = luma.iter().step_by(97).copied().collect();
        unsafe { buffer.Unlock()? };

        frames += 1;
        first.get_or_insert(time);
        last = time;
        let second = (time / 10_000_000) as usize;
        if per_second.len() <= second {
            per_second.resize(second + 1, 0);
        }
        let diff = previous.as_ref().map(|prev| grid.iter().zip(prev).map(|(a, b)| a.abs_diff(*b) as u64).sum::<u64>());
        let repeat = diff.is_some_and(|diff| (diff as f64 / grid.len().max(1) as f64) < REPEAT_THRESHOLD);
        if diff == Some(0) {
            duplicates += 1;
        }
        if repeat {
            repeats += 1;
        } else {
            per_second[second] += 1;
            // How long the picture stood still before this change, including gaps with no frames.
            if let Some(at) = shown_at {
                longest_freeze = longest_freeze.max(time - at);
            }
            shown_at = Some(time);
        }
        previous = Some(grid);
    }
    if let Some(at) = shown_at {
        longest_freeze = longest_freeze.max(last - at);
    }

    // The last second is usually partial; leave it out of the average when there's more than one.
    let full = if per_second.len() > 1 { &per_second[..per_second.len() - 1] } else { &per_second[..] };
    let unique_fps = if full.is_empty() { 0.0 } else { full.iter().sum::<u32>() as f64 / full.len() as f64 };
    Ok(Smoothness {
        analyzed_seconds: first.map_or(0.0, |f| (last - f) as f64 / 1e7),
        unique_fps,
        repeated_percent: if frames > 0 { repeats as f64 * 100.0 / frames as f64 } else { 0.0 },
        duplicated_percent: if frames > 0 { duplicates as f64 * 100.0 / frames as f64 } else { 0.0 },
        longest_freeze_ms: (longest_freeze / 10_000) as u32,
        per_second,
    })
}

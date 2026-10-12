//! Renders an edited clip: the kept sections, a colour filter, a crop and a volume change,
//! re-encoded to a new H.264/AAC MP4 with Media Foundation. The original clip is never touched.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use windows::core::{GUID, HSTRING};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Variant::VT_I8;

use crate::config::{self, debug_log};
use crate::library::{self, RecordingMeta};
use crate::overlay::{Overlay, OverlaySpec};
use crate::replay::remux;
use crate::settings::SettingsStore;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub const PROGRESS_EVENT: &str = "editor://progress";
const TICKS_PER_MS: i64 = 10_000;
/// Progress events at most this often.
const PROGRESS_EVERY_MS: u128 = 150;

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub start_ms: u64,
    pub end_ms: u64,
}

/// A crop rectangle in source pixels.
#[derive(Deserialize, Clone, Copy, Debug)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EditSpec {
    /// Sections to keep, in order. Everything else is cut.
    pub segments: Vec<Segment>,
    /// 4x5 colour matrix, rows R, G, B, A, the same one the editor previews with an SVG
    /// feColorMatrix. Offsets (column 5) are in 0..1 units. `None` leaves colour alone.
    pub color_matrix: Option<Vec<f32>>,
    pub crop: Option<Crop>,
    /// 1.0 keeps the audio as recorded; 0 mutes it.
    pub volume: f32,
    pub title: String,
    /// Burned-in captions, drawn by the editor.
    #[serde(default)]
    pub overlays: Vec<OverlaySpec>,
    /// Scale down to at most this height (share presets, e.g. 720 for Discord).
    #[serde(default)]
    pub max_height: Option<u32>,
    /// Fixed video bitrate, for exports that must fit a size limit.
    #[serde(default)]
    pub video_kbps: Option<u32>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub done_ms: u64,
    pub total_ms: u64,
}

/// Set by "Cancel" in the editor; checked between frames.
#[derive(Default)]
pub struct EditorState {
    cancel: AtomicBool,
    busy: AtomicBool,
}

impl EditorState {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

/// Renders `spec` from clip `id` into a new clip and returns it.
pub fn render(app: &AppHandle, id: &str, spec: EditSpec) -> Result<RecordingMeta, String> {
    let state = app.state::<EditorState>();
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("Already saving an edit".into());
    }
    state.cancel.store(false, Ordering::SeqCst);
    let result = render_inner(app, id, spec);
    state.busy.store(false, Ordering::SeqCst);
    result
}

fn render_inner(app: &AppHandle, id: &str, spec: EditSpec) -> Result<RecordingMeta, String> {
    let source = library::get(app, id)?;
    let mut meta = library::new_recording(app, &source.source, source.is_game)?;
    meta.title = spec.title.trim().chars().take(120).collect();
    if meta.title.is_empty() {
        meta.title = format!("{} (edit)", source.title);
    }
    let out = PathBuf::from(&meta.video_path);
    let (width, height, total_ms) = run(app, &source, spec, &out)?;
    meta.width = width;
    meta.height = height;
    meta.duration_ms = total_ms;
    if let Err(e) = remux::thumbnail(out.clone(), library::thumb_path(&library::recordings_dir(app)?, &meta.id)) {
        crate::logs::warn(format!("edit thumbnail failed: {e}"));
    }
    library::save(app, &meta)?;
    library::get(app, &meta.id)
}

/// Where share exports go: a folder next to the clips, kept out of the library.
pub fn exports_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = library::recordings_dir(app)?.join("Exports");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// A file-name-safe version of a title.
fn slug(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let short: String = cleaned.chars().take(60).collect();
    if short.is_empty() { "GetRekt clip".into() } else { short }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Exported {
    pub path: String,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
}

/// Renders an edit of clip `id` to a file in the Exports folder (not the library), for sharing.
pub fn export(app: &AppHandle, id: &str, spec: EditSpec, label: &str) -> Result<Exported, String> {
    let state = app.state::<EditorState>();
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("Already saving an edit".into());
    }
    state.cancel.store(false, Ordering::SeqCst);
    let result = (|| {
        let source = library::get(app, id)?;
        let stamp = chrono::Local::now().format("%Y-%m-%d %H-%M-%S");
        let out = exports_dir(app)?.join(format!("{} - {label} {stamp}.mp4", slug(&spec.title)));
        let (width, height, duration_ms) = run(app, &source, spec, &out)?;
        let bytes = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
        Ok(Exported { path: out.to_string_lossy().into_owned(), bytes, width, height, duration_ms })
    })();
    state.busy.store(false, Ordering::SeqCst);
    result
}

/// Renders `spec` from `source` into `out`. Returns the output size and duration.
fn run(app: &AppHandle, source: &RecordingMeta, spec: EditSpec, out: &Path) -> Result<(u32, u32, u64), String> {
    let segments = clean_segments(&spec.segments, source.duration_ms);
    if segments.is_empty() {
        return Err("Nothing left to save: every part of the clip was cut".into());
    }
    let total_ms: u64 = segments.iter().map(|s| s.end_ms - s.start_ms).sum();
    let quality = app.state::<SettingsStore>().get(app).quality.bitrate_scale().max(1.0);

    let job = Job {
        input: PathBuf::from(&source.video_path),
        output: out.to_path_buf(),
        segments,
        matrix: spec.color_matrix.filter(|m| m.len() == 20 && !is_identity(m)),
        crop: spec.crop,
        volume: spec.volume.clamp(0.0, 4.0),
        quality,
        overlays: spec.overlays,
        max_height: spec.max_height,
        video_kbps: spec.video_kbps,
    };
    let app_for_progress = app.clone();
    let cancel = &app.state::<EditorState>().cancel;
    let started = Instant::now();
    let result = with_media_foundation(|| unsafe {
        encode(&job, cancel, |done_ms| {
            let _ = app_for_progress.emit(PROGRESS_EVENT, Progress { done_ms, total_ms });
        })
    });

    match result {
        Ok((width, height)) => {
            debug_log!("rendered {} in {:?}", out.display(), started.elapsed());
            let _ = app.emit(PROGRESS_EVENT, Progress { done_ms: total_ms, total_ms });
            Ok((width, height, total_ms))
        }
        Err(e) => {
            let _ = std::fs::remove_file(out);
            if cancel.load(Ordering::SeqCst) {
                Err("Cancelled".into())
            } else {
                Err(format!("Couldn't save the edit: {e}"))
            }
        }
    }
}

/// Sorted, clamped to the clip, overlaps merged, slivers under a frame dropped.
fn clean_segments(segments: &[Segment], duration_ms: u64) -> Vec<Segment> {
    let limit = if duration_ms > 0 { duration_ms } else { u64::MAX };
    let mut kept: Vec<Segment> = segments
        .iter()
        .map(|s| Segment { start_ms: s.start_ms.min(limit), end_ms: s.end_ms.min(limit) })
        .filter(|s| s.end_ms > s.start_ms + 16)
        .collect();
    kept.sort_by_key(|s| s.start_ms);
    let mut merged: Vec<Segment> = Vec::with_capacity(kept.len());
    for s in kept {
        match merged.last_mut() {
            Some(last) if s.start_ms <= last.end_ms => last.end_ms = last.end_ms.max(s.end_ms),
            _ => merged.push(s),
        }
    }
    merged
}

/// Names the Media Foundation call that failed; its HRESULTs alone don't say.
fn step(what: &str, e: windows::core::Error) -> BoxError {
    format!("{what}: {e}").into()
}

fn is_identity(m: &[f32]) -> bool {
    const IDENTITY: [f32; 20] = [1., 0., 0., 0., 0., 0., 1., 0., 0., 0., 0., 0., 1., 0., 0., 0., 0., 0., 1., 0.];
    m.iter().zip(IDENTITY).all(|(a, b)| (a - b).abs() < 1e-4)
}

fn with_media_foundation<T: Send>(job: impl FnOnce() -> Result<T, BoxError> + Send) -> Result<T, BoxError> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| unsafe {
                let _ = wasapi::initialize_mta();
                MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
                let result = job();
                let _ = MFShutdown();
                result
            })
            .join()
            .map_err(|_| -> BoxError { "render thread panicked".into() })?
    })
}

/// Renders straight from one file to another, for the diagnostics example.
#[doc(hidden)]
pub fn render_file(
    input: PathBuf,
    output: PathBuf,
    segments: Vec<Segment>,
    color_matrix: Option<Vec<f32>>,
    crop: Option<Crop>,
    volume: f32,
) -> Result<(u32, u32), BoxError> {
    let job = Job {
        input,
        output,
        segments: clean_segments(&segments, 0),
        matrix: color_matrix,
        crop,
        volume,
        quality: 1.0,
        overlays: Vec::new(),
        max_height: None,
        video_kbps: None,
    };
    let cancel = AtomicBool::new(false);
    with_media_foundation(|| unsafe { encode(&job, &cancel, |_| {}) })
}

struct Job {
    input: PathBuf,
    output: PathBuf,
    segments: Vec<Segment>,
    matrix: Option<Vec<f32>>,
    crop: Option<Crop>,
    volume: f32,
    quality: f64,
    overlays: Vec<OverlaySpec>,
    max_height: Option<u32>,
    video_kbps: Option<u32>,
}

struct Source {
    reader: IMFSourceReader,
    video: u32,
    audio: Option<u32>,
    width: u32,
    height: u32,
    fps: (u32, u32),
    audio_rate: u32,
    audio_channels: u32,
}

unsafe fn open(path: &Path) -> Result<Source, BoxError> {
    let reader = unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)? };

    // Real stream indices: ReadSample(ANY_STREAM) reports these, not the FIRST_* placeholders.
    let (mut video, mut audio_index) = (None, None);
    for index in 0..8u32 {
        let Ok(kind) = (unsafe { reader.GetNativeMediaType(index, 0) }) else { break };
        let major = unsafe { kind.GetGUID(&MF_MT_MAJOR_TYPE)? };
        if major == MFMediaType_Video && video.is_none() {
            video = Some(index);
        } else if major == MFMediaType_Audio && audio_index.is_none() {
            audio_index = Some(index);
        }
    }
    let video = video.ok_or("no video in this clip")?;
    let native = unsafe { reader.GetNativeMediaType(video, 0)? };
    let rate = unsafe { native.GetUINT64(&MF_MT_FRAME_RATE) }.unwrap_or((60u64 << 32) | 1);
    let fps = ((rate >> 32) as u32, (rate as u32).max(1));

    // NV12 is what the H.264 decoder produces and the encoder wants: no colour conversion on the
    // way in or out unless a filter needs one, and then it's done across every core.
    let nv12 = unsafe { MFCreateMediaType()? };
    unsafe {
        nv12.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        nv12.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        reader.SetCurrentMediaType(video, None, &nv12)?;
    }
    let current = unsafe { reader.GetCurrentMediaType(video)? };
    let size = unsafe { current.GetUINT64(&MF_MT_FRAME_SIZE)? };
    let (width, height) = ((size >> 32) as u32, size as u32);

    // Audio is optional: clips recorded with sound off have none.
    let mut audio = None;
    let (mut audio_rate, mut audio_channels) = (0, 0);
    if let Some(audio_index) = audio_index {
        let pcm = unsafe { MFCreateMediaType()? };
        unsafe {
            pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        }
        if unsafe { reader.SetCurrentMediaType(audio_index, None, &pcm) }.is_ok() {
            let current = unsafe { reader.GetCurrentMediaType(audio_index)? };
            audio_rate = unsafe { current.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? };
            audio_channels = unsafe { current.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? };
            // The AAC encoder only takes these rates.
            if matches!(audio_rate, 44_100 | 48_000) && matches!(audio_channels, 1 | 2 | 6) {
                audio = Some(audio_index);
            }
        }
    }

    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(video, true)?;
        if let Some(a) = audio {
            reader.SetStreamSelection(a, true)?;
        }
    }

    Ok(Source {
        reader,
        video,
        audio,
        width,
        height,
        fps,
        audio_rate,
        audio_channels,
    })
}

struct Sink {
    writer: IMFSinkWriter,
    video: u32,
    audio: Option<u32>,
}

unsafe fn create_sink(job: &Job, src: &Source, width: u32, height: u32) -> Result<Sink, BoxError> {
    let mut attributes = None;
    unsafe { MFCreateAttributes(&mut attributes, 2)? };
    let attributes = attributes.ok_or("no attributes")?;
    unsafe {
        // GPU encoder when there is one (NVENC, Quick Sync, AMF), as recording uses.
        attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        attributes.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
    }
    let writer = unsafe { MFCreateSinkWriterFromURL(&HSTRING::from(job.output.as_os_str()), None, &attributes) }.map_err(|e| step("create writer", e))?;

    let fps_packed = ((src.fps.0 as u64) << 32) | src.fps.1 as u64;
    let size_packed = ((width as u64) << 32) | height as u64;
    let fps = (src.fps.0 as f64 / src.fps.1 as f64).round().max(1.0) as u32;

    let out = unsafe { MFCreateMediaType()? };
    unsafe {
        out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
        let bitrate = job.video_kbps.map_or_else(|| config::bitrate_for(width, height, fps, job.quality), |kbps| kbps.max(300) * 1000);
        out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
        out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        out.SetUINT64(&MF_MT_FRAME_SIZE, size_packed)?;
        out.SetUINT64(&MF_MT_FRAME_RATE, fps_packed)?;
        out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
    }
    let video = unsafe { writer.AddStream(&out) }.map_err(|e| step("add video stream", e))?;

    let input = unsafe { MFCreateMediaType()? };
    unsafe {
        input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        input.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        input.SetUINT64(&MF_MT_FRAME_SIZE, size_packed)?;
        input.SetUINT64(&MF_MT_FRAME_RATE, fps_packed)?;
        input.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
        // Frames are written tightly packed: a width-byte luma row, then half-height interleaved chroma.
        input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width)?;
        writer.SetInputMediaType(video, &input, None).map_err(|e| step("video input type", e))?;
    }

    let audio = match src.audio {
        Some(_) if job.volume > 0.0 => {
            let aac = unsafe { MFCreateMediaType()? };
            unsafe {
                aac.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                aac.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
                aac.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                aac.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, src.audio_rate)?;
                aac.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, src.audio_channels)?;
                aac.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
            }
            let index = unsafe { writer.AddStream(&aac) }.map_err(|e| step("add audio stream", e))?;
            let pcm = unsafe { MFCreateMediaType()? };
            let block = src.audio_channels * 2;
            unsafe {
                pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                pcm.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, src.audio_rate)?;
                pcm.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, src.audio_channels)?;
                pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, block)?;
                pcm.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, block * src.audio_rate)?;
                writer.SetInputMediaType(index, &pcm, None).map_err(|e| step("audio input type", e))?;
            }
            Some(index)
        }
        _ => None,
    };

    unsafe { writer.BeginWriting() }.map_err(|e| step("begin writing", e))?;
    Ok(Sink { writer, video, audio })
}

unsafe fn seek(reader: &IMFSourceReader, ticks: i64) -> Result<(), BoxError> {
    let mut position = PROPVARIANT::default();
    unsafe {
        let inner = &mut *position.Anonymous.Anonymous;
        inner.vt = VT_I8;
        inner.Anonymous.hVal = ticks;
        reader.SetCurrentPosition(&GUID::zeroed(), &position).map_err(|e| step("seek", e))?;
    }
    Ok(())
}

/// Row length and row count of a decoded NV12 buffer. Decoders pad both to multiples of 16 (a
/// 2562x1478 frame arrives as 2576 wide, 1488 tall), and the padded height puts the chroma plane
/// further down than `width * height` would suggest.
fn nv12_layout(len: usize, width: u32, height: u32) -> (usize, usize) {
    let align = |value: u32, to: u32| (value.div_ceil(to) * to) as usize;
    for rows in [height as usize, align(height, 16), align(height, 32)] {
        if rows > 0 && (len * 2) % (rows * 3) == 0 {
            let stride = len * 2 / (rows * 3);
            if stride >= width as usize {
                return (stride, rows);
            }
        }
    }
    (width as usize, height as usize)
}

/// BT.709 limited range, the convention the recorder's encoder writes. Used both ways, so a frame
/// with no filter comes back out exactly as it went in.
#[inline]
fn yuv_to_rgb(y: f32, u: f32, v: f32) -> [f32; 3] {
    let (c, d, e) = (1.164 * (y - 16.0), u - 128.0, v - 128.0);
    [c + 1.793 * e, c - 0.213 * d - 0.533 * e, c + 2.112 * d]
}

#[inline]
fn luma(rgb: [f32; 3]) -> f32 {
    16.0 + 0.183 * rgb[0] + 0.614 * rgb[1] + 0.062 * rgb[2]
}

/// Copies the kept region of a decoded NV12 frame into a tight NV12 buffer, applying the colour
/// matrix (in RGB) when there is one.
fn process_frame(pixels: &[u8], layout: (usize, usize), crop: Crop, matrix: Option<&[f32]>, out: &mut [u8]) {
    let (stride, rows) = layout;
    let (w, h) = (crop.width as usize, crop.height as usize);
    let (cx, cy) = (crop.x as usize, crop.y as usize);
    let src_uv = stride * rows;
    let (out_y, out_uv) = out.split_at_mut(w * h);

    let m: Option<[f32; 12]> = matrix.map(|m| {
        [m[0], m[1], m[2], m[4] * 255.0, m[5], m[6], m[7], m[9] * 255.0, m[10], m[11], m[12], m[14] * 255.0]
    });
    let apply = |m: &[f32; 12], p: [f32; 3]| {
        [
            (m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3]).clamp(0.0, 255.0),
            (m[4] * p[0] + m[5] * p[1] + m[6] * p[2] + m[7]).clamp(0.0, 255.0),
            (m[8] * p[0] + m[9] * p[1] + m[10] * p[2] + m[11]).clamp(0.0, 255.0),
        ]
    };

    // Work in 2-row bands: one chroma row covers two luma rows.
    let bands = h / 2;
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);
    let per = bands.div_ceil(threads).max(1);

    std::thread::scope(|scope| {
        for (chunk, (ys, uvs)) in out_y.chunks_mut(per * 2 * w).zip(out_uv.chunks_mut(per * w)).enumerate() {
            scope.spawn(move || {
                let first_band = chunk * per;
                for (i, uv_row) in uvs.chunks_mut(w).enumerate() {
                    let band = first_band + i;
                    let (y0, y1) = (cy + band * 2, cy + band * 2 + 1);
                    let (row0, row1) = (y0 * stride + cx, y1 * stride + cx);
                    let crow = src_uv + (cy / 2 + band) * stride + cx;
                    let (Some(src0), Some(src1), Some(src_c)) =
                        (pixels.get(row0..row0 + w), pixels.get(row1..row1 + w), pixels.get(crow..crow + w))
                    else {
                        continue;
                    };
                    let (dst0, rest) = ys[i * 2 * w..].split_at_mut(w);
                    let dst1 = &mut rest[..w];
                    match &m {
                        None => {
                            dst0.copy_from_slice(src0);
                            dst1.copy_from_slice(src1);
                            uv_row.copy_from_slice(src_c);
                        }
                        Some(m) => {
                            for x in (0..w).step_by(2) {
                                let (u, v) = (src_c[x] as f32, src_c[x + 1] as f32);
                                let px = [
                                    apply(m, yuv_to_rgb(src0[x] as f32, u, v)),
                                    apply(m, yuv_to_rgb(src0[x + 1] as f32, u, v)),
                                    apply(m, yuv_to_rgb(src1[x] as f32, u, v)),
                                    apply(m, yuv_to_rgb(src1[x + 1] as f32, u, v)),
                                ];
                                dst0[x] = luma(px[0]).clamp(0.0, 255.0) as u8;
                                dst0[x + 1] = luma(px[1]).clamp(0.0, 255.0) as u8;
                                dst1[x] = luma(px[2]).clamp(0.0, 255.0) as u8;
                                dst1[x + 1] = luma(px[3]).clamp(0.0, 255.0) as u8;
                                // Chroma from the average of the four pixels it covers.
                                let avg = |c: usize| (px[0][c] + px[1][c] + px[2][c] + px[3][c]) * 0.25;
                                let (r, g, b) = (avg(0), avg(1), avg(2));
                                uv_row[x] = (128.0 - 0.101 * r - 0.339 * g + 0.439 * b).clamp(0.0, 255.0) as u8;
                                uv_row[x + 1] = (128.0 + 0.439 * r - 0.399 * g - 0.040 * b).clamp(0.0, 255.0) as u8;
                            }
                        }
                    }
                }
            });
        }
    });
}

/// Decodes the kept sections, processes each frame and writes the new file. Returns the output size.
unsafe fn encode(job: &Job, cancel: &AtomicBool, progress: impl Fn(u64)) -> Result<(u32, u32), BoxError> {
    let src = unsafe { open(&job.input) }.map_err(|e| format!("open: {e}"))?;
    let even = |v: u32| v & !1;
    let crop = match job.crop {
        Some(c) => {
            let x = c.x.min(src.width.saturating_sub(2));
            let y = c.y.min(src.height.saturating_sub(2));
            Crop { x: even(x), y: even(y), width: even(c.width.min(src.width - x)).max(2), height: even(c.height.min(src.height - y)).max(2) }
        }
        None => Crop { x: 0, y: 0, width: even(src.width), height: even(src.height) },
    };
    let (out_w, out_h) = match job.max_height {
        Some(max) if crop.height > max && max >= 144 => {
            let scale = max as f64 / crop.height as f64;
            (even((crop.width as f64 * scale).round() as u32).max(2), even(max))
        }
        _ => (crop.width, crop.height),
    };
    let scaling = (out_w, out_h) != (crop.width, crop.height);
    let mut cropped = if scaling { vec![0u8; (crop.width * crop.height * 3 / 2) as usize] } else { Vec::new() };
    let sink = unsafe { create_sink(job, &src, out_w, out_h)? };
    if let (Some(a), None) = (src.audio, sink.audio) {
        // Muted: don't decode audio at all.
        unsafe { src.reader.SetStreamSelection(a, false) }.map_err(|e| step("mute", e))?;
    }
    let frame_ticks = (10_000_000i64 * src.fps.1 as i64) / src.fps.0.max(1) as i64;
    let block = (src.audio_channels * 2).max(1) as usize;
    let frame_bytes = (out_w * out_h * 3 / 2) as usize;
    // Captions are drawn at the output size, so they stay sharp after scaling.
    let overlays: Vec<Overlay> = job
        .overlays
        .iter()
        .filter_map(|spec| Overlay::prepare(spec, out_w, out_h).map_err(|e| debug_log!("caption image skipped: {e}")).ok().flatten())
        .collect();

    let mut offset_ticks = 0i64;
    let mut last_progress = Instant::now();

    for segment in &job.segments {
        let (start, end) = (segment.start_ms as i64 * TICKS_PER_MS, segment.end_ms as i64 * TICKS_PER_MS);
        unsafe { seek(&src.reader, start)? };
        let (mut video_done, mut audio_done) = (false, sink.audio.is_none());

        while !(video_done && audio_done) {
            if cancel.load(Ordering::SeqCst) {
                return Err("cancelled".into());
            }
            let (mut stream, mut flags, mut time, mut sample) = (0u32, 0u32, 0i64, None);
            unsafe {
                src.reader.ReadSample(
                    MF_SOURCE_READER_ANY_STREAM.0 as u32,
                    0,
                    Some(&mut stream),
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )
                .map_err(|e| step("read", e))?
            };
            let ended = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
            let is_video = stream == src.video;

            if ended || time >= end {
                // Past this section (or the file). The other stream may still be catching up; its
                // samples keep arriving and this one's are simply dropped.
                if is_video {
                    video_done = true;
                } else {
                    audio_done = true;
                }
                continue;
            }
            let Some(sample) = sample else { continue };
            if (is_video && video_done) || (!is_video && audio_done) {
                continue;
            }

            if is_video {
                if time < start {
                    continue;
                }
                let buffer = unsafe { sample.ConvertToContiguousBuffer() }.map_err(|e| step("frame buffer", e))?;
                let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
                unsafe { buffer.Lock(&mut ptr, None, Some(&mut len)) }.map_err(|e| step("lock frame", e))?;
                let pixels = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
                let layout = nv12_layout(len as usize, src.width, src.height);

                let out = unsafe { MFCreateMemoryBuffer(frame_bytes as u32) }.map_err(|e| step("alloc frame", e))?;
                let (mut dst, mut _max) = (std::ptr::null_mut(), 0u32);
                unsafe { out.Lock(&mut dst, Some(&mut _max), None) }.map_err(|e| step("lock out", e))?;
                let dst_slice = unsafe { std::slice::from_raw_parts_mut(dst, frame_bytes) };
                if scaling {
                    process_frame(pixels, layout, crop, job.matrix.as_deref(), &mut cropped);
                    scale_nv12(&cropped, crop.width as usize, crop.height as usize, dst_slice, out_w as usize, out_h as usize);
                } else {
                    process_frame(pixels, layout, crop, job.matrix.as_deref(), dst_slice);
                }
                let at_ms = (time / TICKS_PER_MS).max(0) as u64;
                for overlay in overlays.iter().filter(|o| o.covers(at_ms)) {
                    overlay.blend(dst_slice, out_w as usize, out_h as usize);
                }
                unsafe {
                    out.Unlock()?;
                    buffer.Unlock()?;
                    out.SetCurrentLength(frame_bytes as u32)?;
                }

                let frame = unsafe { MFCreateSample()? };
                unsafe {
                    frame.AddBuffer(&out)?;
                    frame.SetSampleTime(offset_ticks + (time - start))?;
                    frame.SetSampleDuration(frame_ticks)?;
                    sink.writer.WriteSample(sink.video, &frame).map_err(|e| step("write video", e))?;
                }

                if last_progress.elapsed().as_millis() >= PROGRESS_EVERY_MS {
                    last_progress = Instant::now();
                    progress(((offset_ticks + time - start) / TICKS_PER_MS) as u64);
                }
            } else if let Some(audio_out) = sink.audio {
                let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
                let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
                unsafe { buffer.Lock(&mut ptr, None, Some(&mut len))? };
                let pcm = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
                let frames = pcm.len() / block;
                let tick_per_frame = 10_000_000f64 / src.audio_rate as f64;

                // Keep only the frames inside [start, end).
                let first = if time < start { ((start - time) as f64 / tick_per_frame).ceil() as usize } else { 0 };
                let last = (((end - time) as f64 / tick_per_frame).floor() as usize).min(frames);
                if first < last {
                    let kept = &pcm[first * block..last * block];
                    let out = unsafe { MFCreateMemoryBuffer(kept.len() as u32)? };
                    let mut dst = std::ptr::null_mut();
                    unsafe { out.Lock(&mut dst, None, None)? };
                    let dst_slice = unsafe { std::slice::from_raw_parts_mut(dst, kept.len()) };
                    if (job.volume - 1.0).abs() < 1e-3 {
                        dst_slice.copy_from_slice(kept);
                    } else {
                        for (d, s) in dst_slice.chunks_exact_mut(2).zip(kept.chunks_exact(2)) {
                            let v = (i16::from_le_bytes([s[0], s[1]]) as f32 * job.volume).clamp(-32768.0, 32767.0) as i16;
                            d.copy_from_slice(&v.to_le_bytes());
                        }
                    }
                    unsafe {
                        out.Unlock()?;
                        out.SetCurrentLength(kept.len() as u32)?;
                    }
                    let at = offset_ticks + (time + (first as f64 * tick_per_frame) as i64 - start).max(0);
                    let duration = ((last - first) as f64 * tick_per_frame) as i64;
                    let piece = unsafe { MFCreateSample()? };
                    unsafe {
                        piece.AddBuffer(&out)?;
                        piece.SetSampleTime(at)?;
                        piece.SetSampleDuration(duration)?;
                        sink.writer.WriteSample(audio_out, &piece).map_err(|e| step("write audio", e))?;
                    }
                }
                unsafe { buffer.Unlock()? };
            }
        }

        offset_ticks += end - start;
    }

    unsafe { sink.writer.Finalize() }.map_err(|e| step("finalize", e))?;
    progress((offset_ticks / TICKS_PER_MS) as u64);
    Ok((out_w, out_h))
}

/// Area-average downscale of a tight NV12 frame, across all cores. Each output pixel is the mean of
/// the source pixels it covers, which keeps fine detail (HUD text, foliage) from shimmering.
fn scale_nv12(src: &[u8], sw: usize, sh: usize, dst: &mut [u8], dw: usize, dh: usize) {
    let spans = |from: usize, to: usize| -> Vec<(usize, usize)> {
        (0..to)
            .map(|i| {
                let a = i * from / to;
                let b = ((i + 1) * from / to).max(a + 1).min(from);
                (a, b)
            })
            .collect()
    };
    let (src_y, src_uv) = src.split_at(sw * sh);
    let (dst_y, dst_uv) = dst.split_at_mut(dw * dh);
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);

    // Luma.
    let (xs, ys) = (spans(sw, dw), spans(sh, dh));
    let rows_per = dh.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (chunk, rows) in dst_y.chunks_mut(rows_per * dw).enumerate() {
            let (xs, ys) = (&xs, &ys);
            scope.spawn(move || {
                for (r, row) in rows.chunks_mut(dw).enumerate() {
                    let (y0, y1) = ys[chunk * rows_per + r];
                    for (x, out) in row.iter_mut().enumerate() {
                        let (x0, x1) = xs[x];
                        let mut sum = 0u32;
                        for y in y0..y1 {
                            sum += src_y[y * sw + x0..y * sw + x1].iter().map(|&v| v as u32).sum::<u32>();
                        }
                        *out = (sum / ((y1 - y0) * (x1 - x0)) as u32) as u8;
                    }
                }
            });
        }
    });

    // Chroma: interleaved U, V at half resolution.
    let (cxs, cys) = (spans(sw / 2, dw / 2), spans(sh / 2, dh / 2));
    let crows_per = (dh / 2).div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (chunk, rows) in dst_uv.chunks_mut(crows_per * dw).enumerate() {
            let (cxs, cys) = (&cxs, &cys);
            scope.spawn(move || {
                for (r, row) in rows.chunks_mut(dw).enumerate() {
                    let (y0, y1) = cys[chunk * crows_per + r];
                    for (x, pair) in row.chunks_exact_mut(2).enumerate() {
                        let (x0, x1) = cxs[x];
                        let (mut u, mut v) = (0u32, 0u32);
                        for y in y0..y1 {
                            for cx in x0..x1 {
                                u += src_uv[y * sw + cx * 2] as u32;
                                v += src_uv[y * sw + cx * 2 + 1] as u32;
                            }
                        }
                        let n = ((y1 - y0) * (x1 - x0)) as u32;
                        pair[0] = (u / n) as u8;
                        pair[1] = (v / n) as u8;
                    }
                }
            });
        }
    });
}

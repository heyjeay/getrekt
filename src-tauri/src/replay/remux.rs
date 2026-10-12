//! Joins buffered replay segments into one MP4 without re-encoding.
//!
//! Every segment comes from an identical encoder, so their compressed H.264/AAC samples can be read
//! with a source reader and written straight to a sink writer: passthrough, which is fast and lossless.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::path::{Path, PathBuf};

use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;
use windows_capture::encoder::{ImageEncoder, ImageEncoderPixelFormat, ImageFormat};

use crate::config;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

const TICKS_PER_SECOND: i64 = 10_000_000;
const THUMB_AT_TICKS: i64 = TICKS_PER_SECOND;

/// Runs `job` with COM and Media Foundation started, on a fresh thread so callers can be anywhere.
fn with_media_foundation<T: Send + 'static>(job: impl FnOnce() -> Result<T, BoxError> + Send + 'static) -> Result<T, BoxError> {
    std::thread::spawn(move || unsafe {
        wasapi::initialize_mta().ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let result = job();
        let _ = MFShutdown();
        result
    })
    .join()
    .map_err(|_| "media foundation thread panicked")?
}

struct Streams {
    video: (u32, IMFMediaType),
    audio: Option<(u32, IMFMediaType)>,
}

/// Finds the video and (optional) audio stream by walking stream indices until the reader runs out.
unsafe fn streams(reader: &IMFSourceReader) -> Result<Streams, BoxError> {
    let (mut video, mut audio) = (None, None);
    for index in 0..8u32 {
        let Ok(kind) = (unsafe { reader.GetNativeMediaType(index, 0) }) else { break };
        let major = unsafe { kind.GetGUID(&MF_MT_MAJOR_TYPE)? };
        if major == MFMediaType_Video && video.is_none() {
            video = Some((index, kind));
        } else if major == MFMediaType_Audio && audio.is_none() {
            audio = Some((index, kind));
        }
    }
    Ok(Streams { video: video.ok_or("segment has no video")?, audio })
}

/// Time of the last keyframe at or before `at` in a segment, so the joined clip starts decodable.
unsafe fn keyframe_before(path: &Path, at: i64) -> Result<i64, BoxError> {
    let reader = unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)? };
    let video = unsafe { streams(&reader)? }.video.0;
    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(video, true)?;
    }
    let (mut best, mut first) = (None, None);
    loop {
        let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
        unsafe { reader.ReadSample(video, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))? };
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        let Some(sample) = sample else { continue };
        first.get_or_insert(time);
        if time > at {
            break;
        }
        if unsafe { sample.GetUINT32(&MFSampleExtension_CleanPoint) }.unwrap_or(0) != 0 {
            best = Some(time);
        }
    }
    Ok(best.or(first).unwrap_or(0))
}

/// Writes `segments` (oldest first) into `out`, dropping the first `skip_ticks` of the first one
/// (snapped back to a keyframe). Returns the clip length in 100ns ticks.
pub fn join(segments: Vec<PathBuf>, skip_ticks: i64, out: PathBuf) -> Result<i64, BoxError> {
    join_counted(segments, skip_ticks, out, None)
}

/// `join`, counting segments into `done` as each is copied, so a slow save can say where it is.
pub fn join_counted(segments: Vec<PathBuf>, skip_ticks: i64, out: PathBuf, done: Option<Arc<AtomicUsize>>) -> Result<i64, BoxError> {
    with_media_foundation(move || unsafe {
        let first = segments.first().ok_or("nothing buffered yet")?;
        let origin_of_first = keyframe_before(first, skip_ticks.max(0))?;

        // The writer's throttle is for live sources: it pauses whichever stream runs ahead until the
        // other catches up. Copying both from one thread, the stream it waits for can only come from
        // the call it's blocking, so it sat until an internal timeout let go: 85 seconds and four
        // minutes on real Reclips, both of games drawing few frames, where video runs furthest
        // ahead of audio. These are finished files; there's nothing to pace.
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.ok_or("no attributes")?;
        attributes.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(out.as_os_str()), None, &attributes)?;
        let layout = streams(&MFCreateSourceReaderFromURL(&HSTRING::from(first.as_os_str()), None)?)?;
        // Same type in and out: the sink writer copies compressed samples instead of transcoding.
        let video_out = writer.AddStream(&layout.video.1)?;
        writer.SetInputMediaType(video_out, &layout.video.1, None)?;
        let audio_out = match &layout.audio {
            Some((_, kind)) => {
                let index = writer.AddStream(kind)?;
                writer.SetInputMediaType(index, kind, None)?;
                Some(index)
            }
            None => None,
        };
        writer.BeginWriting()?;

        let mut offset = 0i64;
        for (i, path) in segments.iter().enumerate() {
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)?;
            let Streams { video, audio } = streams(&reader)?;
            let origin = if i == 0 { origin_of_first } else { 0 };
            let mut open = 1 + audio.is_some() as u32;
            let mut end = offset;

            while open > 0 {
                let (mut stream, mut flags, mut time, mut sample) = (0u32, 0u32, 0i64, None);
                reader.ReadSample(
                    MF_SOURCE_READER_ANY_STREAM.0 as u32,
                    0,
                    Some(&mut stream),
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    open -= 1;
                    continue;
                }
                let Some(sample) = sample else { continue };
                let target = if stream == video.0 {
                    video_out
                } else if audio.as_ref().is_some_and(|(index, _)| *index == stream) {
                    match audio_out {
                        Some(index) => index,
                        None => continue,
                    }
                } else {
                    continue;
                };
                if time < origin {
                    continue;
                }
                let placed = time - origin + offset;
                sample.SetSampleTime(placed)?;
                writer.WriteSample(target, &sample)?;
                end = end.max(placed + sample.GetSampleDuration().unwrap_or(0));
            }
            offset = end;
            if let Some(done) = &done {
                done.store(i + 1, Ordering::Relaxed);
            }
        }

        writer.Finalize()?;
        Ok(offset)
    })
}

/// Bytes per row in a decoded RGB32 frame.
///
/// Decoders pad both dimensions to a multiple of 16 pixels, so a 2562x1478 capture comes back as
/// 2576x1488 with the declared stride still reading 2562*4. Reading rows at that stride shears the
/// picture into diagonal streaks. The padded height is what gives the real row length away.
pub(crate) fn row_bytes(len: usize, width: u32, height: u32, declared_stride: i32) -> usize {
    let packed = width as usize * 4;
    let align = |value: u32, to: u32| value.div_ceil(to) * to;
    for rows in [height, align(height, 16), align(height, 32)] {
        let rows = rows as usize;
        if rows > 0 && len % rows == 0 {
            let stride = len / rows;
            if stride >= packed && stride % 4 == 0 {
                return stride;
            }
        }
    }
    (declared_stride.unsigned_abs() as usize).max(packed)
}

/// A 640px-ish JPEG from about a second into `video`, decoded by Media Foundation.
pub fn thumbnail(video: PathBuf, thumb: PathBuf) -> Result<(), BoxError> {
    with_media_foundation(move || unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.ok_or("no attributes")?;
        attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;

        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(video.as_os_str()), &attributes)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(stream, true)?;
        let rgb = MFCreateMediaType()?;
        rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(stream, None, &rgb)?;

        let current = reader.GetCurrentMediaType(stream)?;
        let size = current.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (width, height) = ((size >> 32) as u32, size as u32);
        let stride = current.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((width * 4) as i32);

        let mut chosen = None;
        loop {
            let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
            reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            if sample.is_some() {
                chosen = sample;
                if time >= THUMB_AT_TICKS {
                    break;
                }
            }
        }
        let sample = chosen.ok_or("no video frames")?;
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
        buffer.Lock(&mut ptr, None, Some(&mut len))?;
        let pixels = std::slice::from_raw_parts(ptr, len as usize);

        // Nearest-neighbour downscale; negative stride means the rows are stored bottom-up.
        let row_bytes = row_bytes(len as usize, width, height, stride);
        let step = (width / config::THUMB_WIDTH).max(1);
        let (tw, th) = (width / step, height / step);
        let mut small = Vec::with_capacity((tw * th * 4) as usize);
        for y in 0..th {
            let src_y = (y * step) as usize;
            let row = if stride < 0 { height as usize - 1 - src_y } else { src_y };
            for x in 0..tw {
                let i = row * row_bytes + (x * step) as usize * 4;
                if let Some(px) = pixels.get(i..i + 4) {
                    // RGB32 leaves alpha undefined; force opaque.
                    small.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
            }
        }
        buffer.Unlock()?;

        let bytes = ImageEncoder::new(ImageFormat::Jpeg, ImageEncoderPixelFormat::Bgra8)?.encode(&small, tw, th)?;
        std::fs::write(thumb, bytes)?;
        Ok(())
    })
}

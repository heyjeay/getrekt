//! Audio diagnostics: lists render devices (and which is default), then decodes the audio track of
//! each clip passed on the command line and prints its peak and RMS level.
//! Run: `cargo run --example audio_probe -- path\to\clip.mp4 ...`

use wasapi::{initialize_mta, DeviceEnumerator, Direction};
use windows::core::{HSTRING, GUID};
use windows::Win32::Media::MediaFoundation::*;

type BoxError = Box<dyn std::error::Error>;

fn list_devices() -> Result<(), BoxError> {
    let enumerator = DeviceEnumerator::new()?;
    for direction in [Direction::Render, Direction::Capture] {
        let default = enumerator.get_default_device(&direction)?.get_id()?;
        println!("{direction:?} devices:");
        for device in &enumerator.get_device_collection(&direction)? {
            let device = device?;
            let marker = if device.get_id()? == default { "*" } else { " " };
            println!("  {marker} {} [{:?}]", device.get_friendlyname()?, device.get_state()?);
        }
    }
    Ok(())
}

fn probe(path: &str) -> Result<(), BoxError> {
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None)?;
        let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let pcm = MFCreateMediaType()?;
        pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        reader.SetCurrentMediaType(stream, None, &pcm)?;

        let (mut peak, mut sum_sq, mut samples, mut loud) = (0u32, 0f64, 0u64, 0u64);
        let (mut first_loud, mut last_loud) = (None, 0u64);
        let mut format = None;
        let current = reader.GetCurrentMediaType(stream)?;
        let rate = current.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
        let channels = current.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?;
        format.get_or_insert((rate, channels));
        loop {
            let mut flags = 0u32;
            let mut sample = None;
            reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let buffer = sample.ConvertToContiguousBuffer()?;
            let mut ptr = std::ptr::null_mut();
            let mut len = 0u32;
            buffer.Lock(&mut ptr, None, Some(&mut len))?;
            let bytes = std::slice::from_raw_parts(ptr, len as usize);
            for c in bytes.chunks_exact(2) {
                let v = i16::from_le_bytes([c[0], c[1]]).unsigned_abs() as u32;
                peak = peak.max(v);
                sum_sq += (v as f64).powi(2);
                samples += 1;
                if v > 327 {
                    loud += 1; // above 1% full scale
                    first_loud.get_or_insert(samples);
                    last_loud = samples;
                }
            }
            buffer.Unlock()?;
        }
        let rms = (sum_sq / samples.max(1) as f64).sqrt();
        let per_second = (rate * channels) as f64;
        if let Some(first) = first_loud {
            println!("  audible from {:.3}s to {:.3}s ({rate} Hz, {channels} ch)", first as f64 / per_second, last_loud as f64 / per_second);
        }
        println!(
            "{path}\n  samples: {samples}, peak: {:.1}%, rms: {:.2}%, non-silent: {:.1}%",
            peak as f64 / 327.67,
            rms / 327.67,
            loud as f64 * 100.0 / samples.max(1) as f64
        );
    }
    Ok(())
}

fn main() -> Result<(), BoxError> {
    initialize_mta().ok()?;
    list_devices()?;
    unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL)? };
    for path in std::env::args().skip(1) {
        if let Err(e) = probe(&path) {
            println!("{path}: {e}");
        }
    }
    let _ = GUID::zeroed();
    Ok(())
}

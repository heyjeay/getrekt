//! Decodes a clip and measures how often a frame is an exact or near repeat of the previous one.
//! Timestamps can look perfect while capture repeated frames, which is what "choppy" looks like.
//! Run: `cargo run --release --example smoothness_probe -- clip.mp4 [max_seconds]`

use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;

fn main() -> windows::core::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: smoothness_probe <clip.mp4> [max_seconds]");
    let max_ticks = args.next().and_then(|s| s.parse::<f64>().ok()).map(|s| (s * 1e7) as i64).unwrap_or(i64::MAX);

    unsafe {
        wasapi::initialize_mta().ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.unwrap();
        attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_str()), &attributes)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(stream, true)?;
        let rgb = MFCreateMediaType()?;
        rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(stream, None, &rgb)?;

        // Compare a sparse grid of pixels: enough to spot any motion, cheap enough for 1440p60.
        let mut previous: Option<Vec<u8>> = None;
        let (mut frames, mut exact, mut near, mut run, mut longest_run) = (0u32, 0u32, 0u32, 0u32, 0u32);
        let mut diffs = Vec::new();
        loop {
            let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
            reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || time > max_ticks {
                break;
            }
            let Some(sample) = sample else { continue };
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
            buffer.Lock(&mut ptr, None, Some(&mut len))?;
            let pixels = std::slice::from_raw_parts(ptr, len as usize);
            let grid: Vec<u8> = pixels.iter().step_by(4 * 97).copied().collect();
            buffer.Unlock()?;
            frames += 1;

            if let Some(prev) = &previous {
                let diff: u64 = grid.iter().zip(prev).map(|(a, b)| a.abs_diff(*b) as u64).sum();
                let mean = diff as f64 / grid.len() as f64;
                diffs.push(mean);
                if diff == 0 {
                    exact += 1;
                    run += 1;
                    longest_run = longest_run.max(run);
                } else {
                    run = 0;
                }
                if mean < 0.05 {
                    near += 1;
                }
            }
            previous = Some(grid);
        }
        let moving = diffs.iter().filter(|d| **d >= 0.5).count();
        println!("decoded {frames} frames");
        println!(
            "exact repeats: {exact} ({:.1}%), near-identical: {near} ({:.1}%), longest repeat run: {longest_run} frames",
            exact as f64 * 100.0 / frames.max(1) as f64,
            near as f64 * 100.0 / frames.max(1) as f64
        );
        println!("frames with visible motion vs previous: {moving} ({:.1}%)", moving as f64 * 100.0 / frames.max(1) as f64);
        MFShutdown()?;
    }
    Ok(())
}

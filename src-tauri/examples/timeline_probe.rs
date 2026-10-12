//! Reads every video frame timestamp in an MP4 (without decoding) and reports gaps, backwards jumps
//! and keyframes, to check that joined replay segments play as one continuous clip.
//! Run: `cargo run --example timeline_probe -- clip.mp4`

use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;

fn main() -> windows::core::Result<()> {
    let path = std::env::args().nth(1).expect("usage: timeline_probe <clip.mp4>");
    unsafe {
        wasapi::initialize_mta().ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_str()), None)?;
        let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(video, true)?;

        let (mut frames, mut keyframes, mut backwards, mut max_gap, mut last) = (0u32, Vec::new(), 0u32, 0i64, None::<i64>);
        let mut deltas: Vec<i64> = Vec::new();
        loop {
            let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
            reader.ReadSample(video, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            frames += 1;
            if sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0 {
                keyframes.push(format!("{:.2}s", time as f64 / 1e7));
            }
            if let Some(prev) = last {
                if time < prev {
                    backwards += 1;
                }
                max_gap = max_gap.max(time - prev);
                deltas.push(time - prev);
            }
            last = Some(time);
        }
        println!("frames: {frames}, last at {:.2}s", last.unwrap_or(0) as f64 / 1e7);
        println!("largest gap between frames: {:.0}ms, backwards jumps: {backwards}", max_gap as f64 / 1e4);
        println!("keyframes: {}", keyframes.len());
        deltas.sort_unstable();
        if !deltas.is_empty() {
            let pct = |p: f64| deltas[((deltas.len() - 1) as f64 * p) as usize] as f64 / 1e4;
            let median = pct(0.5);
            let long = deltas.iter().filter(|d| **d as f64 / 1e4 > median * 1.5).count();
            println!(
                "frame time ms: p50 {median:.1}  p90 {:.1}  p99 {:.1}  max {:.1} | frames >1.5x median: {long} ({:.1}%)",
                pct(0.9),
                pct(0.99),
                pct(1.0),
                long as f64 * 100.0 / deltas.len() as f64
            );
        }
        MFShutdown()?;
    }
    Ok(())
}

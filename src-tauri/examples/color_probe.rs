//! What range a recorded clip's pixels are actually in.
//!
//! An MP4 with no colour box leaves every player to guess, and they all guess the same: BT.709 at
//! limited range, where black is 16 and white is 235. If the encoder wrote full-range pixels (0 to
//! 255) into an untagged file, every player stretches it and the picture comes out harsh — the
//! same everywhere, which is exactly what was reported.
//!
//! This reads the clip's own NV12 frames, the format it was encoded in, with no conversion in the
//! way, and says which range the numbers sit in.
//!
//! Run: `cargo run --release --example color_probe -- "C:\path\to\clip.mp4"`

use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("give it a clip to look at")?;
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;

        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_str()), None)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(stream, true)?;

        // NV12 is what H.264 decodes to, so asking for it keeps anything from quietly rescaling.
        let nv12 = MFCreateMediaType()?;
        nv12.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        nv12.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        reader.SetCurrentMediaType(stream, None, &nv12)?;

        let current = reader.GetCurrentMediaType(stream)?;
        let size = current.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (width, height) = ((size >> 32) as u32, size as u32);
        println!("{width}x{height}");

        // What the file says about itself, if anything.
        let named = |name: &str, got: windows::core::Result<u32>| match got {
            Ok(value) => println!("  {name}: {value}"),
            Err(_) => println!("  {name}: not stated"),
        };
        named("nominal range (1 = 0-255 full, 2 = 16-235 limited)", current.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE));
        named("primaries", current.GetUINT32(&MF_MT_VIDEO_PRIMARIES));
        named("transfer function", current.GetUINT32(&MF_MT_TRANSFER_FUNCTION));
        named("yuv matrix", current.GetUINT32(&MF_MT_YUV_MATRIX));

        // With --png, the frame is decoded all the way to RGB the way a player would, using
        // whatever the file says about itself. If that comes back matching a screenshot of the
        // same thing, the file is right and the problem is further along.
        if let Some(out) = std::env::args().position(|a| a == "--png").and_then(|at| std::env::args().nth(at + 1)) {
            let rgb = MFCreateMediaType()?;
            rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(stream, None, &rgb)?;
            let mut keep = None;
            for _ in 0..200 {
                let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
                reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
                if sample.is_some() {
                    keep = sample;
                    if time > 2_000_0000 {
                        break;
                    }
                }
            }
            let sample = keep.ok_or("no frames")?;
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
            buffer.Lock(&mut ptr, None, Some(&mut len))?;
            let bgra = std::slice::from_raw_parts(ptr, len as usize).to_vec();
            let _ = buffer.Unlock();
            let file = std::fs::File::create(&out)?;
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header()?;
            // Media Foundation hands RGB32 back bottom-up, and as BGRA.
            let row = width as usize * 4;
            let mut top_down = Vec::with_capacity(bgra.len());
            for y in (0..height as usize).rev() {
                for pixel in bgra[y * row..(y + 1) * row].chunks_exact(4) {
                    top_down.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
                }
            }
            writer.write_image_data(&top_down)?;
            println!("wrote {out}");
            MFShutdown()?;
            return Ok(());
        }

        // A frame a little way in, so it isn't the black one at the start.
        let mut chosen = None;
        for _ in 0..90 {
            let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
            reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            if sample.is_some() {
                chosen = sample;
                if time > 2_000_0000 {
                    break;
                }
            }
        }
        let sample = chosen.ok_or("no frames in that clip")?;
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
        buffer.Lock(&mut ptr, None, Some(&mut len))?;
        let pixels = std::slice::from_raw_parts(ptr, len as usize);

        // The first plane is brightness, one byte a pixel.
        let luma = &pixels[..(width as usize * height as usize).min(pixels.len())];
        let mut counts = [0u64; 256];
        for &value in luma {
            counts[value as usize] += 1;
        }
        let total: u64 = counts.iter().sum();
        let darkest = counts.iter().position(|&n| n > 0).unwrap_or(0);
        let brightest = 255 - counts.iter().rev().position(|&n| n > 0).unwrap_or(0);
        let below: u64 = counts[..16].iter().sum();
        let above: u64 = counts[236..].iter().sum();

        println!("\nbrightness over {total} pixels:");
        println!("  darkest {darkest}, brightest {brightest}");
        println!("  below 16: {:.3}%   above 235: {:.3}%", below as f64 * 100.0 / total as f64, above as f64 * 100.0 / total as f64);
        println!(
            "\nso the clip holds {} pixels",
            match darkest < 12 || above * 200 > total {
                true => "FULL RANGE (0-255). Untagged, every player reads it as 16-235 and stretches it: that's the saturation",
                false => "limited range (16-235), which is what players assume anyway",
            }
        );

        let _ = buffer.Unlock();
        MFShutdown()?;
    }
    Ok(())
}

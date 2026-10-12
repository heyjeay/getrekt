//! Puts a known picture through GetRekt's encoder and reads it back out.
//!
//! A grey ramp from 0 to 255 goes in. Whatever comes out says exactly what the recording pipeline
//! does to the brightness: if 0 comes back as 16 and 255 as 235, it squeezed the picture into the
//! narrow range and the file's "full range" label is a lie, which is what makes a clip look harsh.
//! If it comes back as it went in, the file is honest and the trouble is further along.
//!
//! Run: `cargo run --release --example encode_probe`

use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;
use windows_capture::encoder::{
    AudioSettingsBuilder, ContainerSettingsBuilder, VideoEncoder, VideoSettingsBuilder, VideoSettingsSubType,
};

const WIDTH: u32 = 256;
const HEIGHT: u32 = 128;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::env::temp_dir().join("getrekt-encode-probe.mp4");
    let _ = std::fs::remove_file(&out);

    // A column for every possible brightness, so every value is in the picture exactly once.
    let mut frame = vec![0u8; (WIDTH * HEIGHT * 4) as usize];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let at = ((y * WIDTH + x) * 4) as usize;
            let value = x as u8;
            frame[at] = value; // b
            frame[at + 1] = value; // g
            frame[at + 2] = value; // r
            frame[at + 3] = 255;
        }
    }

    let mut encoder = VideoEncoder::new(
        VideoSettingsBuilder::new(WIDTH, HEIGHT).sub_type(VideoSettingsSubType::H264).frame_rate(30).bitrate(20_000_000),
        AudioSettingsBuilder::default().disabled(true),
        ContainerSettingsBuilder::default(),
        &out,
    )?;
    // A second of it, so the encoder settles and there's a clean frame to read back.
    for i in 0..30 {
        encoder.send_frame_buffer(&frame, i * 333_333)?;
    }
    encoder.finish()?;
    println!("encoded a grey ramp to {}", out.display());

    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.ok_or("no attributes")?;
        // Decoded the way a player does it, using whatever the file says about itself.
        attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(out.as_os_str()), &attributes)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let rgb = MFCreateMediaType()?;
        rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(stream, None, &rgb)?;

        let mut keep = None;
        for _ in 0..20 {
            let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
            reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            if sample.is_some() {
                keep = sample;
                if time > 3_000_000 {
                    break;
                }
            }
        }
        let sample = keep.ok_or("nothing came back")?;
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
        buffer.Lock(&mut ptr, None, Some(&mut len))?;
        let pixels = std::slice::from_raw_parts(ptr, len as usize);

        // A row from the middle, away from the edges the encoder softens.
        let row = (WIDTH * 4) as usize;
        let middle = (HEIGHT / 2) as usize * row;
        let read = |x: u32| -> u8 {
            let at = middle + (x * 4) as usize;
            pixels.get(at + 2).copied().unwrap_or(0)
        };

        println!("\n  sent -> came back");
        for value in [0u32, 8, 16, 32, 64, 128, 192, 219, 235, 247, 255] {
            println!("   {value:>4} -> {}", read(value));
        }
        let (black, white) = (read(0) as i32, read(255) as i32);
        println!(
            "\n{}",
            match (black > 8, white < 247) {
                (true, true) => "SQUEEZED into the narrow range on the way in, while the file claims the full one.\n  Players then open it back out and the picture comes apart: that's the harshness.",
                _ => "came back as it went in, so the file is honest about what it holds",
            }
        );
        let _ = buffer.Unlock();
        MFShutdown()?;
    }
    let _ = std::fs::remove_file(&out);
    Ok(())
}

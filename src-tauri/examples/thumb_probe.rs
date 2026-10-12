//! Prints what Media Foundation actually hands back for a clip's decoded frame.
//! Run: `cargo run --release --example thumb_probe -- clip.mp4`

use windows::core::{Interface, HSTRING};
use windows::Win32::Media::MediaFoundation::*;

fn main() -> windows::core::Result<()> {
    let path = std::env::args().nth(1).expect("usage: thumb_probe <clip.mp4>");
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

        let native = reader.GetNativeMediaType(stream, 0)?;
        let nsize = native.GetUINT64(&MF_MT_FRAME_SIZE)?;
        println!("native: {}x{}", (nsize >> 32) as u32, nsize as u32);

        let rgb = MFCreateMediaType()?;
        rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(stream, None, &rgb)?;
        let current = reader.GetCurrentMediaType(stream)?;
        let size = current.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (width, height) = ((size >> 32) as u32, size as u32);
        println!("output: {width}x{height} declared stride {:?}", current.GetUINT32(&MF_MT_DEFAULT_STRIDE));

        let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
        loop {
            reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
            if sample.is_some() || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        let sample = sample.expect("a frame");
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
        buffer.Lock(&mut ptr, None, Some(&mut len))?;
        println!("buffer {len} bytes; len/height = {}; width*4 = {}", len / height, width * 4);
        buffer.Unlock()?;

        if let Ok(two_d) = buffer.cast::<IMF2DBuffer>() {
            let (mut scanline, mut pitch) = (std::ptr::null_mut(), 0i32);
            two_d.Lock2D(&mut scanline, &mut pitch)?;
            println!("IMF2DBuffer pitch = {pitch}");
            two_d.Unlock2D()?;
        } else {
            println!("no IMF2DBuffer");
        }
        MFShutdown()?;
    }
    Ok(())
}

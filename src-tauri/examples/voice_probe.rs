//! Runs WAV files through the voice command's transcription and phrase check.
//! Run: `cargo run --release --example voice_probe -- ggml-tiny.en.bin a.wav b.wav ...`

use getrekt_lib::diagnostics::{is_command, voice_model, voice_transcribe};

/// 16-bit PCM WAV to 16 kHz mono floats.
fn read_wav(path: &str) -> Vec<f32> {
    let bytes = std::fs::read(path).expect("wav");
    let channels = u16::from_le_bytes([bytes[22], bytes[23]]) as usize;
    let rate = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]) as f64;
    let data = bytes.windows(4).position(|w| w == b"data").expect("data chunk") + 8;
    let mono: Vec<f32> = bytes[data..]
        .chunks_exact(2 * channels)
        .map(|f| f.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]) as f32).sum::<f32>() / channels as f32 / 32768.0)
        .collect();
    let ratio = rate / 16_000.0;
    (0..(mono.len() as f64 / ratio) as usize).map(|i| mono[((i as f64) * ratio) as usize]).collect()
}

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut args = std::env::args().skip(1);
    let model = voice_model(&std::path::PathBuf::from(args.next().expect("model")))?;
    for wav in args {
        let started = std::time::Instant::now();
        let text = voice_transcribe(&model, &read_wav(&wav))?;
        println!("{:<40} {:>6?}  command: {:<5}  heard: {text:?}", std::path::Path::new(&wav).file_name().unwrap().to_string_lossy(), started.elapsed(), is_command(&text));
    }
    Ok(())
}

//! Finds a clip's highlights from the command line, using its captions file if it has one.
//! Run: `cargo run --release --example highlights_probe -- clip.mp4`

use getrekt_lib::diagnostics::{decode_audio, find_highlights, Transcript};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let clip = std::env::args().nth(1).expect("usage: highlights_probe <clip.mp4>");
    let started = std::time::Instant::now();
    let audio = decode_audio(clip.clone().into())?;
    let transcript: Option<Transcript> =
        std::fs::read(clip.replace(".mp4", ".captions.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let result = find_highlights(&audio, transcript.as_ref());
    println!("{} s of audio, speech: {}, {:?}", audio.len() / 16_000, result.used_speech, started.elapsed());
    for m in &result.moments {
        println!("  {:>5.1}s - {:>5.1}s  peak {:>5.1}s  score {:>3}  {:?}", m.start_ms as f64 / 1000.0, m.end_ms as f64 / 1000.0, m.peak_ms as f64 / 1000.0, m.score, m.reasons);
    }
    let bars: String = result.intensity.iter().map(|v| [' ', '.', ':', '-', '=', '+', '*', '#', '%', '@'][(*v as usize * 9) / 100]).collect();
    println!("  intensity |{bars}|");
    Ok(())
}

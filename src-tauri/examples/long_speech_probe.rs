//! Checks that "clip that" at the end of nonstop talk is heard: cuts a recording the way the voice
//! command's listener does, runs each piece through the model, and says which pieces count.
//! Run: `cargo run --release --example long_speech_probe -- <48kHz mono 16-bit wav> <ggml-tiny.en.bin>`

use std::path::PathBuf;

const RATE: usize = 48_000;
/// The listener used to throw away anything longer than this, command and all.
const OLD_LIMIT_SECONDS: f32 = 3.5;

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut args = std::env::args().skip(1);
    let wav = args.next().ok_or("usage: long_speech_probe <wav> <model>")?;
    let model = args.next().ok_or("usage: long_speech_probe <wav> <model>")?;

    let bytes = std::fs::read(&wav)?;
    let data = bytes.windows(4).position(|w| w == b"data").ok_or("no data chunk in the wav")? + 8;
    let speech: Vec<f32> = bytes[data..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
    println!("speech: {:.1}s", speech.len() as f32 / RATE as f32);

    // A second of room either side, as if it were said mid-game.
    let mut audio = vec![0.0f32; RATE];
    audio.extend_from_slice(&speech);
    audio.extend(std::iter::repeat_n(0.0, RATE));

    let ctx = getrekt_lib::diagnostics::voice_model(&PathBuf::from(model))?;
    let pieces = getrekt_lib::diagnostics::voice_pieces(&audio);
    println!("cut into {} piece(s)\n", pieces.len());

    let mut heard_command = false;
    for (i, (piece, long)) in pieces.iter().enumerate() {
        let text = getrekt_lib::diagnostics::voice_transcribe(&ctx, piece)?;
        let command = getrekt_lib::diagnostics::is_command(&text);
        heard_command |= command;
        println!(
            "piece {}: {:.1}s{}  {:?}{}",
            i + 1,
            piece.len() as f32 / 16_000.0,
            if *long { " (nonstop talk)" } else { "" },
            text,
            if command { "  <- CLIP THAT" } else { "" }
        );
    }

    let seconds = speech.len() as f32 / RATE as f32;
    println!();
    if seconds > OLD_LIMIT_SECONDS {
        println!("before this fix: {seconds:.1}s without a pause was thrown away unheard");
    }
    println!("now: {}", if heard_command { "the command is heard" } else { "the command was NOT heard" });
    Ok(())
}

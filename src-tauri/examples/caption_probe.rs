//! Transcribes a clip with a Whisper model, the way the editor's captions do.
//! Run: `cargo run --release --example caption_probe -- ggml-base.bin ggml-silero-v5.1.2.bin clip.mp4`

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut args = std::env::args().skip(1);
    let model = args.next().expect("usage: caption_probe <model.bin> <vad.bin> <clip.mp4>");
    let vad = args.next().expect("usage: caption_probe <model.bin> <vad.bin> <clip.mp4>");
    let clip = args.next().expect("usage: caption_probe <model.bin> <vad.bin> <clip.mp4>");
    let started = std::time::Instant::now();
    let transcript = getrekt_lib::diagnostics::transcribe_file(model.into(), vad.into(), clip.into(), &std::env::var("LANG_CODE").unwrap_or_else(|_| "en".into()))?;
    println!("language {} · {} words · {:?}", transcript.language, transcript.words.len(), started.elapsed());
    for w in transcript.words.iter().take(60) {
        println!("{:>6} {:>6}  {}", w.start_ms, w.end_ms, w.text);
    }
    Ok(())
}

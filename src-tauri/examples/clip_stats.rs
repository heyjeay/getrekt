//! Prints what the Advanced panel shows for a clip: formats, bitrate, frame timing and smoothness.
//! Run: `cargo run --release --example clip_stats -- clip.mp4`

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let path = std::env::args().nth(1).expect("usage: clip_stats <clip.mp4>");
    let started = std::time::Instant::now();
    let stats = getrekt_lib::diagnostics::clip_stats(path.clone().into())?;
    println!("{stats:#?}\ninfo took {:?}", started.elapsed());
    let started = std::time::Instant::now();
    let smooth = getrekt_lib::diagnostics::clip_smoothness(path.into())?;
    println!("{smooth:?}\nsmoothness took {:?}", started.elapsed());
    Ok(())
}

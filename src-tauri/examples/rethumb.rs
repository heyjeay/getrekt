//! Rebuilds the thumbnail for a clip. Run: `cargo run --release --example rethumb -- clip.mp4 [out.jpg]`

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let video = std::env::args().nth(1).expect("usage: rethumb <clip.mp4> [out.jpg]");
    let thumb = std::env::args().nth(2).unwrap_or_else(|| video.replace(".mp4", ".jpg"));
    getrekt_lib::diagnostics::thumbnail(video.into(), thumb.clone().into())?;
    println!("wrote {thumb}");
    Ok(())
}

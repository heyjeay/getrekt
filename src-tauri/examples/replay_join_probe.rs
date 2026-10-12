//! Joins replay segment files the way "Save replay" does and writes a thumbnail, to check the
//! passthrough join on real segments.
//! Run: `cargo run --example replay_join_probe -- <out.mp4> <skip_seconds> <segment.mp4>...`

fn main() {
    let mut args = std::env::args().skip(1);
    let out = std::path::PathBuf::from(args.next().expect("out path"));
    let skip: f64 = args.next().and_then(|s| s.parse().ok()).expect("skip seconds");
    let segments: Vec<_> = args.map(std::path::PathBuf::from).collect();

    let started = std::time::Instant::now();
    match getrekt_lib::diagnostics::join_segments(segments, (skip * 1e7) as i64, out.clone()) {
        Ok(ticks) => println!("joined in {:?}: {:.2}s of video", started.elapsed(), ticks as f64 / 1e7),
        Err(e) => {
            println!("join failed: {e}");
            std::process::exit(1);
        }
    }
    let thumb = out.with_extension("jpg");
    match getrekt_lib::diagnostics::thumbnail(out, thumb.clone()) {
        Ok(()) => println!("thumbnail: {} ({} bytes)", thumb.display(), std::fs::metadata(&thumb).map(|m| m.len()).unwrap_or(0)),
        Err(e) => println!("thumbnail failed: {e}"),
    }
}

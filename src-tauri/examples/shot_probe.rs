//! Takes one screenshot the way the Print Screen key does and writes it out, to check the capture
//! and PNG encoding without the app running. With `--compare` it also takes the same screen the
//! old 8-bit way, so the two can be held up against each other.
//! Run: `cargo run --release --example shot_probe -- out.png [--compare]`

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // The app itself is per-monitor DPI aware, so the probe has to be too or Windows hands back
    // scaled-down screen rects and the numbers don't match what the app sees.
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let out = std::env::args().nth(1).unwrap_or_else(|| "shot.png".into());
    let compare = std::env::args().any(|arg| arg == "--compare");

    if let Some(at) = std::env::args().position(|arg| arg == "--display") {
        let index: usize = std::env::args().nth(at + 1).and_then(|n| n.parse().ok()).unwrap_or(0);
        let (hdr, plain) = getrekt_lib::diagnostics::display_both_ways(index)?;
        std::fs::write("display-hdr.png", hdr)?;
        std::fs::write("display-plain.png", plain)?;
        println!("wrote display-hdr.png (what a screenshot does) and display-plain.png (what recording feeds in)");
        return Ok(());
    }

    if std::env::args().any(|arg| arg == "--region") {
        print!("{}", getrekt_lib::diagnostics::region_report()?);
        return Ok(());
    }

    if std::env::args().any(|arg| arg == "--white") {
        for (name, white) in getrekt_lib::diagnostics::white_levels() {
            println!("{name}: white {white:.3}x");
        }
        println!("window in front: white {:.3}x", getrekt_lib::diagnostics::window_white()?);
        return Ok(());
    }

    let started = std::time::Instant::now();
    let png = getrekt_lib::diagnostics::screen_png()?;
    println!("half-float capture in {:?}: {} bytes", started.elapsed(), png.len());
    std::fs::write(&out, png)?;
    println!("wrote {out}");

    if std::env::args().any(|arg| arg == "--samples") {
        let points = [(60, 60), (300, 200), (900, 300), (400, 900), (1500, 1000)];
        for (x, y, r, g, b, a) in getrekt_lib::diagnostics::window_samples(&points)? {
            println!("at {x},{y}: r {r:.5} g {g:.5} b {b:.5} a {a:.3}");
        }
        return Ok(());
    }

    if std::env::args().any(|arg| arg == "--window") {
        // Same window, both ways, a moment apart: the only difference should be the colour path.
        for (half, name) in [(true, "window-halffloat.png"), (false, "window-8bit.png")] {
            let png = getrekt_lib::diagnostics::window_png(half)?;
            std::fs::write(name, png)?;
            println!("wrote {name}");
        }
        return Ok(());
    }

    if compare {
        let started = std::time::Instant::now();
        let plain = getrekt_lib::diagnostics::screen_png_8bit()?;
        let other = format!("{}-8bit.png", out.trim_end_matches(".png"));
        println!("plain 8-bit capture in {:?}: {} bytes", started.elapsed(), plain.len());
        std::fs::write(&other, plain)?;
        println!("wrote {other}");
    }
    Ok(())
}

//! Checks per-app audio capture: records only the given process tree for a few seconds and reports
//! the peak level. Run: `cargo run --example app_audio_probe -- <pid> [seconds]`

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use getrekt_lib::audio::{self, AudioCapture, Input};

fn main() {
    let mut args = std::env::args().skip(1);
    let pid: u32 = args.next().and_then(|a| a.parse().ok()).expect("usage: app_audio_probe <pid> [seconds]");
    let seconds: u64 = args.next().and_then(|a| a.parse().ok()).unwrap_or(3);

    let peak = Arc::new(AtomicU64::new(0));
    let bytes = Arc::new(AtomicU64::new(0));
    let (peak_w, bytes_w) = (peak.clone(), bytes.clone());
    let sink: audio::Sink = Box::new(move |pcm| {
        let loudest = pcm.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs() as u64).max();
        peak_w.fetch_max(loudest.unwrap_or(0), Ordering::Relaxed);
        bytes_w.fetch_add(pcm.len() as u64, Ordering::Relaxed);
        true
    });

    let capture = AudioCapture::start(
        &[Input::Process(pid)],
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(true)),
        false,
        sink,
    );
    std::thread::sleep(Duration::from_secs(seconds));
    capture.stop();

    let seconds_sent = bytes.load(Ordering::Relaxed) as f64 / (audio::SAMPLE_RATE * audio::CHANNELS * 2) as f64;
    println!(
        "pid {pid}: {seconds_sent:.2}s of audio, peak {:.1}%",
        peak.load(Ordering::Relaxed) as f64 / i16::MAX as f64 * 100.0
    );
}

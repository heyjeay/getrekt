/// Toggles verbose development logging across the backend.
pub const DEBUG: bool = false;

/// Width (px) thumbnails are downscaled to, roughly.
pub const THUMB_WIDTH: u32 = 640;

/// Default folder created inside the user's Videos directory.
pub const RECORDINGS_DIR: &str = "GetRekt";

/// How long the island stays up after recording starts, pauses or resumes.
pub const ISLAND_PEEK_MS: u64 = 7000;

/// How long the island lingers on "Recording Finished" before hiding.
pub const FINISHED_LINGER_MS: u64 = 4000;

macro_rules! debug_log {
    ($($arg:tt)*) => {
        if $crate::config::DEBUG {
            println!("[getrekt] {}", format!($($arg)*));
        }
    };
}
pub(crate) use debug_log;

/// Largest frame Media Foundation's H.264 encoders accept.
const H264_MAX: (u32, u32) = (4096, 2304);

/// Output size that fits H.264 limits, preserving aspect ratio (e.g. 5120x1440 -> 4096x1152).
pub fn encode_size(width: u32, height: u32) -> (u32, u32) {
    let scale = f64::min(H264_MAX.0 as f64 / width as f64, H264_MAX.1 as f64 / height as f64).min(1.0);
    let even = |v: f64| ((v.round() as u32) & !1).max(2);
    (even(width as f64 * scale), even(height as f64 * scale))
}

/// Bitrate scaled to resolution, frame rate and quality, clamped to sane bounds.
pub fn bitrate_for(width: u32, height: u32, fps: u32, quality_scale: f64) -> u32 {
    let bits = (width as f64 * height as f64 * fps as f64 / 10.0) * quality_scale;
    bits.clamp(4_000_000.0, 60_000_000.0) as u32
}

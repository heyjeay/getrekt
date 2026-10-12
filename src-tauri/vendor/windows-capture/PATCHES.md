# Vendored windows-capture 2.0.1

Upstream: https://crates.io/crates/windows-capture (v2.0.1), wired in via `[patch.crates-io]`.

## Local changes
- `src/encoder.rs`: added `VideoEncoder::skip_time(ticks)` so the recorder can collapse
  paused time out of the timeline. Upstream stamps frames with raw capture time, which
  leaves a frozen frame for the entire pause.
- Removed `rust-toolchain.toml`, `Cargo.lock`, `Cargo.toml.orig`.

When upgrading, re-apply the `skip_time` patch (or drop it if upstream adds a pause API).
- `src/encoder.rs`: added `VideoSettingsBuilder::output_size(w, h)`. Frames are still sent at
  capture size (no CPU copy), but the encoding profile uses the output size so Media Foundation
  scales on the GPU. Needed for super-ultrawide monitors (H.264 encoders cap out at 4096px wide).
- `src/encoder.rs`: added `VideoEncoder::send_frame_at(frame, ticks)`. GetRekt paces frames onto a
  fixed output clock itself (see `src-tauri/src/pacing.rs`) and supplies the presentation time,
  instead of using raw capture timestamps.
- `src/encoder.rs`: `send_frame`/`send_frame_at` copy every frame into an encoder-owned texture
  (a small pool reused once the transcoder releases each one) instead of queueing the capture frame
  pool's single texture, which Windows overwrites with the next frame before the transcoder reads it.
  That race showed up as ~35% repeated and dropped frames in 1440p60 recordings.
- `src/encoder.rs`: added `describe_colour()` and called it on both the encoded output and the
  uncompressed input. Upstream writes an MP4 with no colour information at all, so every player
  guesses Rec. 709 at 16-235 and stretches full-range pixels, which looks oversaturated everywhere.
  Also added the `Win32_Media_MediaFoundation` feature for the attribute GUIDs.

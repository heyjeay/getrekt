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

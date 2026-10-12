//! Burned-in overlays (captions) for the editor's export.
//!
//! The editor draws each caption state in the webview, with the same code as its live preview, and
//! sends PNGs positioned on the output frame. Here they are converted once to NV12-shaped planes with
//! alpha and blended onto every frame they cover.

use base64::Engine;
use serde::Deserialize;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct OverlaySpec {
    /// Shown while the source timestamp is in [start_ms, end_ms).
    pub start_ms: u64,
    pub end_ms: u64,
    /// Top-left on the output (cropped) frame, in pixels.
    pub x: i32,
    pub y: i32,
    /// Base64 PNG, RGBA.
    pub png: String,
}

/// An overlay ready to blend: luma and chroma planes with their own alpha, on even coordinates.
pub struct Overlay {
    pub start_ms: u64,
    pub end_ms: u64,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    /// Per pixel: Y and alpha.
    luma: Vec<[u8; 2]>,
    /// Per 2x2 block: U, V and alpha.
    chroma: Vec<[u8; 3]>,
}

impl Overlay {
    /// Decodes and converts one overlay, clipped to a `frame_width` x `frame_height` frame.
    pub fn prepare(spec: &OverlaySpec, frame_width: u32, frame_height: u32) -> Result<Option<Self>, BoxError> {
        let bytes = base64::engine::general_purpose::STANDARD.decode(spec.png.as_bytes())?;
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut reader = decoder.read_info()?;
        let mut rgba = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut rgba)?;
        if info.color_type != png::ColorType::Rgba {
            return Err("caption image isn't RGBA".into());
        }
        let (img_w, img_h) = (info.width as i64, info.height as i64);

        // Snap to even pixels (chroma is per 2x2) and clip to the frame.
        let (fw, fh) = (frame_width as i64 & !1, frame_height as i64 & !1);
        let x0 = (spec.x as i64 & !1).max(0);
        let y0 = (spec.y as i64 & !1).max(0);
        let x1 = ((spec.x as i64 + img_w) & !1).min(fw);
        let y1 = ((spec.y as i64 + img_h) & !1).min(fh);
        if x1 <= x0 || y1 <= y0 {
            return Ok(None);
        }
        let (width, height) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let (ox, oy) = (x0 - spec.x as i64, y0 - spec.y as i64);
        let pixel = |x: usize, y: usize| -> [f32; 4] {
            let (sx, sy) = (x as i64 + ox, y as i64 + oy);
            if sx < 0 || sy < 0 || sx >= img_w || sy >= img_h {
                return [0.0; 4];
            }
            let i = ((sy * img_w + sx) * 4) as usize;
            [rgba[i] as f32, rgba[i + 1] as f32, rgba[i + 2] as f32, rgba[i + 3] as f32]
        };

        let mut luma = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let [r, g, b, a] = pixel(x, y);
                let value = 16.0 + 0.183 * r + 0.614 * g + 0.062 * b;
                luma.push([value.clamp(0.0, 255.0) as u8, a as u8]);
            }
        }
        let mut chroma = Vec::with_capacity(width * height / 4);
        for y in (0..height).step_by(2) {
            for x in (0..width).step_by(2) {
                let px = [pixel(x, y), pixel(x + 1, y), pixel(x, y + 1), pixel(x + 1, y + 1)];
                let alpha: f32 = px.iter().map(|p| p[3]).sum();
                if alpha <= 0.0 {
                    chroma.push([128, 128, 0]);
                    continue;
                }
                // Alpha-weighted colour, so soft edges don't pull in the transparent black around them.
                let avg = |c: usize| px.iter().map(|p| p[c] * p[3]).sum::<f32>() / alpha;
                let (r, g, b) = (avg(0), avg(1), avg(2));
                let u = 128.0 - 0.101 * r - 0.339 * g + 0.439 * b;
                let v = 128.0 + 0.439 * r - 0.399 * g - 0.040 * b;
                chroma.push([u.clamp(0.0, 255.0) as u8, v.clamp(0.0, 255.0) as u8, (alpha / 4.0) as u8]);
            }
        }

        Ok(Some(Self { start_ms: spec.start_ms, end_ms: spec.end_ms, x: x0 as usize, y: y0 as usize, width, height, luma, chroma }))
    }

    pub fn covers(&self, ms: u64) -> bool {
        ms >= self.start_ms && ms < self.end_ms
    }

    /// Blends onto a tightly packed NV12 frame of `frame_width` x `frame_height`.
    pub fn blend(&self, frame: &mut [u8], frame_width: usize, frame_height: usize) {
        let mix = |dst: &mut u8, src: u8, alpha: u8| {
            if alpha == 255 {
                *dst = src;
            } else if alpha > 0 {
                let a = alpha as u32;
                *dst = ((src as u32 * a + *dst as u32 * (255 - a) + 127) / 255) as u8;
            }
        };
        let (luma_plane, chroma_plane) = frame.split_at_mut(frame_width * frame_height);
        for row in 0..self.height {
            let dst = &mut luma_plane[(self.y + row) * frame_width + self.x..][..self.width];
            for (d, [value, alpha]) in dst.iter_mut().zip(&self.luma[row * self.width..(row + 1) * self.width]) {
                mix(d, *value, *alpha);
            }
        }
        let chroma_w = self.width / 2;
        for row in 0..self.height / 2 {
            let start = (self.y / 2 + row) * frame_width + self.x;
            let dst = &mut chroma_plane[start..start + self.width];
            for (pair, [u, v, alpha]) in dst.chunks_exact_mut(2).zip(&self.chroma[row * chroma_w..(row + 1) * chroma_w]) {
                mix(&mut pair[0], *u, *alpha);
                mix(&mut pair[1], *v, *alpha);
            }
        }
    }
}

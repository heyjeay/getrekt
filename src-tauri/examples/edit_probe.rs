//! Renders an edit of a clip from the command line, then checks the result.
//! Run: `cargo run --release --example edit_probe -- clip.mp4 out.mp4`

use getrekt_lib::diagnostics::{clip_stats, render_edit, Crop, Segment};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut args = std::env::args().skip(1);
    let input = args.next().expect("usage: edit_probe <clip.mp4> <out.mp4>");
    let output = args.next().expect("usage: edit_probe <clip.mp4> <out.mp4>");
    // Two sections (2-6s and 10-14s), "Vivid" saturation, a centred 9:16 crop, audio at 80%.
    let app_like = std::env::var("APP_LIKE").is_ok();
    let segments = if app_like {
        vec![Segment { start_ms: 0, end_ms: 9000 }, Segment { start_ms: 18_000, end_ms: 30_000 }]
    } else {
        vec![Segment { start_ms: 2000, end_ms: 6000 }, Segment { start_ms: 10_000, end_ms: 14_000 }]
    };
    let sat = 1.35f32;
    let (lr, lg, lb) = (0.2126f32, 0.7152f32, 0.0722f32);
    let matrix = vec![
        lr + (1. - lr) * sat - (1. - sat) * 0., lg * (1. - sat), lb * (1. - sat), 0., 0.,
        lr * (1. - sat), lg + (1. - lg) * sat, lb * (1. - sat), 0., 0.,
        lr * (1. - sat), lg * (1. - sat), lb + (1. - lb) * sat, 0., 0.,
        0., 0., 0., 1., 0.,
    ];
    let vivid = vec![1.429, -0.280, -0.028, 0.0, -0.060, -0.083, 1.232, -0.028, 0.0, -0.060, -0.083, -0.280, 1.484, 0.0, -0.060, 0.0, 0.0, 0.0, 1.0, 0.0];
    let matrix = if app_like { vivid } else { matrix };
    let stats = clip_stats(input.clone().into())?;
    let (w, h) = (stats.video.width, stats.video.height);
    let crop_w = (h * 9 / 16) & !1;
    let crop = Crop { x: ((w - crop_w) / 2) & !1, y: 0, width: crop_w, height: h };
    let started = std::time::Instant::now();
    let size = render_edit(input.into(), output.clone().into(), segments, Some(matrix), Some(crop), 0.8)?;
    println!("rendered {size:?} in {:?}", started.elapsed());
    let out = clip_stats(output.into())?;
    println!("{out:#?}");
    Ok(())
}

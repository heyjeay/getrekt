//! Smart highlights: finds the moments in a clip most worth keeping.
//!
//! Two kinds of evidence, both worked out on this PC:
//! - the sound itself: loudness surging above the clip's usual level, and bursts of sharp hits
//!   (gunfire, explosions, impacts), measured every 10 ms;
//! - what was said, when the clip has captions: laughter Whisper tagged, and hype like "let's go",
//!   "no way" or "oh my god".
//! Each second gets a score, the peaks become moments with a little build-up before and payoff
//! after, and the strongest few come back with the reasons they stood out.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::captions::{self, Transcript, SAMPLE_RATE};
use crate::config::debug_log;
use crate::library;

pub const FOUND_EVENT: &str = "highlights://found";

/// 10 ms analysis frames.
const FRAME: usize = (SAMPLE_RATE / 100) as usize;
/// Seconds of build-up kept before a peak, and payoff after it.
const LEAD_S: f64 = 8.0;
const TAIL_S: f64 = 4.0;
/// Clips shorter than this don't get automatic highlights: a Reclip already is one.
pub const AUTO_MIN_MS: u64 = 60_000;

const HYPE: &[&str] = &[
    "let's go", "lets go", "let's goo", "no way", "oh my god", "oh my gosh", "omg", "holy", "what the", "oh shit", "insane",
    "clutch", "headshot", "one tap", "get rekt", "gg", "ace", "sheesh", "no shot", "bro what", "yes", "wow", "crazy",
];
const LAUGHS: &[&str] = &["laugh", "chuckl", "giggl", "haha", "hehe", "lmao"];

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Moment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub peak_ms: u64,
    /// 0..100, relative to the other moments in the clip.
    pub score: u32,
    /// Short reasons, strongest first, e.g. "Laughter", "Rapid fire", "\"LET'S GO\"".
    pub reasons: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Highlights {
    pub moments: Vec<Moment>,
    /// Whether speech (captions) was part of the analysis.
    pub used_speech: bool,
    /// Per-second score, 0..100, for drawing the intensity along the timeline.
    pub intensity: Vec<u8>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct Found {
    id: String,
    count: usize,
}

fn path(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    Ok(library::recordings_dir(app)?.join(format!("{id}.highlights.json")))
}

pub fn load(app: &AppHandle, id: &str) -> Result<Option<Highlights>, String> {
    library::get(app, id)?;
    Ok(std::fs::read(path(app, id)?).ok().and_then(|b| serde_json::from_slice(&b).ok()))
}

/// Analyses a clip, using its captions if it has any, and stores the result.
pub fn find(app: &AppHandle, id: &str) -> Result<Highlights, String> {
    let clip = library::get(app, id)?;
    let audio = captions::decode_audio(PathBuf::from(&clip.video_path)).map_err(|e| format!("Couldn't read the clip's audio: {e}"))?;
    let transcript = captions::load(app, id)?;
    let result = analyse(&audio, transcript.as_ref());
    let json = serde_json::to_vec_pretty(&result).map_err(|e| e.to_string())?;
    std::fs::write(path(app, id)?, json).map_err(|e| e.to_string())?;
    let _ = app.emit(FOUND_EVENT, Found { id: id.to_string(), count: result.moments.len() });
    debug_log!("highlights for {id}: {} moments", result.moments.len());
    Ok(result)
}

/// After a long recording: find its highlights in the background so they're waiting in the editor.
pub fn scan_in_background(app: &AppHandle, id: String) {
    let app = app.clone();
    let _ = std::thread::Builder::new().name("highlights".into()).spawn(move || {
        // Let the file settle and the machine get back to the game first.
        std::thread::sleep(std::time::Duration::from_secs(3));
        if let Err(e) = find(&app, &id) {
            crate::logs::warn(format!("background highlights failed for {id}: {e}"));
        }
    });
}

fn median(values: &mut [f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    values[values.len() / 2]
}

/// Robust z-scores: distance from the median in units of the median absolute deviation.
fn robust_z(values: &[f32]) -> Vec<f32> {
    let mut sorted = values.to_vec();
    let mid = median(&mut sorted);
    let mut deviations: Vec<f32> = values.iter().map(|v| (v - mid).abs()).collect();
    let mad = median(&mut deviations).max(1e-3) * 1.4826;
    values.iter().map(|v| (v - mid) / mad).collect()
}

pub fn analyse(audio: &[f32], transcript: Option<&Transcript>) -> Highlights {
    let seconds = audio.len() / SAMPLE_RATE as usize;
    if seconds < 3 {
        return Highlights { moments: Vec::new(), used_speech: transcript.is_some(), intensity: Vec::new() };
    }

    // Loudness every 10 ms, in dB.
    let db: Vec<f32> = audio
        .chunks(FRAME)
        .map(|f| 10.0 * (f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32 + 1e-10).log10())
        .collect();
    let mut sorted = db.clone();
    let floor = median(&mut sorted);

    // Sharp hits: a jump of 9 dB over the quietest of the last 50 ms, well above the usual level,
    // at most one per 50 ms. Gunfire and explosions stack these up.
    let mut hits = vec![0f32; seconds + 1];
    let mut last_hit = 0usize;
    for i in 5..db.len() {
        let recent_min = db[i - 5..i].iter().copied().fold(f32::INFINITY, f32::min);
        if db[i] - recent_min > 9.0 && db[i] > floor + 6.0 && i - last_hit >= 5 {
            hits[(i / 100).min(seconds)] += 1.0;
            last_hit = i;
        }
    }

    // Per second: average power in dB.
    let loud: Vec<f32> = (0..=seconds)
        .map(|s| {
            let frames = &db[(s * 100).min(db.len())..((s + 1) * 100).min(db.len())];
            if frames.is_empty() {
                return floor;
            }
            let power = frames.iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>() / frames.len() as f32;
            10.0 * (power + 1e-10).log10()
        })
        .collect();

    let loud_z = robust_z(&loud);
    let hit_z = robust_z(&hits);
    let mut raw: Vec<f32> = (0..=seconds).map(|s| loud_z[s].max(0.0) + 0.7 * hit_z[s].max(0.0)).collect();
    // Reason bookkeeping per second.
    let mut laughs = vec![0f32; seconds + 1];
    let mut hype: Vec<Option<String>> = vec![None; seconds + 1];

    if let Some(t) = transcript {
        for event in &t.events {
            let text = event.text.to_lowercase();
            if LAUGHS.iter().any(|l| text.contains(l)) {
                for s in (event.start_ms / 1000) as usize..=((event.end_ms / 1000) as usize).min(seconds) {
                    laughs[s] += 1.0;
                }
            }
        }
        // Hype phrases, matched on a sliding window of up to three words.
        let clean = |w: &str| w.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_string();
        for i in 0..t.words.len() {
            for len in (1..=3).rev() {
                if i + len > t.words.len() {
                    continue;
                }
                let phrase = t.words[i..i + len].iter().map(|w| clean(&w.text)).collect::<Vec<_>>().join(" ");
                if HYPE.contains(&phrase.as_str()) || LAUGHS.iter().any(|l| phrase.starts_with(l)) {
                    let s = ((t.words[i].start_ms / 1000) as usize).min(seconds);
                    let shouted = t.words[i..i + len].iter().any(|w| w.text.ends_with('!'));
                    if LAUGHS.iter().any(|l| phrase.starts_with(l)) {
                        laughs[s] += 1.0;
                    } else if hype[s].is_none() {
                        hype[s] = Some(phrase.to_uppercase());
                    }
                    raw[s] += if shouted { 2.5 } else { 2.0 };
                    break;
                }
            }
        }
        for s in 0..=seconds {
            raw[s] += 2.5 * laughs[s].min(2.0);
        }
    }

    // Action is sustained: smooth over 3 seconds.
    let smooth: Vec<f32> = (0..=seconds)
        .map(|s| {
            let lo = s.saturating_sub(1);
            let hi = (s + 1).min(seconds);
            raw[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32
        })
        .collect();
    let top = smooth.iter().copied().fold(0f32, f32::max).max(1e-3);
    let intensity: Vec<u8> = smooth.iter().map(|v| ((v / top) * 100.0).round().clamp(0.0, 100.0) as u8).collect();

    // Peaks worth a clip: well above this clip's typical second.
    let mut ranked: Vec<usize> = (0..=seconds).filter(|&s| smooth[s] >= 1.2).collect();
    ranked.sort_by(|&a, &b| smooth[b].total_cmp(&smooth[a]));
    let wanted = ((seconds / 60) + 2).clamp(2, 10);
    let mut moments: Vec<Moment> = Vec::new();
    let duration_ms = (audio.len() as u64 * 1000) / SAMPLE_RATE as u64;
    for peak in ranked {
        if moments.len() >= wanted {
            break;
        }
        let start = (peak as f64 - LEAD_S).max(0.0);
        let end = (peak as f64 + TAIL_S + 1.0).min(duration_ms as f64 / 1000.0);
        let (start_ms, end_ms) = ((start * 1000.0) as u64, (end * 1000.0) as u64);
        if end_ms <= start_ms + 3_000 || moments.iter().any(|m| start_ms < m.end_ms && end_ms > m.start_ms) {
            continue;
        }

        // Why it stood out, strongest first.
        let span = start as usize..=(end as usize).min(seconds);
        let mut reasons: Vec<(f32, String)> = Vec::new();
        let laugh_total: f32 = laughs[span.clone()].iter().sum();
        if laugh_total > 0.0 {
            reasons.push((3.0 + laugh_total, "Laughter".into()));
        }
        if let Some(phrase) = hype[span.clone()].iter().flatten().next() {
            reasons.push((3.0, format!("\u{201c}{phrase}\u{201d}")));
        }
        let hit_peak = hit_z[span.clone()].iter().copied().fold(0f32, f32::max);
        if hit_peak > 1.5 {
            reasons.push((hit_peak, "Rapid fire".into()));
        }
        let loud_peak = loud_z[span.clone()].iter().copied().fold(0f32, f32::max);
        if loud_peak > 1.5 {
            reasons.push((loud_peak * 0.9, "Loud action".into()));
        }
        if reasons.is_empty() {
            reasons.push((0.0, "Intense moment".into()));
        }
        reasons.sort_by(|a, b| b.0.total_cmp(&a.0));

        moments.push(Moment {
            start_ms,
            end_ms,
            peak_ms: peak as u64 * 1000,
            score: ((smooth[peak] / top) * 100.0).round() as u32,
            reasons: reasons.into_iter().map(|(_, r)| r).take(3).collect(),
        });
    }
    moments.sort_by_key(|m| m.start_ms);

    Highlights { moments, used_speech: transcript.is_some(), intensity }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f32, amplitude: f32) -> Vec<f32> {
        (0..(seconds * SAMPLE_RATE as f32) as usize).map(|i| amplitude * ((i as f32) * 0.07).sin()).collect()
    }

    #[test]
    fn a_loud_burst_in_a_quiet_clip_is_found() {
        let mut audio = tone(40.0, 0.01);
        // Gunfire-like: 3 s of short loud bursts starting at 25 s.
        let start = 25 * SAMPLE_RATE as usize;
        for burst in 0..30 {
            let at = start + burst * (SAMPLE_RATE as usize / 10);
            for s in &mut audio[at..at + 400] {
                *s = 0.8;
            }
        }
        let result = analyse(&audio, None);
        assert!(!result.moments.is_empty(), "found nothing");
        let m = &result.moments[0];
        assert!(m.start_ms <= 25_000 && m.end_ms >= 27_000, "moment {m:?} misses the burst");
    }

    #[test]
    fn steady_sound_has_no_highlights() {
        let result = analyse(&tone(40.0, 0.2), None);
        assert!(result.moments.is_empty(), "found {:?}", result.moments);
    }

    #[test]
    fn laughter_in_captions_counts() {
        let audio = tone(40.0, 0.05);
        let transcript = Transcript {
            language: "en".into(),
            model: "base".into(),
            words: vec![],
            events: vec![crate::captions::Word { text: "(laughing)".into(), start_ms: 20_000, end_ms: 23_000 }],
        };
        let result = analyse(&audio, Some(&transcript));
        assert!(result.moments.iter().any(|m| m.reasons.iter().any(|r| r == "Laughter")), "{:?}", result.moments);
    }
}

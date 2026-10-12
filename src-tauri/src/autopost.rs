//! Auto-post: after a Reclip (the Reclip key or "clip that"), count down 5 seconds on the island and
//! post the clip to the destinations picked in Settings → Social: Discord channels, YouTube (as a
//! Short) and TikTok (to drafts). Off by default. The Reclip key cancels during the countdown.
//!
//! Exports run while the countdown ticks, so posting starts right after it: one 720p file sized
//! under Discord's 10 MB limit, and one vertical 9:16 file for YouTube and TikTok.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::editor::{self, Crop, EditSpec, Exported, Segment};
use crate::island;
use crate::library;
use crate::logs;
use crate::replay::ReplayService;
use crate::settings::SettingsStore;
use crate::social::{discord, tiktok, youtube};

pub const POST_EVENT: &str = "autopost://status";
pub const COUNTDOWN_S: u64 = 5;
const DISCORD_LIMIT_BYTES: f64 = 10.0 * 1024.0 * 1024.0;
/// YouTube counts vertical videos up to 3 minutes as Shorts.
const SHORTS_MAX_MS: u64 = 3 * 60 * 1000;

#[derive(Clone, Copy, Debug)]
pub enum Trigger {
    Hotkey,
    Voice,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PostStatus {
    /// "countdown", "posting", "posted", "cancelled" or "failed".
    pub phase: &'static str,
    pub seconds_left: u64,
    pub destinations: Vec<String>,
    pub error: Option<String>,
    /// The Reclip hotkey, which cancels during the countdown.
    pub cancel_key: String,
}

#[derive(Default)]
pub struct AutoPostService {
    /// Set while a post counts down; the Reclip key cancels instead of saving another clip.
    pending: AtomicBool,
    cancel: AtomicBool,
}

impl AutoPostService {
    /// The Reclip key during a countdown: cancel the post. Returns true if there was one.
    pub fn cancel_pending(&self) -> bool {
        if self.pending.load(Ordering::SeqCst) {
            self.cancel.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    }
}

/// Where this Reclip goes, from settings and which accounts are connected.
struct Destinations {
    discord: Vec<(String, String)>,
    youtube: bool,
    tiktok: bool,
}

impl Destinations {
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.discord.iter().map(|(name, _)| name.clone()).collect();
        if self.youtube {
            names.push("YouTube".into());
        }
        if self.tiktok {
            names.push("TikTok".into());
        }
        names
    }

    fn is_empty(&self) -> bool {
        self.discord.is_empty() && !self.youtube && !self.tiktok
    }
}

/// Saves a Reclip and, when auto-post is on, posts it. Runs on a worker thread (it blocks).
pub fn reclip(app: &AppHandle, trigger: Trigger) {
    let settings = app.state::<SettingsStore>().get(app);
    let saved = match app.state::<ReplayService>().save(app) {
        Ok(saved) => saved,
        Err(e) => {
            logs::warn(format!("{trigger:?} reclip failed: {e}"));
            return;
        }
    };
    let Some(id) = saved.recording_id else { return };
    if !settings.auto_post {
        return;
    }
    let destinations = Destinations {
        discord: settings
            .discord_webhooks
            .iter()
            .filter(|w| settings.voice_destinations.contains(&w.url))
            .map(|w| (w.name.clone(), w.url.clone()))
            .collect(),
        youtube: settings.auto_post_youtube && app.state::<youtube::YouTubeService>().status(app).connected,
        tiktok: settings.auto_post_tiktok && app.state::<tiktok::TikTokService>().status(app).connected,
    };
    if destinations.is_empty() {
        logs::info("auto-post is on but no destinations are picked; clip saved only");
        return;
    }
    post(app, &id, &destinations);
}

fn post(app: &AppHandle, id: &str, to: &Destinations) {
    let names = to.names();
    let meta = match library::get(app, id) {
        Ok(meta) => meta,
        Err(e) => {
            status(app, "failed", 0, &names, Some(e));
            return;
        }
    };
    logs::info(format!("auto-post of {id} to {} starting", names.join(", ")));

    // 1. Export while the countdown runs.
    let discord_export = (!to.discord.is_empty()).then(|| {
        let app = app.clone();
        let (id, spec) = (id.to_string(), discord_spec(&meta));
        std::thread::spawn(move || editor::export(&app, &id, spec, "Discord"))
    });
    let shorts = meta.duration_ms <= SHORTS_MAX_MS;
    let vertical_export = (to.youtube || to.tiktok).then(|| {
        let app = app.clone();
        let (id, spec) = (id.to_string(), vertical_spec(&meta));
        std::thread::spawn(move || editor::export(&app, &id, spec, "Vertical"))
    });

    // 2. Count down on the island; the Reclip key cancels.
    let service = app.state::<AutoPostService>();
    service.cancel.store(false, Ordering::SeqCst);
    service.pending.store(true, Ordering::SeqCst);
    'countdown: for left in (1..=COUNTDOWN_S).rev() {
        status(app, "countdown", left, &names, None);
        let tick = Instant::now();
        while tick.elapsed() < Duration::from_secs(1) {
            if service.cancel.load(Ordering::SeqCst) {
                break 'countdown;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let cancelled = service.cancel.swap(false, Ordering::SeqCst);
    service.pending.store(false, Ordering::SeqCst);
    let join = |handle: Option<std::thread::JoinHandle<Result<Exported, String>>>| handle.map(|h| h.join().unwrap_or_else(|_| Err("export crashed".into())));
    let discord_file = join(discord_export);
    let vertical_file = join(vertical_export);
    if cancelled {
        logs::info("auto-post cancelled with the Reclip key");
        status(app, "cancelled", 0, &names, None);
        for file in [&discord_file, &vertical_file].into_iter().flatten().flatten() {
            let _ = std::fs::remove_file(&file.path);
        }
        return;
    }

    // 3. Post everywhere, collecting what failed.
    status(app, "posting", 0, &names, None);
    let text = Text::for_clip(&meta.source);
    let mut failures = Vec::new();
    let mut fail = |to: &str, e: String| {
        logs::warn(format!("auto-post to {to} failed: {e}"));
        failures.push(format!("{to}: {e}"));
    };

    match discord_file {
        Some(Ok(file)) => {
            for (name, url) in &to.discord {
                if let Err(e) = tauri::async_runtime::block_on(discord::post(url, Path::new(&file.path), &text.discord)) {
                    fail(name, e);
                }
            }
        }
        Some(Err(e)) => fail("Discord", e),
        None => {}
    }
    match &vertical_file {
        Some(Ok(file)) => {
            if to.youtube {
                let upload = youtube::Upload {
                    path: file.path.clone(),
                    title: text.youtube_title.clone(),
                    description: text.description.clone(),
                    tags: text.tags("shorts"),
                    privacy: youtube::Privacy::Public,
                    shorts,
                };
                let service = app.state::<youtube::YouTubeService>();
                if let Err(e) = tauri::async_runtime::block_on(service.upload(app, Path::new(&file.path), &upload)) {
                    fail("YouTube", e);
                }
            }
            if to.tiktok {
                // Drafts: TikTok wants the creator to pick privacy themselves for a direct post.
                let upload = tiktok::Upload {
                    path: file.path.clone(),
                    mode: "draft".into(),
                    caption: String::new(),
                    privacy: None,
                    allow_comments: false,
                    allow_duet: false,
                    allow_stitch: false,
                    brand_organic: false,
                    branded: false,
                };
                let service = app.state::<tiktok::TikTokService>();
                if let Err(e) = tauri::async_runtime::block_on(service.upload(app, Path::new(&file.path), &upload)) {
                    fail("TikTok", e);
                }
            }
        }
        Some(Err(e)) => fail("YouTube/TikTok export", e.clone()),
        None => {}
    }

    if failures.is_empty() {
        logs::info(format!("auto-posted {id} to {}", names.join(", ")));
        status(app, "posted", 0, &names, None);
    } else {
        status(app, "failed", 0, &names, Some(failures.join("; ")));
    }
}

fn status(app: &AppHandle, phase: &'static str, seconds_left: u64, destinations: &[String], error: Option<String>) {
    let cancel_key = app.state::<SettingsStore>().get(app).hotkeys.replay;
    let _ = app.emit(POST_EVENT, PostStatus { phase, seconds_left, destinations: destinations.to_vec(), error, cancel_key });
    // Keep the island up while this plays out.
    island::peek_result(app, None);
}

fn whole_clip(duration_ms: u64) -> Vec<Segment> {
    vec![Segment { start_ms: 0, end_ms: duration_ms.max(1) }]
}

/// 720p at a bitrate that keeps the file under Discord's free 10 MB.
fn discord_spec(meta: &library::RecordingMeta) -> EditSpec {
    let seconds = meta.duration_ms.max(1) as f64 / 1000.0;
    let kbps = (((DISCORD_LIMIT_BYTES * 8.0 * 0.9) / seconds / 1000.0) as u32).saturating_sub(192).max(300);
    EditSpec {
        segments: whole_clip(meta.duration_ms),
        color_matrix: None,
        crop: None,
        volume: 1.0,
        title: meta.source.clone(),
        overlays: Vec::new(),
        max_height: Some(720),
        video_kbps: Some(kbps),
    }
}

/// The middle 9:16 of the frame, for Shorts and TikTok (the same crop the Share dialog uses).
fn vertical_spec(meta: &library::RecordingMeta) -> EditSpec {
    EditSpec {
        segments: whole_clip(meta.duration_ms),
        color_matrix: None,
        crop: vertical_crop(meta.width, meta.height),
        volume: 1.0,
        title: meta.source.clone(),
        overlays: Vec::new(),
        max_height: None,
        video_kbps: None,
    }
}

fn vertical_crop(width: u32, height: u32) -> Option<Crop> {
    let even = |v: u32| v & !1;
    if height == 0 || width * 16 <= height * 9 + 16 {
        return None; // Already vertical (or square-ish enough).
    }
    let crop_width = even(height * 9 / 16);
    Some(Crop { x: even((width - crop_width) / 2), y: 0, width: crop_width, height: even(height) })
}

/// Titles and hashtags for a clip, a compact version of the Share dialog's presets.
struct Text {
    game_tags: Vec<String>,
    youtube_title: String,
    description: String,
    discord: String,
}

const GAME_TAGS: &[(&[&str], &[&str])] = &[
    (&["fivem", "gta v", "gtav", "grand theft auto"], &["fivem", "gta5", "gtarp"]),
    (&["wardogs"], &["wardogs", "fps"]),
    (&["fortnite"], &["fortnite", "fortniteclips"]),
    (&["valorant"], &["valorant", "valorantclips"]),
    (&["counter-strike", "counter strike", "cs2"], &["cs2", "counterstrike"]),
    (&["apex"], &["apexlegends"]),
    (&["call of duty", "warzone", "black ops", "modern warfare"], &["warzone", "callofduty"]),
    (&["minecraft"], &["minecraft"]),
    (&["rocket league"], &["rocketleague"]),
    (&["overwatch"], &["overwatch2"]),
    (&["marvel rivals"], &["marvelrivals"]),
];
const HOOKS: &[&str] = &["{game} moments you have to see 👀", "Only in {game} 😭", "Wait for it… 👀", "This is why I play {game} 🔥", "Pure chaos in {game} 💥"];

impl Text {
    fn for_clip(source: &str) -> Self {
        let lower = source.to_lowercase();
        let known = GAME_TAGS.iter().find(|(names, _)| names.iter().any(|n| lower.contains(n)));
        let game = if lower.contains("fivem") {
            "FiveM".to_string()
        } else {
            let cleaned = source.replace(['®', '™', '©'], "");
            let first = cleaned.split(" - ").next().unwrap_or("").split(" | ").next().unwrap_or("").split(" by ").next().unwrap_or("").trim().to_string();
            if first.is_empty() { "Gaming".to_string() } else { first }
        };
        let game_tags: Vec<String> = match known {
            Some((_, tags)) => tags.iter().map(|t| t.to_string()).collect(),
            None => vec![game.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>()].into_iter().filter(|t| !t.is_empty()).collect(),
        };
        // A different hook each time, without pulling in a random number crate.
        let pick = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as usize) % HOOKS.len();
        let hook = HOOKS[pick].replace("{game}", &game);
        let youtube_title = if HOOKS[pick].contains("{game}") { hook.clone() } else { format!("{hook} | {game}") };
        let mut text = Self { game_tags, youtube_title, description: String::new(), discord: format!("{game} · clipped with GetRekt") };
        text.description = format!("{}\n\n{}\nClipped with GetRekt", text.youtube_title, text.tags("shorts").iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" "));
        text
    }

    fn tags(&self, platform: &str) -> Vec<String> {
        let mut tags = self.game_tags.clone();
        tags.extend(["gaming", "gamer", "clips"].map(String::from));
        if platform == "shorts" {
            tags.extend(["shorts", "gamingshorts"].map(String::from));
        }
        let mut seen = std::collections::HashSet::new();
        tags.retain(|t| seen.insert(t.clone()));
        tags.truncate(8);
        tags
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crops_wide_clips_to_the_middle_nine_by_sixteen() {
        let crop = vertical_crop(2560, 1440).unwrap();
        assert_eq!((crop.width, crop.height), (810, 1440));
        // Offsets stay even for the encoder.
        assert_eq!(crop.x, 874);
        // Super-ultrawide keeps the centre too.
        let crop = vertical_crop(4096, 1152).unwrap();
        assert_eq!((crop.width, crop.x), (648, (4096 - 648) / 2));
        // Already vertical: nothing to crop.
        assert!(vertical_crop(1080, 1920).is_none());
    }

    #[test]
    fn text_names_the_game_and_tags_it() {
        let text = Text::for_clip("FiveM® by Cfx.re - Kudos RP");
        assert_eq!(text.discord, "FiveM · clipped with GetRekt");
        assert!(text.tags("shorts").starts_with(&["fivem".to_string(), "gta5".into(), "gtarp".into()]));
        assert!(text.tags("shorts").contains(&"shorts".to_string()));
        let text = Text::for_clip("Some Indie Game");
        assert_eq!(text.discord, "Some Indie Game · clipped with GetRekt");
        assert_eq!(text.tags("tiktok")[0], "someindiegame");
        assert!(text.youtube_title.contains("Some Indie Game"));
    }
}

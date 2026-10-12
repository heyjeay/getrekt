//! Discord Rich Presence: "Playing GetRekt" on your profile, with what you're clipping, a rotating
//! gamer quote, and buttons to download GetRekt and join the Discord.
//!
//! It talks to the Discord desktop app over its local pipe, so it only needs the public application
//! (client) id. No bot token or client secret belongs in here: anything in a shipped exe is public.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use discord_rich_presence::activity::{Activity, ActivityType, Assets, Button, Timestamps};
use discord_rich_presence::{DiscordIpc, DiscordIpcClient};
use tauri::{AppHandle, Manager};

use crate::config::debug_log;
use crate::recorder::{Phase, Recorder};
use crate::replay::ReplayService;
use crate::settings::SettingsStore;

/// Application id from the Discord Developer Portal. Public by design.
const CLIENT_ID: &str = "1550182622435479562";
/// Art asset key uploaded under Rich Presence → Art Assets.
const LARGE_IMAGE: &str = "getrekt";
const DOWNLOAD_URL: &str = "https://github.com/heyjeay/getrekt_public/releases/latest";
const DISCORD_URL: &str = "https://discord.gg/ctRBtskn6T";

/// How often the desired presence is re-evaluated. Discord accepts ~5 updates per 20s; unchanged
/// presences are never re-sent, so this stays far below that.
const TICK: Duration = Duration::from_secs(5);
const QUOTE_EVERY: Duration = Duration::from_secs(30);
/// Discord isn't running (or restarted): try the pipe again this often.
const RECONNECT_EVERY: Duration = Duration::from_secs(30);

const QUOTES: &[&str] = &[
    "BOOM HEADSHOT!",
    "ASK ME TO GETREKT!",
    "Clip it or it didn't happen",
    "Press F4 to pay respects",
    "gg ez (it was not ez)",
    "No scope. No problem.",
    "Lag? Never heard of her",
    "Git gud, then GetRekt",
    "Respawning in 3… 2… 1…",
    "One more game. Promise.",
    "Certified 1v5 enjoyer",
    "Top frag or top clip",
    "Hold my energy drink",
    "It's not a bug, it's a highlight",
    "Diff. Big diff.",
    "Touch grass? After this clip",
    "Built different, clipped different",
    "Rage quit? Not on camera",
    "That was a 200 IQ play",
    "Spawn. Frag. Reclip. Repeat.",
    "Carried. Clipped. Posted.",
    "Low ping, high skill",
    "Speedrunning the highlight reel",
    "Friendly fire is still content",
    "Who needs sleep when you have clips",
    "Victory screech loading…",
    "Main character energy",
    "Reloading the highlight reel",
    "Clutch or kick",
    "Sorry, was that your spawn?",
];

/// What the profile should show right now; compared to what was last sent so nothing is re-sent.
#[derive(PartialEq, Clone, Debug)]
struct Presence {
    details: String,
    state: String,
    /// Identifies the timer: a new recording, or a resume after pause, restarts it.
    timer_key: String,
}

fn unix_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Game names are shown; window titles aren't, since they can be a browser tab or a private chat.
fn describe(source: Option<(String, bool)>) -> String {
    match source {
        Some((name, true)) => {
            let name: String = name.chars().take(60).collect();
            name.trim().to_string()
        }
        _ => "something epic".into(),
    }
}

/// What to show now, and when its timer started. Every state has a start time: without one, Discord
/// times the status from the last update, so the rotating quote reset the timer every 30 seconds.
fn current(app: &AppHandle, quote: &str, session_start: i64) -> (Presence, i64) {
    let recorder = app.state::<Recorder>();
    let status = recorder.status();
    let (details, timer_key, start) = match status.phase {
        Phase::Recording => (
            format!("Recording {}", describe(recorder.source())),
            format!("rec:{}", status.recording_id.clone().unwrap_or_default()),
            unix_ms() - status.elapsed_ms as i64,
        ),
        // Paused and idle count from when GetRekt opened: a steady "for 3:12:05" all day.
        Phase::Paused => (format!("Paused on {}", describe(recorder.source())), "paused".into(), session_start),
        _ => match app.state::<ReplayService>().source() {
            Some(source) => (format!("Ready to Reclip {}", describe(Some(source))), "idle".into(), session_start),
            None => ("Browsing clips".into(), "idle".into(), session_start),
        },
    };
    (Presence { details, state: quote.to_string(), timer_key }, start)
}

fn activity<'a>(presence: &'a Presence, start: i64) -> Activity<'a> {
    Activity::new()
        .activity_type(ActivityType::Playing)
        .details(&presence.details)
        .state(&presence.state)
        .assets(Assets::new().large_image(LARGE_IMAGE).large_text("GetRekt: clip anything, instantly"))
        .buttons(vec![Button::new("Download GetRekt", DOWNLOAD_URL), Button::new("Join the Discord", DISCORD_URL)])
        .timestamps(Timestamps::new().start(start))
}

/// Runs for the app's lifetime. Cheap: one pipe write when something changes, otherwise a sleep.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("discord-presence".into()).spawn(move || {
        let mut client: Option<DiscordIpcClient> = None;
        let mut sent: Option<Presence> = None;
        let mut next_connect = Instant::now();
        // Start somewhere different each launch so the first quote isn't always the same.
        let mut quote = (unix_ms() as usize / 1000) % QUOTES.len();
        let mut rotated = Instant::now();
        let session_start = unix_ms();

        loop {
            std::thread::sleep(TICK);

            if !app.state::<SettingsStore>().get(&app).discord_presence {
                if let Some(mut c) = client.take() {
                    let _ = c.clear_activity();
                    let _ = c.close();
                    debug_log!("discord presence off");
                }
                sent = None;
                continue;
            }

            if client.is_none() {
                if Instant::now() < next_connect {
                    continue;
                }
                let mut c = DiscordIpcClient::new(CLIENT_ID);
                match c.connect() {
                    Ok(()) => {
                        debug_log!("discord presence connected");
                        client = Some(c);
                        sent = None;
                    }
                    Err(e) => {
                        debug_log!("discord not reachable: {e}");
                        next_connect = Instant::now() + RECONNECT_EVERY;
                        continue;
                    }
                }
            }

            if rotated.elapsed() >= QUOTE_EVERY {
                quote = (quote + 1) % QUOTES.len();
                rotated = Instant::now();
            }
            let (presence, start) = current(&app, QUOTES[quote], session_start);
            if sent.as_ref() == Some(&presence) {
                continue;
            }
            let c = client.as_mut().expect("connected above");
            match c.set_activity(activity(&presence, start)) {
                Ok(()) => sent = Some(presence),
                Err(e) => {
                    // Discord closed or restarted; reconnect on a later tick.
                    crate::logs::warn(format!("discord presence update failed: {e}"));
                    let _ = c.close();
                    client = None;
                    next_connect = Instant::now() + RECONNECT_EVERY;
                }
            }
        }
    });
    if let Err(e) = spawned {
        crate::logs::warn(format!("discord presence thread failed to start: {e}"));
    }
}

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::config::debug_log;

/// What to record when capture starts.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum CaptureTarget {
    /// Detect a running game; fall back to the primary display when none is found.
    Auto,
    /// A whole display, by one-based index.
    Display { index: usize },
    /// A specific app's window. Stored by exe name because window handles don't survive restarts.
    Window { process: String, title: String },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SystemAudio {
    /// Everything you hear: game, Discord, music.
    All,
    /// Only the recorded app's process tree, so Discord, music and other tabs stay out of the clip.
    /// A whole display has no single app, so display recordings fall back to `All`.
    App,
    Off,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Quality {
    Low,
    Medium,
    High,
}

impl Quality {
    pub fn bitrate_scale(self) -> f64 {
        match self {
            Quality::Low => 0.55,
            Quality::Medium => 1.0,
            Quality::High => 1.6,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Hotkeys {
    /// Save the instant replay buffer as a clip.
    pub replay: String,
    pub record: String,
    pub pause: String,
    /// Screenshot of whatever is being recorded. Empty turns a key off.
    #[serde(default = "default_shot")]
    pub shot: String,
    /// Screenshot of part of the screen, dragged out.
    #[serde(default = "default_shot_region")]
    pub shot_region: String,
    /// Screenshot of the whole screen the mouse is on.
    #[serde(default = "default_shot_screen")]
    pub shot_screen: String,
    /// Turns recording off and on entirely — the master switch, for when you'd rather GetRekt
    /// wasn't watching at all.
    #[serde(default = "default_recording_switch")]
    pub recording_switch: String,
}

fn default_recording_switch() -> String {
    "F10".into()
}

fn default_shot() -> String {
    "PrintScreen".into()
}

fn default_shot_region() -> String {
    "Shift+PrintScreen".into()
}

fn default_shot_screen() -> String {
    "Ctrl+PrintScreen".into()
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            replay: "F4".into(),
            record: "F5".into(),
            pause: "Shift+F5".into(),
            shot: default_shot(),
            shot_region: default_shot_region(),
            shot_screen: default_shot_screen(),
            recording_switch: default_recording_switch(),
        }
    }
}

/// Instant replay lengths offered in Settings, in seconds.
pub const REPLAY_LENGTHS: [u32; 5] = [15, 30, 60, 120, 300];

pub const CHANGED_EVENT: &str = "settings://changed";

/// Bumped when a settings default changes in a way existing files should adopt.
const SETTINGS_VERSION: u32 = 2;

/// Someone whose posted clips show up in your Feed, streamed straight from their PC.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Friend {
    /// Their GetRekt install id, so re-adding the same person replaces rather than duplicates.
    pub id: String,
    pub name: String,
    /// e.g. `http://203.0.113.7:47800`
    pub base_url: String,
    pub key: String,
}

/// What the plain screenshot key takes a picture of.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ShotTarget {
    /// The window being used right now: the game you're playing, or whatever is in front.
    Window,
    /// Whatever GetRekt is set to record, which may be a screen.
    Source,
    /// The whole screen, the way Windows' own Print Screen works.
    Screen,
}

fn default_shot_target() -> ShotTarget {
    ShotTarget::Window
}

/// What "Teach GetRekt your voice" learned: how loud this person actually speaks into their mic,
/// and what the speech model writes down when they say "clip that".
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceProfile {
    /// The quietest level that still counts as speech, in dB. Replaces the one-size default.
    pub speech_min_db: f32,
    /// How far above the room's noise speech has to be, in dB. Lower for someone who talks from
    /// across the room. Profiles from before this existed keep the default.
    #[serde(default = "default_over_floor")]
    pub speech_over_floor_db: f32,
    /// Extra phrases that mean "clip that" for this voice, e.g. "click that". Lowercase words.
    pub phrases: Vec<String>,
    /// Unix milliseconds, shown as "set up on …".
    pub trained_at: u64,
}

fn default_over_floor() -> f32 {
    12.0
}

/// serde default for flags that are on unless a settings file from before them says otherwise.
fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    // Capture
    pub target: CaptureTarget,
    pub system_audio: SystemAudio,
    /// Set once existing settings have been moved to the app-only audio default. `#[serde(default)]`
    /// on the field (false) rather than the struct (true) is what makes old files migrate.
    #[serde(default)]
    pub app_audio_migrated: bool,
    /// Set once the thumbnails written with the old row length have been redrawn (see library::repair_thumbnails).
    #[serde(default)]
    pub thumbs_repaired: bool,
    /// Output device to loop back for "everything". `None` picks automatically (see audio::resolve_outputs).
    pub audio_output: Option<String>,
    pub microphone: bool,
    // Recording
    pub fps: u32,
    pub quality: Quality,
    pub show_cursor: bool,
    /// Where clips are saved. `None` means `Videos\GetRekt`.
    pub output_dir: Option<String>,
    // Behaviour
    pub hotkeys: Hotkeys,
    /// Whether GetRekt may record at all. Off stops both recording and the Reclip buffer, so
    /// nothing is being captured in the background either — a switch that left the buffer running
    /// would not be off in any sense that matters.
    #[serde(default = "yes")]
    pub recording_enabled: bool,
    pub minimize_on_record: bool,
    pub show_island: bool,
    /// Scrolling in the viewer goes the other way: down for the one before rather than the next.
    #[serde(default)]
    pub invert_scroll: bool,
    pub sound_effects: bool,
    /// Chime when a friend's PC comes up or goes away. Follows Sound effects, and can be turned
    /// off on its own: it's the only chime that happens while you're not doing anything.
    #[serde(default = "yes")]
    pub friend_sounds: bool,
    /// Show what you're clipping on your Discord profile (Rich Presence).
    pub discord_presence: bool,
    /// Let friends see the game you're playing in their friends list. Games only, the same rule
    /// the Discord status follows: other windows are never named.
    #[serde(default = "yes")]
    pub share_activity: bool,
    /// Launch with Windows, straight to the tray, so Reclip is ready without opening anything.
    pub start_with_windows: bool,
    // Instant replay
    /// Keep the last `replay_seconds` recording in the background so a hotkey can save it.
    pub replay_enabled: bool,
    pub replay_seconds: u32,
    /// See SETTINGS_VERSION. Field-level default (0) so files written before it existed migrate.
    #[serde(default)]
    pub version: u32,
    // P2P sharing
    /// Serve posted clips to other people. Off: the server only listens on 127.0.0.1 for this app.
    pub sharing_enabled: bool,
    pub share_port: u16,
    /// Fall back to a Cloudflare quick tunnel when the router won't open a port, so an invite link
    /// works for everyone without anyone touching router settings. Nothing runs with sharing off.
    #[serde(default = "yes")]
    pub tunnel_enabled: bool,
    /// Secret carried in every invite link. Resetting it revokes all existing links.
    pub share_key: String,
    /// Stable id for this install; how replies know which are yours.
    pub client_id: String,
    /// Proves to the phonebook that this PC owns its entry. Never shown, never shared.
    #[serde(default)]
    pub phonebook_secret: String,
    /// This PC's own key for sealed mail. The public half goes in the directory; this half never
    /// leaves the machine, and without it nothing left in our mailbox can be read.
    #[serde(default)]
    pub mail_key: String,
    /// What this PC goes by to friends, like "jeay#01". Claimed once, then kept.
    #[serde(default)]
    pub handle: String,
    /// The code that moves that name to another PC. Kept so it can be read off the screen at any
    /// time; the directory only ever holds a hash of it.
    #[serde(default)]
    pub handle_recovery: String,
    pub display_name: String,
    pub friends: Vec<Friend>,
    /// Discord channels clips can be posted to.
    pub discord_webhooks: Vec<DiscordWebhook>,
    /// Where screenshots are saved. `None` means `Pictures\GetRekt`.
    #[serde(default)]
    pub screenshot_dir: Option<String>,
    /// Put every screenshot on the clipboard too, ready to paste into Discord.
    #[serde(default = "yes")]
    pub screenshot_copy: bool,
    /// Record over the whole 0-255 range instead of the 16-235 every player expects. Only useful
    /// for taking clips into an editor that handles the range itself.
    #[serde(default)]
    pub clip_full_range: bool,
    /// Keep each game's clips in its own folder, the same as screenshots.
    #[serde(default = "yes")]
    pub clip_app_folders: bool,
    /// Handle HDR screens properly when taking a screenshot. Off takes the plain 8-bit picture
    /// Windows offers, which on an HDR screen comes out oversaturated.
    #[serde(default = "yes")]
    pub screenshot_hdr: bool,
    /// Keep each app's screenshots in its own folder, e.g. Pictures\GetRekt\TheFinals.
    #[serde(default = "yes")]
    pub screenshot_app_folders: bool,
    /// What the plain screenshot key captures.
    #[serde(default = "default_shot_target")]
    pub screenshot_target: ShotTarget,
    /// Take the Print Screen key from Windows' Snipping Tool, so it reaches GetRekt. Off leaves the
    /// key to Windows, and a Print Screen hotkey then never fires.
    #[serde(default = "yes")]
    pub take_print_screen: bool,
    /// Set once the welcome tour has been shown, so it only appears for new installs.
    pub onboarding_seen: bool,
    /// Listen for "clip that" on the microphone.
    pub voice_clip: bool,
    /// Which microphone the voice command listens to, by device id. None: whatever Windows says is
    /// the default (and it follows the default when that changes).
    pub voice_mic: Option<String>,
    /// Set by the voice setup; None listens with the defaults.
    #[serde(default)]
    pub voice_profile: Option<VoiceProfile>,
    /// Discord channels auto-post sends to, by webhook link. (Named from when only "clip that" posted.)
    pub voice_destinations: Vec<String>,
    /// Post every Reclip (the Reclip key or "clip that") after a 5-second countdown. Off by default.
    pub auto_post: bool,
    /// Auto-post to the connected YouTube channel, as a Short.
    pub auto_post_youtube: bool,
    /// Auto-post to the connected TikTok account's drafts.
    pub auto_post_tiktok: bool,
}

/// A Discord channel to post clips to, by webhook link.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscordWebhook {
    /// What the user calls it, e.g. "#clips on Kudos".
    pub name: String,
    pub url: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            target: CaptureTarget::Auto,
            system_audio: SystemAudio::App,
            app_audio_migrated: true,
            thumbs_repaired: true,
            audio_output: None,
            microphone: false,
            fps: 60,
            quality: Quality::Medium,
            show_cursor: true,
            output_dir: None,
            hotkeys: Hotkeys::default(),
            recording_enabled: true,
            minimize_on_record: true,
            show_island: true,
            invert_scroll: false,
            sound_effects: true,
            friend_sounds: true,
            discord_presence: true,
            share_activity: true,
            start_with_windows: true,
            replay_enabled: true,
            replay_seconds: 30,
            version: SETTINGS_VERSION,
            sharing_enabled: false,
            share_port: 47800,
            tunnel_enabled: true,
            share_key: String::new(),
            client_id: String::new(),
            phonebook_secret: String::new(),
            mail_key: String::new(),
            handle: String::new(),
            handle_recovery: String::new(),
            display_name: String::new(),
            friends: Vec::new(),
            discord_webhooks: Vec::new(),
            screenshot_dir: None,
            screenshot_copy: true,
            clip_full_range: false,
            clip_app_folders: true,
            screenshot_hdr: true,
            screenshot_app_folders: true,
            screenshot_target: ShotTarget::Window,
            take_print_screen: true,
            onboarding_seen: false,
            voice_clip: false,
            voice_mic: None,
            voice_profile: None,
            voice_destinations: Vec::new(),
            auto_post: false,
            auto_post_youtube: false,
            auto_post_tiktok: false,
        }
    }
}

impl AppSettings {
    /// Clamp anything a hand-edited file or a buggy client could get wrong.
    fn sanitized(mut self) -> Self {
        if self.version < 2 {
            // v2: F4 saves the replay and recording moves to F5. Only move keys still on the old
            // defaults; anything the user rebound stays theirs.
            if self.hotkeys.record == "F4" && self.hotkeys.pause == "Shift+F4" {
                self.hotkeys = Hotkeys::default();
            } else if [&self.hotkeys.record, &self.hotkeys.pause].contains(&&self.hotkeys.replay) {
                self.hotkeys.replay = "F6".into();
            }
        }
        self.version = SETTINGS_VERSION;
        if !REPLAY_LENGTHS.contains(&self.replay_seconds) {
            self.replay_seconds = 30;
        }
        // "Everything" used to be the default, so almost nobody chose it: move them to app-only once.
        if !self.app_audio_migrated {
            if self.system_audio == SystemAudio::All {
                self.system_audio = SystemAudio::App;
            }
            self.app_audio_migrated = true;
        }
        self.fps = if self.fps <= 30 { 30 } else { 60 };
        if self.output_dir.as_deref().is_some_and(|d| d.trim().is_empty()) {
            self.output_dir = None;
        }
        if self.share_port < 1024 {
            self.share_port = 47800;
        }
        if self.share_key.len() < 24 {
            self.share_key = new_key();
        }
        if self.client_id.is_empty() {
            self.client_id = uuid::Uuid::new_v4().to_string();
        }
        if self.mail_key.len() != 64 {
            self.mail_key = crate::share::mail::new_secret().unwrap_or_default();
        }
        if self.phonebook_secret.len() < 24 {
            self.phonebook_secret = new_key();
        }
        self.display_name = self.display_name.trim().chars().take(40).collect();
        if self.display_name.is_empty() {
            self.display_name = std::env::var("USERNAME").unwrap_or_else(|_| "GetRekt user".into());
        }
        self.friends.retain(|f| !f.base_url.is_empty() && !f.key.is_empty());
        self.friends.dedup_by(|a, b| a.id == b.id);
        self
    }
}

/// 32 hex chars from two v4 UUIDs' randomness: unguessable, and safe to paste in a URL.
pub fn new_key() -> String {
    let a = uuid::Uuid::new_v4().simple().to_string();
    let b = uuid::Uuid::new_v4().simple().to_string();
    format!("{}{}", &a[..16], &b[..16])
}

impl AppSettings {
    fn needs_first_save(&self, loaded: &Option<AppSettings>) -> bool {
        loaded.as_ref().is_none_or(|l| {
            l.share_key != self.share_key
                || l.client_id != self.client_id
                || l.phonebook_secret != self.phonebook_secret
                || l.mail_key != self.mail_key
                || l.app_audio_migrated != self.app_audio_migrated
                || l.thumbs_repaired != self.thumbs_repaired
                || l.version != self.version
        })
    }
}

#[derive(Default)]
pub struct SettingsStore {
    current: Mutex<Option<AppSettings>>,
}

fn path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("settings.json"))
}

impl SettingsStore {
    pub fn get(&self, app: &AppHandle) -> AppSettings {
        let mut guard = self.current.lock().unwrap();
        if let Some(settings) = guard.as_ref() {
            return settings.clone();
        }
        let raw: Option<AppSettings> = path(app)
            .ok()
            .and_then(|p| fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let loaded = raw.clone().unwrap_or_default().sanitized();
        // Generated ids and keys must be written once, or every launch would mint new ones.
        if loaded.needs_first_save(&raw) {
            if let (Ok(p), Ok(json)) = (path(app), serde_json::to_vec_pretty(&loaded)) {
                let _ = fs::write(p, json);
            }
        }
        *guard = Some(loaded.clone());
        loaded
    }

    pub fn set(&self, app: &AppHandle, settings: AppSettings) -> Result<AppSettings, String> {
        let settings = settings.sanitized();
        let json = serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?;
        fs::write(path(app)?, json).map_err(|e| e.to_string())?;
        debug_log!("settings saved: {settings:?}");
        *self.current.lock().unwrap() = Some(settings.clone());
        // Windows hold a copy and save by sending it all back. Without this, a change made here
        // (turning sharing on, a voice setup) is undone by the next unrelated setting they save.
        let _ = app.emit(CHANGED_EVENT, &settings);
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_is_allowed_until_somebody_turns_it_off() {
        // A recorder that arrives switched off is a bug report, and a settings file written
        // before the switch existed has to read as on rather than as missing.
        assert!(AppSettings::default().recording_enabled, "the default has to be on");

        let old: AppSettings = serde_json::from_str("{}").expect("an empty file is still settings");
        assert!(old.recording_enabled, "a file from before the switch should read as on");

        let off: AppSettings = serde_json::from_str(r#"{"recordingEnabled":false}"#).expect("should read");
        assert!(!off.recording_enabled, "and an explicit off has to stick");
    }

    #[test]
    fn the_switch_has_a_key_by_default() {
        assert_eq!(Hotkeys::default().recording_switch, "F10");
    }
}

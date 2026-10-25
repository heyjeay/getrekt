pub mod audio;
mod captions;
mod config;
mod discord;
mod editor;
mod elevation;
mod foreground;
mod highlights;
mod hotkeys;
mod island;
mod friends;
mod library;
mod lock;
mod overlay;
mod pacing;
mod recorder;
mod rendering;
mod replay;

/// Internals exposed only for the diagnostic examples in `examples/`.
#[doc(hidden)]
pub mod diagnostics {
    pub use crate::replay::remux::{join as join_segments, thumbnail};
    pub use crate::captions::{decode_audio, transcribe_file, Transcript};
    pub use crate::highlights::analyse as find_highlights;
    pub use crate::voice::{is_command, load_model as voice_model, pieces as voice_pieces, transcribe as voice_transcribe};
    pub use crate::editor::{render_file as render_edit, Crop, Segment};
    pub use crate::stats::{analyze as clip_stats, smoothness as clip_smoothness};
    pub use crate::screenshot::{display_both_ways, screen_png, screen_png_8bit, region_report, white_levels, window_png, window_samples, window_white};
}
pub mod settings;
pub mod share;
mod social;
mod sounds;
pub mod sources;
mod stats;
mod storage;
mod updates;
mod keyhook;
mod screenshot;
mod voice;
mod autopost;
mod logs;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_global_shortcut::ShortcutState;

use library::{RecordingMeta, RecordingPatch};
use recorder::{Recorder, Status};
use settings::{AppSettings, SettingsStore};
use replay::{ReplayService, ReplayStatus};
use share::{ShareService, ShareStatus};
use sources::Source;
use stats::{ClipStats, LiveCapture, Smoothness, SmoothnessCache, StatsCache};

/// Passed by the Windows startup entry: begin in the tray instead of opening the window.
const AUTOSTART_ARG: &str = "--autostart";

const MAIN: &str = "main";
const SPLASH: &str = "splash";

/// Long enough for one bounce of the splash icon. Ready in well under a second, a splash that
/// appears and vanishes reads as a glitch rather than a loading screen.
const SPLASH_MIN: std::time::Duration = std::time::Duration::from_millis(1100);
/// Never let a splash that fails to load hold the app hostage.
const SPLASH_LOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);
/// When the splash page finished loading. The window exists well before its webview has painted
/// anything, so the minimum is counted from here rather than from launch.
static SPLASH_PAINTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
const NAVIGATE_EVENT: &str = "app://open-recording";

// ---------------------------------------------------------------------------
// Commands. Recorder ones are async so encoder flushes never block the UI thread.
// ---------------------------------------------------------------------------

#[tauri::command]
async fn recorder_start(
    app: AppHandle,
    recorder: State<'_, Recorder>,
    settings: State<'_, SettingsStore>,
) -> Result<Status, String> {
    recorder.start(&app, &settings.get(&app))
}

#[tauri::command]
async fn recorder_stop(app: AppHandle, recorder: State<'_, Recorder>) -> Result<Status, String> {
    recorder.stop(&app)
}

#[tauri::command]
async fn recorder_toggle_pause(app: AppHandle, recorder: State<'_, Recorder>) -> Result<Status, String> {
    recorder.toggle_pause(&app)
}

#[tauri::command]
fn recorder_status(recorder: State<'_, Recorder>) -> Status {
    recorder.status()
}

#[tauri::command]
async fn list_recordings(app: AppHandle) -> Result<Vec<RecordingMeta>, String> {
    library::list(&app)
}

#[tauri::command]
async fn get_recording(app: AppHandle, id: String) -> Result<RecordingMeta, String> {
    library::get(&app, &id)
}

#[tauri::command]
async fn update_recording(app: AppHandle, id: String, patch: RecordingPatch) -> Result<RecordingMeta, String> {
    library::update(&app, &id, patch)
}

#[tauri::command]
async fn delete_recording(app: AppHandle, id: String) -> Result<(), String> {
    library::delete(&app, &id)
}

/// The clip's file on the clipboard, ready to paste into Discord.
#[tauri::command]
async fn copy_recording(app: AppHandle, id: String) -> Result<(), String> {
    library::copy(&app, &id)
}

/// Puts a screenshot in your feed, where friends can see it, or takes it back out.
#[tauri::command]
async fn post_screenshot(app: AppHandle, path: String, on: bool) -> Result<(), String> {
    screenshot::set_posted(&app, &path, on)
}

/// A friend's PC came up, or went away. The front end is what asks their PCs, so it's what says
/// when to chime; the sound itself is played back here so it works with the window out of the way.
#[tauri::command]
async fn friend_chime(app: AppHandle, online: bool) {
    let sound = if online { sounds::Sound::FriendOn } else { sounds::Sound::FriendOff };
    crate::logs::info(format!("friend went {}{}", if online { "online" } else { "offline" }, if sounds::enabled(&app, sound) { "" } else { " (chime off)" }));
    sounds::play(&app, sound);
}

/// Names a screenshot and writes the line under it, for the feed.
#[tauri::command]
async fn describe_screenshot(app: AppHandle, path: String, title: String, caption: String) -> Result<(), String> {
    screenshot::set_words(&app, &path, &title, &caption)
}

/// The master switch, from the window. `on` of nothing flips it.
#[tauri::command]
async fn set_recording_allowed_command(app: AppHandle, on: Option<bool>) {
    set_recording_allowed(&app, on);
}

/// Stars a screenshot, or takes the star off.
#[tauri::command]
async fn star_screenshot(app: AppHandle, path: String, on: bool) -> Result<(), String> {
    screenshot::star(&app, &path, on)
}

/// The name this PC goes by, claiming one the first time it's asked for.
#[tauri::command]
async fn my_handle(app: AppHandle) -> Result<String, String> {
    let have = app.state::<settings::SettingsStore>().get(&app).handle;
    match have.is_empty() {
        false => Ok(have),
        true => friends::claim_name(&app, None).await,
    }
}

/// The name and the code that moves it to another PC, for showing in Settings.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct NameAndCode {
    handle: String,
    recovery: String,
}

#[tauri::command]
async fn my_name(app: AppHandle) -> NameAndCode {
    let settings = app.state::<settings::SettingsStore>().get(&app);
    NameAndCode { handle: settings.handle, recovery: settings.handle_recovery }
}

/// Moves a name from another PC onto this one, given its code.
#[tauri::command]
async fn recover_name(app: AppHandle, name: String, code: String) -> Result<String, String> {
    friends::recover_name(&app, &name, &code).await
}

/// Takes a different name, if the one picked for you isn't to your taste.
#[tauri::command]
async fn change_handle(app: AppHandle, wanted: String) -> Result<String, String> {
    friends::claim_name(&app, Some(wanted)).await
}

/// Knocks on the PC that goes by this name.
#[tauri::command]
async fn ask_to_be_friends(app: AppHandle, name: String) -> Result<friends::Asked, String> {
    friends::ask(&app, &name).await
}

/// The knocks waiting on us, and the ones we're waiting on.
#[tauri::command]
async fn friend_requests(app: AppHandle) -> friends::Book {
    friends::load(&app)
}

#[tauri::command]
async fn accept_friend(app: AppHandle, id: String) -> Result<(), String> {
    friends::accept(&app, &id).await
}

#[tauri::command]
async fn decline_friend(app: AppHandle, id: String) -> Result<(), String> {
    friends::decline(&app, &id)
}

/// Asks everyone we've knocked on how it went; returns how many said yes.
#[tauri::command]
async fn collect_friend_answers(app: AppHandle) -> Result<usize, String> {
    friends::collect(&app).await
}

/// What's locked, and whether it's open at the moment.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LockState {
    /// A code has been set, so locking is available.
    has_code: bool,
    /// The code has been entered this time round.
    unlocked: bool,
    folders: Vec<String>,
    hide_in_explorer: bool,
}

#[tauri::command]
async fn lock_state(app: AppHandle) -> LockState {
    LockState {
        has_code: lock::has_code(&app),
        unlocked: lock::is_open(),
        folders: lock::folders(&app),
        hide_in_explorer: lock::hides_in_explorer(&app),
    }
}

/// Sets the code, changes it, or clears it with an empty one.
#[tauri::command]
async fn lock_set_code(app: AppHandle, current: String, next: String) -> Result<(), String> {
    lock::set_code(&app, &current, &next)
}

/// Opens the locked folders for as long as GetRekt is running.
#[tauri::command]
async fn lock_unlock(app: AppHandle, code: String) -> bool {
    lock::unlock(&app, &code)
}

/// Puts them away again now rather than at the next restart.
#[tauri::command]
async fn lock_relock() {
    lock::relock()
}

#[tauri::command]
async fn lock_folder(app: AppHandle, folder: String, locked: bool) -> Result<(), String> {
    lock::set_locked(&app, &folder, locked)
}

#[tauri::command]
async fn lock_hide_in_explorer(app: AppHandle, on: bool) -> Result<(), String> {
    lock::set_hide_in_explorer(&app, on)
}

/// Where GetRekt stands against the games that are running, for the notice in Settings.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ElevationState {
    /// GetRekt itself is running as administrator.
    elevated: bool,
    /// Something is open that GetRekt's keys can't reach, named for the notice.
    blocked_by: Option<String>,
    /// Start with Windows is set up as an administrator task rather than an ordinary entry.
    startup_task: bool,
}

#[tauri::command]
async fn elevation_state() -> ElevationState {
    let elevated = elevation::as_admin();
    ElevationState {
        elevated,
        blocked_by: (!elevated).then(sources::elevated_app).flatten(),
        startup_task: elevation::task::exists(),
    }
}

/// Starts GetRekt again as administrator. This one closes as the new one opens.
#[tauri::command]
async fn restart_as_admin(app: AppHandle) -> Result<(), String> {
    elevation::restart_as_admin(&app)
}

#[tauri::command]
async fn reveal_recording(app: AppHandle, id: String) -> Result<(), String> {
    library::reveal(&app, &id)
}

#[tauri::command]
async fn list_sources() -> Vec<Source> {
    sources::list()
}

/// What Auto mode would record right now, if anything.
#[tauri::command]
async fn detect_source() -> Option<Source> {
    sources::detect()
}

#[tauri::command]
async fn list_audio_inputs() -> Result<Vec<audio::OutputDevice>, String> {
    tauri::async_runtime::spawn_blocking(audio::input_devices).await.map_err(|e| e.to_string())?
}

/// Speakers GetRekt can capture "everything you hear" from.
#[tauri::command]
async fn list_audio_outputs() -> Result<Vec<audio::OutputDevice>, String> {
    audio::output_devices()
}

#[tauri::command]
fn get_settings(app: AppHandle, settings: State<'_, SettingsStore>) -> AppSettings {
    settings.get(&app)
}

/// Validates and applies side effects (hotkeys, folder access) before persisting.
#[tauri::command]
fn set_settings(app: AppHandle, settings: State<'_, SettingsStore>, value: AppSettings) -> Result<AppSettings, String> {
    let previous = settings.get(&app);

    if value.hotkeys != previous.hotkeys || value.take_print_screen != previous.take_print_screen {
        // Saved first: claiming the key reads the new settings.
        settings.set(&app, value.clone())?;
        screenshot::claim_print_screen(&app);
        keyhook::apply(&app, &value.hotkeys);
    }
    if value.hotkeys != previous.hotkeys {
        if let Err(e) = hotkeys::apply(&app, &value.hotkeys) {
            let _ = hotkeys::apply(&app, &previous.hotkeys);
            return Err(e);
        }
    }
    if value.output_dir != previous.output_dir {
        if let Some(dir) = &value.output_dir {
            std::fs::create_dir_all(dir).map_err(|e| format!("Can't use that folder: {e}"))?;
            allow_media_dir(&app, std::path::Path::new(dir));
        }
    }
    // Name changes go through the share service too, so replies you send pick up the new name.
    let sharing_changed = value.sharing_enabled != previous.sharing_enabled
        || value.share_port != previous.share_port
        || value.share_key != previous.share_key
        || value.display_name != previous.display_name;
    if value.start_with_windows != previous.start_with_windows {
        apply_autostart(&app, value.start_with_windows);
    }
    let voice_changed = value.voice_clip != previous.voice_clip;
    // A different microphone means reopening it, so the listener is stopped and started again.
    let mic_changed = value.voice_mic != previous.voice_mic;
    let saved = settings.set(&app, value)?;
    app.state::<ReplayService>().poke();
    if mic_changed {
        app.state::<voice::VoiceService>().shutdown();
    }
    if voice_changed || mic_changed {
        app.state::<voice::VoiceService>().apply(&app);
    }
    if sharing_changed {
        let app = app.clone();
        tauri::async_runtime::spawn(async move { app.state::<ShareService>().apply(&app).await });
    }
    Ok(saved)
}

#[tauri::command]
fn replay_status(replay: State<'_, ReplayService>) -> ReplayStatus {
    replay.status()
}

#[tauri::command]
async fn replay_save(app: AppHandle) -> Result<replay::Saved, String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<ReplayService>().save(&app))
        .await
        .map_err(|e| e.to_string())?
}

/// What's inside a saved clip: resolution, frame rate, bitrate, codecs, keyframes.
#[tauri::command]
async fn clip_stats(app: AppHandle, id: String) -> Result<ClipStats, String> {
    if let Some(stats) = app.state::<StatsCache>().get(&id) {
        return Ok(stats);
    }
    let meta = library::get(&app, &id)?;
    let stats = tauri::async_runtime::spawn_blocking(move || stats::analyze(meta.video_path.into()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    app.state::<StatsCache>().put(&id, stats.clone());
    Ok(stats)
}

/// How smooth a clip really plays: decodes the start and counts frames that changed. Takes a few seconds.
#[tauri::command]
async fn clip_smoothness(app: AppHandle, id: String) -> Result<Smoothness, String> {
    if let Some(result) = app.state::<SmoothnessCache>().get(&id) {
        return Ok(result);
    }
    let meta = library::get(&app, &id)?;
    let result = tauri::async_runtime::spawn_blocking(move || stats::smoothness(meta.video_path.into()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    app.state::<SmoothnessCache>().put(&id, result.clone());
    Ok(result)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct CaptureStats {
    recording: Option<LiveCapture>,
    replay: Option<LiveCapture>,
}

/// Live frame rates of the recording and the replay buffer. Rates cover the time since the last call.
#[tauri::command]
fn capture_stats(recorder: State<'_, Recorder>, replay: State<'_, ReplayService>) -> CaptureStats {
    CaptureStats { recording: recorder.live_stats(), replay: replay.live_stats() }
}

/// Whether a newer tester build is published. `None` when up to date.
#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Option<updates::UpdateInfo>, String> {
    updates::check(&app).await
}

/// Saves an edited copy of a clip (kept sections, filter, crop, volume) as a new clip.
#[tauri::command]
async fn render_edit(app: AppHandle, id: String, spec: editor::EditSpec) -> Result<RecordingMeta, String> {
    tauri::async_runtime::spawn_blocking(move || editor::render(&app, &id, spec)).await.map_err(|e| e.to_string())?
}

/// Caption models and whether each is downloaded.
#[tauri::command]
fn caption_models(app: AppHandle) -> Result<Vec<captions::ModelStatus>, String> {
    captions::models(&app)
}

/// Downloads a caption model; progress arrives as `captions://download` events.
#[tauri::command]
async fn download_caption_model(app: AppHandle, model: String) -> Result<(), String> {
    captions::download(&app, &model).await
}

/// Transcribes a clip on this PC with Whisper; progress arrives as `captions://progress` (0-100).
#[tauri::command]
async fn transcribe_clip(app: AppHandle, id: String, model: String, language: String) -> Result<captions::Transcript, String> {
    tauri::async_runtime::spawn_blocking(move || captions::transcribe(&app, &id, &model, &language)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_captions(app: AppHandle, id: String) -> Result<Option<captions::Transcript>, String> {
    captions::load(&app, &id)
}

#[tauri::command]
fn save_captions(app: AppHandle, id: String, transcript: captions::Transcript) -> Result<(), String> {
    captions::save(&app, &id, &transcript)
}

/// Best moments in a clip from its sound (and captions, if it has them). Stored with the clip.
#[tauri::command]
async fn find_highlights(app: AppHandle, id: String) -> Result<highlights::Highlights, String> {
    tauri::async_runtime::spawn_blocking(move || highlights::find(&app, &id)).await.map_err(|e| e.to_string())?
}

/// Highlights found earlier, e.g. automatically after a long recording.
#[tauri::command]
fn get_highlights(app: AppHandle, id: String) -> Result<Option<highlights::Highlights>, String> {
    highlights::load(&app, &id)
}

/// Renders an edit to the Exports folder for sharing (not added to the library).
#[tauri::command]
async fn export_edit(app: AppHandle, id: String, spec: editor::EditSpec, label: String) -> Result<editor::Exported, String> {
    tauri::async_runtime::spawn_blocking(move || editor::export(&app, &id, spec, &label)).await.map_err(|e| e.to_string())?
}

/// Checks a Discord webhook link and returns the channel it posts to.
#[tauri::command]
async fn inspect_discord_webhook(url: String) -> Result<social::discord::WebhookInfo, String> {
    social::discord::inspect(url.trim()).await
}

/// Posts an exported clip to a saved Discord channel.
#[tauri::command]
async fn post_to_discord(app: AppHandle, webhook: usize, path: String, message: String) -> Result<(), String> {
    let url = app.state::<SettingsStore>().get(&app).discord_webhooks.get(webhook).map(|w| w.url.clone()).ok_or("That Discord channel isn't set up anymore")?;
    let file = std::path::PathBuf::from(&path);
    // Only files GetRekt exported can be posted.
    let exports = editor::exports_dir(&app)?;
    if !file.starts_with(&exports) {
        return Err("Only clips exported by GetRekt can be posted".into());
    }
    social::discord::post(&url, &file, &message).await
}

/// Writes a line from the interface (errors shown to the user, crashes) into the app log.
#[tauri::command]
fn log_frontend(level: String, message: String) {
    let message = format!("ui: {}", message.chars().take(2000).collect::<String>());
    match level.as_str() {
        "error" => logs::error(message),
        "warn" => logs::warn(message),
        _ => logs::info(message),
    }
}

/// What a support log should say about this setup. Nothing private: no webhook links, keys,
/// share key, names or window titles.
fn support_details(app: &AppHandle) -> String {
    let settings = serde_json::to_value(app.state::<SettingsStore>().get(app)).unwrap_or_default();
    let pick = |key: &str| settings.get(key).map(|v| v.to_string()).unwrap_or_else(|| "?".into());
    let replay = app.state::<ReplayService>().status();
    // Only the format: reading the live rates here would reset the Advanced panel's counters.
    let capture = app.state::<ReplayService>().capture_format().unwrap_or_else(|| "none".into());
    let mut lines = vec![
        "Setup".to_string(),
        format!("  capture target: {}", pick("target")),
        format!("  fps {} · quality {} · system audio {} · microphone {}", pick("fps"), pick("quality"), pick("systemAudio"), pick("microphone")),
        format!("  reclip: enabled {} · {}s · hotkeys {}", pick("replayEnabled"), pick("replaySeconds"), pick("hotkeys")),
        format!("  voice command {} · island {} · sounds {} · start with Windows {}", pick("voiceClip"), pick("showIsland"), pick("soundEffects"), pick("startWithWindows")),
        format!("  discord channels: {}", settings.get("discordWebhooks").and_then(|w| w.as_array()).map_or(0, |w| w.len())),
        format!("  youtube connected: {} · tiktok connected: {}", app.state::<social::youtube::YouTubeService>().status(app).connected, app.state::<social::tiktok::TikTokService>().status(app).connected),
        "Right now".to_string(),
        format!("  reclip buffer: {}", serde_json::to_string(&replay).unwrap_or_default()),
        format!("  capture: {capture}"),
    ];
    lines.push(String::new());
    lines.join("
")
}

/// Saves a support log (setup details plus the recent app log) to the Desktop and shows it.
#[tauri::command]
fn export_logs(app: AppHandle) -> Result<String, String> {
    let path = logs::export(&app, &support_details(&app))?;
    let _ = library::show_in_explorer(&path);
    Ok(path.display().to_string())
}

/// Where the app log lives, to show in Settings → Support.
#[tauri::command]
fn logs_dir() -> Option<String> {
    logs::dir().map(|d| d.display().to_string())
}

/// Shows a support log that was exported earlier.
#[tauri::command]
fn reveal_log(path: String) -> Result<(), String> {
    let file = std::path::PathBuf::from(&path);
    let name_ok = file.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("GetRekt log ") && n.ends_with(".txt"));
    if !name_ok || !file.exists() {
        return Err("That log isn't there anymore".into());
    }
    library::show_in_explorer(&file)
}

#[tauri::command]
fn open_logs_folder() -> Result<(), String> {
    let dir = logs::dir().ok_or("Logging isn't running")?;
    std::process::Command::new("explorer").arg(dir).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Whether YouTube posting is available in this build and which channel is connected.
#[tauri::command]
fn youtube_status(app: AppHandle) -> social::youtube::Status {
    app.state::<social::youtube::YouTubeService>().status(&app)
}

/// Signs in to YouTube in the browser (Google's own page) and remembers the channel.
#[tauri::command]
async fn youtube_connect(app: AppHandle) -> Result<social::youtube::Status, String> {
    app.state::<social::youtube::YouTubeService>().connect(&app).await
}

/// Gives up on a sign-in that's waiting for the browser.
#[tauri::command]
fn youtube_cancel_connect(app: AppHandle) {
    app.state::<social::youtube::YouTubeService>().cancel_connect();
}

#[tauri::command]
async fn youtube_disconnect(app: AppHandle) -> Result<social::youtube::Status, String> {
    app.state::<social::youtube::YouTubeService>().disconnect(&app).await
}

/// Uploads an exported clip to the connected channel. Progress: `youtube://upload` events.
#[tauri::command]
async fn post_to_youtube(app: AppHandle, upload: social::youtube::Upload) -> Result<social::youtube::Posted, String> {
    let file = std::path::PathBuf::from(&upload.path);
    // Only files GetRekt exported can be posted.
    if !file.starts_with(editor::exports_dir(&app)?) {
        return Err("Only clips exported by GetRekt can be posted".into());
    }
    app.state::<social::youtube::YouTubeService>().upload(&app, &file, &upload).await
}

#[tauri::command]
fn tiktok_status(app: AppHandle) -> social::tiktok::Status {
    app.state::<social::tiktok::TikTokService>().status(&app)
}

/// Signs in to TikTok in the browser (TikTok's own page).
#[tauri::command]
async fn tiktok_connect(app: AppHandle) -> Result<social::tiktok::Status, String> {
    app.state::<social::tiktok::TikTokService>().connect(&app).await
}

#[tauri::command]
fn tiktok_cancel_connect(app: AppHandle) {
    app.state::<social::tiktok::TikTokService>().cancel_connect();
}

#[tauri::command]
async fn tiktok_disconnect(app: AppHandle) -> Result<social::tiktok::Status, String> {
    app.state::<social::tiktok::TikTokService>().disconnect(&app).await
}

/// The connected creator's name and allowed post settings, for the Direct Post screen.
#[tauri::command]
async fn tiktok_creator_info(app: AppHandle) -> Result<social::tiktok::CreatorInfo, String> {
    app.state::<social::tiktok::TikTokService>().creator_info(&app).await
}

/// Sends an exported clip to TikTok as a draft or a direct post. Progress: `tiktok://upload`.
#[tauri::command]
async fn post_to_tiktok(app: AppHandle, upload: social::tiktok::Upload) -> Result<social::tiktok::Posted, String> {
    let file = std::path::PathBuf::from(&upload.path);
    if !file.starts_with(editor::exports_dir(&app)?) {
        return Err("Only clips exported by GetRekt can be posted".into());
    }
    app.state::<social::tiktok::TikTokService>().upload(&app, &file, &upload).await
}

/// Opens a link to something GetRekt just posted. Only those sites.
#[tauri::command]
fn open_posted(url: String) -> Result<(), String> {
    const ALLOWED: &[&str] = &[
        "https://www.youtube.com/shorts/",
        "https://youtu.be/",
        "https://studio.youtube.com/",
        // TikTok's policies the Direct Post screen links to.
        "https://www.tiktok.com/legal/",
        // GetRekt's Discord, from Settings → Support.
        "https://discord.gg/ctRBtskn6T",
    ];
    let safe = ALLOWED.iter().any(|prefix| url.starts_with(prefix)) && !url.contains(char::is_whitespace);
    if !safe {
        return Err("Not a link GetRekt posted".into());
    }
    std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", &url]).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Opens a social network's upload page in the default browser. Only the known upload pages.
#[tauri::command]
fn open_upload_page(url: String) -> Result<(), String> {
    const ALLOWED: &[&str] = &[
        "https://www.tiktok.com/upload",
        "https://www.tiktok.com/tiktokstudio/upload",
        "https://studio.youtube.com/",
        "https://www.youtube.com/upload",
        "https://www.instagram.com/",
        "https://x.com/compose/post",
    ];
    if !ALLOWED.contains(&url.as_str()) {
        return Err("Not an upload page GetRekt knows".into());
    }
    std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", &url]).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Shows an exported file in Explorer.
#[tauri::command]
fn reveal_export(app: AppHandle, path: String) -> Result<(), String> {
    let file = std::path::PathBuf::from(&path);
    if !file.starts_with(editor::exports_dir(&app)?) || !file.exists() {
        return Err("That export isn't there anymore".into());
    }
    library::show_in_explorer(&file)
}

/// Takes a screenshot now: "source", "screen", or "region" (which opens the area picker).
#[tauri::command]
async fn take_screenshot(app: AppHandle, kind: screenshot::Kind) -> Result<Option<screenshot::Shot>, String> {
    tauri::async_runtime::spawn_blocking(move || screenshot::take(&app, kind)).await.map_err(|e| e.to_string())?
}

/// The area picker is done: save that part of the frozen frame.
#[tauri::command]
async fn finish_region_screenshot(app: AppHandle, x: u32, y: u32, width: u32, height: u32) -> Result<screenshot::Shot, String> {
    tauri::async_runtime::spawn_blocking(move || screenshot::finish_region(&app, x, y, width, height))
        .await
        .map_err(|e| e.to_string())?
}

/// The size of the frame the picker is showing, in its own pixels.
#[tauri::command]
fn region_frame(app: AppHandle) -> Option<(u32, u32)> {
    screenshot::region_frame(&app)
}

#[tauri::command]
fn cancel_region_screenshot(app: AppHandle) {
    screenshot::cancel_region(&app);
}

/// Where screenshots are saved, for the Settings line and the "Open folder" button.
#[tauri::command]
fn screenshot_folder(app: AppHandle) -> Result<String, String> {
    Ok(screenshot::folder(&app)?.to_string_lossy().into_owned())
}

#[tauri::command]
fn open_screenshot_folder(app: AppHandle) -> Result<(), String> {
    let dir = screenshot::folder(&app)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::process::Command::new("explorer").arg(&dir).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// Every screenshot in the folder, newest first, for the Media view.
#[tauri::command]
async fn list_screenshots(app: AppHandle) -> Result<Vec<screenshot::ShotFile>, String> {
    tauri::async_runtime::spawn_blocking(move || screenshot::list(&app)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn delete_screenshot(app: AppHandle, path: String) -> Result<(), String> {
    screenshot::delete(&app, &path)
}

#[tauri::command]
async fn copy_screenshot(path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || screenshot::copy(&path)).await.map_err(|e| e.to_string())?
}

/// Shows one screenshot in Explorer, selected.
#[tauri::command]
fn reveal_screenshot(path: String) -> Result<(), String> {
    library::show_in_explorer(std::path::Path::new(&path))
}

/// Whether Windows has Print Screen reserved for the Snipping Tool, which stops GetRekt seeing it.
#[tauri::command]
fn print_screen_taken() -> bool {
    screenshot::print_screen_taken()
}

/// Hands Print Screen back, with the user's say-so (a per-user Windows setting, no admin needed).
#[tauri::command]
fn release_print_screen(app: AppHandle) -> Result<(), String> {
    screenshot::release_print_screen()?;
    hotkeys::apply(&app, &app.state::<SettingsStore>().get(&app).hotkeys)
}

/// Whether the voice command is listening, and what it last heard.
#[tauri::command]
fn voice_status(app: AppHandle) -> voice::VoiceStatus {
    app.state::<voice::VoiceService>().status(&app)
}

/// Re-checks the voice command after its model finished downloading.
#[tauri::command]
fn refresh_voice(app: AppHandle) -> voice::VoiceStatus {
    let service = app.state::<voice::VoiceService>();
    service.apply(&app);
    service.status(&app)
}

/// "Teach GetRekt your voice": from here, each phrase heard arrives as a `voice://take` event.
#[tauri::command]
fn voice_training_start(app: AppHandle) -> Result<(), String> {
    app.state::<voice::VoiceService>().start_training(&app)
}

/// Ends the voice setup, saving what it learned when `save` is set.
#[tauri::command]
fn voice_training_finish(app: AppHandle, save: bool) -> Result<Option<settings::VoiceProfile>, String> {
    app.state::<voice::VoiceService>().finish_training(&app, save)
}

/// Forgets the voice setup and listens with the defaults again.
#[tauri::command]
fn voice_profile_reset(app: AppHandle) -> Result<(), String> {
    app.state::<voice::VoiceService>().reset_profile(&app)
}

/// Stops a `render_edit` in progress; it removes its partial file.
#[tauri::command]
fn cancel_edit(state: State<'_, editor::EditorState>) {
    state.cancel();
}

/// Space the clips take, and what's left on their drive.
#[tauri::command]
async fn storage_usage(app: AppHandle) -> Result<storage::StorageUsage, String> {
    tauri::async_runtime::spawn_blocking(move || storage::usage(&app)).await.map_err(|e| e.to_string())?
}

/// Bins leftover videos from recordings that never finished. Returns bytes reclaimed.
#[tauri::command]
async fn clean_leftovers(app: AppHandle) -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(move || storage::clean_orphans(&app)).await.map_err(|e| e.to_string())?
}

/// The waiting update and when the automatic checks last ran and run next.
#[tauri::command]
fn update_status(app: AppHandle) -> updates::UpdateStatus {
    updates::status(&app)
}

/// Downloads, installs and relaunches into the update found by `check_update`.
#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    updates::install(&app).await
}

#[tauri::command]
fn share_status(app: AppHandle, share: State<'_, ShareService>) -> ShareStatus {
    share.status(&app)
}

#[tauri::command]
async fn set_sharing(app: AppHandle, enabled: bool) -> Result<ShareStatus, String> {
    let store = app.state::<SettingsStore>();
    let mut value = store.get(&app);
    value.sharing_enabled = enabled;
    store.set(&app, value)?;
    Ok(app.state::<ShareService>().apply(&app).await)
}

/// Starts the server and the search for a way in from scratch, for the "Try again" button.
#[tauri::command]
async fn retry_sharing(app: AppHandle) -> Result<ShareStatus, String> {
    let share = app.state::<ShareService>();
    share.shutdown().await;
    Ok(share.apply(&app).await)
}

/// New invite key: every link handed out before stops working.
#[tauri::command]
async fn reset_share_key(app: AppHandle) -> Result<ShareStatus, String> {
    let store = app.state::<SettingsStore>();
    let mut value = store.get(&app);
    value.share_key = settings::new_key();
    store.set(&app, value)?;
    Ok(app.state::<ShareService>().apply(&app).await)
}

/// Global hotkeys swallow their keys before the webview sees them, so rebinding needs them off.
#[tauri::command]
fn set_hotkeys_suspended(app: AppHandle, settings: State<'_, SettingsStore>, suspended: bool) -> Result<(), String> {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    if suspended {
        app.global_shortcut().unregister_all().map_err(|e| e.to_string())
    } else {
        hotkeys::apply(&app, &settings.get(&app).hotkeys)
    }
}

#[tauri::command]
async fn open_recordings_dir(app: AppHandle) -> Result<(), String> {
    let dir = library::recordings_dir(&app)?;
    std::process::Command::new("explorer").arg(dir).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn default_recordings_dir(app: AppHandle) -> Result<String, String> {
    library::default_dir(&app).map(|p| p.to_string_lossy().into_owned())
}

/// Brings the main window forward and tells it which clip to open.
#[tauri::command]
fn open_recording(app: AppHandle, id: String) {
    show_main(&app);
    let _ = app.emit_to(MAIN, NAVIGATE_EVENT, id);
}

/// Called by the main window once its first paint is ready; swaps the splash out.
#[tauri::command]
fn app_ready(app: AppHandle) {
    std::thread::spawn(move || {
        let waiting_since = std::time::Instant::now();
        let painted = loop {
            if let Some(at) = SPLASH_PAINTED.get() {
                break Some(*at);
            }
            if waiting_since.elapsed() >= SPLASH_LOAD_TIMEOUT {
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        if let Some(at) = painted {
            std::thread::sleep(SPLASH_MIN.saturating_sub(at.elapsed()));
        }
        // Main first, then the splash: the other order leaves a moment with no window at all.
        if !started_by_windows() {
            show_main(&app);
        }
        if let Some(splash) = app.get_webview_window(SPLASH) {
            let _ = splash.close();
        }
    });
}

// ---------------------------------------------------------------------------

/// Lets the webview load clips from a folder outside the static asset scope.
fn allow_media_dir(app: &AppHandle, dir: &std::path::Path) {
    if let Err(e) = app.asset_protocol_scope().allow_directory(dir, true) {
        crate::logs::warn(format!("asset scope for {} failed: {e}", dir.display()));
    }
}

/// The flag a startup entry passes, wherever that entry lives.
pub(crate) fn lib_autostart_arg() -> &'static str {
    AUTOSTART_ARG
}

/// Whether Windows started GetRekt at login rather than the user opening it.
fn started_by_windows() -> bool {
    std::env::args().any(|arg| arg == AUTOSTART_ARG)
}

/// Keeps the Windows startup entry in step with the setting (people also turn these off in Task Manager).
fn apply_autostart(app: &AppHandle, wanted: bool) {
    use tauri_plugin_autostart::ManagerExt;

    // As administrator the ordinary startup entry is no good: Windows would start GetRekt as a
    // normal program at sign-in and the keys would go deaf in anything running as administrator.
    // A scheduled task starts it with the rights it already has, and without a prompt every time.
    if elevation::as_admin() {
        let _ = app.autolaunch().disable();
        let done = match wanted {
            true => elevation::task::create(),
            false => {
                elevation::task::remove();
                Ok(())
            }
        };
        if let Err(e) = done {
            crate::logs::warn(format!("couldn't set start with Windows: {e}"));
        }
        return;
    }
    // Back to a normal program: the task would start an administrator copy we didn't ask for.
    elevation::task::remove();

    let manager = app.autolaunch();
    let result = if wanted {
        // Rewritten rather than left alone: the entry stores the exe path, which changes if GetRekt is
        // reinstalled somewhere else.
        let _ = manager.disable();
        manager.enable()
    } else {
        manager.disable()
    };
    if let Err(e) = result {
        crate::logs::warn(format!("couldn't set start with Windows to {wanted}: {e}"));
    }
}

fn show_main(app: &AppHandle) {
    let Some(win) = app.get_webview_window(MAIN) else { return };
    rendering::set_active(&win, true);
    let _ = win.unminimize();
    let _ = win.show();
    let _ = win.set_focus();
    // Tauri's own focus is a plain SetForegroundWindow, which Windows refuses from a program the
    // user isn't currently in. Without this the window comes back behind everything, which is
    // indistinguishable from the click having done nothing.
    if let Ok(hwnd) = win.hwnd() {
        // Tauri carries its own copy of the windows crate, so the handle is re-wrapped in ours.
        foreground::bring_to_front(windows::Win32::Foundation::HWND(hwnd.0));
    }
}

/// Recorder calls can block on encoder flush, so shortcuts and tray run them off the main thread.
fn in_background(app: &AppHandle, job: fn(&AppHandle, &Recorder) -> Result<Status, String>) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = job(&app, &app.state::<Recorder>()) {
            crate::logs::warn(format!("recorder action failed: {e}"));
        }
    });
}

/// What the window and the island are told when the switch moves, so both can say so. Carries
/// the new state, because a message that only says "it changed" makes the reader go and look.
pub const SWITCH_EVENT: &str = "recording://switch";

/// Turns recording off, or back on. `want` of `None` flips it.
///
/// Switching off stops whatever is running first and the buffer with it, then saves. The other
/// order would leave a recording going for as long as the save took, which is exactly the moment
/// somebody reaching for this key does not want recorded.
fn set_recording_allowed(app: &AppHandle, want: Option<bool>) {
    let store = app.state::<SettingsStore>();
    let mut settings = store.get(app);
    let on = want.unwrap_or(!settings.recording_enabled);
    if on == settings.recording_enabled {
        return;
    }

    if !on {
        let app = app.clone();
        // Stopping can block on the encoder flushing, so it happens off the hotkey's thread.
        tauri::async_runtime::spawn_blocking(move || {
            let recorder = app.state::<Recorder>();
            if recorder.is_active() {
                if let Err(e) = recorder.stop(&app) {
                    logs::warn(format!("couldn't stop the recording while switching off: {e}"));
                }
            }
        });
    }

    settings.recording_enabled = on;
    if let Err(e) = store.set(app, settings) {
        logs::warn(format!("couldn't save the recording switch: {e}"));
        return;
    }
    logs::info(format!("recording switched {}", if on { "on" } else { "off" }));

    // The buffer follows the switch: off means nothing is being captured in the background either.
    // The buffer's watcher re-reads settings when poked, so it stops or starts itself.
    app.state::<ReplayService>().poke();

    let _ = app.emit(SWITCH_EVENT, on);
    // The window is usually behind a game when this key is pressed, so the island says it too.
    island::peek_result(app, None);
}

fn toggle_recording(app: &AppHandle) {
    in_background(app, |app, rec| {
        if rec.is_active() {
            return rec.stop(app);
        }
        // Hotkeys fire mid-game, so failures have to show on the island rather than in the app.
        rec.start(app, &app.state::<SettingsStore>().get(app)).inspect_err(|e| recorder::report_failure(app, e))
    });
}

fn toggle_pause(app: &AppHandle) {
    in_background(app, |app, rec| rec.toggle_pause(app));
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open GetRekt", true, None::<&str>)?;
    let record = MenuItem::with_id(app, "record", "Start / Stop Recording", true, None::<&str>)?;
    let pause = MenuItem::with_id(app, "pause", "Pause / Resume", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &record, &pause, &separator, &quit])?;

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("GetRekt")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main(app),
            "record" => toggle_recording(app),
            "pause" => toggle_pause(app),
            "quit" => {
                let app = app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    // Never exit mid-recording: the MP4 is unplayable until finalised.
                    let recorder = app.state::<Recorder>();
                    if recorder.is_active() {
                        let _ = recorder.stop(&app);
                    }
                    app.exit(0);
                });
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
/// Picks the TLS crypto for every HTTPS request GetRekt makes. reqwest is built without a default
/// and panics if none is installed, so this must run before the first request.
pub fn net_init() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

pub fn run() {
    // A copy started by "restart as administrator" waits for the old one to close first.
    elevation::wait_for_the_old_one();
    // Clicking the taskbar icon starts a second copy, which the single-instance plugin below turns
    // into "show the one already running" and then exits. Windows would refuse that one the
    // foreground, so this copy — the one the user just started, and so the one allowed to — hands
    // its right over first. Done here because the plugin ends this process without asking us.
    foreground::hand_over_to_the_running_copy();
    net_init();
    // Registered in setup from saved settings, so the keys can be rebound at runtime.
    let shortcuts = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, shortcut, event| {
            if event.state != ShortcutState::Pressed {
                return;
            }
            logs::info(format!("hotkey {} pressed", shortcut.into_string()));
            match hotkeys::action_for(&app.state::<SettingsStore>().get(app).hotkeys, shortcut) {
                Some(hotkeys::Action::SaveReplay) => {
                    // During an auto-post countdown the Reclip key cancels the post instead.
                    if app.state::<autopost::AutoPostService>().cancel_pending() {
                        return;
                    }
                    let app = app.clone();
                    // A plain thread: auto-post blocks on uploads, which can't run inside the async runtime.
                    std::thread::spawn(move || autopost::reclip(&app, autopost::Trigger::Hotkey));
                }
                Some(hotkeys::Action::ToggleRecording) => toggle_recording(app),
                Some(hotkeys::Action::ToggleRecordingAllowed) => set_recording_allowed(app, None),
                Some(hotkeys::Action::TogglePause) => toggle_pause(app),
                Some(kind @ (hotkeys::Action::Shot | hotkeys::Action::ShotRegion | hotkeys::Action::ShotScreen)) => {
                    let app = app.clone();
                    let kind = match kind {
                        hotkeys::Action::ShotRegion => screenshot::Kind::Region,
                        hotkeys::Action::ShotScreen => screenshot::Kind::Screen,
                        _ => screenshot::Kind::Source,
                    };
                    // Capturing waits on a frame from the game; the hotkey handler mustn't.
                    std::thread::spawn(move || {
                        if let Err(e) = screenshot::take(&app, kind) {
                            screenshot::trouble(&app, e);
                        }
                    });
                }
                None => {}
            }
        })
        .build();

    tauri::Builder::default()
        // Must be first: a second launch (Start menu, desktop icon) focuses this one and exits, instead
        // of starting another copy that fights over hotkeys, the capture and the share port.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(shortcuts)
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![AUTOSTART_ARG]),
        ))
        .on_page_load(|webview, payload| {
            if webview.label() == SPLASH && payload.event() == tauri::webview::PageLoadEvent::Finished {
                SPLASH_PAINTED.get_or_init(std::time::Instant::now);
            }
        })
        .manage(Recorder::default())
        .manage(SettingsStore::default())
        .manage(ShareService::default())
        .manage(ReplayService::default())
        .manage(StatsCache::default())
        .manage(SmoothnessCache::default())
        .manage(updates::Updates::default())
        .manage(editor::EditorState::default())
        .manage(captions::CaptionState::default())
        .manage(voice::VoiceService::default())
        .manage(screenshot::ShotService::default())
        .manage(autopost::AutoPostService::default())
        .manage(social::youtube::YouTubeService::default())
        .manage(social::tiktok::TikTokService::default())
        .setup(|app| {
            let handle = app.handle();
            logs::init(handle);
            logs::info(recorder::capture_support());
            // Dev builds otherwise keep the stock icon on the taskbar until the exe is relaunched.
            if let (Some(icon), Some(main)) = (app.default_window_icon(), app.get_webview_window(MAIN)) {
                main.set_icon(icon.clone())?;
            }
            island::setup(handle)?;
            setup_tray(handle)?;
            sounds::preload();

            // Started by the boot task, GetRekt runs as administrator and Windows blocks the
            // single-instance plugin's "show yourself" message from an ordinary copy. This is the
            // way in that survives that: a knock on a named event, answered on the main thread.
            {
                let handle = handle.clone();
                foreground::listen_for_knocks(move || {
                    let handle = handle.clone();
                    let _ = handle.clone().run_on_main_thread(move || show_main(&handle));
                });
            }

            // The key friends seal requests to. Published whether or not sharing is on: a PC
            // nobody can reach directly can still be written to, which is how a request left
            // while this one was off gets picked up at all.
            {
                let handle = handle.clone();
                tauri::async_runtime::spawn(async move {
                    let settings = handle.state::<SettingsStore>().get(&handle);
                    let Some(public) = share::mail::public_of(&settings.mail_key) else { return };
                    if let Err(e) =
                        share::phonebook::register_key(&settings.client_id, &settings.phonebook_secret, &public).await
                    {
                        logs::warn(format!("couldn't publish this PC's mail key: {e}"));
                        return;
                    }
                    // Anything left for us while this PC was off, taken in before anyone looks.
                    if let Err(e) = friends::collect(&handle).await {
                        logs::warn(format!("couldn't read the mailbox: {e}"));
                    }
                });
            }

            let saved = handle.state::<SettingsStore>().get(handle);
            // Windows 11 keeps Print Screen for its Snipping Tool; take it back before registering,
            // or a Print Screen hotkey would register fine and then never fire.
            screenshot::claim_print_screen(handle);
            // Windows' own hook runs before any registered hotkey, so Print Screen is watched for
            // directly rather than registered.
            keyhook::apply(handle, &saved.hotkeys);
            // A taken hotkey shouldn't stop the app from opening; Settings reports it on save.
            if let Err(e) = hotkeys::apply(handle, &saved.hotkeys) {
                logs::error(format!("hotkeys not registered: {e}"));
            }
            if let Some(dir) = &saved.output_dir {
                allow_media_dir(handle, std::path::Path::new(dir));
            }

            apply_autostart(handle, saved.start_with_windows);
            if !saved.thumbs_repaired {
                library::repair_thumbnails(handle);
                let mut value = saved.clone();
                value.thumbs_repaired = true;
                let _ = handle.state::<SettingsStore>().set(handle, value);
            }
            ReplayService::start_watcher(handle);
            discord::start(handle);
            updates::start_schedule(handle);
            handle.state::<voice::VoiceService>().apply(handle);

            let share_app = handle.clone();
            tauri::async_runtime::spawn(async move { share_app.state::<ShareService>().apply(&share_app).await });
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the main window keeps GetRekt in the tray so hotkeys keep working.
            if window.label() != MAIN {
                return;
            }
            let Some(main) = window.app_handle().get_webview_window(MAIN) else { return };
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = window.hide();
                    rendering::set_active(&main, false);
                }
                // Minimizing arrives as a resize to zero; restoring as a resize back.
                WindowEvent::Resized(_) => {
                    let visible = window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false);
                    rendering::set_active(&main, visible);
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            recorder_start,
            recorder_stop,
            recorder_toggle_pause,
            recorder_status,
            list_recordings,
            get_recording,
            update_recording,
            delete_recording,
            copy_recording,
            my_handle,
            my_name,
            recover_name,
            change_handle,
            ask_to_be_friends,
            friend_requests,
            accept_friend,
            decline_friend,
            collect_friend_answers,
            lock_state,
            lock_set_code,
            lock_unlock,
            lock_relock,
            lock_folder,
            lock_hide_in_explorer,
            elevation_state,
            restart_as_admin,
            star_screenshot,
            post_screenshot,
            set_recording_allowed_command,
            describe_screenshot,
            friend_chime,
            reveal_recording,
            open_recording,
            app_ready,
            list_sources,
            detect_source,
            get_settings,
            set_settings,
            list_audio_outputs,
            list_audio_inputs,
            default_recordings_dir,
            set_hotkeys_suspended,
            open_recordings_dir,
            share_status,
            replay_status,
            replay_save,
            set_sharing,
            retry_sharing,
            reset_share_key,
            clip_stats,
            clip_smoothness,
            capture_stats,
            check_update,
            update_status,
            storage_usage,
            clean_leftovers,
            render_edit,
            export_edit,
            inspect_discord_webhook,
            post_to_discord,
            open_upload_page,
            voice_status,
            take_screenshot,
            finish_region_screenshot,
            cancel_region_screenshot,
            region_frame,
            screenshot_folder,
            list_screenshots,
            delete_screenshot,
            copy_screenshot,
            reveal_screenshot,
            open_screenshot_folder,
            print_screen_taken,
            release_print_screen,
            log_frontend,
            export_logs,
            open_logs_folder,
            logs_dir,
            reveal_log,
            youtube_status,
            youtube_connect,
            youtube_cancel_connect,
            youtube_disconnect,
            post_to_youtube,
            open_posted,
            tiktok_status,
            tiktok_connect,
            tiktok_cancel_connect,
            tiktok_disconnect,
            tiktok_creator_info,
            post_to_tiktok,
            refresh_voice,
            voice_training_start,
            voice_training_finish,
            voice_profile_reset,
            reveal_export,
            caption_models,
            download_caption_model,
            transcribe_clip,
            get_captions,
            save_captions,
            find_highlights,
            get_highlights,
            cancel_edit,
            install_update,
        ])
        .build(tauri::generate_context!())
        .expect("error while building GetRekt")
        .run(|app, event| {
            // Close the router port on quit so nothing stays forwarded to this PC.
            if let tauri::RunEvent::Exit = event {
                app.state::<ReplayService>().shutdown();
                app.state::<voice::VoiceService>().shutdown();
                tauri::async_runtime::block_on(app.state::<ShareService>().shutdown());
            }
        });
}

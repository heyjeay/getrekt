pub mod audio;
mod config;
mod hotkeys;
mod island;
mod library;
mod recorder;
pub mod settings;
mod sounds;
pub mod sources;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_global_shortcut::ShortcutState;

use config::debug_log;
use library::{RecordingMeta, RecordingPatch};
use recorder::{Recorder, Status};
use settings::{AppSettings, SettingsStore};
use sources::Source;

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
    settings.set(&app, value)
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
        show_main(&app);
        if let Some(splash) = app.get_webview_window(SPLASH) {
            let _ = splash.close();
        }
    });
}

// ---------------------------------------------------------------------------

/// Lets the webview load clips from a folder outside the static asset scope.
fn allow_media_dir(app: &AppHandle, dir: &std::path::Path) {
    if let Err(e) = app.asset_protocol_scope().allow_directory(dir, true) {
        debug_log!("asset scope for {} failed: {e}", dir.display());
    }
}

fn show_main(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(MAIN) {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

/// Recorder calls can block on encoder flush, so shortcuts and tray run them off the main thread.
fn in_background(app: &AppHandle, job: fn(&AppHandle, &Recorder) -> Result<Status, String>) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = job(&app, &app.state::<Recorder>()) {
            debug_log!("recorder action failed: {e}");
        }
    });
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
pub fn run() {
    // Registered in setup from saved settings, so the keys can be rebound at runtime.
    let shortcuts = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, shortcut, event| {
            if event.state != ShortcutState::Pressed {
                return;
            }
            debug_log!("hotkey {}", shortcut.into_string());
            match hotkeys::action_for(&app.state::<SettingsStore>().get(app).hotkeys, shortcut) {
                Some(hotkeys::Action::ToggleRecording) => toggle_recording(app),
                Some(hotkeys::Action::TogglePause) => toggle_pause(app),
                None => {}
            }
        })
        .build();

    tauri::Builder::default()
        .plugin(shortcuts)
        .plugin(tauri_plugin_dialog::init())
        .on_page_load(|webview, payload| {
            if webview.label() == SPLASH && payload.event() == tauri::webview::PageLoadEvent::Finished {
                SPLASH_PAINTED.get_or_init(std::time::Instant::now);
            }
        })
        .manage(Recorder::default())
        .manage(SettingsStore::default())
        .setup(|app| {
            let handle = app.handle();
            // Dev builds otherwise keep the stock icon on the taskbar until the exe is relaunched.
            if let (Some(icon), Some(main)) = (app.default_window_icon(), app.get_webview_window(MAIN)) {
                main.set_icon(icon.clone())?;
            }
            island::setup(handle)?;
            setup_tray(handle)?;
            sounds::preload();

            let saved = handle.state::<SettingsStore>().get(handle);
            // A taken hotkey shouldn't stop the app from opening; Settings reports it on save.
            if let Err(e) = hotkeys::apply(handle, &saved.hotkeys) {
                debug_log!("hotkeys not registered: {e}");
            }
            if let Some(dir) = &saved.output_dir {
                allow_media_dir(handle, std::path::Path::new(dir));
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the main window keeps GetRekt in the tray so hotkeys keep working.
            if window.label() == MAIN {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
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
            reveal_recording,
            open_recording,
            app_ready,
            list_sources,
            detect_source,
            get_settings,
            set_settings,
            list_audio_outputs,
            default_recordings_dir,
            set_hotkeys_suspended,
            open_recordings_dir,
        ])
        .run(tauri::generate_context!())
        .expect("error while running GetRekt");
}

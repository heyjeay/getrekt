use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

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
    /// Only the recorded app's audio. Falls back to `All` when recording a display.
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
    pub record: String,
    pub pause: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self { record: "F4".into(), pause: "Shift+F4".into() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    // Capture
    pub target: CaptureTarget,
    pub system_audio: SystemAudio,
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
    pub minimize_on_record: bool,
    pub show_island: bool,
    pub sound_effects: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            target: CaptureTarget::Auto,
            system_audio: SystemAudio::All,
            audio_output: None,
            microphone: false,
            fps: 60,
            quality: Quality::Medium,
            show_cursor: true,
            output_dir: None,
            hotkeys: Hotkeys::default(),
            minimize_on_record: true,
            show_island: true,
            sound_effects: true,
        }
    }
}

impl AppSettings {
    /// Clamp anything a hand-edited file or a buggy client could get wrong.
    fn sanitized(mut self) -> Self {
        self.fps = if self.fps <= 30 { 30 } else { 60 };
        if self.output_dir.as_deref().is_some_and(|d| d.trim().is_empty()) {
            self.output_dir = None;
        }
        self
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
        let loaded: AppSettings = path(app)
            .ok()
            .and_then(|p| fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let loaded = loaded.sanitized();
        *guard = Some(loaded.clone());
        loaded
    }

    pub fn set(&self, app: &AppHandle, settings: AppSettings) -> Result<AppSettings, String> {
        let settings = settings.sanitized();
        let json = serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?;
        fs::write(path(app)?, json).map_err(|e| e.to_string())?;
        debug_log!("settings saved: {settings:?}");
        *self.current.lock().unwrap() = Some(settings.clone());
        Ok(settings)
    }
}

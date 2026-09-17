use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::config::{self, debug_log};
use crate::settings::SettingsStore;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RecordingMeta {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub caption: String,
    pub created_at: i64,
    #[serde(default)]
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub posted: bool,
    /// What was recorded, e.g. "Fortnite" or "Display 1".
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub is_game: bool,
    // Resolved on load so the library survives the folder being moved.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub video_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub thumb_path: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RecordingPatch {
    pub title: Option<String>,
    pub caption: Option<String>,
    pub posted: Option<bool>,
}

pub fn default_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().video_dir().map_err(|e| e.to_string())?.join(config::RECORDINGS_DIR))
}

pub fn recordings_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = match app.state::<SettingsStore>().get(app).output_dir {
        Some(custom) => PathBuf::from(custom),
        None => default_dir(app)?,
    };
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub fn video_path(dir: &PathBuf, id: &str) -> PathBuf {
    dir.join(format!("{id}.mp4"))
}

pub fn thumb_path(dir: &PathBuf, id: &str) -> PathBuf {
    dir.join(format!("{id}.jpg"))
}

fn meta_path(dir: &PathBuf, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

/// Ids come back from the webview, so never let them escape the recordings folder.
fn validate_id(id: &str) -> Result<(), String> {
    let ok = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok { Ok(()) } else { Err(format!("invalid recording id: {id}")) }
}

fn resolve(dir: &PathBuf, mut meta: RecordingMeta) -> RecordingMeta {
    meta.video_path = video_path(dir, &meta.id).to_string_lossy().into_owned();
    let thumb = thumb_path(dir, &meta.id);
    meta.thumb_path = if thumb.exists() { thumb.to_string_lossy().into_owned() } else { String::new() };
    meta
}

/// Size is filled in when recording stops, once the encoder knows it.
pub fn new_recording(app: &AppHandle, source: &str, is_game: bool) -> Result<RecordingMeta, String> {
    let dir = recordings_dir(app)?;
    let now = chrono::Local::now();
    let meta = RecordingMeta {
        id: now.format("GetRekt_%Y-%m-%d_%H-%M-%S").to_string(),
        title: format!("{source} - {}", now.format("%b %-d, %H:%M")),
        caption: String::new(),
        created_at: now.timestamp_millis(),
        duration_ms: 0,
        width: 0,
        height: 0,
        posted: false,
        source: source.to_string(),
        is_game,
        video_path: String::new(),
        thumb_path: String::new(),
    };
    Ok(resolve(&dir, meta))
}

pub fn save(app: &AppHandle, meta: &RecordingMeta) -> Result<(), String> {
    let dir = recordings_dir(app)?;
    let json = serde_json::to_vec_pretty(meta).map_err(|e| e.to_string())?;
    fs::write(meta_path(&dir, &meta.id), json).map_err(|e| e.to_string())
}

pub fn get(app: &AppHandle, id: &str) -> Result<RecordingMeta, String> {
    validate_id(id)?;
    let dir = recordings_dir(app)?;
    let bytes = fs::read(meta_path(&dir, id)).map_err(|e| e.to_string())?;
    let meta = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    Ok(resolve(&dir, meta))
}

pub fn list(app: &AppHandle) -> Result<Vec<RecordingMeta>, String> {
    let dir = recordings_dir(app)?;
    let mut items: Vec<RecordingMeta> = fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .filter_map(|path| {
            let parsed = fs::read(&path).ok().and_then(|b| serde_json::from_slice::<RecordingMeta>(&b).ok());
            if parsed.is_none() {
                debug_log!("skipping unreadable meta {}", path.display());
            }
            parsed
        })
        .filter(|meta| video_path(&dir, &meta.id).exists())
        .map(|meta| resolve(&dir, meta))
        .collect();
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(items)
}

pub fn update(app: &AppHandle, id: &str, patch: RecordingPatch) -> Result<RecordingMeta, String> {
    let mut meta = get(app, id)?;
    if let Some(title) = patch.title {
        meta.title = title.trim().chars().take(120).collect();
    }
    if let Some(caption) = patch.caption {
        meta.caption = caption.trim().chars().take(500).collect();
    }
    if let Some(posted) = patch.posted {
        meta.posted = posted;
    }
    save(app, &meta)?;
    Ok(meta)
}

/// Sends the clip, thumbnail and metadata to the Recycle Bin (recoverable).
pub fn delete(app: &AppHandle, id: &str) -> Result<(), String> {
    validate_id(id)?;
    let dir = recordings_dir(app)?;
    let files: Vec<PathBuf> = [video_path(&dir, id), thumb_path(&dir, id), meta_path(&dir, id)]
        .into_iter()
        .filter(|p| p.exists())
        .collect();
    trash::delete_all(&files).map_err(|e| e.to_string())
}

pub fn reveal(app: &AppHandle, id: &str) -> Result<(), String> {
    validate_id(id)?;
    let path = video_path(&recordings_dir(app)?, id);
    std::process::Command::new("explorer")
        .arg(format!("/select,{}", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

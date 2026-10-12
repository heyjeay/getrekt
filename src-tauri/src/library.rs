use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
    /// Kept out of the way of a clear-out, and findable from the Starred pill.
    #[serde(default)]
    pub starred: bool,
    /// What was recorded, e.g. "Fortnite" or "Display 1".
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub is_game: bool,
    /// File size, measured on load (what's in the file is ignored).
    #[serde(default)]
    pub bytes: u64,
    /// Smart highlights found for this clip, read on load.
    #[serde(default)]
    pub highlights: u32,
    /// How many frames a second the game actually drew while this was captured. A clip can't be
    /// smoother than this, so it tells a choppy game apart from a choppy recording.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_fps: Option<f32>,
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
    pub starred: Option<bool>,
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

/// Which folder a clip lives in, under the recordings folder: a game's own folder, or the top
/// level for the ones recorded before clips were filed this way. Looked up rather than assumed, so
/// both kinds keep working and nothing has to be moved.
static PLACES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// Remembers where a clip's files are, named for the folder ("" being the top level).
pub fn file_under(id: &str, folder: &str) {
    let mut places = PLACES.lock().unwrap_or_else(|e| e.into_inner());
    places.get_or_insert_with(HashMap::new).insert(id.to_string(), folder.to_string());
}

/// The folder holding this clip. Checked against what we've been told first, then the top level,
/// then one level of game folders; a clip that doesn't exist yet goes wherever it was filed.
fn home(dir: &Path, id: &str) -> PathBuf {
    if let Some(folder) = PLACES.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|p| p.get(id)) {
        return match folder.is_empty() {
            true => dir.to_path_buf(),
            false => dir.join(folder),
        };
    }
    if dir.join(format!("{id}.mp4")).exists() {
        file_under(id, "");
        return dir.to_path_buf();
    }
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let folder = entry.path();
        if folder.is_dir() && folder.join(format!("{id}.mp4")).exists() {
            file_under(id, &entry.file_name().to_string_lossy());
            return folder;
        }
    }
    dir.to_path_buf()
}

pub fn video_path(dir: &PathBuf, id: &str) -> PathBuf {
    home(dir, id).join(format!("{id}.mp4"))
}

pub fn thumb_path(dir: &PathBuf, id: &str) -> PathBuf {
    home(dir, id).join(format!("{id}.jpg"))
}

fn meta_path(dir: &PathBuf, id: &str) -> PathBuf {
    home(dir, id).join(format!("{id}.json"))
}

/// Ids come back from the webview, so never let them escape the recordings folder.
fn validate_id(id: &str) -> Result<(), String> {
    let ok = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok { Ok(()) } else { Err(format!("invalid recording id: {id}")) }
}

fn resolve(dir: &PathBuf, mut meta: RecordingMeta) -> RecordingMeta {
    let video = video_path(dir, &meta.id);
    meta.bytes = fs::metadata(&video).map(|m| m.len()).unwrap_or(0);
    meta.highlights = fs::read(dir.join(format!("{}.highlights.json", meta.id)))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("moments").and_then(|m| m.as_array()).map(|m| m.len() as u32))
        .unwrap_or(0);
    meta.video_path = video.to_string_lossy().into_owned();
    let thumb = thumb_path(dir, &meta.id);
    meta.thumb_path = if thumb.exists() { thumb.to_string_lossy().into_owned() } else { String::new() };
    meta
}

/// Size is filled in when recording stops, once the encoder knows it.
pub fn new_recording(app: &AppHandle, source: &str, is_game: bool) -> Result<RecordingMeta, String> {
    let dir = recordings_dir(app)?;
    let now = chrono::Local::now();
    let id = now.format("GetRekt_%Y-%m-%d_%H-%M-%S").to_string();

    // Filed under the game it came from, so the folder on disk reads like the library does. Off
    // puts them all together, the way they used to be.
    let folder = match app.state::<SettingsStore>().get(app).clip_app_folders {
        true => crate::screenshot::app_name(source),
        false => String::new(),
    };
    if !folder.is_empty() {
        fs::create_dir_all(dir.join(&folder)).map_err(|e| format!("Couldn't use {}: {e}", dir.join(&folder).display()))?;
    }
    file_under(&id, &folder);

    let meta = RecordingMeta {
        id,
        title: format!("{source} - {}", now.format("%b %-d, %H:%M")),
        caption: String::new(),
        created_at: now.timestamp_millis(),
        duration_ms: 0,
        width: 0,
        height: 0,
        posted: false,
        starred: false,
        source: source.to_string(),
        is_game,
        bytes: 0,
        highlights: 0,
        source_fps: None,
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

/// Redraws thumbnails saved before the row-length fix. Only clips whose width isn't a multiple of 16
/// were affected: the decoder pads those, and the old code read the rows at the wrong offset, which
/// turned the picture into diagonal streaks. Runs once, in the background.
pub fn repair_thumbnails(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Ok(dir) = recordings_dir(&app) else { return };
        let Ok(items) = list(&app) else { return };
        let mut repaired = 0;
        for meta in items.iter().filter(|m| m.width % 16 != 0) {
            let thumb = thumb_path(&dir, &meta.id);
            if !thumb.exists() {
                continue;
            }
            match crate::replay::remux::thumbnail(PathBuf::from(&meta.video_path), thumb) {
                Ok(()) => repaired += 1,
                Err(e) => crate::logs::warn(format!("couldn't redraw thumbnail for {}: {e}", meta.id)),
            }
        }
        debug_log!("redrew {repaired} thumbnail(s)");
    });
}

pub fn list(app: &AppHandle) -> Result<Vec<RecordingMeta>, String> {
    let dir = recordings_dir(app)?;
    // The folder itself, then one level of game folders. Deeper is somebody else's filing.
    let files: Vec<PathBuf> = fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .flat_map(|entry| match entry.path().is_dir() {
            true => fs::read_dir(entry.path()).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>(),
            false => vec![entry.path()],
        })
        .collect();

    let mut items: Vec<RecordingMeta> = files
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .inspect(|path| {
            // Where it was found is where it lives, so nothing has to go looking again.
            let folder = match path.parent() {
                Some(parent) if parent != dir => parent.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                _ => String::new(),
            };
            if let Some(id) = path.file_stem().map(|n| n.to_string_lossy().into_owned()) {
                file_under(&id, &folder);
            }
        })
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
    // Folders behind the code are left out. A clip recorded before clips were filed by game is
    // matched on where it came from instead, so locking a game hides the older ones as well.
    items.retain(|meta| {
        let folder = home(&dir, &meta.id);
        let named = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let from = crate::screenshot::app_name(&meta.source);
        !crate::lock::hidden(app, &named) && !crate::lock::hidden(app, &from)
    });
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
    if let Some(starred) = patch.starred {
        meta.starred = starred;
    }
    save(app, &meta)?;
    Ok(meta)
}

/// Sends the clip, thumbnail and metadata to the Recycle Bin (recoverable).
pub fn delete(app: &AppHandle, id: &str) -> Result<(), String> {
    validate_id(id)?;
    let dir = recordings_dir(app)?;
    let files: Vec<PathBuf> =
        [
            video_path(&dir, id),
            thumb_path(&dir, id),
            meta_path(&dir, id),
            dir.join(format!("{id}.social.json")),
            dir.join(format!("{id}.captions.json")),
            dir.join(format!("{id}.highlights.json")),
        ]
        .into_iter()
        .filter(|p| p.exists())
        .collect();
    trash::delete_all(&files).map_err(|e| e.to_string())
}

/// Puts the clip's file on the clipboard the way Explorer does, so it can be pasted straight into
/// Discord or a folder. The file itself, not the picture: a video has no picture to paste.
pub fn copy(app: &AppHandle, id: &str) -> Result<(), String> {
    validate_id(id)?;
    let path = video_path(&recordings_dir(app)?, id);
    if !path.exists() {
        return Err("That clip's file has gone".into());
    }
    copy_files(&[path]).inspect_err(|e| crate::logs::warn(format!("couldn't copy the clip: {e}")))
}

/// The clipboard's list-of-files format: a header saying the names are wide, then the paths one
/// after another with an extra ending nothing, which is how Windows knows the list has finished.
fn copy_files(paths: &[PathBuf]) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{HANDLE, POINT};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::UI::Shell::DROPFILES;

    const CF_HDROP: u32 = 15;

    let mut names: Vec<u16> = Vec::new();
    for path in paths {
        names.extend(path.as_os_str().encode_wide());
        names.push(0);
    }
    names.push(0);

    let header = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        pt: POINT::default(),
        fNC: false.into(),
        fWide: true.into(),
    };
    let mut bytes = Vec::with_capacity(size_of::<DROPFILES>() + names.len() * 2);
    bytes.extend_from_slice(unsafe { std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of::<DROPFILES>()) });
    for unit in &names {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }

    unsafe {
        OpenClipboard(None).map_err(|e| format!("The clipboard is busy: {e}"))?;
        let result = (|| -> Result<(), String> {
            EmptyClipboard().map_err(|e| e.to_string())?;
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|e| e.to_string())?;
            let target = GlobalLock(memory);
            if target.is_null() {
                return Err("Windows wouldn't lend us memory for the clipboard".into());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast::<u8>(), bytes.len());
            let _ = GlobalUnlock(memory);
            // The clipboard owns the memory from here, so nothing frees it on this side.
            SetClipboardData(CF_HDROP, Some(HANDLE(memory.0))).map(|_| ()).map_err(|e| e.to_string())
        })();
        let _ = CloseClipboard();
        result
    }
}

pub fn reveal(app: &AppHandle, id: &str) -> Result<(), String> {
    validate_id(id)?;
    show_in_explorer(&video_path(&recordings_dir(app)?, id))
}

/// Opens Explorer with the file selected. Explorer wants exactly `/select,"C:\my clips\c.mp4"`: quoting the
/// whole argument (what `Command::arg` does for a path with spaces) makes it open Documents instead.
pub fn show_in_explorer(path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod folder_tests {
    use super::*;

    /// A clip recorded before clips were filed by game sits at the top of the folder.
    #[test]
    fn an_older_clip_is_found_where_it_always_was() {
        let dir = std::env::temp_dir().join(format!("getrekt-flat-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let id = "GetRekt_flat_one";
        fs::write(dir.join(format!("{id}.mp4")), b"x").unwrap();
        assert_eq!(home(&dir, id), dir);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A newer one is in its game's folder, and is found there without being told.
    #[test]
    fn a_clip_in_a_game_folder_is_found_there() {
        let dir = std::env::temp_dir().join(format!("getrekt-filed-{}", std::process::id()));
        let game = dir.join("TheFinals");
        let _ = fs::create_dir_all(&game);
        let id = "GetRekt_filed_one";
        fs::write(game.join(format!("{id}.mp4")), b"x").unwrap();
        assert_eq!(home(&dir, id), game);
        assert_eq!(video_path(&dir, id), game.join(format!("{id}.mp4")));
        let _ = fs::remove_dir_all(&dir);
    }

    /// One that doesn't exist yet goes where it was filed, so the recorder knows where to write.
    #[test]
    fn a_clip_about_to_be_recorded_goes_where_it_was_filed() {
        let dir = std::env::temp_dir().join(format!("getrekt-new-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let id = "GetRekt_new_one";
        file_under(id, "Bodycam");
        assert_eq!(video_path(&dir, id), dir.join("Bodycam").join(format!("{id}.mp4")));
        let _ = fs::remove_dir_all(&dir);
    }
}

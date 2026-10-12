//! How much room the clips take, how much is left on their drive, and what's left over.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Serialize;
use tauri::{AppHandle, Manager};
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

use crate::config::debug_log;
use crate::library;

/// A recording only gets its metadata when it stops, so anything younger than this could still be
/// being written and is never treated as leftover.
const SETTLE: Duration = Duration::from_secs(10 * 60);

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StorageUsage {
    /// Where clips are saved.
    pub dir: String,
    /// Bytes of clips, thumbnails and their metadata.
    pub clip_bytes: u64,
    pub clip_count: u32,
    /// Video files with no clip to go with them: recordings interrupted by a crash or a forced quit.
    pub orphan_bytes: u64,
    pub orphan_count: u32,
    /// Bytes the Reclip buffer is holding in the temp folder right now.
    pub buffer_bytes: u64,
    /// Whole drive holding the clips folder, and what's free on it.
    pub drive_total: u64,
    pub drive_free: u64,
    /// Drive letter, e.g. "C:".
    pub drive: String,
}

fn folder_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()
}

/// Video files in the clips folder with no metadata beside them, old enough to have finished writing.
fn orphans(dir: &Path) -> Vec<(PathBuf, u64)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext != "mp4") || path.extension().is_none() {
                return None;
            }
            if path.with_extension("json").exists() {
                return None;
            }
            let meta = entry.metadata().ok()?;
            let settled = meta.modified().ok().and_then(|at| SystemTime::now().duration_since(at).ok());
            settled.is_some_and(|age| age > SETTLE).then(|| (path, meta.len()))
        })
        .collect()
}

/// Free and total bytes of the volume holding `path`, as Windows reports them for this user.
fn drive_space(path: &Path) -> (u64, u64) {
    let wide = HSTRING::from(path.as_os_str());
    let (mut free, mut total) = (0u64, 0u64);
    // Takes any path on the volume; the trailing component doesn't have to exist.
    let ok = unsafe { GetDiskFreeSpaceExW(&wide, Some(&mut free), Some(&mut total), None) };
    if ok.is_err() { (0, 0) } else { (total, free) }
}

pub fn usage(app: &AppHandle) -> Result<StorageUsage, String> {
    let dir = library::recordings_dir(app)?;
    let total_bytes = folder_bytes(&dir);
    let leftovers = orphans(&dir);
    let orphan_bytes: u64 = leftovers.iter().map(|(_, bytes)| bytes).sum();
    let buffer = app.path().app_cache_dir().map(|cache| folder_bytes(&cache.join("replay"))).unwrap_or(0);
    let (drive_total, drive_free) = drive_space(&dir);
    let drive = dir
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().trim_end_matches('\\').to_string())
        .unwrap_or_default();

    Ok(StorageUsage {
        dir: dir.to_string_lossy().into_owned(),
        clip_bytes: total_bytes.saturating_sub(orphan_bytes),
        clip_count: library::list(app).map(|items| items.len() as u32).unwrap_or(0),
        orphan_bytes,
        orphan_count: leftovers.len() as u32,
        buffer_bytes: buffer,
        drive_total,
        drive_free,
        drive,
    })
}

/// Sends leftover videos to the Recycle Bin. Returns the bytes reclaimed.
pub fn clean_orphans(app: &AppHandle) -> Result<u64, String> {
    let dir = library::recordings_dir(app)?;
    let leftovers = orphans(&dir);
    if leftovers.is_empty() {
        return Ok(0);
    }
    let bytes: u64 = leftovers.iter().map(|(_, size)| size).sum();
    let paths: Vec<&PathBuf> = leftovers.iter().map(|(path, _)| path).collect();
    trash::delete_all(&paths).map_err(|e| e.to_string())?;
    debug_log!("binned {} leftover file(s), {bytes} bytes", paths.len());
    Ok(bytes)
}

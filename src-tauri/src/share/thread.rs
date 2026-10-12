//! Replies, likes and viewers for one posted thing, stored on this PC. A clip's thread sits next
//! to the recording as `<id>.social.json`; a screenshot's goes in the app's own folder, so nothing
//! appears in the Pictures folder the user browses.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::library;

/// Marks a room as a screenshot's rather than a clip's. Clip ids never contain a colon, so the
/// two can't be confused, and a colon can't be in a Windows filename either way.
pub const SHOT: &str = "s:";

pub const MAX_REPLIES: usize = 2000;
pub const MAX_BODY: usize = 500;
pub const MAX_NAME: usize = 40;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    pub id: String,
    pub author_id: String,
    pub author: String,
    pub body: String,
    pub sent_at: i64,
    /// Written by the PC that owns the clip.
    #[serde(default)]
    pub is_host: bool,
}

#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Thread {
    pub replies: Vec<Reply>,
    /// Client ids, so each person counts once.
    pub likes: BTreeSet<String>,
    pub viewers: BTreeSet<String>,
}

/// The file behind one room. A screenshot's share id is hex by construction, and anything else is
/// refused rather than reaching the filesystem: a room id is never spliced into a path unchecked.
pub fn path(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    let Some(share_id) = id.strip_prefix(SHOT) else {
        return Ok(library::recordings_dir(app)?.join(format!("{id}.social.json")));
    };
    if share_id.is_empty() || !share_id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("{share_id} isn't a screenshot id"));
    }
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("shots").join("social");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join(format!("{share_id}.social.json")))
}

pub fn load(app: &AppHandle, clip_id: &str) -> Thread {
    path(app, clip_id)
        .ok()
        .and_then(|p| fs::read(p).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(app: &AppHandle, clip_id: &str, thread: &Thread) {
    let result = path(app, clip_id).and_then(|p| {
        let json = serde_json::to_vec(thread).map_err(|e| e.to_string())?;
        // Write-then-rename so a crash mid-write never truncates the thread.
        let tmp = p.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &p).map_err(|e| e.to_string())
    });
    if let Err(e) = result {
        crate::logs::warn(format!("saving thread {clip_id} failed: {e}"));
    }
}

/// Drops a room's thread, for when the thing it belonged to is gone. A screenshot taken again at
/// the same path would otherwise inherit the old likes.
pub fn forget(app: &AppHandle, id: &str) {
    if let Ok(p) = path(app, id) {
        let _ = fs::remove_file(p);
    }
}

impl Thread {
    pub fn push(&mut self, reply: Reply) {
        self.replies.push(reply);
        let excess = self.replies.len().saturating_sub(MAX_REPLIES);
        self.replies.drain(..excess);
    }
}

/// Trim, strip control characters and cap length. Names and bodies are rendered as text, never HTML.
pub fn clean(text: &str, max: usize) -> String {
    text.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect::<String>().trim().to_string()
}

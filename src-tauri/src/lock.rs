//! Folders kept out of sight behind a code.
//!
//! What this is: a locked folder's clips and screenshots are left out of the library until the code
//! is entered, and the folder can be marked hidden in Explorer at the same time. What it isn't:
//! protection. The files stay exactly where they are, unencrypted, and anyone who opens the folder
//! in Explorer or searches the drive will find them. It stops a glance over a shoulder, not
//! somebody looking.
//!
//! The code is kept as a salted hash rather than as itself, so it isn't sitting readable anywhere.
//! A short code is still a short code: the hashing is stretched to make guessing slower, which is
//! worth something and not much. It lives in a file of its own rather than in the settings, so it
//! never travels out to the window with everything else.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager};

/// How many times the code is run through the hash. Enough to make a guess cost something without
/// anybody noticing when they unlock.
const ROUNDS: u32 = 120_000;

/// The code has been given this time round, which is what locking and unlocking folders needs.
static KNOWN: AtomicBool = AtomicBool::new(false);
/// The folders being shown despite being locked: everything that was locked when the code was
/// given. Locking one takes it straight back out of this, so it goes away as soon as you lock it
/// rather than waiting for a restart.
static SHOWING: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);

fn showing(folder: &str) -> bool {
    SHOWING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|open| open.contains(&folder.to_lowercase()))
}

fn show_all(folders: &[String]) {
    *SHOWING.lock().unwrap_or_else(|e| e.into_inner()) = Some(folders.iter().map(|one| one.to_lowercase()).collect());
}

fn show_none() {
    *SHOWING.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
/// What's on disk, once it's been read.
static KEPT: Mutex<Option<Locks>> = Mutex::new(None);

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Locks {
    /// "salt$hash", or empty when no code has been set.
    #[serde(default)]
    code: String,
    /// Folder names, as they appear under Videos\GetRekt and Pictures\GetRekt.
    #[serde(default)]
    folders: Vec<String>,
    /// Mark them hidden in Explorer as well as leaving them out of the library.
    #[serde(default)]
    pub hide_in_explorer: bool,
}

fn file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("locks.json"))
}

fn load(app: &AppHandle) -> Locks {
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(locks) = kept.as_ref() {
        return locks.clone();
    }
    let locks = file(app)
        .ok()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|raw| serde_json::from_slice::<Locks>(&raw).ok())
        .unwrap_or_default();
    *kept = Some(locks.clone());
    locks
}

fn store(app: &AppHandle, locks: Locks) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(&locks).map_err(|e| e.to_string())?;
    std::fs::write(file(app)?, json).map_err(|e| e.to_string())?;
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = Some(locks);
    Ok(())
}

/// salt and hash, kept together the way they're stored.
fn scramble(salt: &str, code: &str) -> String {
    let mut digest = Sha256::digest(format!("{salt}:{code}").as_bytes());
    for _ in 1..ROUNDS {
        digest = Sha256::digest(digest);
    }
    format!("{salt}${}", hex(&digest))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a code has been set at all. Without one, nothing is hidden.
pub fn has_code(app: &AppHandle) -> bool {
    !load(app).code.is_empty()
}

/// Whether the code has been given this time round, so folders can be locked and unlocked.
pub fn is_open() -> bool {
    KNOWN.load(Ordering::Relaxed)
}

/// Is this folder hidden right now? Nothing is hidden while unlocked, or before a code has been
/// set, so a forgotten code can never shut somebody out of their own clips for good.
pub fn hidden(app: &AppHandle, folder: &str) -> bool {
    if folder.is_empty() || showing(folder) {
        return false;
    }
    let locks = load(app);
    !locks.code.is_empty() && locks.folders.iter().any(|one| one.eq_ignore_ascii_case(folder))
}

/// Checks a code against the stored one.
pub fn matches(app: &AppHandle, code: &str) -> bool {
    let stored = load(app).code;
    let Some((salt, _)) = stored.split_once('$') else { return false };
    scramble(salt, code) == stored
}

/// Opens everything up until GetRekt closes.
pub fn unlock(app: &AppHandle, code: &str) -> bool {
    let right = matches(app, code);
    if right {
        KNOWN.store(true, Ordering::Relaxed);
        show_all(&load(app).folders);
        crate::logs::info("locked folders unlocked");
    }
    right
}

/// Puts them away again without waiting for a restart.
pub fn relock() {
    show_none();
    if KNOWN.swap(false, Ordering::Relaxed) {
        crate::logs::info("locked folders put away again");
    }
}

/// Sets the code, or changes it. Changing one needs the old one first. An empty new code clears it
/// and shows everything again, because a lock nobody can open is just lost clips.
pub fn set_code(app: &AppHandle, current: &str, next: &str) -> Result<(), String> {
    let mut locks = load(app);
    if !locks.code.is_empty() && !matches(app, current) {
        return Err("That isn't the current code".into());
    }
    if !next.is_empty() && next.chars().count() < 4 {
        return Err("Use at least four characters".into());
    }

    let had = !locks.code.is_empty();
    locks.code = match next.is_empty() {
        true => String::new(),
        false => scramble(&uuid::Uuid::new_v4().to_string(), next),
    };
    if locks.code.is_empty() {
        for folder in locks.folders.clone() {
            hide_in_explorer(app, &folder, false);
        }
        locks.folders.clear();
    }
    let folders = locks.folders.clone();
    store(app, locks)?;
    KNOWN.store(true, Ordering::Relaxed);
    show_all(&folders);
    crate::logs::info(match (had, next.is_empty()) {
        (_, true) => "the folder code was removed",
        (true, false) => "the folder code was changed",
        (false, false) => "a folder code was set",
    });
    Ok(())
}

/// Locks a folder, or unlocks it. Needs the code to have been entered, so nobody can quietly
/// unlock a folder without knowing it.
pub fn set_locked(app: &AppHandle, folder: &str, locked: bool) -> Result<(), String> {
    let mut locks = load(app);
    if locks.code.is_empty() {
        return Err("Set a code first, in Settings".into());
    }
    if !is_open() {
        return Err("Unlock first".into());
    }
    locks.folders.retain(|one| !one.eq_ignore_ascii_case(folder));
    if locked {
        locks.folders.push(folder.to_string());
    }
    store(app, locks)?;
    // Locking something puts it away there and then. Unlocking shows it, obviously.
    {
        let mut showing = SHOWING.lock().unwrap_or_else(|e| e.into_inner());
        let showing = showing.get_or_insert_with(Default::default);
        match locked {
            true => showing.remove(&folder.to_lowercase()),
            false => showing.insert(folder.to_lowercase()),
        };
    }
    hide_in_explorer(app, folder, locked);
    crate::logs::info(format!("{folder} is now {}", if locked { "locked" } else { "unlocked" }));
    Ok(())
}

/// The folders this hides, for the settings list.
pub fn folders(app: &AppHandle) -> Vec<String> {
    load(app).folders
}

/// Whether locked folders are marked hidden in Explorer too, and changing that.
pub fn hides_in_explorer(app: &AppHandle) -> bool {
    load(app).hide_in_explorer
}

pub fn set_hide_in_explorer(app: &AppHandle, on: bool) -> Result<(), String> {
    let mut locks = load(app);
    locks.hide_in_explorer = on;
    let folders = locks.folders.clone();
    store(app, locks)?;
    for folder in folders {
        hide_in_explorer(app, &folder, on);
    }
    Ok(())
}

/// Marks the folder hidden in Explorer as well, when that's turned on. Explorer still shows it to
/// anyone who has "show hidden files" ticked, which plenty of people do.
fn hide_in_explorer(app: &AppHandle, folder: &str, hidden: bool) {
    if !load(app).hide_in_explorer && hidden {
        return;
    }
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{
        GetFileAttributesW, SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_FLAGS_AND_ATTRIBUTES,
    };

    let homes = [crate::screenshot::folder(app), crate::library::recordings_dir(app)];
    for path in homes.into_iter().flatten().map(|dir| dir.join(folder)).filter(|path| path.is_dir()) {
        let path = HSTRING::from(path.as_os_str());
        unsafe {
            let now = GetFileAttributesW(&path);
            if now == u32::MAX {
                continue;
            }
            let next = match hidden {
                true => now | FILE_ATTRIBUTE_HIDDEN.0,
                false => now & !FILE_ATTRIBUTE_HIDDEN.0,
            };
            let _ = SetFileAttributesW(&path, FILE_FLAGS_AND_ATTRIBUTES(next));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_code_scrambles_the_same_way_and_a_different_one_doesnt() {
        let mine = scramble("salt", "1234");
        assert_eq!(mine, scramble("salt", "1234"));
        assert_ne!(mine, scramble("salt", "1235"));
        // The same code under a different salt looks nothing like it, so two people who pick the
        // same code don't have the same thing stored.
        assert_ne!(mine, scramble("other", "1234"));
    }

    #[test]
    fn the_code_itself_is_never_in_what_gets_stored() {
        let stored = scramble("salt", "hunter2");
        assert!(!stored.contains("hunter2"));
        assert!(stored.starts_with("salt$"));
    }
}

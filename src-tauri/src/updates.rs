//! Self-updates for tester builds.
//!
//! Releases are published on the public `heyjeay/getrekt_public` GitHub repo: the NSIS installer
//! plus a signed `latest.json` manifest (see `scripts/release.mjs`). The app checks that manifest,
//! and installing downloads the new installer, verifies its signature against the public key in
//! `tauri.conf.json`, runs it silently-with-progress and relaunches.

use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::config::debug_log;
use crate::recorder::Recorder;
use crate::replay::ReplayService;
use crate::share::ShareService;
use crate::sounds::{self, Sound};

pub const PROGRESS_EVENT: &str = "updater://progress";
pub const STATUS_EVENT: &str = "updater://status";

/// First automatic check, once startup (splash, capture, sharing) has settled.
const FIRST_CHECK: Duration = Duration::from_secs(8);
/// Automatic re-checks while the app runs, in the tray too.
pub const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);

#[derive(Default)]
pub struct Updates {
    pending: Mutex<Option<Update>>,
    /// The version the update chime last played for, so re-checks every 30 minutes stay quiet.
    announced: Mutex<Option<String>>,
    status: Mutex<UpdateStatus>,
}

/// What Settings shows: the update waiting (if any) and when the automatic checks run.
#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub available: Option<UpdateInfo>,
    /// Unix ms of the last finished check.
    pub last_checked: Option<i64>,
    /// Unix ms of the next automatic check.
    pub next_check: Option<i64>,
    pub checking: bool,
    pub error: Option<String>,
}

fn unix_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn publish(app: &AppHandle, change: impl FnOnce(&mut UpdateStatus)) {
    let status = {
        let updates = app.state::<Updates>();
        let mut status = updates.status.lock().unwrap();
        change(&mut status);
        status.clone()
    };
    let _ = app.emit(STATUS_EVENT, status);
}

pub fn status(app: &AppHandle) -> UpdateStatus {
    app.state::<Updates>().status.lock().unwrap().clone()
}

/// Checks shortly after launch and then every 30 minutes for the app's lifetime.
pub fn start_schedule(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut wait = FIRST_CHECK;
        loop {
            publish(&app, |s| s.next_check = Some(unix_ms() + wait.as_millis() as i64));
            tokio::time::sleep(wait).await;
            // Errors (offline, GitHub hiccup) are already in the status; just try again next time.
            let _ = check(&app).await;
            wait = CHECK_EVERY;
        }
    });
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current: String,
    pub version: String,
    /// Release notes (markdown) from the manifest.
    pub notes: Option<String>,
    pub date: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub downloaded: u64,
    pub total: Option<u64>,
    /// "downloading" or "installing".
    pub phase: &'static str,
}

/// Asks the release manifest whether a newer version exists, and remembers it for `install`.
pub async fn check(app: &AppHandle) -> Result<Option<UpdateInfo>, String> {
    publish(app, |s| s.checking = true);
    let result = match app.updater() {
        Ok(updater) => updater.check().await.map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let update = match result {
        Ok(update) => update,
        Err(e) => {
            publish(app, |s| {
                s.checking = false;
                s.error = Some(e.clone());
            });
            return Err(e);
        }
    };
    let info = update.as_ref().map(|u| UpdateInfo {
        current: u.current_version.clone(),
        version: u.version.clone(),
        notes: u.body.clone(),
        date: u.date.map(|d| d.to_string()),
    });
    debug_log!("update check: {info:?}");
    let updates = app.state::<Updates>();
    if let Some(info) = &info {
        let mut announced = updates.announced.lock().unwrap();
        if announced.as_deref() != Some(info.version.as_str()) {
            *announced = Some(info.version.clone());
            sounds::play(app, Sound::Update);
        }
    }
    *updates.pending.lock().unwrap() = update;
    publish(app, |s| {
        s.checking = false;
        s.error = None;
        s.available = info.clone();
        s.last_checked = Some(unix_ms());
    });
    Ok(info)
}

/// Downloads and installs the update found by the last `check`, then relaunches.
pub async fn install(app: &AppHandle) -> Result<(), String> {
    let update = app.state::<Updates>().pending.lock().unwrap().clone().ok_or("No update to install. Check again.")?;

    let mut downloaded = 0u64;
    let mut reported = 0u64;
    let bytes = update
        .download(
            |chunk, total| {
                downloaded += chunk as u64;
                // About every 1% (or 512 KB when the size is unknown); per-chunk events would flood the UI.
                let step = total.map_or(512 * 1024, |t| (t / 100).max(1));
                if downloaded - reported >= step || total == Some(downloaded) {
                    reported = downloaded;
                    let _ = app.emit(PROGRESS_EVENT, Progress { downloaded, total, phase: "downloading" });
                }
            },
            || {
                let _ = app.emit(PROGRESS_EVENT, Progress { downloaded: 0, total: None, phase: "installing" });
            },
        )
        .await
        .map_err(|e| format!("Download failed: {e}"))?;

    // The installer replaces the exe and ends this process: finish anything that writes files first.
    let recorder = app.state::<Recorder>();
    if recorder.is_active() {
        let _ = recorder.stop(app);
    }
    app.state::<ReplayService>().shutdown();
    app.state::<ShareService>().shutdown().await;

    update.install(bytes).map_err(|e| format!("Install failed: {e}"))?;
    app.restart();
}

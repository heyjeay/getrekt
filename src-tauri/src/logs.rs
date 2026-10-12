//! The app log testers can send in: important events and every error, always on (unlike
//! `debug_log!`, which is for verbose development output). Kept small and private by design:
//! no tokens, no webhook links, no window titles of non-games, nothing heard by the voice command.
//!
//! Lives in `%LOCALAPPDATA%\gg.getrekt.app\logs\getrekt.log`, rolling over to `getrekt.old.log`
//! past 2 MB, so there's always the current session and some history.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use tauri::{AppHandle, Manager};

const MAX_BYTES: u64 = 2 * 1024 * 1024;

struct Log {
    dir: PathBuf,
    file: Option<File>,
    written: u64,
}

static LOG: OnceLock<Mutex<Log>> = OnceLock::new();

/// Opens the log (rolling it over if it's grown), writes a session header and catches panics.
pub fn init(app: &AppHandle) {
    let Ok(dir) = app.path().app_local_data_dir().map(|d| d.join("logs")) else { return };
    let _ = std::fs::create_dir_all(&dir);
    let mut log = Log { dir, file: None, written: 0 };
    log.open();
    let _ = LOG.set(Mutex::new(log));

    info(format!(
        "GetRekt {} started on Windows ({}), {} logical CPUs",
        app.package_info().version,
        std::env::consts::ARCH,
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0)
    ));

    // With `panic = "abort"` a crash leaves nothing behind; this writes where it happened first.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        error(format!("crash on thread {thread}: {panic}"));
        previous(panic);
    }));
}

impl Log {
    fn path(&self) -> PathBuf {
        self.dir.join("getrekt.log")
    }

    fn open(&mut self) {
        let path = self.path();
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
            let _ = std::fs::rename(&path, self.dir.join("getrekt.old.log"));
        }
        self.file = OpenOptions::new().create(true).append(true).open(&path).ok();
        self.written = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    }

    fn write(&mut self, level: &str, message: &str) {
        let line = format!("{} {level:<5} {}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"), message.replace('\n', " | "));
        if let Some(file) = self.file.as_mut() {
            let _ = file.write_all(line.as_bytes());
            self.written += line.len() as u64;
        }
        if self.written > MAX_BYTES {
            self.file = None;
            self.open();
        }
        if crate::config::DEBUG {
            print!("[getrekt] {line}");
        }
    }
}

fn write(level: &str, message: &str) {
    if let Some(log) = LOG.get() {
        // A poisoned lock (a crash mid-write) still has a usable file.
        let mut log = log.lock().unwrap_or_else(|e| e.into_inner());
        log.write(level, message);
    }
}

pub fn info(message: impl AsRef<str>) {
    write("INFO", message.as_ref());
}

pub fn warn(message: impl AsRef<str>) {
    write("WARN", message.as_ref());
}

pub fn error(message: impl AsRef<str>) {
    write("ERROR", message.as_ref());
}

/// Snapshots kept at once; each is about a megabyte.
const MAX_SNAPSHOTS: usize = 3;

/// Writes a minidump of this process (every thread's stack) next to the log, for something that's
/// stuck right now: a snapshot after the fact shows a healthy app. Keeps the newest few, and
/// returns the file, or None if Windows wouldn't write it.
pub fn snapshot(label: &str) -> Option<PathBuf> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Diagnostics::Debug::{MiniDumpWithThreadInfo, MiniDumpWithUnloadedModules, MiniDumpWriteDump, MINIDUMP_TYPE};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};

    let dir = dir()?;
    let path = dir.join(format!("{label}-{}.dmp", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")));
    let file = std::fs::File::create(&path).ok()?;
    let kind = MINIDUMP_TYPE(MiniDumpWithThreadInfo.0 | MiniDumpWithUnloadedModules.0);
    let written =
        unsafe { MiniDumpWriteDump(GetCurrentProcess(), GetCurrentProcessId(), HANDLE(file.as_raw_handle()), kind, None, None, None) };
    drop(file);
    if let Err(e) = written {
        warn(format!("couldn't take a thread snapshot: {e}"));
        let _ = std::fs::remove_file(&path);
        return None;
    }
    let mut old = snapshots(&dir);
    while old.len() > MAX_SNAPSHOTS {
        let _ = std::fs::remove_file(old.remove(0));
    }
    Some(path)
}

/// Snapshot files, oldest first (the names sort by time).
fn snapshots(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "dmp"))
        .collect();
    found.sort();
    found
}

/// Where the logs are, for "Open logs folder".
pub fn dir() -> Option<PathBuf> {
    LOG.get().map(|log| log.lock().unwrap_or_else(|e| e.into_inner()).dir.clone())
}

/// Bundles a support report on the Desktop: app and setup details (without anything private) plus
/// the last two log files. Returns where it was saved.
pub fn export(app: &AppHandle, details: &str) -> Result<PathBuf, String> {
    let dir = dir().ok_or("Logging isn't running")?;
    let desktop = app.path().desktop_dir().map_err(|e| e.to_string())?;
    let out = desktop.join(format!("GetRekt log {}.txt", chrono::Local::now().format("%Y-%m-%d %H-%M-%S")));

    let mut report = String::new();
    report.push_str(&format!("GetRekt {} support log\nSaved {}\n\n", app.package_info().version, chrono::Local::now().format("%Y-%m-%d %H:%M:%S")));
    report.push_str(details.trim());
    report.push_str("\n\n");
    let taken = snapshots(&dir);
    if !taken.is_empty() {
        report.push_str("Thread snapshots, in the same folder as the log (send these too if asked):\n");
        for path in &taken {
            report.push_str(&format!("  {}\n", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
        }
        report.push('\n');
    }
    for name in ["getrekt.old.log", "getrekt.log"] {
        if let Ok(text) = std::fs::read_to_string(dir.join(name)) {
            report.push_str(&format!("===== {name} =====\n{text}\n"));
        }
    }
    std::fs::write(&out, report).map_err(|e| format!("Couldn't save the log: {e}"))?;
    info(format!("support log exported ({})", out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_is_written_and_old_ones_are_cleared() {
        let dir = std::env::temp_dir().join(format!("getrekt-snapshot-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let _ = LOG.set(Mutex::new(Log { dir: dir.clone(), file: None, written: 0 }));
        // Older snapshots from earlier sessions.
        for day in 1..=4 {
            std::fs::write(dir.join(format!("slow-reclip-2026-01-0{day}_00-00-00.dmp")), b"old").unwrap();
        }

        let taken = snapshot("slow-reclip").expect("Windows wrote the snapshot");
        assert!(std::fs::metadata(&taken).unwrap().len() > 10_000, "a real minidump, with thread stacks");
        let left = snapshots(&dir);
        assert_eq!(left.len(), MAX_SNAPSHOTS);
        assert_eq!(left.last(), Some(&taken), "the new one is kept, the oldest go");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

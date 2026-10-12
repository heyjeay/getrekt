use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOOWNERZORDER, SWP_SHOWWINDOW,
};

use crate::config::{self, debug_log};
use crate::settings::SettingsStore;

pub const LABEL: &str = "island";
const SHOWN_EVENT: &str = "island://shown";
const HIDE_EVENT: &str = "island://hide";

/// Length of the island's rise-out animation; the window is hidden once it has played.
const HIDE_ANIMATION_MS: u64 = 520;
/// While the island is up it re-claims the top of the z-order this often. Other always-on-top
/// windows (overlays, the game itself, other apps' popups) that activate later land above it otherwise.
const RAISE_EVERY_MS: u64 = 250;

/// Bumped on every show; a pending hide only fires if nothing re-showed the island since.
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// Set while the rise-out animation plays, so a peek arriving mid-exit drops the island back in.
static HIDING: AtomicBool = AtomicBool::new(false);
/// Where the current recording is, so pause/resume peeks land on the same monitor.
static ANCHOR: Mutex<Option<(i32, i32)>> = Mutex::new(None);

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL)
}

/// Top-centre of the monitor containing `anchor` (the recorded window or display), else the primary.
/// The window sits flush with the top edge; the gap above the pill lives inside the window so the
/// drop-in animation falls from the real edge of the screen rather than from an invisible line.
fn place(win: &WebviewWindow, anchor: Option<(i32, i32)>) -> tauri::Result<()> {
    let containing = match anchor {
        Some((ax, ay)) => win.available_monitors()?.into_iter().find(|m| {
            let (p, s) = (m.position(), m.size());
            ax >= p.x && ay >= p.y && ax < p.x + s.width as i32 && ay < p.y + s.height as i32
        }),
        None => None,
    };
    let Some(monitor) = containing.or(win.primary_monitor()?) else { return Ok(()) };

    let size = win.outer_size()?;
    let area = monitor.work_area();
    let x = area.position.x + (area.size.width as i32 - size.width as i32) / 2;
    let target = PhysicalPosition::new(x, area.position.y);
    if win.outer_position().is_ok_and(|current| current == target) {
        return Ok(());
    }
    win.set_position(target)
}

/// Puts the island above every other always-on-top window without taking focus from the game.
/// `alwaysOnTop` alone only makes it topmost; among topmost windows the most recently raised wins.
fn raise(app: &AppHandle) {
    let handle = app.clone();
    // On the UI thread, so it lands after the queued show().
    let _ = app.run_on_main_thread(move || {
        let Some(win) = window(&handle) else { return };
        // Re-centre with the settled size: the first show on a scaled monitor (e.g. 125%) resizes the
        // window after it was placed, which left it off to one side.
        let anchor = *ANCHOR.lock().unwrap();
        if let Err(e) = place(&win, anchor) {
            debug_log!("island re-place failed: {e}");
        }
        let Ok(hwnd) = win.hwnd() else { return };
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW;
        if let Err(e) = unsafe { SetWindowPos(HWND(hwnd.0), Some(HWND_TOPMOST), 0, 0, 0, 0, flags) } {
            debug_log!("island raise failed: {e}");
        }
    });
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    if let Some(win) = window(app) {
        // Hidden until the first peek; nothing to draw.
        crate::rendering::set_active(&win, false);
        // Belt and braces with tauri.conf.json: keep the island out of every recording.
        win.set_content_protected(true)?;
    }
    Ok(())
}

/// Shows the island, then tucks it away after `visible_ms` so it doesn't sit over the game.
/// `anchor` updates the remembered position; `None` reuses the last one.
pub fn peek(app: &AppHandle, anchor: Option<(i32, i32)>, visible_ms: u64) {
    if !app.state::<SettingsStore>().get(app).show_island {
        return;
    }
    let Some(win) = window(app) else { return };

    let anchor = {
        let mut stored = ANCHOR.lock().unwrap();
        if anchor.is_some() {
            *stored = anchor;
        }
        *stored
    };
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;

    let was_visible = win.is_visible().unwrap_or(false);
    crate::rendering::set_active(&win, true);
    if let Err(e) = place(&win, anchor).and_then(|_| win.show()) {
        crate::logs::warn(format!("island show failed: {e}"));
        return;
    }
    raise(app);
    let was_hiding = HIDING.swap(false, Ordering::SeqCst);
    if !was_visible || was_hiding {
        // Replays the drop-in, which otherwise only runs on first mount.
        let _ = app.emit_to(LABEL, SHOWN_EVENT, ());
    }

    let app = app.clone();
    std::thread::spawn(move || {
        // Stay on top for the whole peek; a newer peek takes over this job.
        let mut waited = 0;
        while waited < visible_ms {
            let step = RAISE_EVERY_MS.min(visible_ms - waited);
            std::thread::sleep(Duration::from_millis(step));
            waited += step;
            if GENERATION.load(Ordering::SeqCst) != generation {
                return;
            }
            raise(&app);
        }
        // Let the island rubber-band away before the window disappears under it.
        HIDING.store(true, Ordering::SeqCst);
        let _ = app.emit_to(LABEL, HIDE_EVENT, ());
        std::thread::sleep(Duration::from_millis(HIDE_ANIMATION_MS));
        if GENERATION.load(Ordering::SeqCst) == generation && HIDING.swap(false, Ordering::SeqCst) {
            if let Some(win) = window(&app) {
                let _ = win.hide();
                crate::rendering::set_active(&win, false);
            }
        }
    });
}

/// For recording state changes (start, pause, resume).
pub fn peek_status(app: &AppHandle, anchor: Option<(i32, i32)>) {
    peek(app, anchor, config::ISLAND_PEEK_MS);
}

/// For "finished" and "failed", which don't need to linger as long. `anchor` is for results that
/// didn't come from a recording (an instant replay save), so they show where the game is.
pub fn peek_result(app: &AppHandle, anchor: Option<(i32, i32)>) {
    peek(app, anchor, config::FINISHED_LINGER_MS);
}

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow};

use crate::config::{self, debug_log};
use crate::settings::SettingsStore;

pub const LABEL: &str = "island";
const SHOWN_EVENT: &str = "island://shown";
const HIDE_EVENT: &str = "island://hide";

/// Length of the island's rise-out animation; the window is hidden once it has played.
const HIDE_ANIMATION_MS: u64 = 520;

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
    win.set_position(PhysicalPosition::new(x, area.position.y))
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    if let Some(win) = window(app) {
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
    if let Err(e) = place(&win, anchor).and_then(|_| win.show()) {
        debug_log!("island show failed: {e}");
        return;
    }
    let was_hiding = HIDING.swap(false, Ordering::SeqCst);
    if !was_visible || was_hiding {
        // Replays the drop-in, which otherwise only runs on first mount.
        let _ = app.emit_to(LABEL, SHOWN_EVENT, ());
    }

    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(visible_ms));
        if GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        // Let the island rubber-band away before the window disappears under it.
        HIDING.store(true, Ordering::SeqCst);
        let _ = app.emit_to(LABEL, HIDE_EVENT, ());
        std::thread::sleep(Duration::from_millis(HIDE_ANIMATION_MS));
        if GENERATION.load(Ordering::SeqCst) == generation && HIDING.swap(false, Ordering::SeqCst) {
            if let Some(win) = window(&app) {
                let _ = win.hide();
            }
        }
    });
}

/// For recording state changes (start, pause, resume).
pub fn peek_status(app: &AppHandle, anchor: Option<(i32, i32)>) {
    peek(app, anchor, config::ISLAND_PEEK_MS);
}

/// For "finished" and "failed", which don't need to linger as long.
pub fn peek_result(app: &AppHandle) {
    peek(app, None, config::FINISHED_LINGER_MS);
}

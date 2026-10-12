//! Stops WebView2 from drawing windows nobody can see.
//!
//! Hiding a Tauri window (to the tray, or the island between peeks) or minimizing it doesn't tell
//! WebView2, which keeps compositing every frame. With an endless CSS animation on screen (the
//! breathing Reclip icon) that cost about a third of a CPU core at 240 Hz while GetRekt sat in the
//! tray. Marking the controller invisible makes the page `document.hidden`, which pauses animations
//! and requestAnimationFrame and lets Chromium stop producing frames. Scripts and events still run.

use tauri::{Runtime, WebviewWindow};


/// Turns drawing for `window`'s webview on or off. Cheap, and safe to repeat.
pub fn set_active<R: Runtime>(window: &WebviewWindow<R>, active: bool) {
    let label = window.label().to_string();
    let result = window.with_webview(move |webview| unsafe {
        if let Err(e) = webview.controller().SetIsVisible(active) {
            crate::logs::warn(format!("{label}: SetIsVisible({active}) failed: {e}"));
        }
    });
    if let Err(e) = result {
        crate::logs::warn(format!("rendering toggle failed: {e}"));
    }
}

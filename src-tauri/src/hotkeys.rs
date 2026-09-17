use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::config::debug_log;
use crate::settings::Hotkeys;

pub enum Action {
    ToggleRecording,
    TogglePause,
}

fn parse(label: &str, value: &str) -> Result<Shortcut, String> {
    value.parse::<Shortcut>().map_err(|e| format!("{label} hotkey \"{value}\" isn't valid: {e}"))
}

fn parsed(hotkeys: &Hotkeys) -> Result<(Shortcut, Shortcut), String> {
    let record = parse("Record", &hotkeys.record)?;
    let pause = parse("Pause", &hotkeys.pause)?;
    if record == pause {
        return Err("Record and pause need different hotkeys".into());
    }
    Ok((record, pause))
}

/// Swaps the registered global hotkeys. Leaves nothing registered if the new set fails,
/// so callers should re-apply the previous set on error.
pub fn apply(app: &AppHandle, hotkeys: &Hotkeys) -> Result<(), String> {
    let (record, pause) = parsed(hotkeys)?;
    let manager = app.global_shortcut();
    manager.unregister_all().map_err(|e| e.to_string())?;
    for (label, shortcut) in [("Record", record), ("Pause", pause)] {
        manager
            .register(shortcut)
            .map_err(|e| format!("{label} hotkey is already taken by another app ({e})"))?;
    }
    debug_log!("hotkeys registered: {} / {}", hotkeys.record, hotkeys.pause);
    Ok(())
}

pub fn action_for(hotkeys: &Hotkeys, pressed: &Shortcut) -> Option<Action> {
    let (record, pause) = parsed(hotkeys).ok()?;
    if *pressed == record {
        Some(Action::ToggleRecording)
    } else if *pressed == pause {
        Some(Action::TogglePause)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_parse_and_differ() {
        let (record, pause) = parsed(&Hotkeys::default()).unwrap();
        assert_ne!(record, pause);
    }

    #[test]
    fn accepts_settings_page_format() {
        // HotkeyInput sends modifiers plus KeyboardEvent.code.
        for combo in ["Ctrl+KeyR", "Alt+Shift+Digit1", "Super+F9", "Ctrl+Alt+Backquote"] {
            assert!(parse("test", combo).is_ok(), "{combo} should parse");
        }
        assert!(parsed(&Hotkeys { record: "F4".into(), pause: "F4".into() }).is_err());
    }
}

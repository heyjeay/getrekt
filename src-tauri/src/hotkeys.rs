use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::config::debug_log;
use crate::settings::Hotkeys;

pub enum Action {
    SaveReplay,
    ToggleRecording,
    TogglePause,
    /// Screenshot of what's being recorded.
    Shot,
    /// Screenshot of a dragged-out area.
    ShotRegion,
    /// Screenshot of the whole screen.
    ShotScreen,
    /// Turn recording off, or back on.
    ToggleRecordingAllowed,
}

fn parse(label: &str, value: &str) -> Result<Shortcut, String> {
    value.parse::<Shortcut>().map_err(|e| format!("{label} hotkey \"{value}\" isn't valid: {e}"))
}

fn parsed(hotkeys: &Hotkeys) -> Result<Vec<(Action, &'static str, Shortcut)>, String> {
    // A blank key is one the user switched off, so it registers nothing.
    let wanted = [
        (Action::SaveReplay, "Reclip", &hotkeys.replay),
        (Action::ToggleRecording, "Record", &hotkeys.record),
        (Action::TogglePause, "Pause", &hotkeys.pause),
        (Action::Shot, "Screenshot", &hotkeys.shot),
        (Action::ShotRegion, "Screenshot area", &hotkeys.shot_region),
        (Action::ShotScreen, "Screenshot screen", &hotkeys.shot_screen),
        (Action::ToggleRecordingAllowed, "Recording switch", &hotkeys.recording_switch),
    ];
    let mut keys = Vec::new();
    for (action, label, value) in wanted {
        // Blank means the user switched it off, and Print Screen is watched for by the key hook:
        // registering it as well would do nothing, since Windows' hook gets there first.
        if value.trim().is_empty() || crate::keyhook::handles(value) {
            continue;
        }
        keys.push((action, label, parse(label, value)?));
    }
    for (i, (_, a, key_a)) in keys.iter().enumerate() {
        if let Some((_, b, _)) = keys[i + 1..].iter().find(|(_, _, key_b)| key_b == key_a) {
            return Err(format!("{a} and {b} need different hotkeys"));
        }
    }
    Ok(keys)
}

/// Swaps the registered global hotkeys. Leaves nothing registered if the new set fails,
/// so callers should re-apply the previous set on error.
pub fn apply(app: &AppHandle, hotkeys: &Hotkeys) -> Result<(), String> {
    let keys = parsed(hotkeys)?;
    let manager = app.global_shortcut();
    manager.unregister_all().map_err(|e| e.to_string())?;
    for (_, label, shortcut) in keys {
        manager
            .register(shortcut)
            .map_err(|e| format!("{label} hotkey is already taken by another app ({e})"))?;
    }
    debug_log!(
        "hotkeys: replay {} / record {} / pause {} / shot {} / region {} / screen {}",
        hotkeys.replay,
        hotkeys.record,
        hotkeys.pause,
        hotkeys.shot,
        hotkeys.shot_region,
        hotkeys.shot_screen
    );
    debug_log!("recording switch {}", hotkeys.recording_switch);
    Ok(())
}

pub fn action_for(hotkeys: &Hotkeys, pressed: &Shortcut) -> Option<Action> {
    parsed(hotkeys).ok()?.into_iter().find(|(_, _, key)| key == pressed).map(|(action, _, _)| action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_parse_and_differ() {
        assert!(parsed(&Hotkeys::default()).is_ok());
    }

    #[test]
    fn accepts_settings_page_format() {
        // HotkeyInput sends modifiers plus KeyboardEvent.code.
        for combo in ["Ctrl+KeyR", "Alt+Shift+Digit1", "Super+F9", "Ctrl+Alt+Backquote"] {
            assert!(parse("test", combo).is_ok(), "{combo} should parse");
        }
        let clash = Hotkeys { replay: "F4".into(), pause: "F4".into(), ..Default::default() };
        assert!(parsed(&clash).is_err());
    }

    #[test]
    fn print_screen_and_its_friends_parse() {
        for combo in ["PrintScreen", "Shift+PrintScreen", "Ctrl+PrintScreen"] {
            assert!(parse("test", combo).is_ok(), "{combo} should parse");
        }
    }

    #[test]
    fn print_screen_is_left_to_the_key_hook() {
        let keys = parsed(&Hotkeys::default()).expect("the defaults are fine");
        assert_eq!(keys.len(), 4, "Reclip, Record, Pause and the recording switch; the rest are Print Screen");
    }

    #[test]
    fn a_blank_key_is_switched_off_rather_than_wrong() {
        let off = Hotkeys { shot: String::new(), shot_region: String::new(), shot_screen: String::new(), ..Default::default() };
        let keys = parsed(&off).expect("blank keys are fine");
        assert_eq!(keys.len(), 4, "Reclip, Record, Pause and the recording switch");

        // And the switch itself can be turned off like any other key.
        let no_switch = Hotkeys { recording_switch: String::new(), ..off };
        assert_eq!(parsed(&no_switch).expect("still fine").len(), 3);
    }
}

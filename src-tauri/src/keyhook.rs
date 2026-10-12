//! Catching Print Screen before Windows does.
//!
//! Windows 11 routes Print Screen to its Snipping Tool with a low-level keyboard hook, which runs
//! before any app's registered hotkey. Turning that off in the registry only applies to a fresh
//! sign-in, so on the machine it's set on today the key keeps going to Windows: the hook passes it
//! to the foreground app's hotkey, which is why GetRekt only saw it while GetRekt itself was in
//! front.
//!
//! A hook of our own gets called first, because hooks run newest first. It keeps the key for
//! GetRekt and lets everything else through untouched.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;

use tauri::AppHandle;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_SNAPSHOT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
};

use crate::screenshot::Kind;
use crate::settings::Hotkeys;

/// Which modifiers a Print Screen shortcut wants, and what it takes a picture of.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Combo {
    ctrl: bool,
    shift: bool,
    alt: bool,
    win: bool,
}

/// The shortcuts this hook is watching for, set when the keys change.
static WANTED: Mutex<Vec<(Combo, Kind)>> = Mutex::new(Vec::new());
static HOOK: AtomicIsize = AtomicIsize::new(0);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static SENDER: Mutex<Option<Sender<Kind>>> = Mutex::new(None);

/// Reads "Shift+PrintScreen" and friends. `None` for anything that isn't a Print Screen shortcut,
/// which the ordinary hotkey registration handles instead.
pub fn combo_of(value: &str) -> Option<Combo> {
    let mut combo = Combo::default();
    let mut has_key = false;
    for part in value.split('+').map(str::trim).filter(|part| !part.is_empty()) {
        match part.to_lowercase().as_str() {
            "ctrl" | "control" => combo.ctrl = true,
            "shift" => combo.shift = true,
            "alt" | "option" => combo.alt = true,
            "super" | "win" | "meta" | "cmd" => combo.win = true,
            "printscreen" | "prtsc" | "snapshot" => has_key = true,
            // Anything else means it's not a plain Print Screen shortcut.
            _ => return None,
        }
    }
    has_key.then_some(combo)
}

/// Whether this shortcut is one the hook takes care of, so it isn't registered the usual way too.
pub fn handles(value: &str) -> bool {
    combo_of(value).is_some()
}

/// Points the hook at the current keys. Installs it the first time one of them needs Print Screen,
/// and takes it away again when none do.
pub fn apply(app: &AppHandle, hotkeys: &Hotkeys) {
    let wanted: Vec<(Combo, Kind)> = [
        (&hotkeys.shot, Kind::Source),
        (&hotkeys.shot_region, Kind::Region),
        (&hotkeys.shot_screen, Kind::Screen),
    ]
    .into_iter()
    .filter_map(|(value, kind)| combo_of(value).map(|combo| (combo, kind)))
    .collect();

    let needed = !wanted.is_empty();
    *WANTED.lock().unwrap() = wanted;
    if needed {
        install(app);
    } else {
        remove();
    }
}

fn install(app: &AppHandle) {
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    // Taking the shot waits for a frame, far too long to hold up every key the PC sees.
    let (sender, shots) = mpsc::channel::<Kind>();
    *SENDER.lock().unwrap() = Some(sender);
    let worker = app.clone();
    let _ = std::thread::Builder::new().name("shot-hotkey".into()).spawn(move || {
        while let Ok(kind) = shots.recv() {
            crate::logs::info("Print Screen pressed");
            if let Err(e) = crate::screenshot::take(&worker, kind) {
                crate::screenshot::trouble(&worker, e);
            }
        }
    });

    // A low-level hook belongs to a thread with a message loop: the app's main one.
    let _ = app.run_on_main_thread(|| unsafe {
        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(watch), None, 0) {
            Ok(hook) => {
                HOOK.store(hook.0 as isize, Ordering::SeqCst);
                crate::logs::info("watching for Print Screen ahead of Windows");
            }
            Err(e) => {
                INSTALLED.store(false, Ordering::SeqCst);
                crate::logs::warn(format!("couldn't watch for Print Screen: {e}"));
            }
        }
    });
}

fn remove() {
    if !INSTALLED.swap(false, Ordering::SeqCst) {
        return;
    }
    *SENDER.lock().unwrap() = None;
    let hook = HOOK.swap(0, Ordering::SeqCst);
    if hook != 0 {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(hook as *mut _));
        }
    }
}

fn held(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
}

/// Runs for every key the PC sees, so it does as little as possible: anything that isn't Print
/// Screen goes straight on to whoever is next in the chain.
unsafe extern "system" fn watch(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 && (message.0 as u32 == WM_KEYDOWN || message.0 as u32 == WM_SYSKEYDOWN) {
        let key = unsafe { &*(data.0 as *const KBDLLHOOKSTRUCT) };
        if key.vkCode == VK_SNAPSHOT.0 as u32 {
            let pressed = Combo {
                ctrl: held(VK_CONTROL),
                shift: held(VK_SHIFT),
                alt: held(VK_MENU),
                win: held(VK_LWIN) || held(VK_RWIN),
            };
            if let Some((_, kind)) = WANTED.lock().unwrap().iter().find(|(combo, _)| *combo == pressed) {
                if let Some(sender) = SENDER.lock().unwrap().as_ref() {
                    let _ = sender.send(*kind);
                }
                // Swallowed: Windows' own hook never sees it, so the Snipping Tool stays shut.
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, message, data) }
}

#[cfg(test)]
mod tests {
    use super::{combo_of, handles, Combo};

    #[test]
    fn reads_the_print_screen_shortcuts() {
        assert_eq!(combo_of("PrintScreen"), Some(Combo::default()));
        assert_eq!(combo_of("Shift+PrintScreen"), Some(Combo { shift: true, ..Default::default() }));
        assert_eq!(combo_of("Ctrl+PrintScreen"), Some(Combo { ctrl: true, ..Default::default() }));
        assert_eq!(combo_of("Ctrl+Shift+PrintScreen"), Some(Combo { ctrl: true, shift: true, ..Default::default() }));
    }

    #[test]
    fn leaves_every_other_key_to_the_usual_registration() {
        for other in ["F4", "Shift+F1", "Ctrl+KeyR", "", "Alt+Digit1", "PrintScreen+F1"] {
            assert!(!handles(other), "{other} isn't the hook's business");
        }
    }
}

//! Bringing GetRekt's window to the front, which Windows will not simply let a program do.
//!
//! Only whoever the user last interacted with may put a window in front; anything else is refused
//! and the taskbar button flashes instead. That rule is what made GetRekt look broken when it was
//! started with Windows: clicking it in the taskbar or the tray un-minimized the window behind
//! whatever was already there, so from the user's side nothing happened at all.
//!
//! Two things are needed. A copy launched from the taskbar hands its own right to come forward to
//! the copy already running, because Windows grants that right to the program the user just
//! started. And a tray click, where there is no second copy to hand anything over, borrows the
//! foreground window's input queue for the moment it takes to raise ours — the long-standing way
//! of asking for this honestly rather than hammering `SetForegroundWindow` and hoping.
//!
//! There is a third problem, and it is the one that made GetRekt look dead after a restart. Hotkeys
//! have to keep working in games that run as administrator, so GetRekt is started at login by a
//! scheduled task with the same rights. Windows then refuses to let an ordinary program send it any
//! window message at all — including the one the single-instance plugin uses to say "somebody
//! clicked the icon, show yourself". The message went nowhere and so did the window. A named event
//! is the one kind of door that can be left open across that boundary: nothing travels through it
//! but the knock, and all the knock can ask for is the window.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, MAX_PATH, WAIT_OBJECT_0};
use windows::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Threading::{CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, SetForegroundWindow,
    ShowWindow, SW_RESTORE, SW_SHOW,
};

/// Restores `hwnd` and puts it in front, as far as Windows will allow.
///
/// `SW_RESTORE` rather than a plain show: a minimized window told merely to show stays minimized,
/// which is most of why the tray felt dead.
pub fn bring_to_front(hwnd: HWND) {
    unsafe {
        let was_minimized = IsIconic(hwnd).as_bool();
        let _ = ShowWindow(hwnd, if was_minimized { SW_RESTORE } else { SW_SHOW });

        if SetForegroundWindow(hwnd).as_bool() {
            crate::config::debug_log!("window raised (was {})", if was_minimized { "minimized" } else { "hidden or behind" });
            return;
        }

        // Refused. Attach to whatever is in front: while two threads share an input queue they
        // count as one for this rule, so the same call is then allowed.
        let front = GetForegroundWindow();
        if front.is_invalid() {
            return;
        }
        let theirs = GetWindowThreadProcessId(front, None);
        let ours = GetCurrentThreadId();
        if theirs == 0 || theirs == ours {
            return;
        }
        if AttachThreadInput(theirs, ours, true).as_bool() {
            let _ = BringWindowToTop(hwnd);
            let raised = SetForegroundWindow(hwnd).as_bool();
            // Detached whatever happened: leaving two input queues joined would tie our window's
            // keyboard focus to theirs.
            let _ = AttachThreadInput(theirs, ours, false);
            if !raised {
                crate::logs::warn("Windows wouldn't bring the window to the front, even attached");
            }
        } else {
            crate::logs::warn("couldn't borrow the foreground window's input queue to come forward");
        }
    }
}

/// Hands this copy's right to come forward to the one already running, then it is free to exit.
///
/// Called by a second copy — someone clicking the taskbar icon while GetRekt is already in the
/// tray. Windows lets the program the user just launched put a window in front, and lets it pass
/// that right to another process by id, which is exactly the situation here.
pub fn hand_over_to_the_running_copy() {
    let Some(running) = another_copy() else { return };
    // The right to come forward goes first, so the window is in front rather than behind by the
    // time anyone looks. If Windows says no, the copy already running still has the input-queue
    // route in `bring_to_front`.
    unsafe {
        let _ = AllowSetForegroundWindow(running);
    }
    // Then the knock, which works even when that copy is running as administrator and this one
    // isn't. The single-instance plugin's own message doesn't, which is the bug this is for.
    knock();
}

/// The process id of another GetRekt, if one is already running. Matched on the executable's name
/// rather than a window, so it doesn't depend on how the window happens to be set up.
fn another_copy() -> Option<u32> {
    let ours = unsafe { GetCurrentProcessId() };
    let mine = std::env::current_exe().ok()?;
    let name = mine.file_name()?.to_string_lossy().to_lowercase();

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(MAX_PATH as usize);
                let theirs = String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase();
                if theirs == name && entry.th32ProcessID != ours {
                    found = Some(entry.th32ProcessID);
                    break;
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snapshot);
        found
    }
}

/// What a second copy knocks on. In the global namespace so it is found whatever session or
/// rights the copy doing the knocking happens to have.
const SHOW_EVENT: &str = "Global\\GetRekt.ShowWindow";

/// Everyone may open it, and the low label lets a program with fewer rights than ours through —
/// which is the whole point, since ours may be the one started as administrator. Nothing passes
/// through it in either direction: setting it asks for the window and can ask for nothing else.
const OPEN_TO_ANY_COPY: &str = "D:(A;;0x1F0003;;;WD)S:(ML;;NW;;;LW)";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Waits, for as long as GetRekt runs, for another copy to ask for the window.
///
/// `show` is called on whatever thread this waits on, so it should hand itself to the main thread.
pub fn listen_for_knocks<F: Fn() + Send + 'static>(show: F) {
    std::thread::spawn(move || {
        let Some(event) = open_door() else { return };
        loop {
            if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                crate::logs::warn("stopped listening for other copies");
                return;
            }
            crate::logs::info("another copy asked for the window");
            show();
        }
    });
}

/// Creates the event with a descriptor that lets any copy of GetRekt reach it.
fn open_door() -> Option<HANDLE> {
    unsafe {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(wide(OPEN_TO_ANY_COPY).as_ptr()),
            1,
            &mut descriptor,
            None,
        )
        .is_err()
        {
            crate::logs::warn("couldn't describe who may ask for the window");
            return None;
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        // Auto-resetting: each knock wakes the wait once and clears itself.
        let event = CreateEventW(Some(&attributes), false, false, PCWSTR(wide(SHOW_EVENT).as_ptr()));
        let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(descriptor.0)));
        match event {
            Ok(event) => Some(event),
            Err(e) => {
                crate::logs::warn(format!("couldn't listen for other copies: {e}"));
                None
            }
        }
    }
}

/// Knocks. True if a copy was listening, which means this one has nothing left to do.
fn knock() -> bool {
    unsafe {
        let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(wide(SHOW_EVENT).as_ptr())) else {
            return false;
        };
        let asked = SetEvent(event).is_ok();
        let _ = CloseHandle(event);
        asked
    }
}

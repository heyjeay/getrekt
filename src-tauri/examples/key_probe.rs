//! Which ways of catching a keypress still work while a game running as administrator is in front.
//!
//! Windows keeps a normal program from seeing input meant for one with more privileges, which is
//! why a screenshot key can go dead in some games. There are three ways to listen, and they aren't
//! all blocked the same way, so this listens all three ways at once and says which ones heard you.
//!
//! Run: `cargo run --release --example key_probe`, then click on the game (or Task Manager, which
//! also runs as administrator) and press Print Screen, F8, and a few other keys.

use std::sync::atomic::{AtomicU32, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::core::PWSTR;
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenElevation, TokenIntegrityLevel, TOKEN_ELEVATION,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_NOREPEAT};
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK, RID_INPUT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId,
    RegisterClassW, SetWindowsHookExW, TranslateMessage, HHOOK, KBDLLHOOKSTRUCT, MSG, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_HOTKEY, WM_INPUT, WM_KEYDOWN, WM_SYSKEYDOWN, WNDCLASSW, WH_KEYBOARD_LL,
};

/// Keys that arrived while a window with more privileges than us was in front. These are the only
/// numbers that matter: anything else is the easy case, which was never in doubt.
static HOOK_SAW: AtomicU32 = AtomicU32::new(0);
static RAW_SAW: AtomicU32 = AtomicU32::new(0);
static HOTKEY_SAW: AtomicU32 = AtomicU32::new(0);

/// A process's integrity level: 0x2000 is an ordinary program, 0x3000 is one running as
/// administrator, 0x4000 is Windows itself. This is the thing that decides whether input reaches
/// us, so it's read properly rather than guessed at from whether a handle opens.
fn integrity(pid: u32) -> u32 {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            // Not even allowed to look: assume it's above us, which is the case that matters.
            return u32::MAX;
        };
        let mut token = Default::default();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_err() {
            return u32::MAX;
        }
        let mut size = 0u32;
        let _ = GetTokenInformation(token, TokenIntegrityLevel, None, 0, &mut size);
        if size == 0 {
            return u32::MAX;
        }
        let mut buffer = vec![0u8; size as usize];
        if GetTokenInformation(token, TokenIntegrityLevel, Some(buffer.as_mut_ptr().cast()), size, &mut size).is_err() {
            return u32::MAX;
        }
        let label = &*(buffer.as_ptr() as *const TOKEN_MANDATORY_LABEL);
        let count = *GetSidSubAuthorityCount(label.Label.Sid);
        if count == 0 {
            return u32::MAX;
        }
        *GetSidSubAuthority(label.Label.Sid, (count - 1) as u32)
    }
}

/// Our own level, worked out once.
fn ours() -> u32 {
    static OURS: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *OURS.get_or_init(|| integrity(std::process::id()))
}

fn front_pid() -> u32 {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        pid
    }
}

/// Whether the window in front belongs to something Windows is keeping us away from.
fn above_us() -> bool {
    integrity(front_pid()) > ours()
}

/// Counts one, and says so, only for keys pressed while something above us had the screen.
fn tally(how: &str, key: u32, counter: &AtomicU32) {
    if above_us() {
        counter.fetch_add(1, Ordering::Relaxed);
        println!("  [{how}] key {key:#04x}  front: {}", in_front());
    }
}

/// Is GetRekt itself running? Its own Print Screen handling would eat the key first.
fn getrekt_running() -> bool {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut walking = Process32FirstW(snapshot, &mut entry).is_ok();
        while walking {
            let name = String::from_utf16_lossy(&entry.szExeFile);
            if name.trim_end_matches('\0').eq_ignore_ascii_case("getrekt.exe") {
                return true;
            }
            walking = Process32NextW(snapshot, &mut entry).is_ok();
        }
    }
    false
}

/// Whether this probe is itself running as administrator. Run from an admin window it would see
/// everything no matter what, and the test would prove nothing.
fn we_are_admin() -> bool {
    unsafe {
        let mut token = Default::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut raised = TOKEN_ELEVATION::default();
        let mut size = 0u32;
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut raised).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
        .is_ok()
            && raised.TokenIsElevated != 0
    }
}

/// What's in front, and whether it's running with more privileges than this probe. A window we
/// can't read the token of is one Windows is keeping us away from, which is the whole problem.
fn in_front() -> String {
    unsafe {
        let window = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return format!("pid {pid} ADMIN (can't even open it)");
        };
        let mut name = [0u16; 260];
        let mut length = name.len() as u32;
        let exe = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut length)
            .is_ok()
            .then(|| String::from_utf16_lossy(&name[..length as usize]))
            .unwrap_or_default();
        let exe = exe.rsplit('\\').next().unwrap_or("?").to_string();
        let level = integrity(pid);
        let said = match level {
            u32::MAX => "ADMIN: above us, can't even look".to_string(),
            _ if level > ours() => format!("ADMIN: above us (level {level:#x} vs ours {:#x})", ours()),
            _ => format!("same level as us ({level:#x})"),
        };
        format!("{exe} [{said}]")
    }
}

unsafe extern "system" fn watch(code: i32, which: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 && (which.0 as u32 == WM_KEYDOWN || which.0 as u32 == WM_SYSKEYDOWN) {
        let key = unsafe { &*(data.0 as *const KBDLLHOOKSTRUCT) };
        tally("hook]  ", key.vkCode, &HOOK_SAW);
    }
    unsafe { CallNextHookEx(None, code, which, data) }
}

unsafe extern "system" fn proc(window: HWND, message: u32, which: WPARAM, data: LPARAM) -> LRESULT {
    match message {
        WM_INPUT => {
            let mut raw = RAWINPUT::default();
            let mut size = size_of::<RAWINPUT>() as u32;
            let got = unsafe {
                GetRawInputData(
                    HRAWINPUT(data.0 as *mut _),
                    RID_INPUT,
                    Some((&raw mut raw).cast()),
                    &mut size,
                    size_of::<RAWINPUTHEADER>() as u32,
                )
            };
            // 1 is the keyboard. (0 is the mouse, which is not what this is listening for.)
            if got != u32::MAX && raw.header.dwType == 1 {
                let key = unsafe { raw.data.keyboard };
                // Only the press, not the release.
                if key.Message == WM_KEYDOWN || key.Message == WM_SYSKEYDOWN {
                    tally("raw]   ", key.VKey as u32, &RAW_SAW);
                }
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            tally("hotkey]", if which.0 == 2 { 0x2C } else { 0x77 }, &HOTKEY_SAW);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, which, data) },
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Started from an administrator window it would see everything and prove nothing, so it hands
    // itself to Explorer, which starts things the way a double-click does: as a normal program.
    if we_are_admin() {
        println!("This was started as administrator, which would make the test meaningless.");
        println!("Starting again as a normal program in a new window. This one can be closed.");
        let me = std::env::current_exe()?;
        std::process::Command::new("explorer.exe").arg(me).spawn()?;
        std::thread::sleep(std::time::Duration::from_millis(400));
        return Ok(());
    }

    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: w!("GetRektKeyProbe"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("GetRektKeyProbe"),
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;

        // 1. A low-level hook: what GetRekt uses for Print Screen today.
        let hook: HHOOK = SetWindowsHookExW(WH_KEYBOARD_LL, Some(watch), None, 0)?;
        println!("hook installed: {}", !hook.is_invalid());

        // 2. Raw input with a sink, which is fed by the keyboard stack rather than the message path.
        let keyboard = RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x06,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: window,
        };
        let raw_ok = RegisterRawInputDevices(&[keyboard], size_of::<RAWINPUTDEVICE>() as u32).is_ok();
        println!("raw input registered: {raw_ok}");

        // 3. System hotkeys, which is what GetRekt's other keys use. Print Screen is registered this
        // way too, because if that works where the hook doesn't, it's the fix on its own.
        let f8_ok = RegisterHotKey(Some(window), 1, MOD_NOREPEAT, 0x77).is_ok();
        let print_ok = RegisterHotKey(Some(window), 2, MOD_NOREPEAT, 0x2C).is_ok();
        println!("hotkey F8 registered: {f8_ok}, Print Screen registered: {print_ok}");

        println!("\nthis probe runs at level {:#x} (0x2000 is ordinary, 0x3000 is as administrator)", ours());
        if getrekt_running() {
            println!("\n!! GetRekt is running. Close it first or it will swallow Print Screen before this sees it.\n");
        }
        println!("\nWhat to do:");
        println!("  1. Open Task Manager (Ctrl+Shift+Esc). It runs as administrator, so no game needed.");
        println!("  2. Click on it, and press Print Screen four or five times.");
        println!("  3. Come back here. This window writes the answer out on its own.\n");
        println!("Only keys pressed while something above us is in front are counted; everything else is");
        println!("the easy case. Waiting...\n");

        // Narrates what it sees, so nobody has to guess whether the test actually happened.
        std::thread::spawn(|| {
            let mut said = String::new();
            let mut counts = (0, 0, 0);
            loop {
                std::thread::sleep(std::time::Duration::from_millis(600));
                let now = in_front();
                if now != said {
                    said = now.clone();
                    println!("front: {now}{}", if above_us() { "   <- this is the one that matters" } else { "" });
                }
                let seen = (
                    HOOK_SAW.load(Ordering::Relaxed),
                    RAW_SAW.load(Ordering::Relaxed),
                    HOTKEY_SAW.load(Ordering::Relaxed),
                );
                if seen != counts {
                    counts = seen;
                    println!(
                        "\n  == while an ADMIN window was in front:  hook {}  |  raw {}  |  hotkey {}\n",
                        seen.0, seen.1, seen.2
                    );
                }
            }
        });

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

//! Running as administrator, and knowing when we need to be.
//!
//! Windows sorts every program into a level and won't let a lower one see input meant for a higher
//! one. Games that launch as administrator, which most of the ones with anticheat do, therefore
//! swallow GetRekt's keys whole: not the keyboard hook, not raw input, not even a system hotkey.
//! Nothing gets through. The only way in is to be at the same level, so this works out where we
//! stand and can start GetRekt again with the privileges it needs.

use tauri::AppHandle;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};

/// What Windows calls an ordinary program.
const MEDIUM: u32 = 0x2000;
/// What it calls one running as administrator.
const HIGH: u32 = 0x3000;
/// Couldn't be read, which only happens for something further up than us.
const UNKNOWN: u32 = u32::MAX;

/// A process's integrity level. This, not the account, is what decides whether input reaches us.
pub fn level_of(pid: u32) -> u32 {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return UNKNOWN;
        };
        let mut token = Default::default();
        let opened = OpenProcessToken(process, TOKEN_QUERY, &mut token).is_ok();
        let _ = CloseHandle(process);
        if !opened {
            return UNKNOWN;
        }

        let mut size = 0u32;
        let _ = GetTokenInformation(token, TokenIntegrityLevel, None, 0, &mut size);
        let mut level = UNKNOWN;
        if size > 0 {
            let mut buffer = vec![0u8; size as usize];
            if GetTokenInformation(token, TokenIntegrityLevel, Some(buffer.as_mut_ptr().cast()), size, &mut size).is_ok() {
                let label = &*(buffer.as_ptr() as *const TOKEN_MANDATORY_LABEL);
                let count = *GetSidSubAuthorityCount(label.Label.Sid);
                if count > 0 {
                    level = *GetSidSubAuthority(label.Label.Sid, (count - 1) as u32);
                }
            }
        }
        let _ = CloseHandle(token);
        level
    }
}

/// Our own level, worked out once.
pub fn ours() -> u32 {
    static OURS: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *OURS.get_or_init(|| {
        let level = level_of(std::process::id());
        if level == UNKNOWN {
            MEDIUM
        } else {
            level
        }
    })
}

/// Whether GetRekt is running as administrator.
pub fn as_admin() -> bool {
    ours() >= HIGH
}

/// Whether this process is somewhere our keys can't follow.
pub fn above_us(pid: u32) -> bool {
    level_of(pid) > ours()
}

/// Starts GetRekt again with administrator rights and bows out. The new one waits for this one to
/// go before it starts properly, because only one GetRekt runs at a time.
pub fn restart_as_admin(app: &AppHandle) -> Result<(), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    if as_admin() {
        return Err("GetRekt is already running as administrator".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let file = HSTRING::from(exe.as_os_str());
    let wait = HSTRING::from(format!("{AFTER_ARG} {}", std::process::id()));

    crate::logs::info("restarting as administrator");
    let result = unsafe {
        ShellExecuteW(
            None,
            windows::core::w!("runas"),
            PCWSTR(file.as_ptr()),
            PCWSTR(wait.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // Anything up to 32 is one of the old error codes rather than a handle.
    if result.0 as usize <= 32 {
        crate::logs::warn("the administrator restart was turned down");
        return Err("Windows didn't allow that. Nothing has changed.".into());
    }
    app.exit(0);
    Ok(())
}

/// The argument the new copy is started with, naming the one it has to outlive.
pub const AFTER_ARG: &str = "--after";

/// Waits for the GetRekt that asked for this restart to close, so the two don't trip over each
/// other. Gives up after a moment rather than hanging about.
pub fn wait_for_the_old_one() {
    let Some(pid) = std::env::args().skip_while(|arg| arg != AFTER_ARG).nth(1).and_then(|pid| pid.parse::<u32>().ok()) else {
        return;
    };
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return };
        let _ = WaitForSingleObject(process, 10_000);
        let _ = CloseHandle(process);
    }
}

/// Starting with Windows as administrator, which an ordinary startup entry can't do: that one
/// would start GetRekt as a normal program and the keys would be deaf again. A scheduled task can,
/// and unlike a UAC prompt at every sign-in, it asks once, here, while we already have the rights.
pub mod task {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const NAME: &str = "GetRekt Startup";
    /// No console window flashing up behind the app.
    const QUIET: u32 = 0x0800_0000;

    fn run(args: &[&str]) -> Result<bool, String> {
        Command::new("schtasks.exe")
            .args(args)
            .creation_flags(QUIET)
            .output()
            .map(|out| out.status.success())
            .map_err(|e| e.to_string())
    }

    pub fn exists() -> bool {
        run(&["/Query", "/TN", NAME]).unwrap_or(false)
    }

    pub fn create() -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let command = format!("\"{}\" {}", exe.display(), crate::lib_autostart_arg());
        let made = run(&["/Create", "/TN", NAME, "/TR", &command, "/SC", "ONLOGON", "/RL", "HIGHEST", "/F"])?;
        match made {
            true => {
                crate::logs::info("start with Windows is set up as an administrator task");
                Ok(())
            }
            false => Err("Windows wouldn't set up the startup task".into()),
        }
    }

    pub fn remove() {
        if exists() && run(&["/Delete", "/TN", NAME, "/F"]).unwrap_or(false) {
            crate::logs::info("the administrator startup task was removed");
        }
    }
}

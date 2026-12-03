//! Finds things worth recording: displays, windows, and which of those windows are games.

use std::ffi::c_void;

use serde::Serialize;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowRect, IsIconic};
use windows_capture::monitor::Monitor;
use windows_capture::window::Window;

use crate::config::debug_log;
use crate::settings::CaptureTarget;

/// Install folders used by game stores. Launchers living in the same trees are excluded below.
const GAME_DIRS: &[&str] = &[
    r"\steamapps\common\",
    r"\epic games\",
    r"\riot games\",
    r"\xboxgames\",
    r"\ea games\",
    r"\electronic arts\",
    r"\ubisoft game launcher\games\",
    r"\gog galaxy\games\",
    r"\rockstar games\",
    r"\fivem.app\",
    r"\roblox\versions\",
    r"\call of duty\",
    r"\overwatch\",
];

const LAUNCHER_DIRS: &[&str] = &[r"\epic games\launcher\", r"\riot client\", r"\rockstar games\launcher\"];

const GAME_EXES: &[&str] = &[
    "gta5.exe",
    "gta5_enhanced.exe",
    "cs2.exe",
    "r5apex.exe",
    "r5apex_dx12.exe",
    "overwatch.exe",
    "league of legends.exe",
    "rocketleague.exe",
    "dota2.exe",
    "robloxplayerbeta.exe",
    "vrchat.exe",
    "rainbowsix.exe",
    "cod.exe",
    "destiny2.exe",
    "eldenring.exe",
    "minecraft.windows.exe",
    "osu!.exe",
];

/// Unreal shipping builds and FiveM's game process are games no matter where they're installed.
const GAME_SUFFIXES: &[&str] = &["-win64-shipping.exe", "-wingdk-shipping.exe", "_gtaprocess.exe"];

/// Apps that often run fullscreen but aren't games.
const NON_GAMES: &[&str] = &[
    "explorer.exe",
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "vivaldi.exe",
    "brave.exe",
    "opera.exe",
    "discord.exe",
    "code.exe",
    "devenv.exe",
    "obs64.exe",
    "spotify.exe",
    "vlc.exe",
    "powerpnt.exe",
    "windowsterminal.exe",
    "steamwebhelper.exe",
    "epicgameslauncher.exe",
    "applicationframehost.exe",
    "getrekt.exe",
];

/// Shell surfaces that show up as "windows" but are never worth recording.
const HIDDEN_PROCESSES: &[&str] = &[
    "textinputhost.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "lockapp.exe",
    "nvidia overlay.exe",
    "gamebar.exe",
    "widgets.exe",
];

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// "display" or "window".
    pub kind: &'static str,
    pub title: String,
    /// Exe file name for windows, device name for displays.
    pub process: String,
    pub index: Option<usize>,
    pub is_game: bool,
    pub primary: bool,
    pub minimized: bool,
    pub width: u32,
    pub height: u32,
}

struct WindowInfo {
    window: Window,
    title: String,
    process: String,
    pid: u32,
    rect: RECT,
    looks: Looks,
    fullscreen: bool,
    minimized: bool,
}

impl WindowInfo {
    /// Whether the picker should offer this under Games. Starting a buffer takes more than this.
    fn is_game(&self) -> bool {
        self.looks != Looks::App
    }

    fn area(&self) -> i64 {
        (self.rect.right - self.rect.left) as i64 * (self.rect.bottom - self.rect.top) as i64
    }

    fn source(&self) -> Source {
        Source {
            kind: "window",
            title: self.title.clone(),
            process: self.process.clone(),
            index: None,
            is_game: self.is_game(),
            primary: false,
            minimized: self.minimized,
            width: (self.rect.right - self.rect.left).max(0) as u32,
            height: (self.rect.bottom - self.rect.top).max(0) as u32,
        }
    }
}

pub enum Item {
    Window(Window),
    Display(Monitor),
}

/// A concrete thing to record, resolved from the user's [`CaptureTarget`].
pub struct Resolved {
    pub item: Item,
    /// Identifies the capture target, so the replay buffer can tell when Auto switched games.
    pub key: String,
    pub label: String,
    pub is_game: bool,
    /// Process to take audio from when recording app audio only.
    pub pid: Option<u32>,
    /// Screen point used to put the island on the same monitor as the recording.
    pub anchor: (i32, i32),
}

pub(crate) fn exe_path(pid: u32) -> Option<String> {
    unsafe {
        // Limited access works on anti-cheat protected games where PROCESS_VM_READ is denied.
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(handle);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

fn monitor_rect(monitor: HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(monitor, &mut info).as_bool().then_some(info.rcMonitor) }
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let result = unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, size_of::<u32>() as u32)
    };
    result.is_ok() && cloaked != 0
}

/// What a window looks like.
///
/// `Known` is a game we can name, from its exe or from where it's installed. `Fullscreen` only
/// fills a screen, which is just as true of a chat app parked on a second monitor, so on its own
/// it isn't evidence of much: see `detect_game` for what it takes to act on it. Being wrong here
/// is expensive, because Auto buffers whatever it decides is a game and a buffer is a hardware
/// H.264 encoder running at 60fps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Looks {
    Known,
    Fullscreen,
    App,
}

fn classify(path: &str, process: &str, title: &str, fullscreen: bool) -> Looks {
    let path = path.to_lowercase();
    if NON_GAMES.contains(&process) || LAUNCHER_DIRS.iter().any(|d| path.contains(d)) {
        return Looks::App;
    }
    if GAME_EXES.contains(&process)
        || GAME_SUFFIXES.iter().any(|s| process.ends_with(s))
        || GAME_DIRS.iter().any(|d| path.contains(d))
        || (process == "javaw.exe" && title.starts_with("Minecraft"))
    {
        return Looks::Known;
    }
    match fullscreen {
        true => Looks::Fullscreen,
        false => Looks::App,
    }
}

fn inspect(window: Window, own_pid: u32) -> Option<WindowInfo> {
    let hwnd = HWND(window.as_raw_hwnd());
    let title = window.title().ok()?.trim().to_string();
    if title.is_empty() || title == "Program Manager" || is_cloaked(hwnd) {
        return None;
    }
    let pid = window.process_id().ok()?;
    if pid == own_pid {
        return None;
    }

    let path = exe_path(pid).unwrap_or_default();
    let process = path.rsplit('\\').next().unwrap_or_default().to_lowercase();
    if HIDDEN_PROCESSES.contains(&process.as_str()) {
        return None;
    }

    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect).ok()? };
    let minimized = unsafe { IsIconic(hwnd).as_bool() };
    if !minimized && (rect.right - rect.left < 160 || rect.bottom - rect.top < 120) {
        return None;
    }

    let fullscreen = !minimized
        && monitor_rect(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }).is_some_and(|m| {
            rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
        });
    let looks = classify(&path, &process, &title, fullscreen);

    Some(WindowInfo { window, title, process, pid, rect, looks, fullscreen, minimized })
}

fn windows() -> Vec<WindowInfo> {
    let own_pid = std::process::id();
    Window::enumerate().unwrap_or_default().into_iter().filter_map(|w| inspect(w, own_pid)).collect()
}

fn displays() -> Vec<Source> {
    let primary = Monitor::primary().ok().and_then(|m| m.device_name().ok());
    Monitor::enumerate()
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(i, m)| {
            let device = m.device_name().unwrap_or_default();
            Source {
                kind: "display",
                title: format!("Display {}", i + 1),
                primary: primary.as_deref() == Some(device.as_str()),
                process: device,
                index: Some(i + 1),
                is_game: false,
                minimized: false,
                width: m.width().unwrap_or(0),
                height: m.height().unwrap_or(0),
            }
        })
        .collect()
}

/// Everything the picker can offer: displays first, then games, then other windows.
pub fn list() -> Vec<Source> {
    let mut wins: Vec<Source> = windows().iter().map(WindowInfo::source).collect();
    wins.sort_by(|a, b| b.is_game.cmp(&a.is_game).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    let mut all = displays();
    all.extend(wins);
    all
}

/// Best game to record right now: the foreground game, else the biggest visible one.
///
/// A window that looks like a game only because it fills a screen has to be the foreground one to
/// count. Otherwise a fullscreen app left on a second monitor — a chat client, a dashboard, a
/// browser that isn't on the list — reads as a game for as long as it's open, and Auto buffers it
/// at 60fps for a Reclip nobody is ever going to take. Named games are exempt: alt-tabbing out of
/// one for a moment shouldn't drop the buffer on the fight you're in.
fn detect_game(wins: Vec<WindowInfo>) -> Option<WindowInfo> {
    let foreground = unsafe { GetForegroundWindow() };
    let mut games: Vec<WindowInfo> = wins
        .into_iter()
        .filter(|w| {
            w.is_game() && !w.minimized && (w.looks == Looks::Known || w.window.as_raw_hwnd() == foreground.0)
        })
        .collect();
    if let Some(i) = games.iter().position(|w| w.window.as_raw_hwnd() == foreground.0) {
        return Some(games.swap_remove(i));
    }
    games.sort_by(|a, b| b.fullscreen.cmp(&a.fullscreen).then(b.area().cmp(&a.area())));
    games.into_iter().next()
}

/// What Auto mode would record if capture started now.
/// A window that's open right now and running as administrator, which Windows won't let our keys
/// through from. Games first: those are the ones somebody is pressing a screenshot key in.
pub fn elevated_app() -> Option<String> {
    let mut open: Vec<WindowInfo> = windows().into_iter().filter(|w| !w.minimized).collect();
    open.sort_by_key(|w| !w.is_game());
    open.into_iter()
        .find(|w| crate::elevation::above_us(w.pid))
        // The exe's name rather than the window title, which is what the logs use as well.
        .map(|w| w.process.trim_end_matches(".exe").to_string())
}

pub fn detect() -> Option<Source> {
    detect_game(windows()).map(|w| w.source())
}

fn from_window(info: WindowInfo) -> Resolved {
    let r = info.rect;
    // Read before the fields below move out of `info`.
    let is_game = info.is_game();
    Resolved {
        key: format!("window:{:?}", info.window.as_raw_hwnd()),
        item: Item::Window(info.window),
        label: info.title,
        is_game,
        pid: Some(info.pid),
        anchor: ((r.left + r.right) / 2, (r.top + r.bottom) / 2),
    }
}

fn from_display(monitor: Monitor, index: Option<usize>) -> Result<Resolved, String> {
    let rect = monitor_rect(HMONITOR(monitor.as_raw_hmonitor())).unwrap_or_default();
    let label = match index {
        Some(i) => format!("Display {i}"),
        None => "Desktop".into(),
    };
    Ok(Resolved {
        key: format!("display:{}", monitor.device_name().unwrap_or_default()),
        item: Item::Display(monitor),
        label,
        is_game: false,
        pid: None,
        anchor: ((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2),
    })
}

pub fn resolve(target: &CaptureTarget) -> Result<Resolved, String> {
    let resolved = match target {
        CaptureTarget::Auto => match detect_game(windows()) {
            Some(game) => Ok(from_window(game)),
            None => from_display(Monitor::primary().map_err(|e| e.to_string())?, None),
        },
        CaptureTarget::Display { index } => {
            let monitor = Monitor::from_index(*index).or_else(|_| Monitor::primary()).map_err(|e| e.to_string())?;
            from_display(monitor, Some(*index))
        }
        CaptureTarget::Window { process, title } => {
            let process = process.to_lowercase();
            let mut matches: Vec<WindowInfo> = windows().into_iter().filter(|w| w.process == process).collect();
            if matches.is_empty() {
                return Err(format!("{title} isn't running"));
            }
            // Same title first, then anything not minimized (games often change their title).
            matches.sort_by_key(|w| (w.title != *title, w.minimized));
            Ok(from_window(matches.remove(0)))
        }
    }?;
    debug_log!("resolved capture target: {} (game: {})", resolved.label, resolved.is_game);
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Auto buffers whatever this calls a game, so the line between "a game" and "an app that
    /// happens to fill a screen" is what keeps a hardware encoder from running all day.
    #[test]
    fn a_fullscreen_app_is_not_a_game_the_way_a_named_one_is() {
        // Named outright, wherever it is and whatever shape its window is.
        assert_eq!(classify(r"d:\games\gta5.exe", "gta5.exe", "GTA V", false), Looks::Known);
        assert_eq!(
            classify(r"c:\program files\steam\steamapps\common\x\x.exe", "x.exe", "X", false),
            Looks::Known,
        );
        assert_eq!(classify(r"c:\x\thing-win64-shipping.exe", "thing-win64-shipping.exe", "Thing", false), Looks::Known);
        assert_eq!(classify(r"c:\java\javaw.exe", "javaw.exe", "Minecraft 1.20", false), Looks::Known);

        // On the list of things that fill a screen without being games.
        assert_eq!(classify(r"c:\chrome\chrome.exe", "chrome.exe", "YouTube", true), Looks::App);
        // A launcher inside a game publisher's folder is still a launcher.
        assert_eq!(
            classify(r"c:\program files\epic games\launcher\x.exe", "x.exe", "Epic", true),
            Looks::App,
        );

        // The case that had GetRekt encoding a chat window at 60fps: fullscreen, unlisted, and so
        // indistinguishable from an unknown game by its window alone. `detect_game` is what draws
        // the line, by asking whether it's the window being used.
        assert_eq!(classify(r"c:\users\me\appdata\local\claude\claude.exe", "claude.exe", "Claude", true), Looks::Fullscreen);
        assert_eq!(classify(r"d:\itch\unknown.exe", "unknown.exe", "Some Indie Game", true), Looks::Fullscreen);

        // Windowed and unlisted is just an app.
        assert_eq!(classify(r"c:\x\notepad.exe", "notepad.exe", "notes.txt", false), Looks::App);
    }
}

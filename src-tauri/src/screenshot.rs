//! Screenshots. Print Screen takes whatever GetRekt is set to record, Shift+Print Screen drags out
//! a region and Ctrl+Print Screen takes the screen the mouse is on.
//!
//! Frames come from Windows Graphics Capture, the same place recordings come from, so a fullscreen
//! game is captured properly instead of coming back black the way an old-fashioned screen copy
//! does. Shots are PNGs in Pictures\GetRekt and go straight on the clipboard, ready to paste into
//! Discord. A region is chosen on the frozen frame, so what you drag over is the moment you pressed
//! the key, not wherever the game has got to by the time you let go.

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::encoder::{ImageEncoder, ImageEncoderPixelFormat, ImageFormat};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::ColorFormat;

use crate::settings::{SettingsStore, ShotTarget};
use crate::sources::{self, Item};

type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub const SAVED_EVENT: &str = "shot://saved";
pub const FAILED_EVENT: &str = "shot://failed";
/// A frame is already in flight when capture starts; this is only a guard against a window that
/// never draws (a minimised game), where no frame ever arrives.
const GRAB_TIMEOUT: Duration = Duration::from_secs(3);
/// The window the region is dragged out in.
const SELECT_WINDOW: &str = "shot-select";
/// Tells the picker a new frame is waiting for it.
const REGION_EVENT: &str = "shot://region";

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// What the picker is set to: the game, a window, or a screen.
    Source,
    /// The screen the mouse is on.
    Screen,
    /// Drag out part of that screen.
    Region,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Shot {
    pub path: String,
    /// The app it came from, e.g. "TheFinals". "Screen" for a whole screen, "Region" for an area.
    pub app: String,
    pub width: u32,
    pub height: u32,
    /// Also on the clipboard, so it can be pasted straight away.
    pub copied: bool,
    /// What it's of, e.g. "Bodycam" or "Screen".
    pub source: String,
    /// The small copy, for the island and the Media grid.
    pub thumb_path: String,
}

/// One captured frame: BGRA, top row first, no padding between rows.
pub struct Grab {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
}

impl Grab {
    /// The part of the frame a region selection kept.
    fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Grab {
        let (x, y) = (x.min(self.width), y.min(self.height));
        let (width, height) = (width.min(self.width - x), height.min(self.height - y));
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for row in y..y + height {
            let start = ((row * self.width + x) * 4) as usize;
            pixels.extend_from_slice(&self.pixels[start..start + (width * 4) as usize]);
        }
        Grab { pixels, width, height }
    }

    fn png(&self) -> Result<Vec<u8>, BoxError> {
        Ok(ImageEncoder::new(ImageFormat::Png, ImageEncoderPixelFormat::Bgra8)?.encode(&self.pixels, self.width, self.height)?)
    }

    /// For the frozen frame the area picker shows, which is only there to aim at: a JPEG of the
    /// whole desktop takes a fraction of the time a PNG does, and what gets saved is cropped out of
    /// these pixels in memory rather than out of the file.
    fn jpeg(&self) -> Result<Vec<u8>, BoxError> {
        Ok(ImageEncoder::new(ImageFormat::Jpeg, ImageEncoderPixelFormat::Bgra8)?.encode(&self.pixels, self.width, self.height)?)
    }
}

/// Holds the frozen frame while a region is being dragged out on it.
#[derive(Default)]
pub struct ShotService {
    pending: Mutex<Option<Grab>>,
}

// ---------------------------------------------------------------------------------------------
// Taking one
// ---------------------------------------------------------------------------------------------

/// Takes a shot. A region returns nothing yet: the selector opens, and `finish_region` saves it.
pub fn take(app: &AppHandle, kind: Kind) -> Result<Option<Shot>, String> {
    let settings = app.state::<SettingsStore>().get(app);
    match kind {
        Kind::Source => match settings.screenshot_target {
            ShotTarget::Window => {
                let (window, name) = foreground_window()?;
                let grab = grab(Item::Window(window), settings.show_cursor, settings.screenshot_hdr)?;
                save(app, &grab, &name).map(Some)
            }
            ShotTarget::Source => {
                let resolved = sources::resolve(&settings.target)?;
                let grab = grab(resolved.item, settings.show_cursor, settings.screenshot_hdr)?;
                save(app, &grab, &resolved.label).map(Some)
            }
            ShotTarget::Screen => {
                let (monitor, _) = monitor_under_cursor()?;
                let grab = grab(Item::Display(monitor), settings.show_cursor, settings.screenshot_hdr)?;
                save(app, &grab, "Screen").map(Some)
            }
        },
        Kind::Screen => {
            let (monitor, _) = monitor_under_cursor()?;
            let grab = grab(Item::Display(monitor), settings.show_cursor, settings.screenshot_hdr)?;
            save(app, &grab, "Screen").map(Some)
        }
        Kind::Region => {
            start_region(app, settings.show_cursor, settings.screenshot_hdr)?;
            Ok(None)
        }
    }
}

/// Saves the part of the frozen frame that was dragged out, in its pixels.
pub fn finish_region(app: &AppHandle, x: u32, y: u32, width: u32, height: u32) -> Result<Shot, String> {
    let frozen = app.state::<ShotService>().pending.lock().unwrap().take().ok_or("That selection has already gone")?;
    hide_selector(app);
    if width == 0 || height == 0 {
        return Err("Nothing was selected".into());
    }
    save(app, &frozen.crop(x, y, width, height), "Region")
}

pub fn cancel_region(app: &AppHandle) {
    *app.state::<ShotService>().pending.lock().unwrap() = None;
    hide_selector(app);
}

fn start_region(app: &AppHandle, cursor: bool, hdr: bool) -> Result<(), String> {
    let started = std::time::Instant::now();
    let (frozen, origin) = grab_every_screen(cursor, hdr)?;
    let (width, height) = (frozen.width, frozen.height);
    let grabbed = started.elapsed();

    // The picker shows the frozen frame, so it has to be a file the window can load.
    let path = frozen_path(app)?;
    std::fs::write(&path, frozen.jpeg().map_err(|e| format!("Couldn't hold on to the shot: {e}"))?).map_err(|e| e.to_string())?;
    let written = started.elapsed();
    *app.state::<ShotService>().pending.lock().unwrap() = Some(frozen);

    // Building a webview takes seconds, so the picker is built once and kept, hidden, for the rest
    // of the session. From the second shot on, this is just a move and a show.
    let reused = app.get_webview_window(SELECT_WINDOW).is_some();
    let window = match app.get_webview_window(SELECT_WINDOW) {
        Some(window) => window,
        None => tauri::WebviewWindowBuilder::new(app, SELECT_WINDOW, tauri::WebviewUrl::App("index.html#/shot".into()))
            .title("Choose an area")
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .visible(false)
            .build()
            .map_err(|e| {
                cancel_region(app);
                format!("Couldn't open the area picker: {e}")
            })?,
    };
    // Physical pixels: the frame is the screens' own, whatever Windows' scaling says.
    let _ = window.set_position(tauri::PhysicalPosition::new(origin.0, origin.1));
    let _ = window.set_size(tauri::PhysicalSize::new(width, height));
    // A window that was already up has its view mounted, so it's told; a fresh one asks on mount.
    let _ = window.emit(REGION_EVENT, ());
    crate::logs::info(format!(
        "area picker up in {:?} ({}x{}: screens {:?}, frame {:?}, window {:?}{})",
        started.elapsed(),
        width,
        height,
        grabbed,
        written - grabbed,
        started.elapsed() - written,
        if reused { ", reused" } else { ", built" }
    ));
    Ok(())
}

/// What the picker is for: the frozen frame's own size, asked for on mount so it never has to work
/// it out from the window, which Windows may still be resizing.
pub fn region_frame(app: &AppHandle) -> Option<(u32, u32)> {
    app.state::<ShotService>().pending.lock().unwrap().as_ref().map(|frame| (frame.width, frame.height))
}

/// Out of the way, but still there for the next one.
fn hide_selector(app: &AppHandle) {
    let Some(window) = app.get_webview_window(SELECT_WINDOW) else { return };
    let _ = window.hide();
}


fn save(app: &AppHandle, grab: &Grab, source: &str) -> Result<Shot, String> {
    let png = grab.png().map_err(|e| format!("Couldn't make the screenshot: {e}"))?;
    let settings = app.state::<SettingsStore>().get(app);
    let name = app_name(source);
    let mut dir = folder(app)?;
    if settings.screenshot_app_folders {
        dir = dir.join(&name);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't use {}: {e}", dir.display()))?;
    let path = dir.join(format!("{name}_{}.png", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")));
    std::fs::write(&path, &png).map_err(|e| format!("Couldn't save the screenshot: {e}"))?;

    let copied = settings.screenshot_copy && to_clipboard(grab, &png).is_ok();
    crate::sounds::play(app, crate::sounds::Sound::Shot);
    crate::logs::info(format!(
        "screenshot saved: {} ({}x{} from {source}){}",
        path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(),
        grab.width,
        grab.height,
        if copied { ", copied" } else { "" }
    ));

    // Made now, from the pixels already in hand: the island shows it a moment later, and the
    // Media grid then finds it waiting instead of building it on first sight.
    let thumb = thumb_file(app, &path)
        .and_then(|to| write_thumb(grab, &to).map(|_| to))
        .inspect_err(|e| crate::logs::warn(format!("couldn't make the screenshot thumbnail: {e}")))
        .map(|to| to.to_string_lossy().into_owned())
        .unwrap_or_default();

    let shot = Shot {
        path: path.to_string_lossy().into_owned(),
        app: name,
        width: grab.width,
        height: grab.height,
        copied,
        source: source.to_string(),
        thumb_path: thumb,
    };
    let _ = app.emit(SAVED_EVENT, &shot);
    crate::island::peek_result(app, cursor_anchor());
    Ok(shot)
}

/// Where shots are kept: Pictures\GetRekt unless another folder is set.
pub fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    let settings = app.state::<SettingsStore>().get(app);
    match settings.screenshot_dir {
        Some(dir) if !dir.trim().is_empty() => Ok(PathBuf::from(dir)),
        _ => Ok(app.path().picture_dir().map_err(|e| e.to_string())?.join("GetRekt")),
    }
}

fn frozen_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("shots");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // The frame used to be kept as a PNG; it isn't worth leaving a few megabytes behind.
    let _ = std::fs::remove_file(dir.join("frozen.png"));
    Ok(dir.join("frozen.jpg"))
}

// ---------------------------------------------------------------------------------------------
// What's in the folder
// ---------------------------------------------------------------------------------------------

/// Thumbnails are this wide; the shots themselves can be 5120 across, far too much for a grid.
const THUMB_WIDTH: u32 = 480;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ShotFile {
    pub path: String,
    pub name: String,
    /// Which app it's of, from the folder it's in or the start of its name.
    pub app: String,
    pub thumb_path: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    /// Unix milliseconds, newest first in the list.
    pub taken_at: i64,
    /// Starred, the same as a clip. Screenshots are only files, so the stars live in a list of
    /// their own rather than beside each one.
    pub starred: bool,
    /// In your feed, where friends can see it. Nothing else of yours is reachable.
    pub posted: bool,
    /// What a friend's GetRekt asks for this one by. Worked out from the path, so it stays the
    /// same between runs without anything having to be written down.
    pub share_id: String,
    /// What it's called in the feed. Empty until something is typed, and the app's name is shown
    /// instead — a screenshot is worth posting without having to name it first.
    pub title: String,
    /// The line under it in the feed. Empty unless something was written.
    pub caption: String,
}

/// What somebody wrote about one screenshot. Pictures are only files, so this lives in a list of
/// its own rather than beside each one, the same as the stars and the posted flags.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Words {
    pub title: String,
    pub caption: String,
}

pub const MAX_TITLE: usize = 80;
pub const MAX_CAPTION: usize = 300;

/// Where the written-on ones are remembered.
fn words_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("shots");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("captions.json"))
}

fn all_words(app: &AppHandle) -> std::collections::HashMap<String, Words> {
    words_file(app)
        .and_then(|path| std::fs::read_to_string(path).map_err(|e| e.to_string()))
        .ok()
        .and_then(|text| serde_json::from_str::<std::collections::HashMap<String, Words>>(&text).ok())
        .map(|map| map.into_iter().map(|(path, words)| (path.to_lowercase(), words)).collect())
        .unwrap_or_default()
}

/// Names a screenshot, or clears what was written. Both are trimmed and capped: they're rendered
/// as text on a friend's PC, never as markup, but there's no reason to carry a novel either.
pub fn set_words(app: &AppHandle, path: &str, title: &str, caption: &str) -> Result<(), String> {
    let mut all = all_words(app);
    let key = path.to_lowercase();
    let words = Words {
        title: crate::share::thread::clean(title, MAX_TITLE),
        caption: crate::share::thread::clean(caption, MAX_CAPTION),
    };
    if words.title.is_empty() && words.caption.is_empty() {
        all.remove(&key);
    } else {
        all.insert(key, words);
    }
    std::fs::write(words_file(app)?, serde_json::to_string(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// The name a shot goes by to friends: short, opaque, and nothing of the path in it.
pub fn share_id(path: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(path.to_string_lossy().to_lowercase().as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Where the posted ones are remembered.
fn posted_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("shots");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("posted.json"))
}

fn posted(app: &AppHandle) -> std::collections::HashSet<String> {
    posted_file(app)
        .and_then(|path| std::fs::read_to_string(path).map_err(|e| e.to_string()))
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok())
        .map(|list| list.into_iter().map(|path| path.to_lowercase()).collect())
        .unwrap_or_default()
}

/// Puts a screenshot in your feed, or takes it back out.
pub fn set_posted(app: &AppHandle, path: &str, on: bool) -> Result<(), String> {
    let mut all = posted(app);
    let key = path.to_lowercase();
    if on {
        all.insert(key);
    } else {
        all.remove(&key);
    }
    let list: Vec<String> = all.into_iter().collect();
    std::fs::write(posted_file(app)?, serde_json::to_string(&list).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    crate::logs::info(format!(
        "screenshot {} the feed: {}",
        if on { "added to" } else { "taken out of" },
        std::path::Path::new(path).file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
    ));
    Ok(())
}

/// The ones friends are allowed to see. A locked folder is never in here.
pub fn posted_shots(app: &AppHandle) -> Vec<ShotFile> {
    list(app).unwrap_or_default().into_iter().filter(|shot| shot.posted).collect()
}

/// Finds a posted shot by the name friends know it as. Nothing else is reachable, and no part of
/// the id is ever treated as a path.
pub fn posted_by_share_id(app: &AppHandle, id: &str) -> Option<ShotFile> {
    posted_shots(app).into_iter().find(|shot| shot.share_id == id)
}

/// Where the starred screenshots are remembered.
fn stars_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("shots");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("starred.json"))
}

/// The starred ones, as lower-case paths so a drive letter's case can't lose one.
fn stars(app: &AppHandle) -> std::collections::HashSet<String> {
    stars_file(app)
        .and_then(|path| std::fs::read_to_string(path).map_err(|e| e.to_string()))
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok())
        .map(|list| list.into_iter().map(|path| path.to_lowercase()).collect())
        .unwrap_or_default()
}

/// Stars one, or takes the star off.
pub fn star(app: &AppHandle, path: &str, on: bool) -> Result<(), String> {
    let mut starred = stars(app);
    let key = path.to_lowercase();
    if on {
        starred.insert(key);
    } else {
        starred.remove(&key);
    }
    let list: Vec<String> = starred.into_iter().collect();
    std::fs::write(stars_file(app)?, serde_json::to_string(&list).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// Every screenshot, newest first, from the folder and the per-app folders inside it. Thumbnails
/// are made once and kept in the app's own folder.
pub fn list(app: &AppHandle) -> Result<Vec<ShotFile>, String> {
    let dir = folder(app)?;
    let Ok(entries) = std::fs::read_dir(&dir) else { return Ok(Vec::new()) };
    // The folder itself, then one level of app folders. Deeper is somebody else's filing.
    let files: Vec<std::fs::DirEntry> = entries
        .flatten()
        .flat_map(|entry| match entry.path().is_dir() {
            true => std::fs::read_dir(entry.path()).into_iter().flatten().flatten().collect::<Vec<_>>(),
            false => vec![entry],
        })
        .collect();
    let starred = stars(app);
    let in_feed = posted(app);
    let written = all_words(app);
    let mut shots: Vec<ShotFile> = files
        .into_iter()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png")))
        .filter_map(|entry| {
            let path = entry.path();
            let meta = entry.metadata().ok()?;
            let taken_at = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|since| since.as_millis() as i64)
                .unwrap_or_default();
            let (width, height) = size_of_png(&path).unwrap_or((0, 0));
            Some(ShotFile {
                app: app_of(&path, &dir),
                name: path.file_name()?.to_string_lossy().into_owned(),
                thumb_path: thumbnail(app, &path).unwrap_or_else(|_| path.to_string_lossy().into_owned()),
                path: path.to_string_lossy().into_owned(),
                width,
                height,
                bytes: meta.len(),
                taken_at,
                starred: starred.contains(&path.to_string_lossy().to_lowercase()),
                posted: in_feed.contains(&path.to_string_lossy().to_lowercase()),
                share_id: share_id(&path),
                title: written.get(&path.to_string_lossy().to_lowercase()).map(|w| w.title.clone()).unwrap_or_default(),
                caption: written.get(&path.to_string_lossy().to_lowercase()).map(|w| w.caption.clone()).unwrap_or_default(),
            })
        })
        .collect();
    // Folders behind the code aren't in the list at all, so nothing of theirs reaches the window.
    shots.retain(|shot| !crate::lock::hidden(app, &shot.app));
    shots.sort_by(|a, b| b.taken_at.cmp(&a.taken_at));
    Ok(shots)
}

/// A file-name-safe version of what was captured: "TheFinals", "vivaldi", "Screen".
pub(crate) fn app_name(source: &str) -> String {
    let cleaned: String = source
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-");
    match cleaned.is_empty() {
        true => "Window".into(),
        false => cleaned.chars().take(40).collect(),
    }
}

/// Which app a file on disk belongs to: the folder it sits in, or the start of its name.
fn app_of(path: &std::path::Path, root: &std::path::Path) -> String {
    if let Some(folder) = path.parent().filter(|parent| *parent != root).and_then(|parent| parent.file_name()) {
        return folder.to_string_lossy().into_owned();
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // "<app>_2026-10-02_20-18-32" — anything else (older shots) is filed under Other.
    match stem.rsplitn(3, '_').nth(2) {
        Some(name) if !name.is_empty() && name != "GetRekt" => name.to_string(),
        _ => "Other".into(),
    }
}

/// Width and height from the PNG's header, without decoding the picture.
fn size_of_png(path: &std::path::Path) -> Option<(u32, u32)> {
    let decoder = png::Decoder::new(std::fs::File::open(path).ok()?);
    let reader = decoder.read_info().ok()?;
    let info = reader.info();
    Some((info.width, info.height))
}

/// A small JPEG of a shot, made once and kept in the app's own folder.
/// Where a screenshot's small copy is kept. The app folder is part of the name, so two shots
/// taken in the same second from different games don't land on each other.
fn thumb_file(app: &AppHandle, shot: &std::path::Path) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("shots").join("thumbs");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = shot.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let parent = shot.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(dir.join(format!("{parent}-{name}.jpg")))
}

/// The small copy, made out of the pixels that were just captured rather than by reading the PNG
/// back in and decoding it, which for a screen this size is most of the work.
fn write_thumb(grab: &Grab, to: &std::path::Path) -> Result<(), String> {
    let step = (grab.width / THUMB_WIDTH).max(1);
    let (width, height) = (grab.width / step, grab.height / step);
    let mut small = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let row = (y * step * grab.width) as usize;
        for x in 0..width {
            let at = (row + (x * step) as usize) * 4;
            small.extend_from_slice(&grab.pixels[at..at + 4]);
        }
    }
    let jpeg = ImageEncoder::new(ImageFormat::Jpeg, ImageEncoderPixelFormat::Bgra8)
        .and_then(|encoder| encoder.encode(&small, width, height))
        .map_err(|e| e.to_string())?;
    std::fs::write(to, jpeg).map_err(|e| e.to_string())
}

fn thumbnail(app: &AppHandle, shot: &std::path::Path) -> Result<String, String> {
    let thumb = thumb_file(app, shot)?;
    if thumb.exists() {
        return Ok(thumb.to_string_lossy().into_owned());
    }

    let decoder = png::Decoder::new(std::fs::File::open(shot).map_err(|e| e.to_string())?);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut pixels = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err("not a screenshot GetRekt wrote".into());
    }

    // Nearest neighbour: a grid thumbnail doesn't need better, and this takes a few milliseconds.
    let step = (info.width / THUMB_WIDTH).max(1);
    let (width, height) = (info.width / step, info.height / step);
    let mut small = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let row = (y * step * info.width) as usize;
        for x in 0..width {
            let i = (row + (x * step) as usize) * 4;
            small.extend_from_slice(&pixels[i..i + 4]);
        }
    }
    let jpeg = ImageEncoder::new(ImageFormat::Jpeg, ImageEncoderPixelFormat::Rgba8)
        .and_then(|encoder| encoder.encode(&small, width, height))
        .map_err(|e| e.to_string())?;
    std::fs::write(&thumb, jpeg).map_err(|e| e.to_string())?;
    Ok(thumb.to_string_lossy().into_owned())
}

/// Deletes a shot (and its thumbnail), making sure it really is one of ours first.
pub fn delete(app: &AppHandle, path: &str) -> Result<(), String> {
    let path = std::path::PathBuf::from(path);
    let dir = folder(app)?;
    let inside = path.parent() == Some(dir.as_path()) || path.parent().and_then(|p| p.parent()) == Some(dir.as_path());
    if !inside {
        return Err("That file isn't in the screenshots folder".into());
    }
    // The Recycle Bin, the same as a deleted clip: a screenshot deleted by mistake is worth getting
    // back, and there's nowhere else it exists.
    trash::delete(&path).map_err(|e| format!("Couldn't delete it: {e}"))?;
    if let Ok(thumbs) = app.path().app_local_data_dir().map(|d| d.join("shots").join("thumbs")) {
        if let Some(name) = path.file_stem() {
            let parent = path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let _ = std::fs::remove_file(thumbs.join(format!("{parent}-{}.jpg", name.to_string_lossy())));
        }
    }
    let _ = star(app, &path.to_string_lossy(), false);
    let _ = set_posted(app, &path.to_string_lossy(), false);
    let _ = set_words(app, &path.to_string_lossy(), "", "");
    crate::share::thread::forget(app, &format!("{}{}", crate::share::thread::SHOT, share_id(&path)));
    crate::logs::info(format!("screenshot deleted: {}", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    Ok(())
}

/// Puts a saved shot back on the clipboard.
pub fn copy(path: &str) -> Result<(), String> {
    let png = std::fs::read(path).map_err(|e| format!("Couldn't read it: {e}"))?;
    let decoder = png::Decoder::new(std::io::Cursor::new(&png));
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut pixels = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
    // The clipboard wants BGRA; PNG keeps RGBA.
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    to_clipboard(&Grab { pixels, width: info.width, height: info.height }, &png)
}

// ---------------------------------------------------------------------------------------------
// Capturing a single frame
// ---------------------------------------------------------------------------------------------

/// Below this, a frame is ordinary SDR and is left exactly as it is. Above it, Windows is handing
/// over HDR: highlights brighter than white, which an 8-bit PNG has no room for.
const HDR_ABOVE: f32 = 1.02;
/// Where the highlight roll-off starts. Everything below is untouched, so an HDR screenshot still
/// looks like what was on screen instead of being dimmed all over.
const KNEE: f32 = 0.75;

/// What Windows counts as ordinary white on this screen, as a multiple of the 80 nits that is 1.0
/// in the colour space it hands frames over in. On an SDR screen that's 1. On an HDR screen it's
/// the "SDR content brightness" slider: often 4 or 5, and ignoring it makes a screenshot of
/// ordinary windows four or five times too bright, which is the washed-out look.
fn white_level(monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> f32 {
    use windows::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig, DISPLAYCONFIG_DEVICE_INFO_HEADER,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
        QDC_ONLY_ACTIVE_PATHS,
    };
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFOEXW};

    const NORMAL: f32 = 1.0;

    unsafe {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(monitor, (&raw mut info).cast()).as_bool() {
            return NORMAL;
        }
        let device = info.szDevice;

        let (mut paths, mut modes) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes).is_err() {
            return NORMAL;
        }
        let mut path_info = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode_info = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path_info.as_mut_ptr(), &mut modes, mode_info.as_mut_ptr(), None)
            .is_err()
        {
            return NORMAL;
        }

        for path in path_info.iter().take(paths as usize) {
            let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&raw mut name.header) != 0 || name.viewGdiDeviceName != device {
                continue;
            }
            let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                    size: size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&raw mut white.header) != 0 {
                return NORMAL;
            }
            // 1000 means the usual 80 nits, so this comes out as 1 on an SDR screen.
            return (white.SDRWhiteLevel as f32 / 1000.0).clamp(1.0, 20.0);
        }
    }
    NORMAL
}

/// Half-float to float: Windows hands HDR frames over as scRGB halves.
fn half_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) & 1) as u32;
    let exponent = ((bits >> 10) & 0x1f) as u32;
    let mantissa = (bits & 0x3ff) as u32;
    let bits = match exponent {
        0 if mantissa == 0 => sign << 31,
        // Subnormal: normalise it by hand.
        0 => {
            let shift = mantissa.leading_zeros() - 21;
            (sign << 31) | ((127 - 15 - shift) << 23) | ((mantissa << (shift + 1)) & 0x7f_ffff)
        }
        0x1f => (sign << 31) | 0x7f80_0000 | (mantissa << 13),
        _ => (sign << 31) | ((exponent + 127 - 15) << 23) | (mantissa << 13),
    };
    f32::from_bits(bits)
}

/// Linear light to sRGB, the curve a PNG is read with.
fn to_srgb(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let encoded = if value <= 0.003_130_8 { value * 12.92 } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 };
    (encoded * 255.0 + 0.5) as u8
}

/// Rolls anything above the knee softly into white, leaving everything below it alone.
fn roll_off(value: f32) -> f32 {
    if value <= KNEE {
        return value.max(0.0);
    }
    let room = 1.0 - KNEE;
    KNEE + room * (1.0 - (-(value - KNEE) / room).exp())
}

/// Turns a half-float scRGB frame into the plain 8-bit BGRA the rest of this works in. An SDR frame
/// comes through unchanged; an HDR one has its highlights rolled off first, because saving those
/// values straight out is what makes a screenshot look lurid.
fn from_scrgb(halves: &[u8], width: u32, height: u32, white: f32) -> Vec<u8> {
    let pixels = (width as usize) * (height as usize);
    // Windows hands the frame over as pairs of bytes, which are already half-floats in this
    // machine's own order, so they're read as such rather than put back together one at a time.
    let (ragged, aligned, _) = unsafe { halves.align_to::<u16>() };
    let copied;
    let channels = if ragged.is_empty() {
        aligned
    } else {
        copied = halves.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect::<Vec<_>>();
        &copied[..]
    };
    let channels = &channels[..(pixels * 4).min(channels.len())];

    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(8);
    let band = pixels.div_ceil(threads).max(1);

    // The brightest channel decides whether this is HDR at all. Half-floats that aren't negative
    // sort the same as whole numbers do, so this is a compare per channel and one conversion.
    let brightest = std::thread::scope(|scope| {
        let looking: Vec<_> = channels
            .chunks(band * 4)
            .map(|chunk| scope.spawn(move || chunk.iter().copied().filter(|bits| bits & 0x8000 == 0).max().unwrap_or(0)))
            .collect();
        looking.into_iter().filter_map(|thread| thread.join().ok()).max().unwrap_or(0)
    });
    let hdr = half_to_f32(brightest) / white > HDR_ABOVE;

    // There are only 65,536 half-floats, so the dividing, rolling off and gamma happen once each
    // into a table and every pixel is then four lookups. Doing the sums per channel instead meant
    // tens of millions of `powf` calls for a screen this size, which is what made it drag.
    let colour: Vec<u8> = (0..=u16::MAX)
        .map(|bits| {
            let value = half_to_f32(bits) / white;
            to_srgb(if hdr { roll_off(value) } else { value })
        })
        .collect();
    let alpha: Vec<u8> = (0..=u16::MAX).map(|bits| (half_to_f32(bits).clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect();

    // The one part that touches every pixel, shared out a band of rows at a time.
    let mut bgra = vec![0u8; pixels * 4];
    std::thread::scope(|scope| {
        for (into, from) in bgra.chunks_mut(band * 4).zip(channels.chunks(band * 4)) {
            let (colour, alpha) = (&colour, &alpha);
            scope.spawn(move || {
                for (out, pixel) in into.chunks_exact_mut(4).zip(from.chunks_exact(4)) {
                    out[0] = colour[pixel[2] as usize];
                    out[1] = colour[pixel[1] as usize];
                    out[2] = colour[pixel[0] as usize];
                    out[3] = alpha[pixel[3] as usize];
                }
            });
        }
    });
    bgra
}

/// Keeps the first frame that arrives, then stops the capture.
struct OneShot {
    out: Option<mpsc::Sender<Grab>>,
    /// What counts as white on the screen this came from.
    white: f32,
}

impl GraphicsCaptureApiHandler for OneShot {
    type Flags = (mpsc::Sender<Grab>, f32);
    type Error = BoxError;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let (out, white) = ctx.flags;
        Ok(Self { out: Some(out), white })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, control: InternalCaptureControl) -> Result<(), Self::Error> {
        let buffer = frame.buffer()?;
        let (width, height) = (buffer.width(), buffer.height());
        let mut scratch = Vec::new();
        // Asked for as half-float scRGB, so an HDR desktop arrives with its highlights intact.
        let pixels = from_scrgb(buffer.as_nopadding_buffer(&mut scratch), width, height, self.white);
        if let Some(out) = self.out.take() {
            let _ = out.send(Grab { pixels, width, height });
        }
        control.stop();
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

fn grab(item: Item, cursor: bool, hdr: bool) -> Result<Grab, String> {
    if !hdr {
        return grab_plain(item, cursor);
    }
    let (sender, frames) = mpsc::channel();
    // 60 only decides how often frames would arrive; the first one is all this takes.
    let control = match item {
        Item::Window(window) => {
            let white = white_of(monitor_of_window(window.as_raw_hwnd()));
            crate::recorder::start_capture_as::<OneShot, _>(window, cursor, 60, (sender, white), ColorFormat::Rgba16F)
        }
        Item::Display(monitor) => {
            let white = white_of(windows::Win32::Graphics::Gdi::HMONITOR(monitor.as_raw_hmonitor()));
            crate::recorder::start_capture_as::<OneShot, _>(monitor, cursor, 60, (sender, white), ColorFormat::Rgba16F)
        }
    }?;
    let grab = frames.recv_timeout(GRAB_TIMEOUT).map_err(|_| "Nothing was drawn to capture. Is the game minimised?".to_string());
    let _ = control.stop();
    grab
}

/// The white level, and a note in the log the first time an HDR screen turns up, because a shot that
/// came out wrong is much easier to explain with this number in hand.
fn white_of(monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> f32 {
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let white = white_level(monitor);
    if white > 1.01 && !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
        crate::logs::info(format!("HDR screen: white sits at {white:.2}x, screenshots are brought back into range"));
    }
    white
}

/// The plain 8-bit picture, for anyone who turns the HDR handling off.
fn grab_plain(item: Item, cursor: bool) -> Result<Grab, String> {
    let (sender, frames) = mpsc::channel();
    let control = match item {
        Item::Window(window) => crate::recorder::start_capture::<Plain8, _>(window, cursor, 60, sender),
        Item::Display(monitor) => crate::recorder::start_capture::<Plain8, _>(monitor, cursor, 60, sender),
    }?;
    let grab = frames.recv_timeout(GRAB_TIMEOUT).map_err(|_| "Nothing was drawn to capture. Is the game minimised?".to_string());
    let _ = control.stop();
    grab
}

/// Which screen a window is on, for its white level.
fn monitor_of_window(hwnd: *mut std::ffi::c_void) -> windows::Win32::Graphics::Gdi::HMONITOR {
    use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTOPRIMARY};
    unsafe { MonitorFromWindow(windows::Win32::Foundation::HWND(hwnd), MONITOR_DEFAULTTOPRIMARY) }
}

/// For the diagnostic example: the same screen captured the old way, in plain 8-bit, to check the
/// half-float path doesn't shift the colours of an ordinary SDR desktop.
/// One named screen, both ways, for checking what recording feeds the encoder against what a
/// screenshot now produces. Recording captures plain 8-bit, so if that differs from the HDR-aware
/// path on an HDR screen, clips are wrong in the same way screenshots were.
pub fn display_both_ways(index: usize) -> Result<(Vec<u8>, Vec<u8>), String> {
    let monitor = Monitor::from_index(index).map_err(|e| e.to_string())?;
    let hdr = grab(Item::Display(monitor), false, true)?.png().map_err(|e| e.to_string())?;

    let monitor = Monitor::from_index(index).map_err(|e| e.to_string())?;
    let (sender, frames) = mpsc::channel();
    let control = crate::recorder::start_capture::<Plain8, _>(monitor, false, 60, sender)?;
    let plain = frames.recv_timeout(GRAB_TIMEOUT).map_err(|_| "nothing drawn".to_string())?;
    let _ = control.stop();
    Ok((hdr, plain.png().map_err(|e| e.to_string())?))
}

pub fn screen_png_8bit() -> Result<Vec<u8>, String> {
    let (monitor, _) = monitor_under_cursor()?;
    let (sender, frames) = mpsc::channel();
    let control = crate::recorder::start_capture::<Plain8, _>(monitor, false, 60, sender)?;
    let grab = frames.recv_timeout(GRAB_TIMEOUT).map_err(|_| "nothing drawn".to_string())?;
    let _ = control.stop();
    grab.png().map_err(|e| e.to_string())
}

/// The old path: whatever bytes Windows hands over, used as they are.
struct Plain8 {
    out: Option<mpsc::Sender<Grab>>,
}

impl GraphicsCaptureApiHandler for Plain8 {
    type Flags = mpsc::Sender<Grab>;
    type Error = BoxError;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self { out: Some(ctx.flags) })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, control: InternalCaptureControl) -> Result<(), Self::Error> {
        let buffer = frame.buffer()?;
        let (width, height) = (buffer.width(), buffer.height());
        let mut scratch = Vec::new();
        let pixels = buffer.as_nopadding_buffer(&mut scratch).to_vec();
        if let Some(out) = self.out.take() {
            let _ = out.send(Grab { pixels, width, height });
        }
        control.stop();
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// For the diagnostic example: the raw half-float values at a few points of the window in front,
/// so the colour space Windows is actually handing over can be read rather than guessed at.
/// Each screen's geometry against what a capture of it actually comes back as, and how long each
/// step of the area picker takes. Windows lays screens out in scaled coordinates, so a screen at
/// 150% is smaller on the desktop than the pixels it hands over, which is what has to line up.
pub fn region_report() -> Result<String, String> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };

    let mut out = String::new();
    unsafe {
        out.push_str(&format!(
            "virtual desktop: {},{} {}x{}
",
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN)
        ));
    }
    for monitor in Monitor::enumerate().map_err(|e| e.to_string())? {
        let handle = HMONITOR(monitor.as_raw_hmonitor());
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe { let _ = GetMonitorInfoW(handle, &mut info); };
        let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
        let _ = unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
        let started = std::time::Instant::now();
        let grab = grab(Item::Display(monitor), false, true);
        let took = started.elapsed();
        let name = monitor.device_name().unwrap_or_else(|_| "?".into());
        out.push_str(&format!(
            "{name}: desktop rect {},{} {}x{} at {}dpi ({}%) -> captured {} in {took:?}
",
            info.rcMonitor.left,
            info.rcMonitor.top,
            info.rcMonitor.right - info.rcMonitor.left,
            info.rcMonitor.bottom - info.rcMonitor.top,
            dpi_x,
            dpi_x * 100 / 96,
            match &grab {
                Ok(g) => format!("{}x{}", g.width, g.height),
                Err(e) => format!("nothing ({e})"),
            }
        ));
    }
    let started = std::time::Instant::now();
    let (frozen, origin) = grab_every_screen(false, true)?;
    out.push_str(&format!("every screen: {}x{} from {origin:?} in {:?}
", frozen.width, frozen.height, started.elapsed()));
    let started = std::time::Instant::now();
    let png = frozen.png().map_err(|e| e.to_string())?;
    out.push_str(&format!("png of that: {} MB in {:?}
", png.len() / 1_048_576, started.elapsed()));
    let started = std::time::Instant::now();
    let jpeg = frozen.jpeg().map_err(|e| e.to_string())?;
    out.push_str(&format!("jpeg of that: {} MB in {:?}
", jpeg.len() / 1_048_576, started.elapsed()));
    Ok(out)
}

/// What each screen calls white, for working out why a shot came out wrong.
pub fn white_levels() -> Vec<(String, f32)> {
    use windows_capture::monitor::Monitor;
    let mut out = Vec::new();
    for monitor in Monitor::enumerate().unwrap_or_default() {
        let name = monitor.device_name().unwrap_or_else(|_| "?".into());
        out.push((name, white_level(windows::Win32::Graphics::Gdi::HMONITOR(monitor.as_raw_hmonitor()))));
    }
    out
}

/// The white level of the screen the window in front is on.
pub fn window_white() -> Result<f32, String> {
    Ok(white_level(monitor_of_window(foreground_window()?.0.as_raw_hwnd())))
}

pub fn window_samples(points: &[(u32, u32)]) -> Result<Vec<(u32, u32, f32, f32, f32, f32)>, String> {
    let (sender, frames) = mpsc::channel();
    let control = crate::recorder::start_capture_as::<Raw16, _>(foreground_window()?.0, false, 60, sender, ColorFormat::Rgba16F)?;
    let (halves, width, height) = frames.recv_timeout(GRAB_TIMEOUT).map_err(|_| "nothing drawn".to_string())?;
    let _ = control.stop();
    Ok(points
        .iter()
        .filter(|(x, y)| *x < width && *y < height)
        .map(|&(x, y)| {
            let at = ((y * width + x) as usize) * 8;
            let value = |channel: usize| {
                half_to_f32(u16::from_le_bytes([halves[at + channel * 2], halves[at + channel * 2 + 1]]))
            };
            (x, y, value(0), value(1), value(2), value(3))
        })
        .collect())
}

/// Hands the half-float bytes over untouched.
struct Raw16 {
    out: Option<mpsc::Sender<(Vec<u8>, u32, u32)>>,
}

impl GraphicsCaptureApiHandler for Raw16 {
    type Flags = mpsc::Sender<(Vec<u8>, u32, u32)>;
    type Error = BoxError;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self { out: Some(ctx.flags) })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, control: InternalCaptureControl) -> Result<(), Self::Error> {
        let buffer = frame.buffer()?;
        let (width, height) = (buffer.width(), buffer.height());
        let mut scratch = Vec::new();
        let bytes = buffer.as_nopadding_buffer(&mut scratch).to_vec();
        if let Some(out) = self.out.take() {
            let _ = out.send((bytes, width, height));
        }
        control.stop();
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// For the diagnostic example: the window in front, both ways, to compare them.
pub fn window_png(half_float: bool) -> Result<Vec<u8>, String> {
    let (sender, frames) = mpsc::channel();
    let grab = if half_float {
        let window = foreground_window()?.0;
        let white = white_level(monitor_of_window(window.as_raw_hwnd()));
        let control = crate::recorder::start_capture_as::<OneShot, _>(window, false, 60, (sender, white), ColorFormat::Rgba16F)?;
        let grab = frames.recv_timeout(GRAB_TIMEOUT).map_err(|_| "nothing drawn".to_string())?;
        let _ = control.stop();
        grab
    } else {
        let control = crate::recorder::start_capture::<Plain8, _>(foreground_window()?.0, false, 60, sender)?;
        let grab = frames.recv_timeout(GRAB_TIMEOUT).map_err(|_| "nothing drawn".to_string())?;
        let _ = control.stop();
        grab
    };
    grab.png().map_err(|e| e.to_string())
}

/// For the diagnostic example: the screen the mouse is on, as PNG bytes.
pub fn screen_png() -> Result<Vec<u8>, String> {
    let (monitor, _) = monitor_under_cursor()?;
    grab(Item::Display(monitor), false, true)?.png().map_err(|e| e.to_string())
}

/// Every screen at once, laid out the way they sit on the desk, so an area can be dragged across
/// both of them. Returns the picture and the top-left corner of the whole desktop.
fn grab_every_screen(cursor: bool, hdr: bool) -> Result<(Grab, (i32, i32)), String> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };

    let (left, top, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as u32,
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as u32,
        )
    };
    let monitors = Monitor::enumerate().map_err(|e| format!("Couldn't find the screens: {e}"))?;
    if monitors.len() <= 1 {
        let (monitor, origin) = monitor_under_cursor()?;
        return Ok((grab(Item::Display(monitor), cursor, hdr)?, origin));
    }

    // Every screen at once: one after another is as slow as the slowest plus the rest, and the
    // frames would also be from slightly different moments.
    let mut panes = Vec::new();
    std::thread::scope(|scope| {
        let mut threads = Vec::new();
        for monitor in monitors {
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let known = unsafe { GetMonitorInfoW(HMONITOR(monitor.as_raw_hmonitor()), &mut info).as_bool() };
            if !known {
                continue;
            }
            let at = ((info.rcMonitor.left - left) as usize, (info.rcMonitor.top - top) as usize);
            threads.push(scope.spawn(move || (at, grab(Item::Display(monitor), cursor, hdr))));
        }
        for thread in threads {
            if let Ok((at, Ok(screen))) = thread.join() {
                panes.push((at, screen));
            }
        }
    });

    // Anything not covered by a screen (the gap beside a shorter monitor) stays black.
    let mut desktop = vec![0u8; (width as usize) * (height as usize) * 4];
    let captured = panes.len();
    for ((x, y), screen) in panes {
        for row in 0..screen.height as usize {
            let into = ((y + row) * width as usize + x) * 4;
            let from = row * screen.width as usize * 4;
            let line = (screen.width as usize * 4).min(desktop.len().saturating_sub(into));
            if line == 0 {
                break;
            }
            desktop[into..into + line].copy_from_slice(&screen.pixels[from..from + line]);
        }
    }
    if captured == 0 {
        return Err("Couldn't capture any screen".into());
    }
    Ok((Grab { pixels: desktop, width, height }, (left, top)))
}

/// The window in front, and what to call it. The name is the program's, never the window's title:
/// a title can hold anything, and the log keeps nothing private in it.
fn foreground_window() -> Result<(windows_capture::window::Window, String), String> {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    let window = windows_capture::window::Window::foreground().map_err(|_| "Nothing is in front to capture".to_string())?;
    let name = unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        sources::exe_path(pid)
            .and_then(|path| std::path::PathBuf::from(path).file_stem().map(|stem| stem.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "Window".into())
    };
    Ok((window, name))
}

/// Where the mouse is, so a notification lands on the screen being looked at.
fn cursor_anchor() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok().map(|_| (point.x, point.y))
}

/// A screenshot that didn't happen: said once, in the log, to the app and on the island.
pub fn trouble(app: &AppHandle, problem: String) {
    crate::logs::warn(format!("screenshot failed: {problem}"));
    let _ = app.emit(FAILED_EVENT, problem);
    crate::island::peek_result(app, cursor_anchor());
}

fn monitor_under_cursor() -> Result<(Monitor, (i32, i32)), String> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    unsafe {
        let mut point = POINT::default();
        GetCursorPos(&mut point).map_err(|e| format!("Couldn't find the mouse: {e}"))?;
        let handle = MonitorFromPoint(point, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(handle, &mut info).as_bool() {
            return Err("Couldn't work out which screen the mouse is on".into());
        }
        Ok((Monitor::from_raw_hmonitor(handle.0), (info.rcMonitor.left, info.rcMonitor.top)))
    }
}

// ---------------------------------------------------------------------------------------------
// Windows 11 keeps Print Screen for itself
// ---------------------------------------------------------------------------------------------

/// Windows 11 opens the Snipping Tool on Print Screen by default, and swallows the key before any
/// app sees it. It's a per-user setting, so GetRekt can offer to hand the key back.
const SNIPPING_TOOL_KEY: windows::core::PCWSTR = windows::core::w!(r"Control Panel\Keyboard");
const SNIPPING_TOOL_VALUE: windows::core::PCWSTR = windows::core::w!("PrintScreenKeyForSnippingTool");

pub fn print_screen_taken() -> bool {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            SNIPPING_TOOL_KEY,
            SNIPPING_TOOL_VALUE,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    // The value only exists once it's been changed. Windows 11 keeps the key by default, so a
    // missing value there means the Snipping Tool has it; Windows 10 never took it.
    match read.is_ok() {
        true => value != 0,
        false => windows_11(),
    }
}

/// Build 22000 and up is Windows 11. Read from the registry because the version APIs lie to apps
/// built without a matching manifest.
fn windows_11() -> bool {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    use windows::core::w;
    let mut text = [0u16; 32];
    let mut size = std::mem::size_of_val(&text) as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if read.is_err() {
        return false;
    }
    let build = String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1)]);
    build.trim().parse::<u32>().is_ok_and(|build| build >= 22_000)
}

/// Gives Print Screen to GetRekt if it's one of the screenshot keys and Windows still has it.
/// Done at startup and whenever the keys change, so nobody has to know the setting exists.
pub fn claim_print_screen(app: &AppHandle) {
    let settings = app.state::<SettingsStore>().get(app);
    if !settings.take_print_screen {
        return;
    }
    let wanted = [&settings.hotkeys.shot, &settings.hotkeys.shot_region, &settings.hotkeys.shot_screen]
        .iter()
        .any(|key| key.to_lowercase().contains("printscreen"));
    if !wanted {
        return;
    }
    if print_screen_taken() {
        if let Err(e) = release_print_screen() {
            crate::logs::warn(format!("couldn't take Print Screen: {e}"));
            return;
        }
    }
    // The setting only stops the Snipping Tool hooking the key next time it starts. A copy left
    // running from before keeps swallowing it, so idle ones go whether or not the setting changed.
    let closed = close_idle_snipping_tools();
    if closed > 0 {
        crate::logs::info(format!("closed {closed} idle Snipping Tool process(es) so Print Screen reaches GetRekt"));
    }
}

/// Ends Snipping Tool processes that have no window open. They start again by themselves the next
/// time it's opened, and with the setting off they no longer take the key.
fn close_idle_snipping_tools() -> usize {
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, TRUE};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};

    unsafe extern "system" fn visible_window(window: HWND, found: LPARAM) -> windows::core::BOOL {
        let wanted = unsafe { &mut *(found.0 as *mut (u32, bool)) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        if pid == wanted.0 && unsafe { IsWindowVisible(window) }.as_bool() {
            wanted.1 = true;
            return false.into();
        }
        TRUE
    }

    let mut closed = 0;
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return 0 };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let name = String::from_utf16_lossy(&entry.szExeFile).trim_end_matches('\0').to_lowercase();
                if name == "snippingtool.exe" {
                    let mut found = (entry.th32ProcessID, false);
                    let _ = EnumWindows(Some(visible_window), LPARAM(&raw mut found as isize));
                    if !found.1 {
                        if let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, entry.th32ProcessID) {
                            if TerminateProcess(process, 0).is_ok() {
                                closed += 1;
                            }
                            let _ = CloseHandle(process);
                        }
                    }
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    closed
}

pub fn release_print_screen() -> Result<(), String> {
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD};
    let off = 0u32;
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            SNIPPING_TOOL_KEY,
            SNIPPING_TOOL_VALUE,
            REG_DWORD.0,
            Some((&raw const off).cast()),
            size_of::<u32>() as u32,
        )
    }
    .ok()
    .map_err(|e| format!("Windows wouldn't hand over the Print Screen key: {e}"))?;
    crate::logs::info("Print Screen taken back from the Snipping Tool");
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Clipboard
// ---------------------------------------------------------------------------------------------

/// Puts the shot on the clipboard twice over: as a bitmap, which is what Discord, browsers and
/// Office paste, and as PNG bytes for anything that prefers them.
fn to_clipboard(grab: &Grab, png: &[u8]) -> Result<(), String> {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::Graphics::Gdi::{BITMAPV5HEADER, BI_BITFIELDS};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::core::w;

    const CF_DIBV5: u32 = 17;

    let header = BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: grab.width as i32,
        // Negative means the top row comes first, the way the capture hands it over.
        bV5Height: -(grab.height as i32),
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: (grab.width * grab.height * 4),
        bV5RedMask: 0x00ff0000,
        bV5GreenMask: 0x0000ff00,
        bV5BlueMask: 0x000000ff,
        bV5AlphaMask: 0xff000000,
        // 'Win ' in little-endian: the plain sRGB-ish space every app expects.
        bV5CSType: 0x5769_6E20,
        ..Default::default()
    };
    let mut dib = Vec::with_capacity(size_of::<BITMAPV5HEADER>() + grab.pixels.len());
    dib.extend_from_slice(unsafe { std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of::<BITMAPV5HEADER>()) });
    dib.extend_from_slice(&grab.pixels);

    unsafe {
        OpenClipboard(None).map_err(|e| format!("The clipboard is busy: {e}"))?;
        let result = (|| -> Result<(), String> {
            EmptyClipboard().map_err(|e| e.to_string())?;
            let png_format = RegisterClipboardFormatW(w!("PNG"));
            for (format, bytes) in [(CF_DIBV5, &dib), (png_format, &png.to_vec())] {
                if format == 0 {
                    continue;
                }
                let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|e| e.to_string())?;
                let target = GlobalLock(memory);
                if target.is_null() {
                    return Err("Windows wouldn't lend us memory for the clipboard".into());
                }
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast::<u8>(), bytes.len());
                let _ = GlobalUnlock(memory);
                // The clipboard owns the memory from here, so nothing frees it on this side.
                SetClipboardData(format, Some(HANDLE(memory.0))).map_err(|e| e.to_string())?;
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
    .inspect_err(|e: &String| crate::logs::warn(format!("couldn't copy the screenshot: {e}")))?;
    let _ = HGLOBAL::default();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{from_scrgb, Grab};

    fn grab(width: u32, height: u32) -> Grab {
        // Each pixel carries its own coordinates, so a crop can be checked exactly.
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                pixels.extend_from_slice(&[x as u8, y as u8, 0, 255]);
            }
        }
        Grab { pixels, width, height }
    }

    #[test]
    fn half_floats_decode() {
        use super::half_to_f32;
        assert_eq!(half_to_f32(0x0000), 0.0);
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0x4000), 2.0);
        assert_eq!(half_to_f32(0x3800), 0.5);
        assert_eq!(half_to_f32(0xbc00), -1.0);
        assert!((half_to_f32(0x3555) - 0.333).abs() < 0.001);
    }

    /// A pixel's worth of half-float scRGB.
    fn halves(values: [f32; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        for value in values {
            // Float to half, enough for a test.
            let bits = value.to_bits();
            let sign = ((bits >> 16) & 0x8000) as u16;
            let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
            let mantissa = ((bits >> 13) & 0x3ff) as u16;
            let half = if value == 0.0 { sign } else { sign | ((exponent as u16) << 10) | mantissa };
            out.extend_from_slice(&half.to_le_bytes());
        }
        out
    }

    #[test]
    fn an_sdr_frame_comes_through_untouched() {
        // Mid grey in linear light is 188 once sRGB gamma is applied.
        let frame = from_scrgb(&halves([0.5, 0.5, 0.5, 1.0]), 1, 1, 1.0);
        assert_eq!(frame, vec![188, 188, 188, 255]);
        // White stays white rather than being rolled off.
        assert_eq!(from_scrgb(&halves([1.0, 1.0, 1.0, 1.0]), 1, 1, 1.0), vec![255, 255, 255, 255]);
    }

    #[test]
    fn an_hdr_frame_has_its_highlights_brought_back() {
        // A bright highlight (4x white) alongside an ordinary mid grey.
        let mut frame = halves([4.0, 4.0, 4.0, 1.0]);
        frame.extend(halves([0.5, 0.5, 0.5, 1.0]));
        let out = from_scrgb(&frame, 2, 1, 1.0);
        assert!(out[0] > 240, "the highlight stays bright, got {}", out[0]);
        assert_eq!(out[4], 188, "the mid grey is left exactly as it was");
    }

    #[test]
    fn colours_outside_the_screen_s_range_are_brought_in() {
        // scRGB says negative for colours a plain screen can't show.
        assert_eq!(from_scrgb(&halves([-0.2, 0.0, 0.0, 1.0]), 1, 1, 1.0)[2], 0);
    }

    #[test]
    fn names_are_safe_to_put_in_a_path() {
        use super::app_name;
        assert_eq!(app_name("TheFinals"), "TheFinals");
        assert_eq!(app_name("Rockstar Games - Sign In"), "Rockstar-Games-Sign-In");
        assert_eq!(app_name("FiveM® by Cfx.re"), "FiveM-by-Cfx-re");
        assert_eq!(app_name("  "), "Window");
    }

    #[test]
    fn a_shot_is_filed_under_its_app() {
        use super::app_of;
        use std::path::Path;
        let root = Path::new(r"C:\shots");
        assert_eq!(app_of(Path::new(r"C:\shots\TheFinals\TheFinals_2026-10-02_20-18-32.png"), root), "TheFinals");
        assert_eq!(app_of(Path::new(r"C:\shots\vivaldi_2026-10-02_20-18-32.png"), root), "vivaldi");
        // Shots from before any of this had the app in their name.
        assert_eq!(app_of(Path::new(r"C:\shots\GetRekt_2026-10-02_19-54-00.png"), root), "Other");
        assert_eq!(app_of(Path::new(r"C:\shots\holiday.png"), root), "Other");
    }

    #[test]
    fn a_region_keeps_the_pixels_that_were_dragged_over() {
        let cropped = grab(100, 50).crop(10, 20, 30, 10);
        assert_eq!((cropped.width, cropped.height), (30, 10));
        assert_eq!(&cropped.pixels[..4], &[10, 20, 0, 255], "top left of the selection");
        let last = cropped.pixels.len() - 4;
        assert_eq!(&cropped.pixels[last..], &[39, 29, 0, 255], "bottom right of the selection");
    }

    #[test]
    fn a_selection_past_the_edge_stops_at_the_edge() {
        let cropped = grab(100, 50).crop(90, 45, 40, 40);
        assert_eq!((cropped.width, cropped.height), (10, 5));
        assert_eq!(cropped.pixels.len(), 10 * 5 * 4);
    }
}

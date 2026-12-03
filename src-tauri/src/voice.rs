//! Voice command: say "clip that" and GetRekt Reclips the moment (and auto-posts it, if that's on).
//!
//! The microphone is listened to on this PC only. A cheap level check waits for you to speak; only
//! then does the small English Whisper model hear the few seconds you said, and only a phrase like
//! "clip that" does anything. Posting waits 5 seconds on the island first, so a misheard phrase can
//! be cancelled with the Reclip key.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use wasapi::{initialize_mta, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat};

use crate::captions;
use crate::config::debug_log;
use crate::settings::{SettingsStore, VoiceProfile};

type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub const STATUS_EVENT: &str = "voice://status";

const MIC_RATE: u32 = 48_000;
const WHISPER_RATE: u32 = 16_000;
/// 20 ms level frames.
const FRAME: usize = (MIC_RATE / 50) as usize;
/// Speech must be this far above the room's noise floor to count.
const SPEECH_OVER_FLOOR_DB: f32 = 12.0;
const SPEECH_MIN_DB: f32 = -48.0;
/// Speech is handed to the model in pieces no longer than this. Someone talking without a pause
/// ("no no no he's pushing me, clip that") is still checked, a piece at a time.
const MAX_UTTERANCE_MS: u32 = 3_500;
const MIN_UTTERANCE_MS: u32 = 300;
const END_SILENCE_MS: u32 = 450;
const PRE_ROLL_MS: u32 = 250;
/// Each piece of nonstop speech starts with the last second of the one before, so a command said
/// right across a cut is still heard whole.
const OVERLAP_MS: u32 = 1_000;
/// Pieces waiting for the model. If it falls behind (a slow PC, a long rant), newer speech is
/// skipped instead of queueing up: no growing memory, and no command acted on seconds late.
const QUEUE: usize = 3;
const FRAME_MS: u32 = 1_000 / 50;

const fn frames(ms: u32) -> u32 {
    ms.div_ceil(FRAME_MS)
}

const fn samples(ms: u32) -> usize {
    (MIC_RATE as usize / 1_000) * ms as usize
}
/// One command at a time: ignore repeats while a clip is still being posted.
const COOLDOWN: Duration = Duration::from_secs(8);
/// After a microphone error (a sleeping PC, a driver reset, another app taking the device), wait
/// this long and open it again, rather than going deaf until GetRekt restarts.
const MIC_RETRY: Duration = Duration::from_secs(3);
/// The longest that wait grows to. Three seconds is right for a device that is merely busy; a
/// microphone that isn't plugged in never comes back, and asking Windows for it twenty times a
/// minute for the rest of the session wakes the CPU and fills the log for nothing. Measured on a
/// PC with no capture device at all: 460 failures in 23 minutes.
const MIC_RETRY_MAX: Duration = Duration::from_secs(60);
/// A working capture stream delivers buffers constantly, silence included. Nothing at all for this
/// long means the stream died quietly, so it gets reopened.
const MIC_STALL: Duration = Duration::from_secs(30);
/// Failures in a row before the error is shown in Settings; a blip recovers without saying anything.
const MIC_FAILURES_BEFORE_COMPLAINING: u32 = 3;

pub const TAKE_EVENT: &str = "voice://take";
/// While setting up, anything this loud is kept, so the quietest take can still be measured.
const TRAINING_MIN_DB: f32 = -66.0;
/// Speech said from across the room sits closer to the room's noise. The setup accepts this little
/// headroom so far takes arrive at all, and a profile never goes below it: any lower and fans, game
/// audio and keyboards would all start counting as someone speaking.
const MIN_OVER_FLOOR_DB: f32 = 6.0;
/// Headroom kept under the faintest take's, the same idea as PROFILE_MARGIN_DB.
const OVER_FLOOR_MARGIN_DB: f32 = 3.0;
/// Quiet speech is turned up to this peak before the model hears it...
const TARGET_PEAK: f32 = 0.9;
/// ...but never by more than this (about +30 dB), so a near-silent burst isn't blown up into words.
const MAX_GAIN: f32 = 30.0;
/// The learned bar sits this far under the quietest take, so the soft end of a word still counts.
const PROFILE_MARGIN_DB: f32 = 10.0;
/// Takes a setup needs before it can be saved. The window asks for five.
pub const MIN_TAKES: usize = 3;
/// Learned phrases kept per voice; more would mostly be noise.
const MAX_PHRASES: usize = 8;

/// The quietest level that counts as speech. The default suits most mics; a voice setup replaces it
/// with one measured on this person's, and the setup itself listens lower still so a soft take isn't
/// lost. Read every frame, so a change applies without reopening the microphone.
static SPEECH_MIN_DB_NOW: AtomicU32 = AtomicU32::new(0);

fn speech_min_db() -> f32 {
    match SPEECH_MIN_DB_NOW.load(Ordering::Relaxed) {
        0 => SPEECH_MIN_DB,
        bits => f32::from_bits(bits),
    }
}

fn set_speech_min_db(db: f32) {
    SPEECH_MIN_DB_NOW.store(db.to_bits(), Ordering::Relaxed);
}

/// How far above the room's noise speech must be, live for the same reason as the level above.
static SPEECH_OVER_FLOOR_NOW: AtomicU32 = AtomicU32::new(0);

fn speech_over_floor_db() -> f32 {
    match SPEECH_OVER_FLOOR_NOW.load(Ordering::Relaxed) {
        0 => SPEECH_OVER_FLOOR_DB,
        bits => f32::from_bits(bits),
    }
}

fn set_speech_over_floor_db(db: f32) {
    SPEECH_OVER_FLOOR_NOW.store(db.to_bits(), Ordering::Relaxed);
}

/// A burst of speech ready for the model, and how loud the person was while saying it.
struct Utterance {
    audio: Vec<f32>,
    level_db: f32,
    /// How far above the room's noise it was.
    over_floor_db: f32,
    /// Part of speech that went on without a pause, rather than a short burst on its own.
    long: bool,
}

/// How one "clip that" during a voice setup went.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TakeVerdict {
    /// Already understood as the command.
    Understood,
    /// Written down differently, but close enough to learn as this voice's "clip that".
    Learned,
    /// Something else (a cough, "thank you"): doesn't count.
    NotIt,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Take {
    /// What the model wrote down. Shown to the person saying it, never logged.
    pub heard: String,
    pub level_db: f32,
    pub over_floor_db: f32,
    pub verdict: TakeVerdict,
    /// The phrase this take would teach, for a Learned take.
    pub phrase: Option<String>,
}

struct Training {
    takes: Vec<Take>,
    /// The setup opened the microphone itself (the voice command was off), so it closes it too.
    started_listener: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStatus {
    pub listening: bool,
    pub model_installed: bool,
    pub error: Option<String>,
    /// What was last heard, for the Settings test line.
    pub last_heard: Option<String>,
}


#[derive(Default)]
pub struct VoiceService {
    stop: Mutex<Option<Arc<AtomicBool>>>,
    status: Mutex<Option<VoiceStatus>>,
    last_trigger: AtomicU64,
    training: Mutex<Option<Training>>,
    /// The last reason given for not listening. `apply` runs on every watcher tick now, so the
    /// explanation is written when it changes rather than every five seconds forever.
    quiet_note: Mutex<Option<&'static str>>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

impl VoiceService {
    pub fn status(&self, app: &AppHandle) -> VoiceStatus {
        self.status.lock().unwrap().clone().unwrap_or(VoiceStatus {
            listening: false,
            model_installed: captions::installed_model(app, "voice").is_some(),
            error: None,
            last_heard: None,
        })
    }

    fn publish(&self, app: &AppHandle, change: impl FnOnce(&mut VoiceStatus)) {
        let mut status = self.status(app);
        change(&mut status);
        *self.status.lock().unwrap() = Some(status.clone());
        let _ = app.emit(STATUS_EVENT, status);
    }

    /// Starts or stops listening to match the setting, and whether there is anything to clip.
    ///
    /// Listening is not passive: a microphone held open, and at the first words anyone says a
    /// 74 MB model loaded and inference run on up to eight threads for every burst of speech —
    /// yours, a flatmate's, whatever is on the telly. "Clip that" reclips the buffer, so with no
    /// buffer running there is nothing it could do: `autopost::reclip` fails at
    /// `ReplayService::save` either way. So it follows the buffer, which already waits for a game
    /// and obeys the master switch. Training is the exception, because that is somebody sitting
    /// in Settings teaching it their voice on purpose.
    pub fn apply(&self, app: &AppHandle) {
        let enabled = app.state::<SettingsStore>().get(app).voice_clip;
        let model = captions::installed_model(app, "voice");
        let clippable = app.state::<crate::replay::ReplayService>().status().running;
        let wanted = enabled && model.is_some() && (clippable || self.is_training());
        let running = self.stop.lock().unwrap().is_some();
        if wanted && !running {
            self.use_profile_threshold(app);
            let stop = Arc::new(AtomicBool::new(false));
            *self.stop.lock().unwrap() = Some(stop.clone());
            start_listener(app.clone(), model.unwrap(), stop);
            // Forget the last reason, so if it goes quiet again that reason is written afresh.
            *self.quiet_note.lock().unwrap_or_else(|e| e.into_inner()) = None;
            self.publish(app, |s| {
                s.listening = true;
                s.model_installed = true;
                s.error = None;
            });
        } else if !wanted && running && !self.is_training() {
            if let Some(stop) = self.stop.lock().unwrap().take() {
                stop.store(true, Ordering::SeqCst);
            }
            crate::logs::info(match enabled && model.is_some() {
                true => "voice command stopped: nothing to clip",
                false => "voice command turned off",
            });
            self.publish(app, |s| {
                s.listening = false;
                s.model_installed = model.is_some();
            });
        } else {
            // Say why nothing is listening: a log with no "listening on" line otherwise looks like
            // the voice command is broken when it was simply never switched on. Once per reason,
            // not once per tick.
            let note = if enabled && model.is_none() {
                Some("voice command is on but its model isn't installed, so nothing is listening")
            } else if !enabled {
                Some("voice command is off")
            } else if !clippable {
                Some("voice command is waiting for something to clip")
            } else {
                None
            };
            let mut last = self.quiet_note.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(note) = note {
                if *last != Some(note) {
                    // A missing model is the only one of these that is a fault rather than a
                    // state, so it keeps the louder level it always had.
                    match enabled && model.is_none() {
                        true => crate::logs::warn(note),
                        false => crate::logs::info(note),
                    }
                    *last = Some(note);
                }
            } else {
                *last = None;
            }
            drop(last);
            self.publish(app, |s| s.model_installed = model.is_some());
        }
    }

    pub fn shutdown(&self) {
        if let Some(stop) = self.stop.lock().unwrap().take() {
            stop.store(true, Ordering::SeqCst);
        }
    }

    fn use_profile_threshold(&self, app: &AppHandle) {
        let profile = app.state::<SettingsStore>().get(app).voice_profile;
        set_speech_min_db(profile.as_ref().map_or(SPEECH_MIN_DB, |p| p.speech_min_db));
        set_speech_over_floor_db(profile.as_ref().map_or(SPEECH_OVER_FLOOR_DB, |p| p.speech_over_floor_db));
    }

    fn is_training(&self) -> bool {
        self.training.lock().unwrap().is_some()
    }

    /// Starts "Teach GetRekt your voice": every phrase heard becomes a take instead of a command,
    /// and the bar drops so a quiet take is still caught and measured.
    pub fn start_training(&self, app: &AppHandle) -> Result<(), String> {
        let model = captions::installed_model(app, "voice").ok_or("The voice model isn't downloaded yet. Turn on “clip that” first.")?;
        let mut training = self.training.lock().unwrap();
        let mut started_listener = training.as_ref().is_some_and(|t| t.started_listener);
        if self.stop.lock().unwrap().is_none() {
            let stop = Arc::new(AtomicBool::new(false));
            *self.stop.lock().unwrap() = Some(stop.clone());
            start_listener(app.clone(), model, stop);
            started_listener = true;
        }
        *training = Some(Training { takes: Vec::new(), started_listener });
        drop(training);
        set_speech_min_db(TRAINING_MIN_DB);
        set_speech_over_floor_db(MIN_OVER_FLOOR_DB);
        crate::logs::info("voice setup started");
        self.publish(app, |s| {
            s.listening = true;
            s.error = None;
        });
        Ok(())
    }

    /// Adds a phrase heard during the voice setup as one of its takes.
    fn record_take(&self, app: &AppHandle, heard: &str, level_db: f32, over_floor_db: f32) {
        let mut training = self.training.lock().unwrap();
        let Some(training) = training.as_mut() else { return };
        let phrase = learnable(heard);
        let verdict = if is_command(heard) {
            TakeVerdict::Understood
        } else if phrase.is_some() {
            TakeVerdict::Learned
        } else {
            TakeVerdict::NotIt
        };
        let take = Take { heard: heard.to_string(), level_db, over_floor_db, verdict, phrase: phrase.filter(|_| verdict == TakeVerdict::Learned) };
        let _ = app.emit(TAKE_EVENT, &take);
        training.takes.push(take);
    }

    /// Ends the setup. With `save`, what it learned becomes this voice's profile. Either way the
    /// voice command goes back to how it was: listening with the (new) profile, or off.
    pub fn finish_training(&self, app: &AppHandle, save: bool) -> Result<Option<VoiceProfile>, String> {
        let Some(training) = self.training.lock().unwrap().take() else { return Ok(None) };
        let store = app.state::<SettingsStore>();
        let mut settings = store.get(app);
        let good: Vec<&Take> = training.takes.iter().filter(|t| t.verdict != TakeVerdict::NotIt).collect();

        let result = if save && good.len() >= MIN_TAKES {
            let profile = profile_from(&good);
            crate::logs::info(format!(
                "voice setup saved: speech counts from {:.0} dB and {:.0} dB over the room, {} learned phrase(s), {} of {} takes usable",
                profile.speech_min_db,
                profile.speech_over_floor_db,
                profile.phrases.len(),
                good.len(),
                training.takes.len()
            ));
            settings.voice_profile = Some(profile.clone());
            store.set(app, settings.clone())?;
            Ok(Some(profile))
        } else if save {
            Err(format!("Say “clip that” at least {MIN_TAKES} times first."))
        } else {
            crate::logs::info("voice setup cancelled");
            Ok(None)
        };

        self.use_profile_threshold(app);
        if training.started_listener && !settings.voice_clip {
            self.shutdown();
            self.publish(app, |s| s.listening = false);
        }
        result
    }

    /// Back to the defaults, for someone whose setup made things worse.
    pub fn reset_profile(&self, app: &AppHandle) -> Result<(), String> {
        let store = app.state::<SettingsStore>();
        let mut settings = store.get(app);
        settings.voice_profile = None;
        store.set(app, settings)?;
        if !self.is_training() {
            set_speech_min_db(SPEECH_MIN_DB);
            set_speech_over_floor_db(SPEECH_OVER_FLOOR_DB);
        }
        crate::logs::info("voice setup reset to the defaults");
        Ok(())
    }

}

// ---------------------------------------------------------------------------------------------
// Listening
// ---------------------------------------------------------------------------------------------

fn start_listener(app: AppHandle, model: PathBuf, stop: Arc<AtomicBool>) {
    let (utterances, heard) = mpsc::sync_channel::<Utterance>(QUEUE);
    let mic_stop = stop.clone();
    let mic_app = app.clone();
    let _ = std::thread::Builder::new().name("voice-mic".into()).spawn(move || {
        // `listen` returns when the microphone should be reopened (a new default, a dead stream).
        // Errors are temporary too: a sleeping PC or a busy device comes back, so it keeps trying.
        let mut failures = 0u32;
        while !mic_stop.load(Ordering::SeqCst) {
            let wanted = mic_app.state::<SettingsStore>().get(&mic_app).voice_mic;
            let started = |_name: &str| {
                mic_app.state::<VoiceService>().publish(&mic_app, |s| {
                    s.listening = true;
                    s.error = None;
                });
            };
            match listen(&mic_stop, &utterances, wanted.as_deref(), &started) {
                Ok(()) => failures = 0,
                Err(e) => {
                    failures += 1;
                    // Loud once, then only occasionally: a missing mic would fill the log otherwise.
                    if failures == 1 || failures % 20 == 0 {
                        crate::logs::warn(format!("couldn't listen on the microphone ({failures}): {e}"));
                    }
                    if failures == MIC_FAILURES_BEFORE_COMPLAINING {
                        mic_app.state::<VoiceService>().publish(&mic_app, |s| {
                            s.error = Some(format!("Can't hear the microphone: {e}. Still trying."));
                        });
                    }
                    // Ease off as the failures mount, so a microphone that is never coming back
                    // costs a wakeup a minute rather than twenty.
                    std::thread::sleep((MIC_RETRY * failures).min(MIC_RETRY_MAX));
                }
            }
        }
        crate::logs::info("voice command stopped listening");
    });
    let _ = std::thread::Builder::new().name("voice-words".into()).spawn(move || {
        // The model is 74 MB and is held for as long as GetRekt runs. Nothing can be transcribed
        // before the microphone hands over a burst of speech, and on a PC whose microphone is
        // unplugged that never arrives at all — so it waits for the first one rather than loading
        // while the app starts. The first "clip that" of a session pays a moment for it.
        let mut loaded: Option<whisper_rs::WhisperContext> = None;
        while let Ok(Utterance { audio, level_db, over_floor_db, long }) = heard.recv() {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            if loaded.is_none() {
                match load_model(&model) {
                    Ok(ctx) => loaded = Some(ctx),
                    Err(e) => {
                        crate::logs::warn(format!("voice model failed to load: {e}"));
                        // Without it nothing can be understood, so don't keep claiming to listen.
                        let message = match captions::cpu_ready() {
                            Err(cpu) => cpu,
                            Ok(()) => "The voice model couldn't be loaded. Turn “clip that” off and on to fetch it again.".into(),
                        };
                        app.state::<VoiceService>().publish(&app, |s| {
                            s.listening = false;
                            s.error = Some(message);
                        });
                        return;
                    }
                }
            }
            let ctx = match loaded.as_ref() {
                Some(ctx) => ctx,
                None => return,
            };
            match transcribe(ctx, &audio) {
                Ok(text) => {
                    debug_log!("voice heard: {text:?} at {level_db:.0} dB");
                    let service = app.state::<VoiceService>();
                    service.publish(&app, |s| s.last_heard = Some(text.clone()));
                    // During a voice setup every short phrase is a take, never a command. Nonstop
                    // talk isn't someone saying "clip that" on cue, so it's left out.
                    if service.is_training() {
                        if !long {
                            service.record_take(&app, &text, level_db, over_floor_db);
                        }
                        continue;
                    }
                    let learned = app.state::<SettingsStore>().get(&app).voice_profile.map(|p| p.phrases).unwrap_or_default();
                    let command = is_command_with(&text, &learned);
                    // Never what was said (the log stays private), only that something was heard:
                    // tells "misheard" apart from "the mic sent nothing". Nonstop talk would fill
                    // the log a line every few seconds, so only short bursts are noted.
                    if !command && !long {
                        crate::logs::info(format!("voice command heard speech that wasn't the command ({} words)", text.split_whitespace().count()));
                    }
                    if command {
                        let last = service.last_trigger.load(Ordering::SeqCst);
                        if now_ms().saturating_sub(last) >= COOLDOWN.as_millis() as u64 {
                            service.last_trigger.store(now_ms(), Ordering::SeqCst);
                            let app = app.clone();
                            std::thread::spawn(move || run_command(&app));
                        }
                    }
                }
                Err(e) => crate::logs::warn(format!("voice transcription failed: {e}")),
            }
        }
    });
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// The built-in phrases, or one this voice taught during its setup.
pub fn is_command_with(text: &str, learned: &[String]) -> bool {
    if is_command(text) {
        return true;
    }
    let heard = words(text);
    learned.iter().map(|p| words(p)).any(|phrase| !phrase.is_empty() && heard.windows(phrase.len()).any(|w| w == phrase.as_slice()))
}

/// What "clip that" sounds like to the model for this voice, if a take is close enough to learn:
/// the one to three words nearest to "clip that", within three letters of it. "click that" and
/// "clip dat" qualify; "thank you" (the model's favourite guess for a noise) doesn't.
pub fn learnable(text: &str) -> Option<String> {
    let heard = words(text);
    let mut best: Option<(usize, String)> = None;
    for size in 1..=3 {
        for window in heard.windows(size) {
            let joined = window.concat();
            if joined.len() < 6 {
                continue;
            }
            let distance = edit_distance(&joined, "clipthat");
            if best.as_ref().is_none_or(|(d, _)| distance < *d) {
                best = Some((distance, window.join(" ")));
            }
        }
    }
    best.filter(|(d, _)| *d <= 3).map(|(_, phrase)| phrase)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut diagonal = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let above = row[j];
            row[j] = if a[i - 1] == b[j - 1] { diagonal } else { 1 + diagonal.min(above).min(row[j - 1]) };
            diagonal = above;
        }
    }
    row[b.len()]
}

/// Far from the mic, speech arrives quiet, and the model reads quiet audio worse (and invents words
/// for it). Turn it up to a steady peak first, but only up, and only so far.
fn normalized(audio: &[f32]) -> Vec<f32> {
    let peak = audio.iter().fold(0f32, |m, s| m.max(s.abs()));
    if peak <= f32::EPSILON {
        return audio.to_vec();
    }
    let gain = (TARGET_PEAK / peak).clamp(1.0, MAX_GAIN);
    audio.iter().map(|s| s * gain).collect()
}

fn median(levels: &[f32]) -> f32 {
    if levels.is_empty() {
        return speech_min_db();
    }
    let mut sorted = levels.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted[sorted.len() / 2]
}

/// Turns a setup's usable takes into a profile. The bar only ever moves down from the default:
/// a loud speaker gains nothing from a stricter one, and a quiet one gets heard.
fn profile_from(takes: &[&Take]) -> VoiceProfile {
    let quietest = takes.iter().map(|t| t.level_db).fold(f32::INFINITY, f32::min);
    let mut phrases: Vec<String> = Vec::new();
    for phrase in takes.iter().filter_map(|t| t.phrase.clone()) {
        if !phrases.contains(&phrase) && phrases.len() < MAX_PHRASES {
            phrases.push(phrase);
        }
    }
    let faintest = takes.iter().map(|t| t.over_floor_db).fold(f32::INFINITY, f32::min);
    VoiceProfile {
        speech_min_db: (quietest - PROFILE_MARGIN_DB).clamp(TRAINING_MIN_DB, SPEECH_MIN_DB),
        speech_over_floor_db: (faintest - OVER_FLOOR_MARGIN_DB).clamp(MIN_OVER_FLOOR_DB, SPEECH_OVER_FLOOR_DB),
        phrases,
        trained_at: now_ms(),
    }
}

/// "clip that", "clip it", "clip this", "reclip that", "get rekt clip that"...
pub fn is_command(text: &str) -> bool {
    let words = words(text);
    words.windows(2).any(|pair| {
        (matches!(pair[0].as_str(), "clip" | "clipped" | "clips" | "reclip") && matches!(pair[1].as_str(), "that" | "it" | "this" | "dat" | "thad"))
            // The "th" gets swallowed at the end of fast talk. Only after "clip" itself, though:
            // "my clips at the tournament" isn't a command.
            || (matches!(pair[0].as_str(), "clip" | "reclip") && pair[1] == "at")
    }) || words.iter().any(|w| w == "reclip")
}

/// The microphone to listen to: the one picked in Settings, else the Windows default. Returns its
/// id too, so the listener can notice when the default changes.
/// The picked microphone we last said was missing.
///
/// The retry loop rations its own message — loud once, then every twentieth. This one was logged
/// on every attempt regardless, which is what actually filled the log: 445 copies of it in 22
/// minutes against 23 of the message that was being rationed. Said once per device now, and again
/// if a different one goes missing or that one comes back and leaves again.
static MISSING_MIC: Mutex<Option<String>> = Mutex::new(None);

fn open_mic(wanted: Option<&str>) -> Result<(wasapi::Device, String, String), BoxError> {
    let enumerator = DeviceEnumerator::new()?;
    if let Some(id) = wanted {
        for device in &enumerator.get_device_collection(&Direction::Capture)? {
            let device = device?;
            if device.get_id()? == id {
                let (id, name) = (device.get_id()?, device.get_friendlyname()?);
                *MISSING_MIC.lock().unwrap_or_else(|e| e.into_inner()) = None;
                return Ok((device, id, name));
            }
        }
        let mut missing = MISSING_MIC.lock().unwrap_or_else(|e| e.into_inner());
        if missing.as_deref() != Some(id) {
            crate::logs::warn("the microphone picked for the voice command isn't connected; using the default");
            *missing = Some(id.to_string());
        }
    }
    let device = enumerator.get_default_device(&Direction::Capture)?;
    let (id, name) = (device.get_id()?, device.get_friendlyname()?);
    Ok((device, id, name))
}

/// Whether Windows' default microphone is still the one we opened.
fn default_mic_changed(opened: &str) -> bool {
    DeviceEnumerator::new()
        .and_then(|e| e.get_default_device(&Direction::Capture))
        .and_then(|d| d.get_id())
        .map(|id| id != opened)
        .unwrap_or(false)
}

/// Watches the mic level; hands each short burst of speech to the transcriber. Returns `Ok` when the
/// microphone should be reopened (the default changed), so the caller starts it again.
fn listen(stop: &AtomicBool, out: &mpsc::SyncSender<Utterance>, wanted: Option<&str>, on_start: &dyn Fn(&str)) -> Result<(), BoxError> {
    initialize_mta().ok()?;
    let format = WaveFormat::new(32, 32, &SampleType::Float, MIC_RATE as usize, 1, None);
    let (device, opened_id, opened_name) = open_mic(wanted)?;
    let following_default = wanted.is_none();
    let mut checked = Instant::now();
    let mut client = device.get_iaudioclient()?;
    client.initialize_client(&format, &Direction::Capture, &StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: 2_000_000 })?;
    let reader = client.get_audiocaptureclient()?;
    client.start_stream()?;
    crate::logs::info(format!("voice command listening on {opened_name}"));
    on_start(&opened_name);

    let block = format.get_blockalign() as usize;
    let mut bytes = Vec::new();
    let mut pending: VecDeque<f32> = VecDeque::new();
    let mut segmenter = Segmenter::new();
    let mut last_audio = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        // Following the default: notice a headset being plugged in, or Windows switching mic.
        if following_default && checked.elapsed() >= Duration::from_secs(3) {
            checked = Instant::now();
            if default_mic_changed(&opened_id) {
                crate::logs::info("the default microphone changed; the voice command is switching to it");
                return Ok(());
            }
        }
        while let Some(frames) = reader.get_next_packet_size()? {
            if frames == 0 {
                break;
            }
            last_audio = Instant::now();
            bytes.resize(frames as usize * block, 0);
            let (read, info) = reader.read_from_device(&mut bytes)?;
            let len = read as usize * block;
            if info.flags.silent {
                pending.extend(std::iter::repeat_n(0.0, len / 4));
            } else {
                pending.extend(bytes[..len].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
            }
        }

        // Nothing at all, not even silence: the stream is dead, so open it again.
        if last_audio.elapsed() >= MIC_STALL {
            crate::logs::warn("the microphone stopped sending audio; reopening it");
            return Ok(());
        }

        while pending.len() >= FRAME {
            let frame: Vec<f32> = pending.drain(..FRAME).collect();
            if let Some(piece) = segmenter.push(&frame) {
                if let Err(mpsc::TrySendError::Full(_)) = out.try_send(piece) {
                    debug_log!("the voice model is busy; skipped a piece of speech");
                }
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = client.stop_stream();
    Ok(())
}

/// Cuts the microphone's 20 ms frames into pieces worth transcribing. Counted in frames rather than
/// wall time, so the cuts are exact however bursty the audio arrives, and it can be tested.
struct Segmenter {
    floor_db: f32,
    speaking: bool,
    speech: Vec<f32>,
    /// The last moment before speech was noticed, so the first sound of a word isn't cut off.
    history: VecDeque<f32>,
    /// Levels of the loud frames in the current piece, for the voice setup's measurement.
    levels: Vec<f32>,
    loud_run: u32,
    /// Frames since speech began (or since the piece this one continues).
    length: u32,
    quiet_run: u32,
    /// The room's noise when the current speech began; speech itself nudges the floor up.
    floor_at_start: f32,
    /// This speech has already been cut once for running long.
    continued: bool,
}

impl Segmenter {
    fn new() -> Self {
        Segmenter {
            floor_db: -60.0,
            speaking: false,
            speech: Vec::new(),
            history: VecDeque::with_capacity(samples(PRE_ROLL_MS) + FRAME),
            levels: Vec::new(),
            loud_run: 0,
            length: 0,
            quiet_run: 0,
            floor_at_start: -60.0,
            continued: false,
        }
    }

    /// Takes one frame; returns a piece of speech when one is ready.
    fn push(&mut self, frame: &[f32]) -> Option<Utterance> {
        let db = 10.0 * (frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32 + 1e-10).log10();
        // The noise floor drifts down quickly and up slowly, so speech doesn't raise it.
        self.floor_db = if db < self.floor_db { self.floor_db * 0.9 + db * 0.1 } else { self.floor_db * 0.998 + db * 0.002 };
        let loud = db > self.floor_db + speech_over_floor_db() && db > speech_min_db();
        let mut ready = None;

        if self.speaking {
            self.speech.extend_from_slice(frame);
            self.length += 1;
            if loud {
                self.quiet_run = 0;
                self.levels.push(db);
            } else {
                self.quiet_run += 1;
            }
            if self.quiet_run >= frames(END_SILENCE_MS) {
                self.speaking = false;
                self.loud_run = 0;
                if self.length >= frames(MIN_UTTERANCE_MS) {
                    ready = Some(self.piece());
                }
                self.speech.clear();
            } else if self.length >= frames(MAX_UTTERANCE_MS) {
                // Still talking: check what's been said so far rather than throwing it away, and
                // start the next piece with its last second.
                ready = Some(self.piece());
                let keep = samples(OVERLAP_MS).min(self.speech.len());
                self.speech.drain(..self.speech.len() - keep);
                self.length = frames(OVERLAP_MS);
                self.levels.clear();
                self.continued = true;
            }
        } else {
            self.loud_run = if loud { self.loud_run + 1 } else { 0 };
            if self.loud_run >= 3 {
                self.speaking = true;
                self.length = 0;
                self.quiet_run = 0;
                self.continued = false;
                self.speech.clear();
                self.speech.extend(self.history.iter());
                self.speech.extend_from_slice(frame);
                self.levels.clear();
                self.levels.push(db);
                self.floor_at_start = self.floor_db;
            }
        }

        self.history.extend(frame);
        let excess = self.history.len().saturating_sub(samples(PRE_ROLL_MS));
        self.history.drain(..excess);
        ready
    }

    fn piece(&self) -> Utterance {
        let level_db = median(&self.levels);
        Utterance {
            audio: resample(&self.speech, MIC_RATE, WHISPER_RATE),
            level_db,
            over_floor_db: level_db - self.floor_at_start,
            long: self.continued || self.length >= frames(MAX_UTTERANCE_MS),
        }
    }
}

/// For the diagnostic examples: cuts a 48 kHz mono recording the way the listener would, returning
/// each piece (16 kHz, ready for the model) and whether it came from nonstop talk.
pub fn pieces(audio: &[f32]) -> Vec<(Vec<f32>, bool)> {
    let mut segmenter = Segmenter::new();
    audio.chunks_exact(FRAME).filter_map(|frame| segmenter.push(frame)).map(|piece| (piece.audio, piece.long)).collect()
}

fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    let ratio = from as f64 / to as f64;
    let out_len = (input.len() as f64 / ratio) as usize;
    (0..out_len)
        .map(|i| {
            let start = (i as f64 * ratio) as usize;
            let end = (((i + 1) as f64 * ratio) as usize).clamp(start + 1, input.len());
            input[start..end].iter().sum::<f32>() / (end - start) as f32
        })
        .collect()
}

/// Loads the model for listening; kept for as long as the voice command is on.
pub fn load_model(model: &PathBuf) -> Result<whisper_rs::WhisperContext, BoxError> {
    captions::cpu_ready()?;
    whisper_rs::install_logging_hooks();
    Ok(whisper_rs::WhisperContext::new_with_params(model.to_str().ok_or("model path")?, whisper_rs::WhisperContextParameters::default())?)
}

pub fn transcribe(ctx: &whisper_rs::WhisperContext, audio: &[f32]) -> Result<String, BoxError> {
    use whisper_rs::{FullParams, SamplingStrategy};
    let mut state = ctx.create_state()?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_n_threads(std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8) as i32);
    params.set_language(Some("en"));
    params.set_single_segment(true);
    params.set_no_timestamps(true);
    params.set_suppress_blank(true);
    // No prompt nudging it toward "clip that": that makes Whisper hear the phrase in any noise.
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    // Whisper wants at least a second; pad short commands with silence.
    let mut padded = normalized(audio);
    padded.resize(padded.len().max(WHISPER_RATE as usize + WHISPER_RATE as usize / 4), 0.0);
    // Whisper normally encodes a whole 30 s window. A command is a few seconds, so shrink the window
    // to fit (each unit is 20 ms): about 10x faster.
    let seconds = padded.len() as f32 / WHISPER_RATE as f32;
    params.set_audio_ctx(((seconds * 50.0) as i32 + 256).min(1500));
    // A command is a handful of words. Capping the output stops a looping guess on other talk
    // from burning seconds of CPU, and no retries at higher temperatures for the same reason.
    params.set_max_tokens(24);
    params.set_temperature_inc(0.0);
    params.set_no_context(true);
    state.full(params, &padded)?;
    let mut text = String::new();
    for i in 0..state.full_n_segments() {
        if let Some(segment) = state.get_segment(i) {
            text.push_str(&segment.to_str_lossy()?);
        }
    }
    Ok(drop_repeats(text.trim()))
}

/// Whisper sometimes loops on a short clip ("flip that car over flip that car over …"). Keeps the
/// first run of a phrase that then repeats back-to-back until the end.
fn drop_repeats(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let key = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    for period in 2..=words.len() / 2 {
        if (period..words.len()).all(|i| key(words[i]) == key(words[i % period])) {
            return words[..period].join(" ");
        }
    }
    text.to_string()
}

// ---------------------------------------------------------------------------------------------
// Clip, count down, post
// ---------------------------------------------------------------------------------------------


fn run_command(app: &AppHandle) {
    crate::logs::info("voice command heard: reclipping");
    crate::autopost::reclip(app, crate::autopost::Trigger::Voice);
}

#[cfg(test)]
mod tests {
    use super::{
        drop_repeats, is_command, is_command_with, learnable, normalized, profile_from, Segmenter, Take, TakeVerdict, Utterance, FRAME,
        MAX_GAIN, MAX_UTTERANCE_MS, MIN_OVER_FLOOR_DB, OVERLAP_MS, SPEECH_MIN_DB, SPEECH_OVER_FLOOR_DB, TARGET_PEAK, TRAINING_MIN_DB,
        WHISPER_RATE,
    };

    #[test]
    fn trims_looping_text() {
        assert_eq!(drop_repeats("Flip that car over Flip that car over Flip that car over Flip"), "Flip that car over");
        assert_eq!(drop_repeats("Nice shot. Nice shot. Nice"), "Nice shot.");
        assert_eq!(drop_repeats("Yo, clip it."), "Yo, clip it.");
        assert_eq!(drop_repeats("that was that"), "that was that");
    }

    #[test]
    fn hears_the_commands() {
        for text in ["Clip that!", "clip that", "Yo, clip it.", "reclip", "Get rekt, clip this", "clip dat", "get him get him clip at."] {
            assert!(is_command(text), "{text}");
        }
    }

    #[test]
    fn ignores_other_talk() {
        for text in ["that clip was crazy", "flip that", "clipboard", "I clipped my nails yesterday", "clipping", "my clips at the tournament", "I clipped at the start"] {
            assert!(!is_command(text), "{text}");
        }
    }

    #[test]
    fn learns_what_clip_that_sounds_like() {
        assert_eq!(learnable("Click that.").as_deref(), Some("click that"));
        assert_eq!(learnable("Clip bat!").as_deref(), Some("clip bat"));
        assert_eq!(learnable("okay, flip that").as_deref(), Some("flip that"));
        assert_eq!(learnable("Clipthat").as_deref(), Some("clipthat"));
    }

    #[test]
    fn never_learns_noise_or_other_talk() {
        // What the model tends to write for a cough, a breath or a keyboard.
        for text in ["", "Thank you.", "Thanks for watching!", "you", "Bye.", "[BLANK_AUDIO]", "that was sick", "let's go"] {
            assert_eq!(learnable(text), None, "{text:?}");
        }
    }

    #[test]
    fn learned_phrases_count_only_as_whole_words() {
        let learned = vec!["click that".to_string()];
        assert!(is_command_with("Click that!", &learned));
        assert!(is_command_with("yo click that", &learned));
        assert!(!is_command_with("click the button", &learned));
        assert!(!is_command_with("Click that!", &[]), "only for the voice that taught it");
        assert!(is_command_with("clip that", &[]), "built-in phrases still work");
    }

    fn take(level_db: f32, phrase: Option<&str>) -> Take {
        far_take(level_db, 20.0, phrase)
    }

    fn far_take(level_db: f32, over_floor_db: f32, phrase: Option<&str>) -> Take {
        let verdict = if phrase.is_some() { TakeVerdict::Learned } else { TakeVerdict::Understood };
        Take { heard: String::new(), level_db, over_floor_db, verdict, phrase: phrase.map(str::to_string) }
    }

    #[test]
    fn a_quiet_voice_lowers_the_bar() {
        let takes = [take(-44.0, None), take(-51.0, Some("click that")), take(-47.0, Some("click that"))];
        let profile = profile_from(&takes.iter().collect::<Vec<_>>());
        assert_eq!(profile.speech_min_db, -61.0, "quietest take minus the margin");
        assert_eq!(profile.phrases, vec!["click that"], "learned once, not per take");
    }

    #[test]
    fn the_bar_never_goes_stricter_or_into_the_noise() {
        let loud = [take(-20.0, None), take(-22.0, None), take(-25.0, None)];
        assert_eq!(profile_from(&loud.iter().collect::<Vec<_>>()).speech_min_db, SPEECH_MIN_DB);
        let whisper = [take(-70.0, None), take(-72.0, None), take(-69.0, None)];
        assert_eq!(profile_from(&whisper.iter().collect::<Vec<_>>()).speech_min_db, TRAINING_MIN_DB);
    }

    #[test]
    fn talking_from_across_the_room_lowers_the_headroom_needed() {
        // Two at the desk, two leaning back, two from across the room.
        let takes = [
            far_take(-38.0, 26.0, None),
            far_take(-40.0, 24.0, None),
            far_take(-49.0, 15.0, None),
            far_take(-50.0, 14.0, Some("click that")),
            far_take(-57.0, 9.0, Some("clip bat")),
            far_take(-58.0, 8.5, Some("click that")),
        ];
        let profile = profile_from(&takes.iter().collect::<Vec<_>>());
        assert_eq!(profile.speech_min_db, -66.0, "the furthest take sets the level, within the floor");
        assert_eq!(profile.speech_over_floor_db, 6.0, "8.5 dB of headroom minus the margin, never under 6");
        assert_eq!(profile.phrases, vec!["click that", "clip bat"]);
    }

    #[test]
    fn close_takes_leave_the_headroom_alone() {
        let takes = [take(-38.0, None), take(-41.0, None), take(-40.0, None)];
        assert_eq!(profile_from(&takes.iter().collect::<Vec<_>>()).speech_over_floor_db, SPEECH_OVER_FLOOR_DB);
        assert!(MIN_OVER_FLOOR_DB < SPEECH_OVER_FLOOR_DB);
    }

    const SILENCE_FRAME: [f32; FRAME] = [0.0; FRAME];

    fn voice_frame(n: usize) -> Vec<f32> {
        (0..FRAME).map(|i| 0.1 * ((n * FRAME + i) as f32 / 7.0).sin()).collect()
    }

    /// Runs `ms` of speech between stretches of silence and returns every piece cut from it.
    fn speak(ms: usize) -> Vec<Utterance> {
        let mut segmenter = Segmenter::new();
        let mut pieces = Vec::new();
        for _ in 0..100 {
            pieces.extend(segmenter.push(&SILENCE_FRAME));
        }
        for n in 0..ms / 20 {
            pieces.extend(segmenter.push(&voice_frame(n)));
        }
        for _ in 0..100 {
            pieces.extend(segmenter.push(&SILENCE_FRAME));
        }
        pieces
    }

    fn seconds(piece: &Utterance) -> f32 {
        piece.audio.len() as f32 / WHISPER_RATE as f32
    }

    #[test]
    fn a_short_phrase_is_one_piece() {
        let pieces = speak(700);
        assert_eq!(pieces.len(), 1);
        assert!(!pieces[0].long);
        // The phrase, the pre-roll before it and the pause that ended it.
        assert!((1.0..1.6).contains(&seconds(&pieces[0])), "{}s", seconds(&pieces[0]));
    }

    #[test]
    fn nonstop_talk_is_checked_a_piece_at_a_time() {
        // Ten seconds without a pause used to be thrown away whole, "clip that" and all.
        let pieces = speak(10_000);
        assert!(pieces.len() >= 3, "{} pieces", pieces.len());
        assert!(pieces.iter().all(|p| p.long));
        let longest = (MAX_UTTERANCE_MS + 300) as f32 / 1000.0;
        assert!(pieces.iter().all(|p| seconds(p) <= longest), "a piece ran over {longest}s");
        // Together, with the overlaps, the pieces cover all ten seconds.
        let covered: f32 = pieces.iter().map(seconds).sum::<f32>() - (pieces.len() - 1) as f32 * OVERLAP_MS as f32 / 1000.0;
        assert!(covered >= 10.0, "only {covered}s of 10s covered");
    }

    #[test]
    fn the_overlap_repeats_the_end_of_the_last_piece() {
        let pieces = speak(6_000);
        assert!(pieces.len() >= 2);
        let overlap = WHISPER_RATE as usize * OVERLAP_MS as usize / 1000;
        let (first, second) = (&pieces[0].audio, &pieces[1].audio);
        assert_eq!(&first[first.len() - overlap..], &second[..overlap], "the next piece starts with the last second of this one");
    }

    #[test]
    fn silence_and_a_click_are_not_speech() {
        assert!(speak(0).is_empty());
        // 40 ms: a key or a mouse click.
        assert!(speak(40).is_empty());
    }

    #[test]
    fn quiet_speech_is_turned_up_but_not_without_limit() {
        let far: Vec<f32> = (0..160).map(|i| 0.03 * (i as f32 / 5.0).sin()).collect();
        let peak = normalized(&far).iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!((peak - TARGET_PEAK).abs() < 0.01, "turned up to the target, got {peak}");

        let hiss = vec![0.0005f32, -0.0004, 0.0005];
        let peak = normalized(&hiss).iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!((peak - 0.0005 * MAX_GAIN).abs() < 1e-6, "noise isn't blown up into speech, got {peak}");

        let loud = vec![0.95f32, -0.97];
        assert_eq!(normalized(&loud), loud, "never turned down");
        assert_eq!(normalized(&[0.0, 0.0]), vec![0.0, 0.0]);
    }
}

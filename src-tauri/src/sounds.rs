//! Record start/end, Reclip and update chimes.
//!
//! The MP3s are embedded, decoded once through Media Foundation, trimmed of trailing silence and
//! handed to `PlaySound` as in-memory WAVs. Playback lives in the backend so it works mid-game, with
//! the island turned off, and without webview autoplay rules.

use std::sync::OnceLock;

use tauri::{AppHandle, Manager};
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::UI::Shell::SHCreateMemStream;

use crate::settings::SettingsStore;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

const START_MP3: &[u8] = include_bytes!("../sounds/record_start.mp3");
const END_MP3: &[u8] = include_bytes!("../sounds/record_end.mp3");
const RECLIP_MP3: &[u8] = include_bytes!("../sounds/reclipped.mp3");
const UPDATE_MP3: &[u8] = include_bytes!("../sounds/update.mp3");
const SHOT_MP3: &[u8] = include_bytes!("../sounds/camera.mp3");
const FRIEND_ON_MP3: &[u8] = include_bytes!("../sounds/friend_online.mp3");
const FRIEND_OFF_MP3: &[u8] = include_bytes!("../sounds/friend_offline.mp3");

/// Playback volume for every chime. PlaySound has no volume control, so samples are scaled at decode.
const VOLUME: f32 = 0.10;

/// Samples quieter than 1% of full scale (-40 dB) count as silence when trimming.
const AUDIBLE: u16 = 327;
/// Faded tail kept after the last audible sample so the chime's decay isn't cut dead.
const TAIL_MS: u32 = 150;

#[derive(Clone, Copy, Debug)]
pub enum Sound {
    Start,
    End,
    /// An instant replay was saved.
    Reclip,
    /// A new version is ready to install.
    Update,
    /// A screenshot was taken: a camera shutter.
    Shot,
    /// A friend's PC came up.
    FriendOn,
    /// A friend's PC went away.
    FriendOff,
}

impl Sound {
    /// Friends coming and going have their own switch: they're the only chimes that happen while
    /// you're doing nothing, so they're the ones somebody might want quiet on their own.
    fn is_friend(self) -> bool {
        matches!(self, Sound::FriendOn | Sound::FriendOff)
    }
}

static START_WAV: OnceLock<Option<Vec<u8>>> = OnceLock::new();
static END_WAV: OnceLock<Option<Vec<u8>>> = OnceLock::new();
static RECLIP_WAV: OnceLock<Option<Vec<u8>>> = OnceLock::new();
static UPDATE_WAV: OnceLock<Option<Vec<u8>>> = OnceLock::new();
static SHOT_WAV: OnceLock<Option<Vec<u8>>> = OnceLock::new();
static FRIEND_ON_WAV: OnceLock<Option<Vec<u8>>> = OnceLock::new();
static FRIEND_OFF_WAV: OnceLock<Option<Vec<u8>>> = OnceLock::new();

fn decode(mp3: &'static [u8]) -> Result<Vec<u8>, BoxError> {
    // Media Foundation needs COM; run on a short-lived MTA thread so callers can be anywhere.
    std::thread::spawn(move || unsafe {
        wasapi::initialize_mta().ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let result = (|| -> Result<Vec<u8>, BoxError> {
            let stream = SHCreateMemStream(Some(mp3)).ok_or("couldn't wrap sound in a stream")?;
            let reader = MFCreateSourceReaderFromByteStream(&MFCreateMFByteStreamOnStream(&stream)?, None)?;
            let index = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

            let pcm = MFCreateMediaType()?;
            pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            reader.SetCurrentMediaType(index, None, &pcm)?;
            let format = reader.GetCurrentMediaType(index)?;
            let rate = format.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
            let channels = format.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?;

            let mut samples = Vec::new();
            loop {
                let mut flags = 0u32;
                let mut sample = None;
                reader.ReadSample(index, 0, None, Some(&mut flags), None, Some(&mut sample))?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
                let Some(sample) = sample else { continue };
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
                buffer.Lock(&mut ptr, None, Some(&mut len))?;
                samples.extend_from_slice(std::slice::from_raw_parts(ptr, len as usize));
                buffer.Unlock()?;
            }

            // Trim the near-silent tail (the exports are ~2s but only ~0.5s is audible), ending on a
            // short fade so the cut doesn't click.
            let block = (channels * 2) as usize;
            let last_audible = samples
                .chunks_exact(2)
                .rposition(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs() > AUDIBLE)
                .map(|i| i * 2)
                .unwrap_or(0);
            let tail = (rate * TAIL_MS / 1000) as usize * block;
            let end = ((last_audible / block + 1) * block + tail).min(samples.len() / block * block);
            samples.truncate(end);
            let fade_start = end.saturating_sub(tail);
            let fade_len = (end - fade_start).max(1) as f32;
            for (i, chunk) in samples.chunks_exact_mut(2).enumerate() {
                let fade = if i * 2 >= fade_start { 1.0 - (i * 2 - fade_start) as f32 / fade_len } else { 1.0 };
                let v = (i16::from_le_bytes([chunk[0], chunk[1]]) as f32 * VOLUME * fade) as i16;
                chunk.copy_from_slice(&v.to_le_bytes());
            }

            Ok(wav(&samples, rate, channels as u16))
        })();
        let _ = MFShutdown();
        result
    })
    .join()
    .map_err(|_| "sound decoder panicked")?
}

fn wav(pcm: &[u8], rate: u32, channels: u16) -> Vec<u8> {
    let block_align = channels * 2;
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * block_align as u32).to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

fn cached(sound: Sound) -> Option<&'static [u8]> {
    let (cell, mp3) = match sound {
        Sound::Start => (&START_WAV, START_MP3),
        Sound::End => (&END_WAV, END_MP3),
        Sound::Reclip => (&RECLIP_WAV, RECLIP_MP3),
        Sound::Update => (&UPDATE_WAV, UPDATE_MP3),
        Sound::Shot => (&SHOT_WAV, SHOT_MP3),
        Sound::FriendOn => (&FRIEND_ON_WAV, FRIEND_ON_MP3),
        Sound::FriendOff => (&FRIEND_OFF_WAV, FRIEND_OFF_MP3),
    };
    cell.get_or_init(|| {
        decode(mp3)
            .inspect_err(|e| crate::logs::warn(format!("decoding {sound:?} sound failed: {e}")))
            .ok()
    })
    .as_deref()
}

/// Decode the chimes up front so the first recording doesn't wait on Media Foundation.
pub fn preload() {
    std::thread::spawn(|| {
        cached(Sound::Start);
        cached(Sound::End);
        cached(Sound::Reclip);
        cached(Sound::Update);
        cached(Sound::Shot);
        cached(Sound::FriendOn);
        cached(Sound::FriendOff);
    });
}

/// Whether a chime will actually play. Friends coming and going have a switch of their own on
/// top of the master one, so they can be quiet without silencing the recording chimes.
pub fn enabled(app: &AppHandle, sound: Sound) -> bool {
    let settings = app.state::<SettingsStore>().get(app);
    settings.sound_effects && (!sound.is_friend() || settings.friend_sounds)
}

pub fn play(app: &AppHandle, sound: Sound) {
    if !enabled(app, sound) {
        return;
    }
    let Some(wav) = cached(sound) else { return };
    // SND_MEMORY + SND_ASYNC needs the buffer to outlive playback; it's 'static.
    unsafe {
        let _ = PlaySoundW(PCWSTR(wav.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chimes_decode_and_trim() {
        for (name, mp3) in [("start", START_MP3), ("end", END_MP3), ("reclip", RECLIP_MP3), ("update", UPDATE_MP3), ("camera", SHOT_MP3)] {
            let wav = decode(mp3).expect("decodes");
            assert_eq!(&wav[..4], b"RIFF");
            let rate = u32::from_le_bytes(wav[24..28].try_into().unwrap());
            let byte_rate = u32::from_le_bytes(wav[28..32].try_into().unwrap());
            let seconds = (wav.len() - 44) as f64 / byte_rate as f64;
            println!("{name}: {rate} Hz, {seconds:.3}s after trimming");
            // Short chimes: trimming keeps the audible part plus a short fade.
            assert!(seconds > 0.2 && seconds < 2.5, "{name} trimmed to {seconds}s");
        }
    }
}

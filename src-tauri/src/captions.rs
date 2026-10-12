//! AI captions: speech-to-text with Whisper (whisper.cpp), entirely on this PC.
//!
//! The model is a one-time download into the app's data folder. Transcripts are stored next to the
//! clip as `<id>.captions.json`, with word-level timings for the word-by-word caption styles.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;

use crate::config::debug_log;
use crate::library;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub const DOWNLOAD_EVENT: &str = "captions://download";
pub const PROGRESS_EVENT: &str = "captions://progress";

/// Whisper wants 16 kHz mono.
pub(crate) const SAMPLE_RATE: u32 = 16_000;

#[derive(Clone, Copy)]
struct ModelInfo {
    id: &'static str,
    label: &'static str,
    file: &'static str,
    /// Approximate, for the download prompt; the real size comes from the server.
    size_mb: u32,
    hint: &'static str,
    /// Not offered for captions (e.g. the small English model the voice command listens with).
    hidden: bool,
}

const MODELS: &[ModelInfo] = &[
    ModelInfo { id: "base", label: "Fast", file: "ggml-base.bin", size_mb: 148, hint: "Seconds per clip. Good for clear speech.", hidden: false },
    ModelInfo { id: "small", label: "Accurate", file: "ggml-small.bin", size_mb: 488, hint: "Slower, better with game noise and accents.", hidden: false },
    ModelInfo { id: "voice", label: "Voice command", file: "ggml-tiny.en.bin", size_mb: 78, hint: "Listens for \"clip that\".", hidden: true },
];
const MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";
/// Silero voice activity detection (under 1 MB). Whisper only hears the parts with speech, so game
/// noise, music and gunfire don't turn into invented words.
const VAD_FILE: &str = "ggml-silero-v5.1.2.bin";
const VAD_URL: &str = "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin";
/// A single spoken word longer than this is Whisper stretching a word across a pause; its start is
/// pulled in so the caption appears when the word is actually said.
const LONGEST_WORD_MS: u64 = 1_200;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    pub id: &'static str,
    pub label: &'static str,
    pub size_mb: u32,
    pub hint: &'static str,
    pub installed: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Word {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    /// Detected language code, e.g. "en".
    pub language: String,
    pub model: String,
    pub words: Vec<Word>,
    /// Sounds Whisper tagged rather than transcribed, e.g. "(laughs)" or "[cheering]". Not shown as
    /// captions, but smart highlights use them.
    #[serde(default)]
    pub events: Vec<Word>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct DownloadProgress {
    id: &'static str,
    downloaded: u64,
    total: Option<u64>,
}

#[derive(Default)]
pub struct CaptionState {
    busy: AtomicBool,
}

fn models_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("models");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn model(id: &str) -> Result<ModelInfo, String> {
    MODELS.iter().copied().find(|m| m.id == id).ok_or_else(|| format!("unknown caption model {id}"))
}

/// ggml model files start with the magic 0x67676d6c ("lmgg" on disk).
fn looks_like_model(path: &Path) -> bool {
    use std::io::Read;
    let mut magic = [0u8; 4];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut magic)).is_ok() && u32::from_le_bytes(magic) == 0x6767_6d6c
}

pub fn models(app: &AppHandle) -> Result<Vec<ModelStatus>, String> {
    let dir = models_dir(app)?;
    Ok(MODELS
        .iter()
        .filter(|m| !m.hidden)
        .map(|m| ModelStatus {
            id: m.id,
            label: m.label,
            size_mb: m.size_mb,
            hint: m.hint,
            installed: looks_like_model(&dir.join(m.file)) && looks_like_model(&dir.join(VAD_FILE)),
        })
        .collect())
}

/// Downloads a model into the app's data folder, reporting progress. Resumes nothing: a partial
/// download is discarded and started again.
pub async fn download(app: &AppHandle, id: &str) -> Result<(), String> {
    let info = model(id)?;
    let dir = models_dir(app)?;
    let vad = dir.join(VAD_FILE);
    if !looks_like_model(&vad) {
        let bytes = reqwest::get(VAD_URL)
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("Couldn't reach the model download: {e}"))?
            .bytes()
            .await
            .map_err(|e| format!("Download interrupted: {e}"))?;
        let part = dir.join(format!("{VAD_FILE}.part"));
        std::fs::write(&part, &bytes).map_err(|e| e.to_string())?;
        if !looks_like_model(&part) {
            let _ = std::fs::remove_file(&part);
            return Err("The model download was incomplete. Try again.".into());
        }
        std::fs::rename(&part, &vad).map_err(|e| e.to_string())?;
    }

    let target = dir.join(info.file);
    if looks_like_model(&target) {
        return Ok(());
    }
    let part = dir.join(format!("{}.part", info.file));

    let response = reqwest::get(format!("{MODEL_URL}/{}", info.file))
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Couldn't reach the model download: {e}"))?;
    let total = response.content_length();
    let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut stream = response.bytes_stream();
    let (mut downloaded, mut last_emit) = (0u64, Instant::now());
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Download interrupted: {e}"))?;
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        downloaded += chunk.len() as u64;
        if last_emit.elapsed().as_millis() >= 200 {
            last_emit = Instant::now();
            let _ = app.emit(DOWNLOAD_EVENT, DownloadProgress { id: info.id, downloaded, total });
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);

    if total.is_some_and(|t| t != downloaded) || !looks_like_model(&part) {
        let _ = std::fs::remove_file(&part);
        return Err("The model download was incomplete. Try again.".into());
    }
    std::fs::rename(&part, &target).map_err(|e| e.to_string())?;
    let _ = app.emit(DOWNLOAD_EVENT, DownloadProgress { id: info.id, downloaded, total: Some(downloaded) });
    debug_log!("caption model {id} downloaded ({downloaded} bytes)");
    Ok(())
}

/// Where an installed model file is, if it's there.
pub fn installed_model(app: &AppHandle, id: &str) -> Option<PathBuf> {
    let path = models_dir(app).ok()?.join(model(id).ok()?.file);
    looks_like_model(&path).then_some(path)
}

fn transcript_path(app: &AppHandle, clip_id: &str) -> Result<PathBuf, String> {
    Ok(library::recordings_dir(app)?.join(format!("{clip_id}.captions.json")))
}

pub fn load(app: &AppHandle, clip_id: &str) -> Result<Option<Transcript>, String> {
    library::get(app, clip_id)?;
    let path = transcript_path(app, clip_id)?;
    match std::fs::read(&path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
        Err(_) => Ok(None),
    }
}

pub fn save(app: &AppHandle, clip_id: &str, transcript: &Transcript) -> Result<(), String> {
    library::get(app, clip_id)?;
    let json = serde_json::to_vec_pretty(transcript).map_err(|e| e.to_string())?;
    std::fs::write(transcript_path(app, clip_id)?, json).map_err(|e| e.to_string())
}

/// Transcribes a clip with the given model and stores the result.
pub fn transcribe(app: &AppHandle, clip_id: &str, model_id: &str, language: &str) -> Result<Transcript, String> {
    let state = app.state::<CaptionState>();
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("Already making captions".into());
    }
    let result = transcribe_inner(app, clip_id, model_id, language);
    state.busy.store(false, Ordering::SeqCst);
    result
}

fn transcribe_inner(app: &AppHandle, clip_id: &str, model_id: &str, language: &str) -> Result<Transcript, String> {
    let info = model(model_id)?;
    let dir = models_dir(app)?;
    let model_path = dir.join(info.file);
    let vad_path = dir.join(VAD_FILE);
    if !looks_like_model(&model_path) || !looks_like_model(&vad_path) {
        return Err("Download a caption model first".into());
    }
    let clip = library::get(app, clip_id)?;
    let started = Instant::now();
    let _ = app.emit(PROGRESS_EVENT, 0);

    let audio = decode_audio(PathBuf::from(&clip.video_path)).map_err(|e| format!("Couldn't read the clip's audio: {e}"))?;
    if audio.is_empty() {
        return Err("This clip has no sound to caption".into());
    }
    debug_log!("captions: {} s of audio decoded in {:?}", audio.len() / SAMPLE_RATE as usize, started.elapsed());

    let emitter = app.clone();
    let transcript = run_whisper(&model_path, &vad_path, info.id, language, &audio, move |percent| {
        let _ = emitter.emit(PROGRESS_EVENT, percent);
    })
    .map_err(|e| format!("Captioning failed: {e}"))?;
    debug_log!("captions: {} words in {:?}", transcript.words.len(), started.elapsed());

    save(app, clip_id, &transcript)?;
    let _ = app.emit(PROGRESS_EVENT, 100);
    Ok(transcript)
}

/// Transcribes a file with a model file, for the diagnostics example.
#[doc(hidden)]
pub fn transcribe_file(model: PathBuf, vad: PathBuf, video: PathBuf, language: &str) -> Result<Transcript, BoxError> {
    let audio = decode_audio(video)?;
    run_whisper(&model, &vad, "base", language, &audio, |_| {})
}

fn run_whisper(
    model: &Path,
    vad: &Path,
    model_id: &str,
    language: &str,
    audio: &[f32],
    progress: impl FnMut(i32) + 'static,
) -> Result<Transcript, BoxError> {
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

    cpu_ready()?;
    // Keep whisper.cpp's own logging off the console.
    whisper_rs::install_logging_hooks();
    let path = model.to_str().ok_or("model path isn't valid text")?;
    let ctx = WhisperContext::new_with_params(path, WhisperContextParameters::default())?;
    let mut state = ctx.create_state()?;

    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);
    params.set_n_threads(threads as i32);
    // "auto" guesses from the first seconds, which goes wrong when they're only game noise;
    // the editor defaults to English and offers the rest.
    params.set_language(Some(if language.is_empty() { "auto" } else { language }));
    params.set_translate(false);
    // One word per segment, each with its own timing: what word-by-word captions need.
    params.set_token_timestamps(true);
    params.set_max_len(1);
    params.set_split_on_word(true);
    params.set_suppress_blank(true);
    params.set_suppress_nst(true);
    params.set_vad_model_path(Some(vad.to_str().ok_or("model path isn't valid text")?));
    params.enable_vad(true);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_progress_callback_safe(Box::new(progress) as Box<dyn FnMut(i32)>);

    state.full(params, audio)?;

    let language = whisper_rs::get_lang_str(state.full_lang_id_from_state()).unwrap_or("en").to_string();
    let (mut words, mut events) = (Vec::new(), Vec::new());
    for i in 0..state.full_n_segments() {
        let Some(segment) = state.get_segment(i) else { continue };
        let text = segment.to_str_lossy()?.trim().to_string();
        if text.is_empty() {
            continue;
        }
        // Whisper marks non-speech like [music] or (laughs): not captions, but worth keeping.
        if text.starts_with('[') || text.starts_with('(') || text.starts_with('*') {
            let start_ms = (segment.start_timestamp().max(0) * 10) as u64;
            let end_ms = ((segment.end_timestamp().max(0) * 10) as u64).max(start_ms + 80);
            events.push(Word { text, start_ms, end_ms });
            continue;
        }
        // Timestamps are in centiseconds.
        let end_ms = (segment.end_timestamp().max(0) * 10) as u64;
        let start_ms = ((segment.start_timestamp().max(0) * 10) as u64).max(end_ms.saturating_sub(LONGEST_WORD_MS));
        let end_ms = end_ms.max(start_ms + 80);
        words.push(Word { text, start_ms, end_ms });
    }
    drop_phantoms(&mut words);
    Ok(Transcript { language, model: model_id.to_string(), words, events })
}

/// Whisper's habit on near-silence: stock phrases ("Thank you.", "you", "Bye.") with no speech
/// around them. Only removed when they stand alone, so a real "thank you" mid-sentence stays.
fn drop_phantoms(words: &mut Vec<Word>) {
    const PHANTOMS: &[&str] = &["you", "thank you", "thanks", "thanks for watching", "bye", "to my", "subscribe", "okay"];
    const ALONE_MS: u64 = 1_500;
    let clean = |t: &str| t.trim_matches(|c: char| !c.is_alphanumeric() && c != ' ').to_lowercase();
    let mut i = 0;
    while i < words.len() {
        // A run of words with no big gaps between them.
        let mut j = i + 1;
        while j < words.len() && words[j].start_ms < words[j - 1].end_ms + ALONE_MS {
            j += 1;
        }
        let phrase = words[i..j].iter().map(|w| clean(&w.text)).collect::<Vec<_>>().join(" ");
        // A lone short word ("the", "to", "my") floating seconds from any speech says nothing.
        let lone_filler = j - i == 1 && phrase.chars().count() <= 3;
        if lone_filler || (j - i <= 3 && PHANTOMS.contains(&phrase.as_str())) {
            words.drain(i..j);
        } else {
            i = j;
        }
    }
}

/// The clip's audio as 16 kHz mono floats: mixed down and resampled from what Media Foundation decodes.
pub fn decode_audio(path: PathBuf) -> Result<Vec<f32>, BoxError> {
    std::thread::spawn(move || unsafe {
        let _ = wasapi::initialize_mta();
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let result = (|| -> Result<Vec<f32>, BoxError> {
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)?;
            let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            if reader.SetStreamSelection(stream, true).is_err() {
                return Ok(Vec::new());
            }
            let pcm = MFCreateMediaType()?;
            pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            reader.SetCurrentMediaType(stream, None, &pcm)?;
            let current = reader.GetCurrentMediaType(stream)?;
            let rate = current.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
            let channels = current.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?.max(1) as usize;

            let mut mono: Vec<f32> = Vec::new();
            loop {
                let (mut flags, mut sample) = (0u32, None);
                reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
                let Some(sample) = sample else { continue };
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
                buffer.Lock(&mut ptr, None, Some(&mut len))?;
                let bytes = std::slice::from_raw_parts(ptr, len as usize);
                for frame in bytes.chunks_exact(2 * channels) {
                    let sum: f32 = frame.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]) as f32).sum();
                    mono.push(sum / channels as f32 / 32768.0);
                }
                buffer.Unlock()?;
            }
            Ok(resample(&mono, rate, SAMPLE_RATE))
        })();
        let _ = MFShutdown();
        result
    })
    .join()
    .map_err(|_| "audio thread panicked")?
}

/// Box-filtered downsampling: averages each output sample's span of input. Plenty for speech.
fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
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

/// Whisper is built for AVX2, FMA and F16C (see .cargo/config.toml). On a CPU without them it would
/// hit an instruction the processor doesn't have and Windows would end GetRekt on the spot, so the
/// voice command and captions ask first and say no instead.
pub fn cpu_ready() -> Result<(), String> {
    let missing: Vec<&str> = [
        ("AVX2", std::arch::is_x86_feature_detected!("avx2")),
        ("FMA", std::arch::is_x86_feature_detected!("fma")),
        ("F16C", std::arch::is_x86_feature_detected!("f16c")),
    ]
    .into_iter()
    .filter_map(|(name, present)| (!present).then_some(name))
    .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("This PC's processor is too old for speech recognition (it has no {}).", missing.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_keeps_duration() {
        let input = vec![0.5f32; 48_000];
        let out = resample(&input, 48_000, 16_000);
        assert_eq!(out.len(), 16_000);
        assert!(out.iter().all(|v| (v - 0.5).abs() < 1e-6));
    }
}

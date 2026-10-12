//! Shows what the voice command hears: the default microphone Windows hands GetRekt, its level, and
//! (with a model path) what the words come out as.
//! Run: `cargo run --release --example mic_probe -- [seconds] [ggml-tiny.en.bin]`
//! Set `MIC=<part of a name>` to measure a specific microphone instead of the default.

use std::time::{Duration, Instant};

use wasapi::{initialize_mta, Direction, DeviceEnumerator, SampleType, StreamMode, WaveFormat};

const RATE: u32 = 48_000;
/// Same 20 ms frames and thresholds as the voice command.
const FRAME: usize = (RATE / 50) as usize;
const SPEECH_OVER_FLOOR_DB: f32 = 12.0;
const SPEECH_MIN_DB: f32 = -48.0;

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let seconds: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(15);
    initialize_mta().ok()?;

    let enumerator = DeviceEnumerator::new()?;
    let default = enumerator.get_default_device(&Direction::Capture)?;
    println!("default microphone: {}", default.get_friendlyname()?);
    let device = match std::env::var("MIC") {
        Ok(wanted) => {
            let wanted = wanted.to_lowercase();
            let mut found = None;
            for candidate in &enumerator.get_device_collection(&Direction::Capture)? {
                let candidate = candidate?;
                if candidate.get_friendlyname()?.to_lowercase().contains(&wanted) {
                    found = Some(candidate);
                    break;
                }
            }
            found.ok_or("no microphone matches MIC")?
        }
        Err(_) => default,
    };
    println!("measuring: {}", device.get_friendlyname()?);
    println!("all microphones:");
    for other in &enumerator.get_device_collection(&Direction::Capture)? {
        let other = other?;
        println!("  {} ({:?})", other.get_friendlyname()?, other.get_state()?);
    }

    let format = WaveFormat::new(32, 32, &SampleType::Float, RATE as usize, 1, None);
    let mut client = device.get_iaudioclient()?;
    client.initialize_client(&format, &Direction::Capture, &StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: 2_000_000 })?;
    let reader = client.get_audiocaptureclient()?;
    client.start_stream()?;
    println!("\nlistening for {seconds}s: speak normally, then say \"clip that\"\n");

    let block = format.get_blockalign() as usize;
    let model = std::env::args().nth(2);
    let mut recorded: Vec<f32> = Vec::new();
    let (mut bytes, mut pending) = (Vec::new(), Vec::<f32>::new());
    let (mut floor_db, mut loud_frames, mut peak_db) = (-60f32, 0u32, -120f32);
    let (started, mut printed) = (Instant::now(), Instant::now());

    while started.elapsed() < Duration::from_secs(seconds) {
        while let Some(frames) = reader.get_next_packet_size()? {
            if frames == 0 {
                break;
            }
            bytes.resize(frames as usize * block, 0);
            let (read, info) = reader.read_from_device(&mut bytes)?;
            let len = read as usize * block;
            if info.flags.silent {
                pending.extend(std::iter::repeat_n(0.0, len / 4));
            } else {
                pending.extend(bytes[..len].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
            }
        }
        while pending.len() >= FRAME {
            let frame: Vec<f32> = pending.drain(..FRAME).collect();
            if model.is_some() {
                recorded.extend_from_slice(&frame);
            }
            let db = 10.0 * (frame.iter().map(|s| s * s).sum::<f32>() / FRAME as f32 + 1e-10).log10();
            floor_db = if db < floor_db { floor_db * 0.9 + db * 0.1 } else { floor_db * 0.998 + db * 0.002 };
            peak_db = peak_db.max(db);
            if db > floor_db + SPEECH_OVER_FLOOR_DB && db > SPEECH_MIN_DB {
                loud_frames += 1;
            }
        }
        if printed.elapsed() >= Duration::from_secs(1) {
            printed = Instant::now();
            println!("{:>2}s  peak {peak_db:>6.1} dB  floor {floor_db:>6.1} dB  speech frames {loud_frames}", started.elapsed().as_secs());
            peak_db = -120.0;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("\nspeech frames seen: {loud_frames} (zero means the microphone sent silence)");

    if let Some(model) = model {
        // Same path as the voice command: 48 kHz mono down to 16 kHz, then the tiny English model.
        let audio: Vec<f32> = (0..recorded.len() / 3).map(|i| recorded[i * 3]).collect();
        let ctx = getrekt_lib::diagnostics::voice_model(&std::path::PathBuf::from(model))?;
        let text = getrekt_lib::diagnostics::voice_transcribe(&ctx, &audio)?;
        println!("heard: {text:?}");
        println!("counts as the command: {}", getrekt_lib::diagnostics::is_command(&text));
    }
    Ok(())
}

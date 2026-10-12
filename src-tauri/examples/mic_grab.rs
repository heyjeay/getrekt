//! Takes the microphone exclusively for a while, the way a voice-chat app or a driver reset does,
//! so the voice command loses its stream and has to recover.
//! Run: `cargo run --release --example mic_grab -- [seconds]`

use std::time::Duration;

use wasapi::{initialize_mta, Direction, DeviceEnumerator, StreamMode};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let seconds: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(12);
    initialize_mta().ok()?;

    let device = DeviceEnumerator::new()?.get_default_device(&Direction::Capture)?;
    println!("taking {} for {seconds}s", device.get_friendlyname()?);

    let mut client = device.get_iaudioclient()?;
    let format = device.get_device_format()?;
    let (period, _min) = client.get_device_period()?;
    client.initialize_client(
        &format,
        &Direction::Capture,
        &StreamMode::PollingExclusive { buffer_duration_hns: period, period_hns: period },
    )?;
    client.start_stream()?;
    println!("held. anything else listening should have been kicked off");

    std::thread::sleep(Duration::from_secs(seconds));
    client.stop_stream()?;
    println!("released");
    Ok(())
}

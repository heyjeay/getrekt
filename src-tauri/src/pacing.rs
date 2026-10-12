//! Output frame pacing, the way OBS does it: capture as fast as the source produces frames, then
//! place them on a fixed output clock (e.g. exactly 60 fps) with timestamps tied to real time.
//!
//! Throttling capture to "one frame per 16.67ms" instead lands on the monitor's refresh ticks: on a
//! 240Hz display the next tick after 16.67ms is often 20.8ms, so a 60 fps game recorded at ~48 real
//! frames per second and the encoder padded the rest with repeats. That's the judder this replaces.

use std::time::Duration;

pub const TICKS_PER_SECOND: i64 = 10_000_000;

/// How often Windows Graphics Capture may deliver frames: well above the output rate, so every
/// output slot has a fresh frame whenever the game renders one. Extra frames are just skipped.
pub fn capture_interval(fps: u32) -> Duration {
    let frame = 1_000_000 / fps.max(1) as u64;
    Duration::from_micros((frame / 3).max(2_000))
}

pub struct Pacer {
    interval: i64,
    origin: Option<i64>,
    last_slot: Option<i64>,
    last_ts: i64,
}

impl Pacer {
    pub fn new(fps: u32) -> Self {
        Self { interval: TICKS_PER_SECOND / fps.max(1) as i64, origin: None, last_slot: None, last_ts: 0 }
    }

    /// The presentation time for a captured frame, or `None` when its output slot is already filled.
    ///
    /// Each frame goes to the nearest slot on the output clock. A game faster than the output fills
    /// every slot with a distinct frame; a slower one leaves gaps, which play back as the previous
    /// frame held, exactly as the game showed it. The timeline never drifts from real time.
    pub fn place(&mut self, capture_ts: i64) -> Option<i64> {
        let origin = *self.origin.get_or_insert(capture_ts);
        self.last_ts = capture_ts;
        let slot = (capture_ts - origin + self.interval / 2).div_euclid(self.interval);
        if self.last_slot.is_some_and(|last| slot <= last) {
            return None;
        }
        self.last_slot = Some(slot);
        Some(slot * self.interval)
    }

    /// Removes real time from the timeline (a pause), keeping one frame's display time.
    pub fn close_gap(&mut self, resume_ts: i64) {
        let gap = resume_ts - self.last_ts - self.interval;
        if let (Some(origin), true) = (self.origin.as_mut(), gap > 0) {
            *origin += gap;
        }
    }

    /// Length of the paced timeline so far.
    pub fn duration_ticks(&self) -> i64 {
        self.last_slot.map_or(0, |slot| (slot + 1) * self.interval)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 10_000;

    /// A 92 fps game (like the measured FiveM capture) should fill every 60 fps slot exactly once.
    #[test]
    fn faster_source_fills_every_slot_once() {
        let mut pacer = Pacer::new(60);
        let frame = TICKS_PER_SECOND / 92;
        let placed: Vec<i64> = (0..92 * 3).filter_map(|i| pacer.place(1_000 * MS + i * frame)).collect();
        let slots: Vec<i64> = placed.iter().map(|t| t / (TICKS_PER_SECOND / 60)).collect();
        assert!(slots.windows(2).all(|w| w[1] == w[0] + 1), "no repeated or missing slots");
        assert!((178..=181).contains(&slots.len()), "about 60 per second, got {}", slots.len());
    }

    /// Frames arriving on 240Hz ticks at 16.67 or 20.83ms must not drift or double up.
    #[test]
    fn refresh_tick_jitter_stays_on_the_clock() {
        let mut pacer = Pacer::new(60);
        let tick = TICKS_PER_SECOND / 240;
        let (mut ts, mut last) = (0i64, None);
        for i in 0..600 {
            ts += if i % 3 == 0 { tick * 5 } else { tick * 4 };
            if let Some(t) = pacer.place(ts) {
                // Placed within half a frame of when it was actually captured.
                assert!((t - (ts - tick * 5)).abs() <= TICKS_PER_SECOND / 120 + tick);
                assert!(last.is_none_or(|l| t > l));
                last = Some(t);
            }
        }
    }

    #[test]
    fn pause_is_removed_from_the_timeline() {
        let mut pacer = Pacer::new(60);
        let frame = TICKS_PER_SECOND / 60;
        for i in 0..60 {
            pacer.place(i * frame);
        }
        let resume = 59 * frame + 5 * TICKS_PER_SECOND;
        pacer.close_gap(resume);
        assert_eq!(pacer.place(resume), Some(60 * frame));
    }
}

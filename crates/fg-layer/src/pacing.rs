//! Decides when generated and real frames are shown.
//!
//! When real frame N arrives, the frame between N-1 and N is shown at once and N itself is
//! held for half a real interval, so frames come out evenly spaced.

use std::time::{Duration, Instant};

const SMOOTHING: f64 = 0.2;

#[derive(Debug, PartialEq)]
pub struct Schedule {
    pub show_generated_now: bool,
    pub show_real_at: Instant,
}

pub struct Pacer {
    last_frame: Option<Instant>,
    interval: Option<Duration>,
    shortest: Duration,
    longest: Duration,
}

impl Pacer {
    pub fn new(shortest: Duration, longest: Duration) -> Pacer {
        Pacer { last_frame: None, interval: None, shortest, longest }
    }

    pub fn interval(&self) -> Option<Duration> {
        self.interval
    }

    pub fn on_real_frame(&mut self, now: Instant) -> Schedule {
        let elapsed = self.last_frame.map(|last| now.saturating_duration_since(last));
        self.last_frame = Some(now);
        let plain = Schedule { show_generated_now: false, show_real_at: now };

        let Some(elapsed) = elapsed else { return plain };
        if elapsed < self.shortest || elapsed > self.longest {
            self.interval = None;
            return plain;
        }
        let smoothed = match self.interval {
            Some(interval) => interval.mul_f64(1.0 - SMOOTHING) + elapsed.mul_f64(SMOOTHING),
            None => elapsed,
        };
        self.interval = Some(smoothed);
        Schedule { show_generated_now: true, show_real_at: now + smoothed / 2 }
    }
}

/// Spaces real frames at a fixed rate. Never bursts to catch up after a stall.
#[derive(Default)]
pub struct FrameLimiter {
    next: Option<Instant>,
}

impl FrameLimiter {
    pub fn reset(&mut self) {
        self.next = None;
    }

    /// How long the caller must wait before presenting; records the present as happening then.
    pub fn delay(&mut self, now: Instant, period: Duration) -> Duration {
        let due = match self.next {
            Some(next) if next + period > now => next,
            _ => now,
        };
        self.next = Some(due + period);
        due.saturating_duration_since(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pacer() -> Pacer {
        Pacer::new(Duration::from_millis(8), Duration::from_millis(100))
    }

    #[test]
    fn limiter_spaces_fast_frames() {
        let start = Instant::now();
        let period = Duration::from_millis(33);
        let mut limiter = FrameLimiter::default();
        assert_eq!(limiter.delay(start, period), Duration::ZERO);
        assert_eq!(limiter.delay(start + Duration::from_millis(10), period), Duration::from_millis(23));
        assert_eq!(limiter.delay(start + Duration::from_millis(40), period), Duration::from_millis(26));
    }

    #[test]
    fn limiter_does_not_burst_after_a_stall() {
        let start = Instant::now();
        let period = Duration::from_millis(33);
        let mut limiter = FrameLimiter::default();
        limiter.delay(start, period);
        assert_eq!(limiter.delay(start + Duration::from_millis(500), period), Duration::ZERO);
        assert_eq!(limiter.delay(start + Duration::from_millis(510), period), Duration::from_millis(23));
    }

    #[test]
    fn first_frame_is_shown_plain() {
        let now = Instant::now();
        let schedule = pacer().on_real_frame(now);
        assert_eq!(schedule, Schedule { show_generated_now: false, show_real_at: now });
    }

    #[test]
    fn steady_frames_are_split_evenly() {
        let start = Instant::now();
        let mut pacer = pacer();
        pacer.on_real_frame(start);
        let second = start + Duration::from_millis(25);
        let schedule = pacer.on_real_frame(second);
        assert!(schedule.show_generated_now);
        assert_eq!(schedule.show_real_at, second + Duration::from_micros(12_500));
    }

    #[test]
    fn jitter_is_smoothed() {
        let start = Instant::now();
        let mut pacer = pacer();
        pacer.on_real_frame(start);
        let mut now = start;
        for _ in 0..20 {
            now += Duration::from_millis(25);
            pacer.on_real_frame(now);
        }
        now += Duration::from_millis(40);
        pacer.on_real_frame(now);
        let interval = pacer.interval().unwrap();
        assert!(interval > Duration::from_millis(25) && interval < Duration::from_millis(30));
    }

    #[test]
    fn stall_resets_without_generation() {
        let start = Instant::now();
        let mut pacer = pacer();
        pacer.on_real_frame(start);
        pacer.on_real_frame(start + Duration::from_millis(25));
        let stalled = start + Duration::from_millis(500);
        let schedule = pacer.on_real_frame(stalled);
        assert_eq!(schedule, Schedule { show_generated_now: false, show_real_at: stalled });
        assert!(pacer.interval().is_none());
    }

    #[test]
    fn too_fast_frames_are_not_doubled() {
        let start = Instant::now();
        let mut pacer = pacer();
        pacer.on_real_frame(start);
        let schedule = pacer.on_real_frame(start + Duration::from_millis(2));
        assert!(!schedule.show_generated_now);
    }
}

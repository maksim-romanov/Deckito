//! Decides when generated and real frames are shown.
//!
//! With `n` generated frames per real frame, real frame N is held for `n / (n + 1)` of a real
//! interval and the `n` frames between N-1 and N are shown at `k / (n + 1)` of an interval from
//! its arrival, so everything comes out evenly spaced.

use std::time::{Duration, Instant};

pub const SMOOTHING: f64 = 0.2;
pub const FILL_ABOVE: f64 = 1.08;
pub const PLAIN_BELOW: f64 = 1.02;

pub const MAX_GENERATED: usize = 4;

/// How many generated frames follow each real frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Factor(u8);

impl Factor {
    pub const SINGLE: Factor = Factor(1);

    pub fn new(generated: usize) -> Option<Factor> {
        (1..=MAX_GENERATED)
            .contains(&generated)
            .then_some(Factor(generated as u8))
    }

    pub fn generated(self) -> usize {
        self.0 as usize
    }

    /// Position of generated frame `index` (0-based) between the previous (0) and current (1) real frame.
    pub fn t(self, index: usize) -> f32 {
        (index + 1) as f32 / (self.generated() + 1) as f32
    }

    /// Fewest swapchain images to add on top of the game's own: the game's next image, the frames of
    /// the current round waiting to be shown, and one straggler from the previous round.
    pub fn minimum_extra_images(self) -> u32 {
        2 * u32::from(self.0) + 3
    }

    /// Images to ask for: the minimum plus a whole round of slack, because the compositor keeps
    /// shown images longer than the schedule alone implies.
    pub fn extra_images(self) -> u32 {
        3 * u32::from(self.0) + 4
    }

    /// Real frames per second that keep the shown rate at `shown`.
    pub fn real_cap(self, shown: u32) -> u32 {
        (shown / (u32::from(self.0) + 1)).max(1)
    }
}

#[derive(Debug, PartialEq)]
pub struct Schedule {
    /// How many generated frames to show (0 when the real frame goes out plain).
    pub generated: usize,
    /// Position of each generated frame between the previous (0) and current (1) real frame.
    pub t: [f32; MAX_GENERATED],
    pub generated_at: [Instant; MAX_GENERATED],
    pub real_at: Instant,
    /// Position between the previous (0) and current (1) real frame of the interpolated frame
    /// shown in the real frame's place at `real_at`; `None` shows the real frame itself.
    pub replace_real: Option<f32>,
}

impl Schedule {
    pub fn shift(&mut self, by: Duration) {
        for time in &mut self.generated_at[..self.generated] {
            *time += by;
        }
        self.real_at += by;
    }

    /// Keeps at most `most` generated frames, spread evenly over those planned.
    pub fn limit(mut self, most: usize) -> Schedule {
        if self.generated <= most {
            return self;
        }
        let planned = self.generated;
        let (t, at) = (self.t, self.generated_at);
        for index in 0..most {
            let from = ((2 * index + 1) * planned) / (2 * most.max(1));
            self.t[index] = t[from];
            self.generated_at[index] = at[from];
        }
        self.generated = most;
        self
    }

    pub fn plain(now: Instant) -> Schedule {
        Schedule {
            generated: 0,
            t: [0.0; MAX_GENERATED],
            generated_at: [now; MAX_GENERATED],
            real_at: now,
            replace_real: None,
        }
    }
}

pub struct Pacer {
    last_frame: Option<Instant>,
    interval: Option<Duration>,
    shortest: Duration,
    longest: Duration,
}

impl Pacer {
    pub fn new(shortest: Duration, longest: Duration) -> Pacer {
        Pacer {
            last_frame: None,
            interval: None,
            shortest,
            longest,
        }
    }

    #[cfg(test)]
    pub fn interval(&self) -> Option<Duration> {
        self.interval
    }

    pub fn on_real_frame(&mut self, now: Instant, factor: Factor) -> Schedule {
        let elapsed = self.last_frame.map(|last| now.saturating_duration_since(last));
        self.last_frame = Some(now);
        let plain = Schedule::plain(now);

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
        let parts = factor.generated() as u32 + 1;
        let mut generated_at = [now; MAX_GENERATED];
        for (index, slot) in generated_at.iter_mut().enumerate().take(factor.generated()) {
            *slot = now + smoothed * index as u32 / parts;
        }
        Schedule {
            generated: factor.generated(),
            t: std::array::from_fn(|index| factor.t(index)),
            generated_at,
            real_at: now + smoothed * (parts - 1) / parts,
            replace_real: None,
        }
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
        assert_eq!(
            limiter.delay(start + Duration::from_millis(10), period),
            Duration::from_millis(23)
        );
        assert_eq!(
            limiter.delay(start + Duration::from_millis(40), period),
            Duration::from_millis(26)
        );
    }

    #[test]
    fn limiter_does_not_burst_after_a_stall() {
        let start = Instant::now();
        let period = Duration::from_millis(33);
        let mut limiter = FrameLimiter::default();
        limiter.delay(start, period);
        assert_eq!(
            limiter.delay(start + Duration::from_millis(500), period),
            Duration::ZERO
        );
        assert_eq!(
            limiter.delay(start + Duration::from_millis(510), period),
            Duration::from_millis(23)
        );
    }

    #[test]
    fn first_frame_is_shown_plain() {
        let now = Instant::now();
        let schedule = pacer().on_real_frame(now, Factor::SINGLE);
        assert_eq!(schedule, Schedule::plain(now));
    }

    #[test]
    fn steady_frames_are_split_evenly() {
        let start = Instant::now();
        let mut pacer = pacer();
        pacer.on_real_frame(start, Factor::SINGLE);
        let second = start + Duration::from_millis(25);
        let schedule = pacer.on_real_frame(second, Factor::SINGLE);
        assert_eq!(schedule.generated, 1);
        assert_eq!(schedule.generated_at[0], second);
        assert_eq!(schedule.real_at, second + Duration::from_micros(12_500));
    }

    #[test]
    fn jitter_is_smoothed() {
        let start = Instant::now();
        let mut pacer = pacer();
        pacer.on_real_frame(start, Factor::SINGLE);
        let mut now = start;
        for _ in 0..20 {
            now += Duration::from_millis(25);
            pacer.on_real_frame(now, Factor::SINGLE);
        }
        now += Duration::from_millis(40);
        pacer.on_real_frame(now, Factor::SINGLE);
        let interval = pacer.interval().unwrap();
        assert!(interval > Duration::from_millis(25) && interval < Duration::from_millis(30));
    }

    #[test]
    fn stall_resets_without_generation() {
        let start = Instant::now();
        let mut pacer = pacer();
        pacer.on_real_frame(start, Factor::SINGLE);
        pacer.on_real_frame(start + Duration::from_millis(25), Factor::SINGLE);
        let stalled = start + Duration::from_millis(500);
        let schedule = pacer.on_real_frame(stalled, Factor::SINGLE);
        assert_eq!(schedule, Schedule::plain(stalled));
        assert!(pacer.interval().is_none());
    }

    #[test]
    fn too_fast_frames_are_not_doubled() {
        let start = Instant::now();
        let mut pacer = pacer();
        pacer.on_real_frame(start, Factor::SINGLE);
        let schedule = pacer.on_real_frame(start + Duration::from_millis(2), Factor::SINGLE);
        assert_eq!(schedule.generated, 0);
    }

    #[test]
    fn two_generated_frames_are_spaced_in_thirds() {
        let start = Instant::now();
        let mut pacer = pacer();
        let factor = Factor::new(2).unwrap();
        pacer.on_real_frame(start, factor);
        let arrival = start + Duration::from_millis(30);
        let schedule = pacer.on_real_frame(arrival, factor);
        assert_eq!(schedule.generated, 2);
        assert_eq!(schedule.generated_at[0], arrival);
        assert_eq!(schedule.generated_at[1], arrival + Duration::from_millis(10));
        assert_eq!(schedule.real_at, arrival + Duration::from_millis(20));
    }

    #[test]
    fn every_factor_spaces_frames_evenly_and_in_order() {
        for generated in 1..=MAX_GENERATED {
            let factor = Factor::new(generated).unwrap();
            let start = Instant::now();
            let mut pacer = pacer();
            pacer.on_real_frame(start, factor);
            let arrival = start + Duration::from_millis(36);
            let schedule = pacer.on_real_frame(arrival, factor);
            let mut times: Vec<Instant> = schedule.generated_at[..generated].to_vec();
            times.push(schedule.real_at);
            let gap = Duration::from_millis(36) / (generated as u32 + 1);
            for pair in times.windows(2) {
                assert_eq!(pair[1] - pair[0], gap);
            }
            let next_real = arrival + Duration::from_millis(36);
            assert_eq!(next_real - schedule.real_at, gap);
        }
    }

    #[test]
    fn factor_derives_positions_images_and_cap() {
        assert_eq!(Factor::SINGLE.t(0), 0.5);
        let double = Factor::new(2).unwrap();
        assert!((double.t(0) - 1.0 / 3.0).abs() < 1e-6 && (double.t(1) - 2.0 / 3.0).abs() < 1e-6);
        assert_eq!(Factor::SINGLE.minimum_extra_images(), 5);
        assert_eq!(double.minimum_extra_images(), 7);
        assert_eq!(Factor::SINGLE.extra_images(), 7);
        assert_eq!(double.extra_images(), 10);
        assert_eq!(Factor::SINGLE.real_cap(90), 45);
        assert_eq!(double.real_cap(90), 30);
        assert_eq!(double.real_cap(1), 1);
        assert!(Factor::new(0).is_none() && Factor::new(MAX_GENERATED + 1).is_none());
    }
}

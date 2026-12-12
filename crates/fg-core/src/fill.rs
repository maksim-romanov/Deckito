//! Fills the display up to a target frame rate: every slot of a fixed grid gets a frame, the
//! missing ones generated at the time they are shown.
//!
//! A real frame that arrives at `A` is shown at `A + latency`, snapped to the grid. The grid slots
//! between the previous real frame and this one carry generated frames, each interpolated at the
//! content time `slot - latency`. The latency has to cover the generation time and, because the
//! generated frames lie between two real frames, one real interval minus a slot.

use std::time::{Duration, Instant};

use crate::even::EvenPlanner;
use crate::pacing::{Schedule, FILL_ABOVE, MAX_GENERATED, PLAIN_BELOW, SMOOTHING};
use crate::trace::{Observed, TraceBatch, TraceBuffer};

const GENERATION_TIME: Duration = Duration::from_millis(12);
const LONGEST_LATENCY: Duration = Duration::from_millis(70);
const MARGIN: Duration = Duration::from_micros(1500);
const STALL_FLOOR: Duration = Duration::from_millis(100);
const EDGE: f32 = 0.02;
const STEPS_HYSTERESIS: f64 = 0.1;
const FIRST_READY: Duration = Duration::from_millis(6);

pub struct FillPlanner {
    last_arrival: Option<Instant>,
    last_shown: Option<Instant>,
    interval: Option<Duration>,
    last_slot: Option<Duration>,
    filling: bool,
    last_steps: Option<u32>,
    shortest: Duration,
    longest: Duration,
    dropped_early: u8,
    trace: TraceBuffer,
}

/// The planner a profile asks for: topping up the grid, or the even timeline.
pub enum Filler {
    TopUp(FillPlanner),
    Even(EvenPlanner),
}

impl Filler {
    pub fn new(even: bool, shortest: Duration, longest: Duration) -> Filler {
        if even {
            Filler::Even(EvenPlanner::new(shortest, longest))
        } else {
            Filler::TopUp(FillPlanner::new(shortest, longest))
        }
    }

    pub fn is_even(&self) -> bool {
        matches!(self, Filler::Even(_))
    }

    pub fn on_real_frame(&mut self, arrival: Instant, slot: Duration) -> Schedule {
        match self {
            Filler::TopUp(planner) => planner.on_real_frame(arrival, slot),
            Filler::Even(planner) => planner.on_real_frame(arrival, slot),
        }
    }

    pub fn take_trace(&mut self) -> Option<std::sync::Arc<TraceBatch>> {
        match self {
            Filler::TopUp(planner) => planner.take_trace(),
            Filler::Even(planner) => planner.take_trace(),
        }
    }
}

impl FillPlanner {
    pub fn new(shortest: Duration, longest: Duration) -> FillPlanner {
        FillPlanner {
            last_arrival: None,
            last_shown: None,
            interval: None,
            last_slot: None,
            filling: false,
            last_steps: None,
            shortest,
            longest,
            dropped_early: 0,
            trace: TraceBuffer::new(),
        }
    }

    pub fn reset(&mut self) {
        self.last_arrival = None;
        self.last_shown = None;
        self.interval = None;
        self.filling = false;
        self.last_steps = None;
    }

    pub fn on_real_frame(&mut self, arrival: Instant, slot: Duration) -> Schedule {
        self.dropped_early = 0;
        let schedule = self.plan(arrival, slot);
        self.trace.record(
            arrival,
            &schedule,
            Observed {
                filling: self.filling,
                dropped_early: self.dropped_early,
            },
        );
        schedule
    }

    pub fn take_trace(&mut self) -> Option<std::sync::Arc<TraceBatch>> {
        self.trace.take()
    }

    fn plan(&mut self, arrival: Instant, slot: Duration) -> Schedule {
        if self.last_slot.replace(slot) != Some(slot) {
            self.reset();
        }
        let previous = self.last_arrival.replace(arrival);
        let plain = |planner: &mut FillPlanner| {
            let due = match planner.last_shown {
                Some(shown) if shown + slot > arrival => shown + slot,
                _ => arrival,
            };
            planner.last_shown = Some(due);
            Schedule::plain(due)
        };
        let (Some(previous), Some(shown)) = (previous, self.last_shown) else {
            return plain(self);
        };
        let elapsed = arrival.saturating_duration_since(previous);
        let stalled = self
            .interval
            .is_some_and(|interval| elapsed > (interval * 3).max(STALL_FLOOR));
        if elapsed < self.shortest || elapsed > self.longest || slot.is_zero() || stalled {
            self.reset();
            return plain(self);
        }
        let smoothed = match self.interval {
            Some(interval) => interval.mul_f64(1.0 - SMOOTHING) + elapsed.min(interval * 2).mul_f64(SMOOTHING),
            None => elapsed,
        };
        self.interval = Some(smoothed);
        let ratio = smoothed.as_secs_f64() / slot.as_secs_f64();
        if ratio > FILL_ABOVE {
            self.filling = true;
        } else if ratio < PLAIN_BELOW {
            self.filling = false;
        }
        if !self.filling {
            self.last_steps = None;
            return plain(self);
        }

        let latency = (smoothed.saturating_sub(slot) + GENERATION_TIME + MARGIN).min(LONGEST_LATENCY);
        let wanted = arrival + latency;
        let earliest = arrival + GENERATION_TIME + MARGIN;
        let ahead = |at: Instant| at.saturating_duration_since(shown).as_secs_f64() / slot.as_secs_f64();
        let exact = ahead(wanted);
        let mut steps = exact.round() as u32;
        if let Some(last) = self.last_steps {
            if (exact - f64::from(last)).abs() < 0.5 + STEPS_HYSTERESIS {
                steps = last;
            }
        }
        if steps < 2 {
            self.last_steps = None;
            return plain(self);
        }
        while shown + slot * steps < earliest {
            steps += 1;
        }
        let real_at = shown + slot * steps;
        self.last_steps = Some(steps);

        let open = (steps - 1) as usize;
        let slots: Vec<u32> = if open <= MAX_GENERATED {
            (1..steps).collect()
        } else {
            (0..MAX_GENERATED as u32)
                .map(|index| (f64::from((index + 1) * steps) / (MAX_GENERATED + 1) as f64).round() as u32)
                .collect()
        };
        let ready = arrival + FIRST_READY;
        let mut schedule = Schedule::plain(real_at);
        for step in slots {
            let at = shown + slot * step;
            if at < ready {
                self.dropped_early = self.dropped_early.saturating_add(1);
                continue;
            }
            let before_real = real_at.saturating_duration_since(at).as_secs_f32();
            schedule.t[schedule.generated] = (1.0 - before_real / elapsed.as_secs_f32()).clamp(EDGE, 1.0 - EDGE);
            schedule.generated_at[schedule.generated] = at;
            schedule.generated += 1;
        }
        schedule.real_at = real_at;
        self.last_shown = Some(real_at);
        schedule
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planner() -> FillPlanner {
        FillPlanner::new(Duration::from_millis(8), Duration::from_millis(200))
    }

    fn run(interval_ms: f64, slot_ms: f64, frames: usize) -> (f64, Vec<Schedule>) {
        let start = Instant::now();
        let mut planner = planner();
        let slot = Duration::from_secs_f64(slot_ms / 1000.0);
        let mut schedules = Vec::new();
        for index in 0..frames {
            let arrival = start + Duration::from_secs_f64(interval_ms * index as f64 / 1000.0);
            schedules.push(planner.on_real_frame(arrival, slot));
        }
        let tail = &schedules[frames / 2..];
        let average = tail.iter().map(|schedule| schedule.generated as f64).sum::<f64>() / tail.len() as f64;
        (average, schedules)
    }

    #[test]
    fn fills_the_missing_frames_up_to_the_target() {
        let (average, _) = run(25.0, 11.111, 80);
        assert!((average - 1.25).abs() < 0.2, "average {average}");
        let (average, _) = run(40.0, 11.111, 80);
        assert!((average - 2.6).abs() < 0.2, "average {average}");
        let (average, _) = run(25.0, 22.222, 80);
        assert!(average < 0.3, "average {average}");
    }

    #[test]
    fn a_game_at_the_target_gets_nothing_added() {
        let (average, schedules) = run(11.111, 11.111, 40);
        assert_eq!(average, 0.0);
        assert!(schedules
            .iter()
            .all(|schedule| schedule.real_at == schedules[0].real_at || schedule.generated == 0));
        let (average, _) = run(22.0, 22.222, 40);
        assert_eq!(average, 0.0);
    }

    #[test]
    fn exact_thirds_at_thirty_real_frames() {
        let (average, schedules) = run(33.333, 11.111, 60);
        assert!((average - 2.0).abs() < 0.05, "average {average}");
        let last = schedules.last().unwrap();
        assert!(last.t[0] < last.t[1]);
        assert!(
            (last.t[0] - 0.33).abs() < 0.12 && (last.t[1] - 0.67).abs() < 0.12,
            "{:?}",
            last.t
        );
    }

    #[test]
    fn times_always_increase_and_positions_stay_inside() {
        for interval in [16.7, 22.0, 25.0, 27.8, 31.0, 33.3, 38.9, 45.0, 60.0] {
            let (_, schedules) = run(interval, 11.111, 120);
            let mut previous: Option<Instant> = None;
            for schedule in &schedules {
                let mut times: Vec<Instant> = schedule.generated_at[..schedule.generated].to_vec();
                times.push(schedule.real_at);
                for time in times {
                    if let Some(before) = previous {
                        assert!(time >= before, "interval {interval}: time went backwards");
                    }
                    previous = Some(time);
                }
                for t in &schedule.t[..schedule.generated] {
                    assert!(*t > 0.0 && *t < 1.0, "interval {interval}: t {t}");
                }
                assert!(schedule.generated <= MAX_GENERATED);
            }
        }
    }

    #[test]
    fn a_stall_restarts_the_grid_without_generation() {
        let start = Instant::now();
        let mut planner = planner();
        let slot = Duration::from_millis(11);
        planner.on_real_frame(start, slot);
        planner.on_real_frame(start + Duration::from_millis(25), slot);
        let stalled = start + Duration::from_millis(600);
        assert_eq!(planner.on_real_frame(stalled, slot), Schedule::plain(stalled));
    }

    #[test]
    fn the_count_does_not_flap_at_a_boundary() {
        let start = Instant::now();
        let mut planner = planner();
        let slot = Duration::from_micros(11_111);
        let mut arrival = start;
        let mut counts = Vec::new();
        for index in 0..200 {
            let jitter = if index % 2 == 0 { 600 } else { -600 };
            arrival += Duration::from_micros((33_333 + jitter) as u64);
            counts.push(planner.on_real_frame(arrival, slot).generated);
        }
        let flips = counts[40..].windows(2).filter(|pair| pair[0] != pair[1]).count();
        assert!(flips < 20, "{flips} changes");
    }

    fn jittered(interval_ms: f64, jitter_ms: f64, slot_ms: f64, frames: usize) -> Vec<Schedule> {
        let start = Instant::now();
        let mut planner = planner();
        let slot = Duration::from_secs_f64(slot_ms / 1000.0);
        let mut seed = 12345u64;
        let mut at_ms = 0.0;
        (0..frames)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let noise = ((seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5) * 2.0 * jitter_ms;
                at_ms += interval_ms;
                planner.on_real_frame(start + Duration::from_secs_f64((at_ms + noise) / 1000.0), slot)
            })
            .collect()
    }

    #[test]
    fn times_increase_under_jitter_around_the_target() {
        for (interval, jitter) in [(25.0, 3.0), (23.5, 2.0), (33.3, 3.0), (40.0, 3.0)] {
            let mut previous: Option<Instant> = None;
            for schedule in jittered(interval, jitter, 22.222, 1200) {
                let mut times: Vec<Instant> = schedule.generated_at[..schedule.generated].to_vec();
                times.push(schedule.real_at);
                for time in times {
                    if let Some(before) = previous {
                        assert!(time >= before, "interval {interval}: time went backwards");
                    }
                    previous = Some(time);
                }
            }
        }
    }

    #[test]
    fn a_long_stall_is_not_interpolated_across() {
        let start = Instant::now();
        let mut planner = planner();
        let slot = Duration::from_micros(11_111);
        let mut at = start;
        for _ in 0..40 {
            at += Duration::from_millis(33);
            planner.on_real_frame(at, slot);
        }
        at += Duration::from_millis(150);
        assert_eq!(planner.on_real_frame(at, slot).generated, 0);
    }

    fn shown_times(schedules: &[Schedule]) -> Vec<Instant> {
        let mut times = Vec::new();
        for schedule in schedules {
            times.extend_from_slice(&schedule.generated_at[..schedule.generated]);
            times.push(schedule.real_at);
        }
        times
    }

    #[test]
    fn dips_below_thirty_fill_every_slot_with_up_to_three_frames() {
        let slot_ms = 1000.0 / 90.0;
        for interval in [30.0, 33.3, 35.7, 37.0, 38.0, 40.0, 44.0] {
            let (average, schedules) = run(interval, slot_ms, 240);
            let tail = &schedules[60..];
            let per_real = tail.iter().map(|schedule| schedule.generated as f64 + 1.0).sum::<f64>() / tail.len() as f64;
            assert!(
                (per_real - interval / slot_ms).abs() < 0.1,
                "interval {interval}: {per_real} shown per real"
            );
            assert!(average <= MAX_GENERATED as f64);
            let times = shown_times(tail);
            let slot = Duration::from_secs_f64(slot_ms / 1000.0);
            for pair in times.windows(2) {
                let gap = pair[1] - pair[0];
                assert!(
                    gap <= slot + Duration::from_micros(50),
                    "interval {interval}: hole of {gap:?}"
                );
            }
        }
    }

    #[test]
    fn four_slots_get_three_generated_frames() {
        let (_, schedules) = run(44.444, 11.111, 120);
        let last = schedules.last().unwrap();
        assert_eq!(last.generated, 3, "{:?}", last.t);
        assert!(last.t[0] < last.t[1] && last.t[1] < last.t[2]);
    }

    #[test]
    fn generated_frames_are_never_planned_before_they_can_exist() {
        let start = Instant::now();
        let mut planner = planner();
        let slot = Duration::from_secs_f64(1.0 / 90.0);
        let mut previous_arrival = start;
        for index in 0..300u32 {
            let arrival = start + Duration::from_micros(u64::from(index) * 36_000);
            let schedule = planner.on_real_frame(arrival, slot);
            for at in &schedule.generated_at[..schedule.generated] {
                assert!(*at >= arrival + FIRST_READY, "frame {index}");
            }
            assert!(arrival > previous_arrival || index == 0);
            previous_arrival = arrival;
        }
    }

    #[test]
    fn jitter_changes_the_count_but_not_the_shown_rate() {
        let slot_ms = 11.111;
        let schedules = jittered(33.333, 3.0, slot_ms, 600);
        let tail = &schedules[60..];
        let per_real = tail.iter().map(|schedule| schedule.generated as f64 + 1.0).sum::<f64>() / tail.len() as f64;
        assert!(
            (per_real - 33.333 / slot_ms).abs() < 0.1,
            "{per_real} shown per real frame"
        );
        assert!(tail.iter().all(|schedule| (1..=3).contains(&schedule.generated)));
    }

    #[test]
    fn spacing_stays_on_the_grid_for_random_traces() {
        let slot_ms = 11.111;
        let slot = Duration::from_secs_f64(slot_ms / 1000.0);
        for (interval, jitter) in [(33.3, 4.0), (36.0, 5.0), (30.0, 2.0), (40.0, 6.0)] {
            let schedules = jittered(interval, jitter, slot_ms, 900);
            let times = shown_times(&schedules[3..]);
            for pair in times.windows(2) {
                assert!(pair[1] >= pair[0], "interval {interval}: time went backwards");
                let gap = pair[1] - pair[0];
                assert!(gap < slot * 6, "interval {interval}: gap {gap:?}");
            }
        }
    }

    #[test]
    fn every_real_frame_leaves_one_decision_and_a_flush_clears_them() {
        let (_, _) = run(37.0, 11.111, 10);
        let start = Instant::now();
        let mut planner = planner();
        let slot = Duration::from_secs_f64(1.0 / 90.0);
        for index in 0..100u32 {
            planner.on_real_frame(start + Duration::from_micros(u64::from(index) * 37_000), slot);
        }
        let batch = planner.take_trace().unwrap();
        assert_eq!(batch.len(), 99);
        assert_eq!(batch.bytes().len(), 16 + 99 * 16);
        assert!(batch.summary().starts_with("fill: frames 99 generated"));
        assert!(planner.take_trace().is_none());
        planner.on_real_frame(start + Duration::from_secs(10), slot);
        let later = planner.take_trace().unwrap();
        assert_eq!((later.len(), later.bytes().len()), (1, 16));
    }

    #[test]
    fn the_trace_is_bounded() {
        let start = Instant::now();
        let mut planner = planner();
        let slot = Duration::from_secs_f64(1.0 / 90.0);
        for index in 0..(2048u32 + 500) {
            planner.on_real_frame(start + Duration::from_micros(u64::from(index) * 37_000), slot);
        }
        assert_eq!(planner.take_trace().unwrap().len(), 2047);
    }
}

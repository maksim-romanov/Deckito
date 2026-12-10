//! Fills the display up to a target frame rate: every slot of a fixed grid gets a frame, the
//! missing ones generated at the time they are shown.
//!
//! A real frame that arrives at `A` is shown at `A + latency`, snapped to the grid. The grid slots
//! between the previous real frame and this one carry generated frames, each interpolated at the
//! content time `slot - latency`. The latency has to cover the generation time and, because the
//! generated frames lie between two real frames, one real interval minus a slot.

use std::time::{Duration, Instant};

use crate::pacing::{Schedule, MAX_GENERATED};

const GENERATION_TIME: Duration = Duration::from_millis(12);
const LONGEST_LATENCY: Duration = Duration::from_millis(70);
const SMOOTHING: f64 = 0.2;
const FILL_ABOVE: f64 = 1.08;
const PLAIN_BELOW: f64 = 1.02;
const MARGIN: Duration = Duration::from_micros(1500);
const STALL_FLOOR: Duration = Duration::from_millis(100);
const EDGE: f32 = 0.02;

pub struct FillPlanner {
    last_arrival: Option<Instant>,
    last_shown: Option<Instant>,
    interval: Option<Duration>,
    last_slot: Option<Duration>,
    filling: bool,
    shortest: Duration,
    longest: Duration,
}

impl FillPlanner {
    pub fn new(shortest: Duration, longest: Duration) -> FillPlanner {
        FillPlanner {
            last_arrival: None,
            last_shown: None,
            interval: None,
            last_slot: None,
            filling: false,
            shortest,
            longest,
        }
    }

    pub fn reset(&mut self) {
        self.last_arrival = None;
        self.last_shown = None;
        self.interval = None;
        self.filling = false;
    }

    pub fn on_real_frame(&mut self, arrival: Instant, slot: Duration) -> Schedule {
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
            return plain(self);
        }

        let latency = (smoothed.saturating_sub(slot) + GENERATION_TIME + MARGIN).min(LONGEST_LATENCY);
        let wanted = arrival + latency;
        let earliest = arrival + GENERATION_TIME + MARGIN;
        let ahead = |at: Instant| at.saturating_duration_since(shown).as_secs_f64() / slot.as_secs_f64();
        if (ahead(wanted).round() as u32) < 2 {
            return plain(self);
        }
        let mut steps = ahead(wanted).round() as u32;
        while shown + slot * steps < earliest {
            steps += 1;
        }
        if ratio < 3.5 && steps > 3 && shown + slot * 3 >= earliest {
            steps = 3;
        }
        let real_at = shown + slot * steps;

        let open = (steps - 1) as usize;
        let picks: Vec<u32> = if open <= MAX_GENERATED.min(2) {
            (1..steps).collect()
        } else {
            (0..2u32)
                .map(|index| (((index + 1) * steps) as f64 / 3.0).round() as u32)
                .collect()
        };
        let mut schedule = Schedule::plain(real_at);
        schedule.generated = picks.len();
        for (index, step) in picks.iter().enumerate() {
            let at = shown + slot * *step;
            let content = at.saturating_duration_since(arrival + latency);
            let content_before = (arrival + latency).saturating_duration_since(at);
            let from_previous = if at >= arrival + latency {
                elapsed.as_secs_f32() + content.as_secs_f32()
            } else {
                elapsed.as_secs_f32() - content_before.as_secs_f32()
            };
            schedule.t[index] = (from_previous / elapsed.as_secs_f32()).clamp(EDGE, 1.0 - EDGE);
            schedule.generated_at[index] = at;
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
        assert!((average - 2.0).abs() < 0.2, "average {average}");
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
                assert!(schedule.generated <= 2);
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
}

//! Even timeline: every display slot shows the content of its own moment, so motion advances by
//! the same amount on every refresh whatever the real frame rate does.
//!
//! The slots of the display grid carry content times that advance by exactly one slot. A real
//! frame is shown as it is when a slot falls within `SNAP` of it; otherwise the slot nearest to it
//! carries an interpolated frame in its place (`Schedule::replace_real`) and the real frame is
//! only seen through the frames interpolated from it. The delay between content and display
//! grows quickly when the game slows down, so the frames can still be generated in time, and
//! shrinks slowly afterwards, so the motion never jumps.

use std::time::{Duration, Instant};

use crate::pacing::{Schedule, MAX_GENERATED};
use crate::pacing::{FILL_ABOVE, PLAIN_BELOW, SMOOTHING};
use crate::trace::{Observed, TraceBatch, TraceBuffer};

const EDGE: f32 = 0.02;
const FIRST_READY_MS: f64 = 6.0;
const LATENCY_START_MS: f64 = 30.0;
const LATENCY_UP_MS: f64 = 6.0;
const STALL_FLOOR: Duration = Duration::from_millis(100);
const MOST_SLOTS: usize = 24;

/// How far a real frame may sit from its slot before an interpolated frame replaces it, how far
/// the slot clock is pulled towards the real arrivals per frame, and how fast the delay shrinks.
#[derive(Clone, Copy)]
pub struct EvenTuning {
    pub snap_ms: f64,
    pub phase_pull_ms: f64,
    pub latency_down_ms: f64,
}

impl Default for EvenTuning {
    fn default() -> EvenTuning {
        EvenTuning {
            snap_ms: 3.0,
            phase_pull_ms: 0.5,
            latency_down_ms: 0.25,
        }
    }
}

pub struct EvenPlanner {
    tuning: EvenTuning,
    epoch: Option<Instant>,
    last_arrival_ms: Option<f64>,
    last_present_ms: f64,
    clock_ms: f64,
    latency_ms: f64,
    interval: Option<Duration>,
    last_slot: Option<Duration>,
    filling: bool,
    shortest: Duration,
    longest: Duration,
    late: u8,
    trace: TraceBuffer,
}

impl EvenPlanner {
    pub fn new(shortest: Duration, longest: Duration) -> EvenPlanner {
        EvenPlanner::tuned(shortest, longest, EvenTuning::default())
    }

    pub fn tuned(shortest: Duration, longest: Duration, tuning: EvenTuning) -> EvenPlanner {
        EvenPlanner {
            tuning,
            epoch: None,
            last_arrival_ms: None,
            last_present_ms: 0.0,
            clock_ms: 0.0,
            latency_ms: LATENCY_START_MS,
            interval: None,
            last_slot: None,
            filling: false,
            shortest,
            longest,
            late: 0,
            trace: TraceBuffer::new(),
        }
    }

    pub fn take_trace(&mut self) -> Option<std::sync::Arc<TraceBatch>> {
        self.trace.take()
    }

    fn reset(&mut self) {
        self.last_arrival_ms = None;
        self.interval = None;
        self.filling = false;
        self.latency_ms = LATENCY_START_MS;
    }

    pub fn on_real_frame(&mut self, arrival: Instant, slot: Duration) -> Schedule {
        self.late = 0;
        let epoch = *self.epoch.get_or_insert(arrival);
        let arrival_ms = arrival.saturating_duration_since(epoch).as_secs_f64() * 1000.0;
        let schedule = self.plan(epoch, arrival_ms, slot);
        self.trace.record(
            arrival,
            &schedule,
            Observed {
                filling: self.filling,
                dropped_early: self.late,
            },
        );
        schedule
    }

    fn plain(&mut self, epoch: Instant, arrival_ms: f64, slot_ms: f64) -> Schedule {
        let due = if self.last_present_ms + slot_ms > arrival_ms {
            self.last_present_ms + slot_ms
        } else {
            arrival_ms
        };
        self.last_present_ms = due;
        self.clock_ms = arrival_ms;
        Schedule::plain(instant(epoch, due))
    }

    fn plan(&mut self, epoch: Instant, arrival_ms: f64, slot: Duration) -> Schedule {
        let slot_ms = slot.as_secs_f64() * 1000.0;
        if self.last_slot.replace(slot) != Some(slot) {
            self.reset();
        }
        let previous = self.last_arrival_ms.replace(arrival_ms);
        let Some(previous_ms) = previous else {
            return self.plain(epoch, arrival_ms, slot_ms);
        };
        let elapsed = Duration::from_secs_f64((arrival_ms - previous_ms).max(0.0) / 1000.0);
        let stalled = self
            .interval
            .is_some_and(|interval| elapsed > (interval * 3).max(STALL_FLOOR));
        if elapsed < self.shortest || elapsed > self.longest || slot.is_zero() || stalled {
            self.reset();
            return self.plain(epoch, arrival_ms, slot_ms);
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
            return self.plain(epoch, arrival_ms, slot_ms);
        }

        let mut contents = [0.0f64; MOST_SLOTS];
        let mut count = 0;
        let mut content = self.clock_ms;
        while content + slot_ms <= arrival_ms + self.tuning.snap_ms && count < MOST_SLOTS {
            content += slot_ms;
            contents[count] = content;
            count += 1;
        }
        if count == 0 {
            return self.plain(epoch, arrival_ms, slot_ms);
        }
        let offset = arrival_ms - content;
        let offset = if offset > slot_ms / 2.0 {
            offset - slot_ms
        } else {
            offset
        };
        self.clock_ms = content + offset.clamp(-self.tuning.phase_pull_ms, self.tuning.phase_pull_ms);
        let first = contents[0];
        let kept = thin(&contents[..count]);
        let target = arrival_ms + FIRST_READY_MS - first;

        let elapsed_ms = arrival_ms - previous_ms;
        let mut schedule = Schedule::plain(epoch);
        let mut present_ms = self.last_present_ms;
        for (index, content) in kept.iter().enumerate() {
            let step = if target > self.latency_ms {
                (target - self.latency_ms).min(LATENCY_UP_MS)
            } else {
                (target - self.latency_ms).max(-self.tuning.latency_down_ms)
            };
            self.latency_ms += step;
            let ready = arrival_ms + FIRST_READY_MS;
            let wanted = content + self.latency_ms;
            if wanted < ready {
                self.late = self.late.saturating_add(1);
            }
            present_ms = wanted.max(ready).max(present_ms);
            let t = (((content - previous_ms) / elapsed_ms) as f32).clamp(EDGE, 1.0 - EDGE);
            if index + 1 < kept.len() {
                schedule.t[schedule.generated] = t;
                schedule.generated_at[schedule.generated] = instant(epoch, present_ms);
                schedule.generated += 1;
            } else {
                schedule.real_at = instant(epoch, present_ms);
                if (arrival_ms - content).abs() >= self.tuning.snap_ms {
                    schedule.replace_real = Some(t);
                }
            }
        }
        self.last_present_ms = present_ms;
        schedule
    }
}

fn instant(epoch: Instant, ms: f64) -> Instant {
    epoch + Duration::from_secs_f64(ms.max(0.0) / 1000.0)
}

/// At most `MAX_GENERATED` slots before the last one: the rest are thinned out evenly.
fn thin(contents: &[f64]) -> Vec<f64> {
    let spares = contents.len() - 1;
    let mut kept: Vec<f64> = if spares > MAX_GENERATED {
        (0..MAX_GENERATED)
            .map(|pick| contents[(pick * spares) / MAX_GENERATED])
            .collect()
    } else {
        contents[..spares].to_vec()
    };
    kept.push(contents[spares]);
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planner() -> EvenPlanner {
        EvenPlanner::new(Duration::from_millis(8), Duration::from_millis(200))
    }

    fn run(interval_ms: f64, frames: usize) -> Vec<Schedule> {
        let start = Instant::now();
        let slot = Duration::from_secs_f64(1.0 / 90.0);
        let mut planner = planner();
        (0..frames)
            .map(|index| {
                planner.on_real_frame(
                    start + Duration::from_secs_f64(interval_ms * index as f64 / 1000.0),
                    slot,
                )
            })
            .collect()
    }

    fn shown(schedules: &[Schedule]) -> Vec<Instant> {
        let mut times = Vec::new();
        for schedule in schedules {
            times.extend_from_slice(&schedule.generated_at[..schedule.generated]);
            times.push(schedule.real_at);
        }
        times
    }

    #[test]
    fn a_game_at_the_target_gets_nothing_added() {
        let schedules = run(11.111, 60);
        assert!(schedules
            .iter()
            .all(|schedule| schedule.generated == 0 && schedule.replace_real.is_none()));
    }

    #[test]
    fn thirty_frames_get_two_generated_and_the_real_one_shown() {
        let schedules = run(33.333, 120);
        let tail = &schedules[60..];
        assert!(
            tail.iter().all(|schedule| schedule.generated == 2),
            "{:?}",
            tail.iter().map(|s| s.generated).collect::<Vec<_>>()
        );
        assert!(tail.iter().all(|schedule| schedule.replace_real.is_none()));
        let last = tail.last().unwrap();
        assert!(
            (last.t[0] - 0.33).abs() < 0.12 && (last.t[1] - 0.67).abs() < 0.12,
            "{:?}",
            last.t
        );
    }

    #[test]
    fn dips_fill_every_slot_and_replace_real_frames_that_miss_one() {
        for interval in [35.7, 37.0, 38.5, 40.0] {
            let schedules = run(interval, 400);
            let tail = &schedules[100..];
            let slot = Duration::from_secs_f64(1.0 / 90.0);
            for pair in shown(tail).windows(2) {
                assert!(pair[1] >= pair[0], "interval {interval}: time went backwards");
                assert!(pair[1] - pair[0] < slot * 3, "interval {interval}: hole");
            }
            let per_real = tail.iter().map(|schedule| schedule.generated as f64 + 1.0).sum::<f64>() / tail.len() as f64;
            assert!(
                (per_real - interval / (1000.0 / 90.0)).abs() < 0.15,
                "interval {interval}: {per_real}"
            );
            assert!(
                tail.iter().any(|schedule| schedule.replace_real.is_some()),
                "interval {interval}"
            );
        }
    }

    #[test]
    fn long_intervals_get_up_to_four_generated_frames() {
        let tail: Vec<Schedule> = run(56.0, 300).into_iter().skip(100).collect();
        assert!(
            tail.iter().all(|schedule| schedule.generated == 4),
            "{:?}",
            tail.iter().map(|s| s.generated).collect::<Vec<_>>()
        );
        let widest = run(90.0, 300)
            .into_iter()
            .skip(100)
            .map(|schedule| schedule.generated)
            .max()
            .unwrap();
        assert_eq!(widest, MAX_GENERATED);
    }

    #[test]
    fn positions_stay_strictly_inside_and_ordered() {
        for interval in [16.7, 22.0, 27.8, 33.3, 38.9, 45.0, 60.0] {
            for schedule in run(interval, 200) {
                for t in &schedule.t[..schedule.generated] {
                    assert!(*t > 0.0 && *t < 1.0, "interval {interval}: t {t}");
                }
                assert!(schedule.t[..schedule.generated]
                    .windows(2)
                    .all(|pair| pair[0] < pair[1]));
                if let Some(t) = schedule.replace_real {
                    assert!(t > 0.0 && t < 1.0 && schedule.t[..schedule.generated].iter().all(|before| *before < t));
                }
                assert!(schedule.generated <= MAX_GENERATED);
            }
        }
    }

    #[test]
    fn generated_frames_are_never_shown_before_they_can_exist() {
        let start = Instant::now();
        let slot = Duration::from_secs_f64(1.0 / 90.0);
        let mut planner = planner();
        for index in 0..300u32 {
            let arrival = start + Duration::from_micros(u64::from(index) * 37_000);
            let schedule = planner.on_real_frame(arrival, slot);
            for at in &schedule.generated_at[..schedule.generated] {
                assert!(*at >= arrival + Duration::from_millis(6), "frame {index}");
            }
        }
    }

    #[test]
    fn a_stall_restarts_without_generation() {
        let start = Instant::now();
        let slot = Duration::from_secs_f64(1.0 / 90.0);
        let mut planner = planner();
        let mut at = start;
        for _ in 0..40 {
            at += Duration::from_millis(33);
            planner.on_real_frame(at, slot);
        }
        at += Duration::from_millis(600);
        let schedule = planner.on_real_frame(at, slot);
        assert_eq!(schedule.generated, 0);
        assert!(schedule.replace_real.is_none());
    }

    #[test]
    fn every_frame_leaves_a_decision() {
        let start = Instant::now();
        let slot = Duration::from_secs_f64(1.0 / 90.0);
        let mut planner = planner();
        for index in 0..50u32 {
            planner.on_real_frame(start + Duration::from_millis(u64::from(index) * 37), slot);
        }
        let batch = planner.take_trace().unwrap();
        assert_eq!(batch.len(), 49);
        assert!(batch.summary().contains("real-replaced"));
        assert!(planner.take_trace().is_none());
    }
}

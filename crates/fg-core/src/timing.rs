//! Timing windows with percentiles, logged and reset every window. Writers never lock or
//! allocate: a sample is one atomic add and one store into a fixed array; the window is copied out
//! by the frame report and summarised on the logger thread.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

static ENABLED: AtomicBool = AtomicBool::new(true);
static SEEN: AtomicU32 = AtomicU32::new(0);
static SPENT_NANOS: AtomicU64 = AtomicU64::new(0);
static SPENT_TIMED: AtomicU64 = AtomicU64::new(0);
static SPENT_MAX_NANOS: AtomicU64 = AtomicU64::new(0);

/// One call in this many is timed.
const TIMED_ONE_IN: u32 = 16;

pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Runs one piece of bookkeeping; one call in sixteen is timed, and its cost is added to the
/// telemetry total.
pub fn account<R>(work: impl FnOnce() -> R) -> R {
    let seen = SEEN.load(Ordering::Relaxed);
    SEEN.store(seen.wrapping_add(1), Ordering::Relaxed);
    if !seen.is_multiple_of(TIMED_ONE_IN) {
        return work();
    }
    let started = Instant::now();
    let result = work();
    let nanos = started.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
    SPENT_NANOS.fetch_add(nanos, Ordering::Relaxed);
    SPENT_TIMED.fetch_add(1, Ordering::Relaxed);
    SPENT_MAX_NANOS.fetch_max(nanos, Ordering::Relaxed);
    result
}

/// Cost of the bookkeeping since the last call, as a closure that builds the log line off the
/// present path. The per-frame figure scales the timed calls up to all of them.
pub fn spent_report(frames: u64) -> impl FnOnce() -> String + Send + 'static {
    let calls = u64::from(SEEN.swap(0, Ordering::Relaxed));
    let nanos = SPENT_NANOS.swap(0, Ordering::Relaxed);
    let timed = SPENT_TIMED.swap(0, Ordering::Relaxed);
    let longest = SPENT_MAX_NANOS.swap(0, Ordering::Relaxed);
    move || spent_line(calls, nanos, timed, longest, frames)
}

fn spent_line(calls: u64, nanos: u64, timed: u64, longest: u64, frames: u64) -> String {
    let per_call = nanos as f64 / timed.max(1) as f64;
    let per_frame = per_call * calls as f64 / frames.max(1) as f64 / 1000.0;
    format!(
        "telemetry: {calls} calls ({timed} timed), {per_frame:.1} us per real frame, {per_call:.0} ns per call, longest timed {:.1} us\n",
        longest as f64 / 1000.0
    )
}

#[derive(Debug, PartialEq)]
pub struct Summary {
    pub count: usize,
    pub p50: u32,
    pub p95: u32,
    pub p99: u32,
    pub max: u32,
    pub over_16ms: usize,
    pub over_30ms: usize,
}

fn summarize(mut sorted: Vec<u32>) -> Option<Summary> {
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_unstable();
    let at = |fraction: f64| sorted[((sorted.len() - 1) as f64 * fraction).round() as usize];
    Some(Summary {
        count: sorted.len(),
        p50: at(0.50),
        p95: at(0.95),
        p99: at(0.99),
        max: *sorted.last().unwrap(),
        over_16ms: sorted.iter().filter(|&&micros| micros > 16_000).count(),
        over_30ms: sorted.iter().filter(|&&micros| micros > 30_000).count(),
    })
}

/// Owned samples for code that already holds its own lock (a recording session).
#[derive(Default)]
pub struct Samples {
    micros: Vec<u32>,
}

impl Samples {
    pub fn new() -> Samples {
        Samples::default()
    }

    pub fn push(&mut self, micros: u64) {
        self.micros.push(micros.min(u64::from(u32::MAX)) as u32);
    }

    /// Returns the summary of the window and starts a new one.
    pub fn take_summary(&mut self) -> Option<Summary> {
        summarize(std::mem::take(&mut self.micros))
    }
}

/// The microsecond samples of the current window. A sample that arrives while the window is being
/// copied out can land in either window; a sample past the capacity is counted as dropped.
#[repr(align(64))]
pub struct Series<const CAPACITY: usize> {
    count: AtomicU32,
    micros: [AtomicU32; CAPACITY],
}

impl<const CAPACITY: usize> Default for Series<CAPACITY> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const CAPACITY: usize> Series<CAPACITY> {
    pub const fn new() -> Self {
        Series {
            count: AtomicU32::new(0),
            micros: [const { AtomicU32::new(0) }; CAPACITY],
        }
    }

    pub fn push(&self, micros: u64) {
        let index = self.count.fetch_add(1, Ordering::Relaxed) as usize;
        if index < CAPACITY {
            self.micros[index].store(micros.min(u64::from(u32::MAX)) as u32, Ordering::Relaxed);
        }
    }
}

/// A window source the frame report can take without knowing its capacity.
pub trait Window: Sync {
    fn take(&self) -> (Vec<u32>, u32);
}

impl<const CAPACITY: usize> Window for Series<CAPACITY> {
    /// Copies the window out and starts a new one: the samples and how many did not fit.
    fn take(&self) -> (Vec<u32>, u32) {
        let total = self.count.swap(0, Ordering::Relaxed);
        let kept = (total as usize).min(CAPACITY);
        let window = self.micros[..kept]
            .iter()
            .map(|sample| sample.load(Ordering::Relaxed))
            .collect();
        (window, total - kept as u32)
    }
}

/// Samples per window: the frame report runs every 600 real frames, and each real frame brings at
/// most four shown ones.
const PER_REAL: usize = 640;
const PER_SHOWN: usize = 2560;

pub static REAL_INTERVAL: Series<PER_REAL> = Series::new();
pub static SHOWN_INTERVAL: Series<PER_SHOWN> = Series::new();
pub static BACKLOG_WAIT: Series<PER_REAL> = Series::new();
pub static LIMITER_WAIT: Series<PER_REAL> = Series::new();
pub static COPY_COST: Series<PER_REAL> = Series::new();
pub static GENERATE_COST: Series<PER_REAL> = Series::new();
pub static ACQUIRE_WAIT: Series<PER_REAL> = Series::new();
pub static LATENESS: Series<PER_SHOWN> = Series::new();
pub static HOOK_COST: Series<PER_REAL> = Series::new();
pub static FENCE_WAIT: Series<PER_REAL> = Series::new();
pub static STATE_LOCK_WAIT: Series<PER_SHOWN> = Series::new();
pub static QUEUE_LOCK_WAIT: Series<PER_SHOWN> = Series::new();
pub static QUEUE_HOLD_HOOK: Series<PER_REAL> = Series::new();
pub static QUEUE_HOLD_PRESENTER: Series<PER_SHOWN> = Series::new();
pub static QUEUE_HOLD_POOL: Series<PER_SHOWN> = Series::new();

/// Pushes how long it lived into its series when dropped.
pub struct HoldTimer<const CAPACITY: usize> {
    series: &'static Series<CAPACITY>,
    started: Instant,
}

impl<const CAPACITY: usize> Drop for HoldTimer<CAPACITY> {
    fn drop(&mut self) {
        self.series.push(self.started.elapsed().as_micros() as u64);
    }
}

/// Starts timing a lock hold; one hold in sixteen per thread is timed.
pub fn hold_timer<const CAPACITY: usize>(series: &'static Series<CAPACITY>) -> Option<HoldTimer<CAPACITY>> {
    sampled_turn().then(|| HoldTimer {
        series,
        started: Instant::now(),
    })
}

fn sampled_turn() -> bool {
    enabled()
        && HOOK_CALLS.with(|calls| {
            let next = calls.get().wrapping_add(1);
            calls.set(next);
            next.is_multiple_of(TIMED_ONE_IN)
        })
}

thread_local! {
    static HOOK_CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Runs `acquire` (a lock acquisition made by a hook on a game thread); one call in sixteen per
/// thread is timed into `series`. The counter is thread-local, so untimed calls touch no shared state.
pub fn sampled<const CAPACITY: usize, T>(series: &Series<CAPACITY>, acquire: impl FnOnce() -> T) -> T {
    if !sampled_turn() {
        return acquire();
    }
    let started = Instant::now();
    let value = acquire();
    series.push(started.elapsed().as_micros() as u64);
    value
}

pub fn push<const CAPACITY: usize>(series: &Series<CAPACITY>, since: Instant) {
    if !enabled() {
        return;
    }
    account(|| series.push(since.elapsed().as_micros() as u64));
}

/// Records a frame in `window` and the time since the previous frame in `series`, with one clock
/// read.
pub fn record_interval<const CAPACITY: usize>(series: &Series<CAPACITY>, window: &crate::overlay::RateWindow) {
    let interval = window.push(crate::overlay::now_micros());
    if !enabled() {
        return;
    }
    if let Some(interval) = interval {
        account(|| series.push(u64::from(interval)));
    }
}

/// Takes the window of `source`; the percentiles are computed by the returned closure, which the
/// logger thread runs.
pub fn report(name: &'static str, frame: u64, source: &dyn Window) -> Option<impl FnOnce() -> String + Send + 'static> {
    let (window, dropped) = source.take();
    if window.is_empty() {
        return None;
    }
    Some(move || {
        let summary = summarize(window).expect("window checked non-empty");
        let dropped = if dropped > 0 {
            format!(" dropped={dropped}")
        } else {
            String::new()
        };
        format!(
            "frame {frame}: {name} us: n={} p50={} p95={} p99={} max={} over16ms={} over30ms={}{dropped}\n",
            summary.count, summary.p50, summary.p95, summary.p99, summary.max, summary.over_16ms, summary.over_30ms,
        )
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_hold_in_sixteen_is_timed() {
        static SERIES: Series<64> = Series::new();
        set_enabled(true);
        for _ in 0..160 {
            let _hold = hold_timer(&SERIES);
        }
        let (window, _) = SERIES.take();
        assert_eq!(window.len(), 10);
    }

    #[test]
    fn one_acquisition_in_sixteen_is_timed_and_all_run() {
        static SERIES: Series<64> = Series::new();
        set_enabled(true);
        let mut runs = 0;
        for _ in 0..160 {
            sampled(&SERIES, || runs += 1);
        }
        assert_eq!(runs, 160);
        let (window, _) = SERIES.take();
        assert_eq!(window.len(), 10);
    }

    use super::*;

    #[test]
    fn a_window_is_copied_out_and_restarted() {
        let series: Series<256> = Series::new();
        for value in 1..=100u64 {
            series.push(value);
        }
        let (window, dropped) = series.take();
        assert_eq!((window.len(), dropped), (100, 0));
        assert_eq!(summarize(window).unwrap().p50, 51);
        assert_eq!(series.take(), (Vec::new(), 0));
        series.push(7);
        assert_eq!(series.take().0, [7]);
        assert!(summarize(Vec::new()).is_none());
    }

    #[test]
    fn samples_past_the_capacity_are_counted_not_stored() {
        let series: Series<8> = Series::new();
        for value in 0..20u64 {
            series.push(value);
        }
        let (window, dropped) = series.take();
        assert_eq!((window.len(), dropped), (8, 12));
    }

    #[test]
    fn two_threads_lose_no_samples() {
        static SERIES: Series<2048> = Series::new();
        let writers: Vec<_> = (0..2)
            .map(|_| std::thread::spawn(|| (0..1000u64).for_each(|value| SERIES.push(value))))
            .collect();
        writers.into_iter().for_each(|writer| writer.join().unwrap());
        assert_eq!(SERIES.take().0.len(), 2000);
    }

    #[test]
    fn the_report_line_is_built_by_the_closure() {
        let series: Series<16> = Series::new();
        series.push(1500);
        let line = report("copy cost", 600, &series).unwrap()();
        assert!(line.starts_with("frame 600: copy cost us: n=1 p50=1500"), "{line}");
        assert!(!line.contains("dropped"));
        assert!(report("copy cost", 600, &series).is_none());
    }

    #[test]
    fn the_spent_line_scales_the_timed_calls_up() {
        assert_eq!(
            spent_line(9600, 600_000, 600, 40_000, 600),
            "telemetry: 9600 calls (600 timed), 16.0 us per real frame, 1000 ns per call, longest timed 40.0 us\n"
        );
    }

    #[test]
    fn percentiles() {
        let summary = summarize((1..=100).collect()).unwrap();
        assert_eq!(
            summary,
            Summary {
                count: 100,
                p50: 51,
                p95: 95,
                p99: 99,
                max: 100,
                over_16ms: 0,
                over_30ms: 0
            }
        );
    }
}

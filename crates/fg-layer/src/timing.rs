//! Windowed timing samples with percentiles, logged and reset every window.

use std::sync::Mutex;
use std::time::Instant;

#[derive(Default)]
pub(crate) struct Samples {
    micros: Vec<u32>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Summary {
    pub(crate) count: usize,
    pub(crate) p50: u32,
    pub(crate) p95: u32,
    pub(crate) p99: u32,
    pub(crate) max: u32,
    pub(crate) over_16ms: usize,
    pub(crate) over_30ms: usize,
}

impl Samples {
    pub(crate) const fn new() -> Samples {
        Samples { micros: Vec::new() }
    }

    pub(crate) fn push(&mut self, micros: u64) {
        if self.micros.len() < 20_000 {
            self.micros.push(micros.min(u32::MAX as u64) as u32);
        }
    }

    /// Returns the summary of the window and starts a new one.
    pub(crate) fn take_summary(&mut self) -> Option<Summary> {
        if self.micros.is_empty() {
            return None;
        }
        let mut sorted = std::mem::take(&mut self.micros);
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
}

pub(crate) static REAL_INTERVAL: Mutex<Samples> = Mutex::new(Samples::new());
pub(crate) static SHOWN_INTERVAL: Mutex<Samples> = Mutex::new(Samples::new());
pub(crate) static BACKLOG_WAIT: Mutex<Samples> = Mutex::new(Samples::new());
pub(crate) static LIMITER_WAIT: Mutex<Samples> = Mutex::new(Samples::new());
pub(crate) static COPY_COST: Mutex<Samples> = Mutex::new(Samples::new());
pub(crate) static GENERATE_COST: Mutex<Samples> = Mutex::new(Samples::new());
pub(crate) static ACQUIRE_WAIT: Mutex<Samples> = Mutex::new(Samples::new());

pub(crate) fn push(samples: &Mutex<Samples>, since: std::time::Instant) {
    samples
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(since.elapsed().as_micros() as u64);
}
pub(crate) static LATENESS: Mutex<Samples> = Mutex::new(Samples::new());
pub(crate) static HOOK_COST: Mutex<Samples> = Mutex::new(Samples::new());

/// Records the time since the previous call in `previous` as one sample of `samples`.
pub(crate) fn record_interval(
    samples: &Mutex<Samples>,
    previous: &Mutex<Option<Instant>>,
    average: &std::sync::atomic::AtomicU64,
) {
    let now = Instant::now();
    let last = previous
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .replace(now);
    if let Some(last) = last {
        let micros = now.duration_since(last).as_micros() as u64;
        samples
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(micros);
        crate::overlay::fold_interval(average, micros);
    }
}

pub(crate) static LAST_REAL: Mutex<Option<Instant>> = Mutex::new(None);
pub(crate) static LAST_SHOWN: Mutex<Option<Instant>> = Mutex::new(None);

pub(crate) fn report(name: &str, samples: &Mutex<Samples>) -> Option<String> {
    let summary = samples
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take_summary()?;
    Some(format!(
        "{name} us: n={} p50={} p95={} p99={} max={} over16ms={} over30ms={}",
        summary.count, summary.p50, summary.p95, summary.p99, summary.max, summary.over_16ms, summary.over_30ms,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_and_reset() {
        let mut samples = Samples::new();
        for value in 1..=100u64 {
            samples.push(value);
        }
        let summary = samples.take_summary().unwrap();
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
        assert!(samples.take_summary().is_none());
    }
}

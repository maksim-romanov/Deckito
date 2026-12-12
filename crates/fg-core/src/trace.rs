//! One 16-byte record per real frame: what a fill planner decided and what the present path then
//! did with it, kept in a fixed buffer and flushed in batches. The file is binary
//! (`fill-trace.bin`, `tools/trace2csv.py` turns it into a table); the text of the summary is built
//! by whoever flushes, never on the present path.
//!
//! Layout, little endian: arrival us since the first record (u32), delay us/10 (u16), flags (u8:
//! filling, replaced, generated 3 bits, dropped-early 2 bits), t1 t2 t3 t4 in 1/255 (4 x u8),
//! limiter wait us/100 (u8), acquire wait us/10 in the low 13 bits and acquired images in the high
//! 3 bits (u16), generate cost us/10 (u16).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use crate::pacing::{Schedule, MAX_GENERATED};

const CAPACITY: usize = 2048;
pub const RECORD_BYTES: usize = 16;
pub const HEADER_BYTES: usize = 16;
const MAGIC: &[u8; 8] = b"FGTRACE3";

static LIMITER_MICROS: AtomicU32 = AtomicU32::new(0);
static GENERATE_MICROS: AtomicU32 = AtomicU32::new(0);
static ACQUIRE_MICROS: AtomicU32 = AtomicU32::new(0);
static ACQUIRED: AtomicU32 = AtomicU32::new(0);

/// What the present path did with the frame, noted as it happens and attached to the frame's
/// record when the next frame starts.
pub fn note_limiter(waited: Duration) {
    LIMITER_MICROS.store(waited.as_micros().min(u128::from(u32::MAX)) as u32, Ordering::Relaxed);
}

pub fn note_generate(spent: Duration) {
    GENERATE_MICROS.store(spent.as_micros().min(u128::from(u32::MAX)) as u32, Ordering::Relaxed);
}

pub fn note_acquire(acquired: usize, waited: Duration) {
    ACQUIRED.store(acquired as u32, Ordering::Relaxed);
    ACQUIRE_MICROS.store(waited.as_micros().min(u128::from(u32::MAX)) as u32, Ordering::Relaxed);
}

#[derive(Clone, Copy, Default)]
struct Facts {
    limiter_micros: u32,
    generate_micros: u32,
    acquire_micros: u32,
    acquired: u32,
}

impl Facts {
    fn take() -> Facts {
        let take = |fact: &AtomicU32| fact.swap(0, Ordering::Relaxed);
        Facts {
            limiter_micros: take(&LIMITER_MICROS),
            generate_micros: take(&GENERATE_MICROS),
            acquire_micros: take(&ACQUIRE_MICROS),
            acquired: take(&ACQUIRED),
        }
    }
}

/// What a planner decided for one real frame, and what became of it.
#[derive(Clone, Copy, Default)]
struct Decision {
    arrival_us: u32,
    delay_10us: u16,
    filling: bool,
    replaced: bool,
    generated: u8,
    dropped_early: u8,
    acquired: u8,
    t_255: [u8; MAX_GENERATED],
    limiter_100us: u8,
    acquire_10us: u16,
    generate_10us: u16,
}

impl Decision {
    fn bytes(&self) -> [u8; RECORD_BYTES] {
        let flags = u8::from(self.filling)
            | u8::from(self.replaced) << 1
            | self.generated.min(7) << 2
            | self.dropped_early.min(3) << 5;
        let mut out = [0u8; RECORD_BYTES];
        out[0..4].copy_from_slice(&self.arrival_us.to_le_bytes());
        out[4..6].copy_from_slice(&self.delay_10us.to_le_bytes());
        out[6] = flags;
        out[7..11].copy_from_slice(&self.t_255);
        out[11] = self.limiter_100us;
        let acquire = self.acquire_10us.min(0x1fff) | u16::from(self.acquired.min(7)) << 13;
        out[12..14].copy_from_slice(&acquire.to_le_bytes());
        out[14..16].copy_from_slice(&self.generate_10us.to_le_bytes());
        out
    }

    fn attach(&mut self, facts: Facts) {
        self.limiter_100us = (facts.limiter_micros / 100).min(255) as u8;
        self.generate_10us = (facts.generate_micros / 10).min(u32::from(u16::MAX)) as u16;
        self.acquire_10us = (facts.acquire_micros / 10).min(0x1fff) as u16;
        self.acquired = facts.acquired.min(7) as u8;
    }
}

pub struct TraceBuffer {
    epoch: Option<Instant>,
    decisions: Vec<Decision>,
    header_written: bool,
}

/// The records of one flush.
pub struct TraceBatch {
    decisions: Vec<Decision>,
    header: bool,
}

pub struct Observed {
    pub filling: bool,
    pub dropped_early: u8,
}

impl Default for TraceBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl TraceBuffer {
    pub fn new() -> TraceBuffer {
        TraceBuffer {
            epoch: None,
            decisions: Vec::with_capacity(CAPACITY),
            header_written: false,
        }
    }

    pub fn record(&mut self, arrival: Instant, schedule: &Schedule, observed: Observed) {
        if !crate::timing::enabled() {
            return;
        }
        if let Some(previous) = self.decisions.last_mut() {
            previous.attach(Facts::take());
        }
        if self.decisions.len() >= CAPACITY {
            return;
        }
        crate::timing::account(|| self.store(arrival, schedule, observed));
    }

    fn store(&mut self, arrival: Instant, schedule: &Schedule, observed: Observed) {
        let epoch = *self.epoch.get_or_insert(arrival);
        let mut t_255 = [0u8; MAX_GENERATED];
        for (stored, t) in t_255.iter_mut().zip(&schedule.t[..schedule.generated]) {
            *stored = (t * 255.0).round() as u8;
        }
        self.decisions.push(Decision {
            arrival_us: arrival
                .saturating_duration_since(epoch)
                .as_micros()
                .min(u128::from(u32::MAX)) as u32,
            delay_10us: (schedule.real_at.saturating_duration_since(arrival).as_micros() / 10).min(u128::from(u16::MAX))
                as u16,
            filling: observed.filling,
            replaced: schedule.replace_real.is_some(),
            generated: schedule.generated as u8,
            dropped_early: observed.dropped_early,
            t_255,
            ..Decision::default()
        });
    }

    /// Takes the records of finished frames, or `None` when there are none. The newest record
    /// stays behind: what the present path did with that frame is not known yet.
    pub fn take(&mut self) -> Option<std::sync::Arc<TraceBatch>> {
        if self.decisions.len() < 2 {
            return None;
        }
        let newest = self.decisions.pop().expect("length checked");
        let mut next = Vec::with_capacity(CAPACITY);
        next.push(newest);
        let batch = TraceBatch {
            decisions: std::mem::replace(&mut self.decisions, next),
            header: !self.header_written,
        };
        self.header_written = true;
        Some(std::sync::Arc::new(batch))
    }
}

impl TraceBatch {
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_BYTES * usize::from(self.header) + self.decisions.len() * RECORD_BYTES);
        if self.header {
            out.extend_from_slice(MAGIC);
            out.extend_from_slice(&(RECORD_BYTES as u32).to_le_bytes());
            out.extend_from_slice(&[0; 4]);
        }
        for decision in &self.decisions {
            out.extend_from_slice(&decision.bytes());
        }
        out
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.decisions.len()
    }

    pub fn summary(&self) -> String {
        let mut counts = [0usize; MAX_GENERATED + 1];
        let (mut dropped, mut replaced, mut short) = (0usize, 0usize, 0usize);
        let mut delays: Vec<u16> = Vec::with_capacity(self.decisions.len());
        for decision in &self.decisions {
            counts[(decision.generated as usize).min(MAX_GENERATED)] += 1;
            dropped += usize::from(decision.dropped_early);
            replaced += usize::from(decision.replaced);
            short += usize::from(decision.acquired < decision.generated);
            delays.push(decision.delay_10us);
        }
        delays.sort_unstable();
        let at = |fraction: f64| f64::from(delays[((delays.len() - 1) as f64 * fraction) as usize]) / 100.0;
        format!(
            "fill: frames {} generated 0/1/2/3 = {}/{}/{}/{} dropped-early {} real-replaced {} short-of-images {} delay ms p50 {:.1} p95 {:.1}\n",
            self.decisions.len(),
            counts[0],
            counts[1],
            counts[2],
            counts[3],
            dropped,
            replaced,
            short,
            at(0.5),
            at(0.95),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schedule(generated: usize, replace: bool, start: Instant) -> Schedule {
        let mut schedule = Schedule::plain(start + Duration::from_millis(28));
        schedule.generated = generated;
        schedule.t = [0.25, 0.5, 0.75, 0.0];
        schedule.replace_real = replace.then_some(0.9);
        schedule
    }

    fn observed() -> Observed {
        Observed {
            filling: true,
            dropped_early: 1,
        }
    }

    fn facts(acquired: u32, acquire_micros: u32) -> Facts {
        Facts {
            limiter_micros: 5_990,
            generate_micros: 1_230,
            acquire_micros,
            acquired,
        }
    }

    #[test]
    fn a_record_is_sixteen_bytes_with_the_documented_layout() {
        let start = Instant::now();
        let mut buffer = TraceBuffer::new();
        buffer.store(start, &schedule(3, true, start), observed());
        buffer.decisions[0].attach(facts(2, 7_340));
        buffer.store(
            start + Duration::from_micros(33_333),
            &schedule(2, false, start),
            observed(),
        );
        buffer.store(
            start + Duration::from_micros(66_666),
            &schedule(2, false, start),
            observed(),
        );
        let batch = buffer.take().unwrap();
        let bytes = batch.bytes();
        assert_eq!(&bytes[..8], MAGIC);
        assert_eq!(bytes.len(), HEADER_BYTES + 2 * RECORD_BYTES);
        let first = &bytes[HEADER_BYTES..HEADER_BYTES + RECORD_BYTES];
        assert_eq!(u32::from_le_bytes(first[0..4].try_into().unwrap()), 0);
        assert_eq!(u16::from_le_bytes(first[4..6].try_into().unwrap()), 2800);
        assert_eq!(first[6], 1 | 1 << 1 | 3 << 2 | 1 << 5);
        assert_eq!(&first[7..11], &[64, 128, 191, 0]);
        assert_eq!(first[11], 59);
        let acquire = u16::from_le_bytes(first[12..14].try_into().unwrap());
        assert_eq!((acquire & 0x1fff, acquire >> 13), (734, 2));
        assert_eq!(u16::from_le_bytes(first[14..16].try_into().unwrap()), 123);
        let second = &bytes[HEADER_BYTES + RECORD_BYTES..];
        assert_eq!(u32::from_le_bytes(second[0..4].try_into().unwrap()), 33_333);
    }

    #[test]
    fn the_newest_record_waits_for_its_facts() {
        let start = Instant::now();
        let mut buffer = TraceBuffer::new();
        assert!(buffer.take().is_none());
        buffer.store(start, &schedule(1, false, start), observed());
        assert!(buffer.take().is_none());
        buffer.store(
            start + Duration::from_millis(33),
            &schedule(1, false, start),
            observed(),
        );
        assert_eq!(buffer.take().unwrap().len(), 1);
        assert!(buffer.take().is_none());
        buffer.store(
            start + Duration::from_millis(66),
            &schedule(1, false, start),
            observed(),
        );
        let batch = buffer.take().unwrap();
        assert_eq!(batch.len(), 1);
        assert_eq!(batch.bytes().len(), RECORD_BYTES);
    }

    #[test]
    fn the_summary_counts_frames_short_of_images() {
        let start = Instant::now();
        let mut buffer = TraceBuffer::new();
        for index in 0..3 {
            buffer.store(
                start + Duration::from_millis(33 * index),
                &schedule(2, false, start),
                observed(),
            );
            buffer.decisions[index as usize].attach(facts(1, 12_000));
        }
        let summary = buffer.take().unwrap().summary();
        assert!(summary.contains("short-of-images 2"), "{summary}");
    }
}

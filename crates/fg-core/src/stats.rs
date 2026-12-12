use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::OnceLock;

#[derive(Default)]
pub struct PresentStats {
    pub calls: AtomicU64,
    pub direct_not_eligible: AtomicU64,
    pub no_generation: AtomicU64,
    pub pacer_plain: AtomicU64,
    pub acquire_failed: AtomicU64,
    pub paired: AtomicU64,
    pub degraded: AtomicU64,
    pub first_next_type: AtomicI32,
    pub reason_chain: AtomicU64,
    pub reason_extended: AtomicU64,
    pub detail_logged: AtomicU64,
    pub limited_frames: AtomicU64,
    pub late_frames: AtomicU64,
    pub backlog_waits: AtomicU64,
    pub generation_skipped: AtomicU64,
}

pub fn stats() -> &'static PresentStats {
    static STATS: OnceLock<PresentStats> = OnceLock::new();
    STATS.get_or_init(PresentStats::default)
}

pub fn bump_count(counter: &AtomicU64) -> u64 {
    counter.fetch_add(1, Ordering::Relaxed) + 1
}

pub fn bump(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

pub static SHOWN_TOTAL: AtomicU64 = AtomicU64::new(0);

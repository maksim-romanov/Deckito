use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::OnceLock;

#[derive(Default)]
pub(crate) struct PresentStats {
    pub(crate) calls: AtomicU64,
    pub(crate) direct_not_eligible: AtomicU64,
    pub(crate) no_generation: AtomicU64,
    pub(crate) pacer_plain: AtomicU64,
    pub(crate) acquire_failed: AtomicU64,
    pub(crate) acquire_waited: AtomicU64,
    pub(crate) paired: AtomicU64,
    pub(crate) degraded: AtomicU64,
    pub(crate) first_next_type: AtomicI32,
    pub(crate) reason_chain: AtomicU64,
    pub(crate) reason_extended: AtomicU64,
    pub(crate) detail_logged: AtomicU64,
    pub(crate) limited_frames: AtomicU64,
    pub(crate) late_frames: AtomicU64,
    pub(crate) backlog_waits: AtomicU64,
}

pub(crate) fn stats() -> &'static PresentStats {
    static STATS: OnceLock<PresentStats> = OnceLock::new();
    STATS.get_or_init(PresentStats::default)
}

pub(crate) fn bump_count(counter: &AtomicU64) -> u64 {
    counter.fetch_add(1, Ordering::Relaxed) + 1
}

pub(crate) fn bump(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

pub(crate) static SHOWN_TOTAL: AtomicU64 = AtomicU64::new(0);

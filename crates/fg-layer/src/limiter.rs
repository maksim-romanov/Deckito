use std::time::{Duration, Instant};

use crate::config;
use crate::state::*;
use crate::stats::{bump, stats};

/// Holds the game thread so real frames come out at `real_fps_limit`. Runs before the queue
/// lock is taken, so the presenter thread is never blocked by the wait.
pub(crate) fn limit_frame(profile: &config::Profile) {
    let delay = {
        let mut state = lock();
        let cap = if profile.real_fps_limit > 0 {
            Some(profile.real_fps_limit)
        } else {
            crate::steam_limit::current_real_cap(profile.factor())
        };
        let Some(cap) = cap.filter(|_| profile.mode == config::Mode::Present) else {
            state.limiter.reset();
            return;
        };
        let period = Duration::from_secs_f64(1.0 / cap as f64);
        let now = Instant::now();
        let waited = state.limiter.delay(now, period);
        bump(&stats().limited_frames);
        if waited.is_zero() {
            bump(&stats().late_frames);
        }
        waited
    };
    thread_local! {
        static TUNED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if !TUNED.replace(true) {
        crate::thread_tuning::reduce_timer_slack();
    }
    let until = Instant::now() + delay;
    if delay > Duration::from_micros(1500) {
        std::thread::sleep(delay - Duration::from_micros(1200));
    }
    while Instant::now() < until {
        std::hint::spin_loop();
    }
}

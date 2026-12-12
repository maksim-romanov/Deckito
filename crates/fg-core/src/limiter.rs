use std::time::{Duration, Instant};

use crate::config;
use crate::pacing::FrameLimiter;
use crate::stats::{bump, stats};

/// How long the game thread must wait before presenting so real frames keep to the cap, or `None`
/// without one. `steam_cap` is asked only when the profile sets no limit of its own.
pub fn next_delay(
    limiter: &mut FrameLimiter,
    profile: &config::Profile,
    steam_cap: impl FnOnce() -> Option<u32>,
    now: Instant,
) -> Option<Duration> {
    let cap = if profile.real_fps_limit > 0 {
        Some(profile.real_fps_limit)
    } else {
        steam_cap()
    };
    let Some(cap) = cap.filter(|_| profile.mode == config::Mode::Present) else {
        limiter.reset();
        return None;
    };
    let waited = limiter.delay(now, Duration::from_secs_f64(1.0 / f64::from(cap)));
    bump(&stats().limited_frames);
    if waited.is_zero() {
        bump(&stats().late_frames);
    }
    Some(waited)
}

/// Holds the game thread for `delay`. Runs before the queue lock is taken, so the presenter
/// thread is never blocked by the wait.
pub fn wait(delay: Duration) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(real_fps_limit: u32, mode: config::Mode) -> config::Profile {
        config::Profile {
            real_fps_limit,
            mode,
            ..config::Profile::default()
        }
    }

    #[test]
    fn a_profile_limit_spaces_frames_by_its_period() {
        let mut limiter = FrameLimiter::default();
        let profile = profile(50, config::Mode::Present);
        let start = Instant::now();
        assert_eq!(next_delay(&mut limiter, &profile, || None, start), Some(Duration::ZERO));
        assert_eq!(
            next_delay(&mut limiter, &profile, || None, start),
            Some(Duration::from_millis(20))
        );
    }

    #[test]
    fn the_steam_cap_is_asked_only_without_a_profile_limit() {
        let start = Instant::now();
        let with_limit = profile(50, config::Mode::Present);
        next_delay(&mut FrameLimiter::default(), &with_limit, || panic!("asked"), start);
        let mut limiter = FrameLimiter::default();
        let without = profile(0, config::Mode::Present);
        next_delay(&mut limiter, &without, || Some(25), start);
        assert_eq!(
            next_delay(&mut limiter, &without, || Some(25), start),
            Some(Duration::from_millis(40))
        );
    }

    #[test]
    fn no_cap_or_no_presenting_means_no_wait_and_a_fresh_start() {
        let mut limiter = FrameLimiter::default();
        let start = Instant::now();
        let capped = profile(50, config::Mode::Present);
        next_delay(&mut limiter, &capped, || None, start);
        assert_eq!(
            next_delay(&mut limiter, &profile(0, config::Mode::Present), || None, start),
            None
        );
        assert_eq!(
            next_delay(&mut limiter, &profile(50, config::Mode::Off), || None, start),
            None
        );
        assert_eq!(next_delay(&mut limiter, &capped, || None, start), Some(Duration::ZERO));
    }
}

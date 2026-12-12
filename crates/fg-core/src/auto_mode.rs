//! Auto mode: reaches the target frame rate with as few generated frames as possible.
//!
//! The stepped controller measures the game's natural rate (time between presents minus what the
//! layer itself spent in the hook) and picks the least generation that still reaches the target:
//! none when the game delivers it, 2x when half of it is enough, otherwise 3x. It leaves a level
//! quickly when the game cannot keep up and returns only after the game has held the faster rate
//! for a while.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::config::Profile;
use crate::pacing::MAX_GENERATED;

const UP_MARGIN: f64 = 1.04;
const DOWN_MARGIN: f64 = 0.955;
const PASS_UP_MARGIN: f64 = 1.03;
const PASS_DOWN_MARGIN: f64 = 0.97;
const DOWN_AFTER: Duration = Duration::from_millis(1500);
const UP_AFTER: Duration = Duration::from_secs(8);
const DWELL_BEFORE_DOWN: Duration = Duration::from_secs(4);
const DWELL_BEFORE_UP: Duration = Duration::from_secs(10);
const SMOOTHING: f64 = 0.05;
const SHORTEST: Duration = Duration::from_millis(8);
const LONGEST: Duration = Duration::from_millis(200);

pub struct Switch {
    pub from: usize,
    pub to: usize,
    pub fps: f64,
}

pub struct Controller {
    generated: usize,
    last_entry: Option<Instant>,
    waited: Duration,
    interval_secs: Option<f64>,
    below_since: Option<Instant>,
    above_since: Option<Instant>,
    switched_at: Option<Instant>,
    pub switches: u64,
}

impl Default for Controller {
    fn default() -> Self {
        Self::new()
    }
}

impl Controller {
    pub const fn new() -> Controller {
        Controller {
            generated: 2,
            last_entry: None,
            waited: Duration::ZERO,
            interval_secs: None,
            below_since: None,
            above_since: None,
            switched_at: None,
            switches: 0,
        }
    }

    pub fn generated(&self) -> usize {
        self.generated
    }

    /// Forgets the last present time so a stretch without auto is not read as one slow frame.
    fn pause(&mut self) {
        self.last_entry = None;
        self.waited = Duration::ZERO;
        self.below_since = None;
        self.above_since = None;
    }

    pub fn waited(&mut self, duration: Duration) {
        self.waited = duration;
    }

    /// Records a present and returns the level change it caused, if any. `target` is the frame
    /// rate to show, so 2x is enough while the game holds `target / 2` and nothing is needed
    /// while it holds `target`.
    pub fn enter(&mut self, now: Instant, target: f64) -> Option<Switch> {
        let previous = self.last_entry.replace(now)?;
        let natural = now.saturating_duration_since(previous).saturating_sub(self.waited);
        self.waited = Duration::ZERO;
        if natural > LONGEST {
            self.below_since = None;
            self.above_since = None;
            return None;
        }
        let natural = natural.max(SHORTEST);
        let smoothed = match self.interval_secs {
            Some(interval) => interval * (1.0 - SMOOTHING) + natural.as_secs_f64() * SMOOTHING,
            None => natural.as_secs_f64(),
        };
        self.interval_secs = Some(smoothed);
        let fps = 1.0 / smoothed;
        let dwell = self
            .switched_at
            .map_or(Duration::MAX, |at| now.saturating_duration_since(at));
        let from = self.generated;

        let slower = match from {
            0 => (fps < target * PASS_DOWN_MARGIN).then(|| if fps < target / 2.0 * DOWN_MARGIN { 2 } else { 1 }),
            1 => (fps < target / 2.0 * DOWN_MARGIN).then_some(2),
            _ => None,
        };
        let faster = match from {
            2 => (fps >= target / 2.0 * UP_MARGIN).then_some(1),
            1 => (fps >= target * PASS_UP_MARGIN).then_some(0),
            _ => None,
        };
        match (slower, faster) {
            (Some(level), _) => {
                self.above_since = None;
                if now.saturating_duration_since(*self.below_since.get_or_insert(now)) >= DOWN_AFTER
                    && dwell >= DWELL_BEFORE_DOWN
                {
                    self.switch_to(level, now);
                }
            }
            (None, Some(level)) => {
                self.below_since = None;
                if now.saturating_duration_since(*self.above_since.get_or_insert(now)) >= UP_AFTER
                    && dwell >= DWELL_BEFORE_UP
                {
                    self.switch_to(level, now);
                }
            }
            (None, None) => {
                self.below_since = None;
                self.above_since = None;
            }
        }
        (self.generated != from).then_some(Switch {
            from,
            to: self.generated,
            fps,
        })
    }

    fn switch_to(&mut self, generated: usize, now: Instant) {
        self.generated = generated;
        self.switched_at = Some(now);
        self.below_since = None;
        self.above_since = None;
        self.switches += 1;
    }
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

static CONTROLLER: Mutex<Controller> = Mutex::new(Controller::new());

fn controller() -> std::sync::MutexGuard<'static, Controller> {
    CONTROLLER.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What the present hook has to do for this frame once `auto` is resolved.
#[derive(Default)]
pub struct Resolved {
    /// The game already delivers the target: present it untouched.
    pub passthrough: bool,
    /// The first frame after a pass-through: copy it, but generate nothing yet.
    pub warm_up: bool,
    /// Fill every display slot of this length (the planner decides per frame) instead of stepping.
    pub fill_slot: Option<Duration>,
    pub log: Option<String>,
}

/// Turns an `auto` profile into the fixed settings for this frame: the generated frame count and
/// the real frame limit that holds the shown rate at the target.
pub fn resolve(profile: &mut Profile, now: Instant, most_generated: usize) -> Resolved {
    if !profile.auto {
        if ACTIVE.swap(false, Ordering::Relaxed) {
            controller().pause();
        }
        return Resolved::default();
    }
    let target = profile.target_fps.min(crate::steam_limit::display_hz()).max(1);
    profile.auto = false;
    if profile.exact_fill {
        if ACTIVE.swap(false, Ordering::Relaxed) {
            controller().pause();
        }
        return resolve_fill(profile, target, most_generated);
    }
    ACTIVE.store(true, Ordering::Relaxed);
    let mut controller = controller();
    let switch = controller.enter(now, f64::from(target));
    let level = controller.generated();
    let passthrough = level == 0;
    let generated = level.clamp(1, most_generated.max(1));
    profile.generated_frames = generated;
    profile.real_fps_limit = if passthrough {
        (target * 99 / 100).max(1)
    } else {
        target / (generated as u32 + 1)
    };
    Resolved {
        passthrough,
        warm_up: switch.as_ref().is_some_and(|switch| switch.from == 0),
        fill_slot: None,
        log: switch.map(|switch| {
            format!(
                "auto: {} -> {} generated at {:.1} natural fps, target {} (switch {})\n",
                switch.from, switch.to, switch.fps, target, controller.switches,
            )
        }),
    }
}

/// Fill mode: the grid stays at `target`; the game is held to `fill_cap` (inside what the generated
/// frames can cover) or, without one, to `target`.
fn resolve_fill(profile: &mut Profile, target: u32, most_generated: usize) -> Resolved {
    profile.generated_frames = most_generated.clamp(1, MAX_GENERATED);
    let covered = target.div_ceil(profile.generated_frames as u32 + 1);
    profile.real_fps_limit = if profile.fill_cap == 0 {
        target
    } else {
        profile.fill_cap.clamp(covered, target)
    };
    Resolved {
        fill_slot: Some(Duration::from_secs_f64(1.0 / f64::from(target))),
        ..Resolved::default()
    }
}

pub fn note_waited(duration: Duration) {
    controller().waited(duration);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(controller: &mut Controller, start: Instant, from_ms: u64, to_ms: u64, interval_ms: u64, target: f64) {
        let mut at = from_ms;
        while at < to_ms {
            controller.enter(start + Duration::from_millis(at), target);
            at += interval_ms;
        }
    }

    #[test]
    fn fill_without_a_cap_holds_the_game_at_the_target() {
        let mut profile = Profile::default();
        let resolved = resolve_fill(&mut profile, 90, 2);
        assert_eq!(profile.real_fps_limit, 90);
        assert_eq!(profile.generated_frames, 2);
        assert_eq!(resolved.fill_slot, Some(Duration::from_secs_f64(1.0 / 90.0)));
    }

    #[test]
    fn fill_cap_is_kept_inside_what_the_generated_frames_cover() {
        let mut profile = Profile {
            fill_cap: 30,
            ..Profile::default()
        };
        resolve_fill(&mut profile, 90, 3);
        assert_eq!((profile.real_fps_limit, profile.generated_frames), (30, 3));
        profile.fill_cap = 10;
        resolve_fill(&mut profile, 90, 3);
        assert_eq!(profile.real_fps_limit, 23);
        profile.fill_cap = 27;
        resolve_fill(&mut profile, 90, 2);
        assert_eq!((profile.real_fps_limit, profile.generated_frames), (30, 2));
        profile.fill_cap = 80;
        resolve_fill(&mut profile, 60, 3);
        assert_eq!(profile.real_fps_limit, 60);
    }

    #[test]
    fn starts_safe_and_climbs_when_the_game_is_fast_enough() {
        let start = Instant::now();
        let mut controller = Controller::new();
        assert_eq!(controller.generated(), 2);
        run(&mut controller, start, 0, 6_000, 20, 90.0);
        assert_eq!(controller.generated(), 2);
        run(&mut controller, start, 6_000, 14_000, 20, 90.0);
        assert_eq!(controller.generated(), 1);
    }

    #[test]
    fn a_game_that_delivers_the_target_needs_nothing() {
        let start = Instant::now();
        let mut controller = Controller::new();
        run(&mut controller, start, 0, 40_000, 10, 90.0);
        assert_eq!(controller.generated(), 0);
    }

    #[test]
    fn the_target_moves_the_levels() {
        let start = Instant::now();
        let mut controller = Controller::new();
        run(&mut controller, start, 0, 40_000, 20, 45.0);
        assert_eq!(controller.generated(), 0);
        let mut controller = Controller::new();
        run(&mut controller, start, 0, 40_000, 20, 90.0);
        assert_eq!(controller.generated(), 1);
    }

    #[test]
    fn drops_quickly_when_the_game_is_slow() {
        let start = Instant::now();
        let mut controller = Controller::new();
        run(&mut controller, start, 0, 20_000, 20, 90.0);
        assert_eq!(controller.generated(), 1);
        run(&mut controller, start, 20_000, 22_500, 27, 90.0);
        assert_eq!(controller.generated(), 2);
        let mut controller = Controller::new();
        run(&mut controller, start, 0, 40_000, 10, 90.0);
        assert_eq!(controller.generated(), 0);
        run(&mut controller, start, 40_000, 45_000, 27, 90.0);
        assert_eq!(controller.generated(), 2);
    }

    #[test]
    fn waiting_inside_the_layer_does_not_count_against_the_game() {
        let start = Instant::now();
        let mut controller = Controller::new();
        let mut at = 0;
        while at < 20_000 {
            controller.enter(start + Duration::from_millis(at), 90.0);
            controller.waited(Duration::from_millis(13));
            at += 33;
        }
        assert_eq!(controller.generated(), 1);
    }

    #[test]
    fn does_not_flap_around_the_threshold() {
        let start = Instant::now();
        let mut controller = Controller::new();
        run(&mut controller, start, 0, 20_000, 20, 90.0);
        assert_eq!(controller.generated(), 1);
        for second in 0..60u64 {
            let interval = if second % 2 == 0 { 21 } else { 24 };
            run(
                &mut controller,
                start,
                20_000 + second * 1000,
                21_000 + second * 1000,
                interval,
                90.0,
            );
        }
        assert!(controller.switches <= 4, "{} switches", controller.switches);
    }

    #[test]
    fn long_pauses_are_ignored() {
        let start = Instant::now();
        let mut controller = Controller::new();
        run(&mut controller, start, 0, 20_000, 20, 90.0);
        controller.enter(start + Duration::from_secs(25), 90.0);
        assert_eq!(controller.generated(), 1);
    }
}

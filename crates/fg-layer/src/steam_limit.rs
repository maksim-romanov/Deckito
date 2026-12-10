//! The frame limit chosen in the Steam menu, read from the gamescope root window properties.
//! Steam's value caps the frames shown on screen, so with `n` generated frames per real frame
//! the real frames are capped at `1 / (n + 1)` of it.

use crate::pacing::Factor;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Once;
use std::time::Duration;

static LIMIT: AtomicU32 = AtomicU32::new(0);
static REFRESH: AtomicU32 = AtomicU32::new(0);

pub(crate) fn parse_property(text: &str, name: &str) -> Option<u32> {
    text.lines()
        .find_map(|line| line.strip_prefix(name))
        .and_then(|rest| rest.rsplit('=').next())
        .and_then(|value| value.trim().parse().ok())
}

/// Real frames per second that keep the shown rate at the Steam limit, and never above the
/// display refresh rate.
pub(crate) fn real_cap(limit: u32, refresh: u32, factor: Factor) -> Option<u32> {
    let shown = match (limit, refresh) {
        (0, 0) => return None,
        (0, refresh) => refresh,
        (limit, 0) => limit,
        (limit, refresh) => limit.min(refresh),
    };
    Some(factor.real_cap(shown))
}

/// The display refresh rate when known, otherwise the Deck OLED's 90 Hz.
pub(crate) fn display_hz() -> u32 {
    match REFRESH.load(Ordering::Relaxed) {
        0 => 90,
        refresh => refresh,
    }
}

pub(crate) fn current_real_cap(factor: Factor) -> Option<u32> {
    real_cap(LIMIT.load(Ordering::Relaxed), REFRESH.load(Ordering::Relaxed), factor)
}

fn read_properties(display: &str) -> Option<(u32, u32)> {
    let output = Command::new("xprop")
        .args([
            "-display",
            display,
            "-root",
            "GAMESCOPE_FPS_LIMIT",
            "GAMESCOPE_DISPLAY_REFRESH_RATE_FEEDBACK",
        ])
        .env_remove("LD_PRELOAD")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let limit = parse_property(&text, "GAMESCOPE_FPS_LIMIT")?;
    let refresh = parse_property(&text, "GAMESCOPE_DISPLAY_REFRESH_RATE_FEEDBACK").unwrap_or(0);
    Some((limit, refresh))
}

/// Starts the polling thread once. Does nothing without a display or without `xprop`.
pub(crate) fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let Ok(display) = std::env::var("DISPLAY") else { return };
        let _ = std::thread::Builder::new()
            .name("deckfg-steam-limit".into())
            .spawn(move || {
                let mut last = (u32::MAX, u32::MAX);
                loop {
                    if let Some((limit, refresh)) = read_properties(&display) {
                        LIMIT.store(limit, Ordering::Relaxed);
                        REFRESH.store(refresh, Ordering::Relaxed);
                        if (limit, refresh) != last {
                            last = (limit, refresh);
                            crate::state::lock().append(
                                "layer.log",
                                &format!(
                                    "steam limit {limit}, refresh {refresh}, real cap {:?}\n",
                                    real_cap(limit, refresh, Factor::SINGLE)
                                ),
                            );
                        }
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xprop_output() {
        let text = "GAMESCOPE_FPS_LIMIT(CARDINAL) = 45\nGAMESCOPE_DISPLAY_REFRESH_RATE_FEEDBACK(CARDINAL) = 90\n";
        assert_eq!(parse_property(text, "GAMESCOPE_FPS_LIMIT"), Some(45));
        assert_eq!(
            parse_property(text, "GAMESCOPE_DISPLAY_REFRESH_RATE_FEEDBACK"),
            Some(90)
        );
        assert_eq!(
            parse_property("GAMESCOPE_FPS_LIMIT:  not found.", "GAMESCOPE_FPS_LIMIT"),
            None
        );
    }

    #[test]
    fn real_cap_is_half_the_shown_rate() {
        assert_eq!(real_cap(60, 90, Factor::SINGLE), Some(30));
        assert_eq!(real_cap(45, 90, Factor::SINGLE), Some(22));
        assert_eq!(real_cap(90, 90, Factor::SINGLE), Some(45));
        assert_eq!(real_cap(0, 90, Factor::SINGLE), Some(45));
        assert_eq!(real_cap(90, 60, Factor::SINGLE), Some(30));
        assert_eq!(real_cap(30, 0, Factor::SINGLE), Some(15));
        assert_eq!(real_cap(0, 0, Factor::SINGLE), None);
        assert_eq!(real_cap(90, 90, Factor::new(2).unwrap()), Some(30));
    }
}

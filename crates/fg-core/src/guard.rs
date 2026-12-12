//! Keeps a panic in the layer's own logic from taking the game down: the layer switches itself
//! off and every hook becomes a plain passthrough. Calls into the driver are never run inside a
//! guard, so a panic cannot make them happen twice.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

static DISABLED: AtomicBool = AtomicBool::new(false);

pub fn disabled() -> bool {
    DISABLED.load(Ordering::Relaxed)
}

/// Runs layer logic that has no result. Skipped once the layer is disabled; a panic disables it.
pub fn observe(logic: impl FnOnce()) {
    guarded_with(&DISABLED, || (), logic);
}

/// Runs layer logic that decides what the hook does next. `fallback` is the plain-passthrough answer.
pub fn guarded<R>(fallback: impl FnOnce() -> R, logic: impl FnOnce() -> R) -> R {
    guarded_with(&DISABLED, fallback, logic)
}

pub fn guarded_with<R>(flag: &AtomicBool, fallback: impl FnOnce() -> R, logic: impl FnOnce() -> R) -> R {
    if flag.load(Ordering::Relaxed) {
        return fallback();
    }
    match catch_unwind(AssertUnwindSafe(logic)) {
        Ok(value) => value,
        Err(_) => {
            flag.store(true, Ordering::Relaxed);
            fallback()
        }
    }
}

/// Logs panics of this library to a file instead of the game's stderr and disables the layer.
pub fn install_panic_hook() {
    if cfg!(test) {
        return;
    }
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let from_layer = info.location().is_some_and(|location| {
                ["fg-layer", "fg-core", "fg-gpu"]
                    .iter()
                    .any(|name| location.file().contains(name))
            });
            if !from_layer {
                previous(info);
                return;
            }
            DISABLED.store(true, Ordering::Relaxed);
            let Some(base) = crate::paths::log_base() else { return };
            crate::paths::create_private_directory(&base);
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(format!("{base}/panic.log"))
            {
                use std::io::Write;
                let _ = writeln!(file, "pid {} layer disabled after panic: {info}", std::process::id());
            }
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_panic_disables_and_uses_the_fallback_once() {
        let flag = AtomicBool::new(false);
        let fallback_calls = Cell::new(0);
        let value = guarded_with(
            &flag,
            || {
                fallback_calls.set(fallback_calls.get() + 1);
                7
            },
            || -> i32 { panic!("boom") },
        );
        assert_eq!(value, 7);
        assert_eq!(fallback_calls.get(), 1);
        assert!(flag.load(Ordering::Relaxed));
    }

    #[test]
    fn disabled_skips_the_logic() {
        let flag = AtomicBool::new(true);
        let ran = Cell::new(false);
        let value = guarded_with(
            &flag,
            || 1,
            || {
                ran.set(true);
                2
            },
        );
        assert_eq!(value, 1);
        assert!(!ran.get());
    }

    #[test]
    fn healthy_logic_runs_and_returns() {
        let flag = AtomicBool::new(false);
        assert_eq!(guarded_with(&flag, || 1, || 2), 2);
        assert!(!flag.load(Ordering::Relaxed));
    }
}

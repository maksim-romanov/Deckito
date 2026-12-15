//! Worker thread that copies the real frame stamps into `frame-clock.bin` while telemetry is on.
//! It never runs on the game's threads and takes the layer state only with `try_lock`.

use std::sync::{Once, TryLockError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fg_core::frame_clock::{Anchor, FrameClock};

const TICK: Duration = Duration::from_millis(250);
const FILE_NAME: &str = "frame-clock.bin";

pub(crate) fn start_once() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("deckfg-clock".into()).spawn(run);
    });
}

fn run() {
    let mut clock = FrameClock::default();
    let mut path: Option<String> = None;
    loop {
        std::thread::sleep(TICK);
        if !fg_core::timing::enabled() {
            continue;
        }
        if path.is_none() {
            path = output_path();
        }
        let Some(path) = path.as_ref() else { continue };
        if let Some(bytes) = clock.drain(&fg_core::overlay::REAL_FRAMES, anchor()) {
            crate::logger::append_bytes_built(path.clone(), move || bytes);
        }
    }
}

fn output_path() -> Option<String> {
    let mut state = match crate::state::state().try_lock() {
        Ok(state) => state,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return None,
    };
    state.directory().map(|directory| format!("{directory}/{FILE_NAME}"))
}

fn anchor() -> Anchor {
    let wall = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX));
    Anchor {
        wall_unix_micros: wall,
        overlay_micros: fg_core::overlay::now_micros(),
    }
}

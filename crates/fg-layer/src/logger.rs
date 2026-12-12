//! Appends log lines on a worker thread, so the game thread and the global state lock never wait
//! for the disk. Lines are dropped when the queue is full, when a file reached its size cap, and
//! while the disk is nearly full. Lines can be built on the worker thread too.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::OnceLock;

use fg_core::config::Logging;
use std::time::{Duration, Instant};

const QUEUE_CAPACITY: usize = 4096;
const FILE_CAP_BYTES: u64 = 100 << 20;
const TRACE_CAP_BYTES: u64 = 8 << 20;
const ROOM_CHECK_EVERY: Duration = Duration::from_secs(30);

type Build = Box<dyn FnOnce() -> Vec<u8> + Send>;

enum Text {
    Ready(String),
    Built(Build),
}

type Line = (String, Text);

fn cap_of(path: &str) -> u64 {
    if path.ends_with("fill-trace.bin") {
        TRACE_CAP_BYTES
    } else {
        FILE_CAP_BYTES
    }
}

fn sender() -> Option<&'static SyncSender<Line>> {
    static SENDER: OnceLock<Option<SyncSender<Line>>> = OnceLock::new();
    SENDER
        .get_or_init(|| {
            let (sender, receiver) = sync_channel::<Line>(QUEUE_CAPACITY);
            std::thread::Builder::new()
                .name("deckfg-log".into())
                .spawn(move || {
                    let mut files: HashMap<String, (File, u64)> = HashMap::new();
                    let mut room = true;
                    let mut checked: Option<Instant> = None;
                    for (path, text) in receiver {
                        if checked.is_none_or(|at| at.elapsed() >= ROOM_CHECK_EVERY) {
                            room = Path::new(&path).parent().is_none_or(crate::retention::has_room);
                            checked = Some(Instant::now());
                        }
                        if !room {
                            continue;
                        }
                        if !files.contains_key(&path) {
                            match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                                Ok(file) => {
                                    let written = file.metadata().map_or(0, |metadata| metadata.len());
                                    files.insert(path.clone(), (file, written));
                                }
                                Err(_) => continue,
                            }
                        }
                        let bytes = match text {
                            Text::Ready(text) => text.into_bytes(),
                            Text::Built(build) => build(),
                        };
                        if let Some((file, written)) = files.get_mut(&path) {
                            if *written + bytes.len() as u64 > cap_of(&path) {
                                continue;
                            }
                            if file.write_all(&bytes).is_ok() {
                                *written += bytes.len() as u64;
                            }
                        }
                    }
                })
                .ok()
                .map(|_| sender)
        })
        .as_ref()
}

static LEVEL: AtomicU8 = AtomicU8::new(Logging::Basic as u8);

pub(crate) fn set_level(level: Logging) {
    LEVEL.store(level as u8, Ordering::Relaxed);
}

fn permitted_at(level: Logging, path: &str) -> bool {
    match level {
        Logging::Off => false,
        Logging::Basic => path.ends_with("/layer.log") || path.ends_with("/counters.log"),
        Logging::Full => true,
    }
}

fn permitted(path: &str) -> bool {
    let level = match LEVEL.load(Ordering::Relaxed) {
        0 => Logging::Off,
        1 => Logging::Basic,
        _ => Logging::Full,
    };
    permitted_at(level, path)
}

pub(crate) fn append(path: String, text: &str) {
    if !permitted(&path) {
        return;
    }
    match sender() {
        Some(sender) => {
            if let Err(TrySendError::Disconnected(_)) = sender.try_send((path, Text::Ready(text.to_string()))) {
                // The worker is gone; nothing more can be logged.
            }
        }
        None => {
            if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = file.write_all(text.as_bytes());
            }
        }
    }
}

/// Queues text that the worker thread builds when it gets to it.
pub(crate) fn append_built(path: String, build: impl FnOnce() -> String + Send + 'static) {
    append_bytes_built(path, move || build().into_bytes());
}

/// Queues bytes that the worker thread builds when it gets to it.
pub(crate) fn append_bytes_built(path: String, build: impl FnOnce() -> Vec<u8> + Send + 'static) {
    if !permitted(&path) {
        return;
    }
    if let Some(sender) = sender() {
        let _ = sender.try_send((path, Text::Built(Box::new(build))));
    }
}

#[cfg(test)]
mod level_tests {
    use super::*;

    #[test]
    fn each_level_permits_its_own_files() {
        let files = [
            "/d/layer.log",
            "/d/counters.log",
            "/d/images.log",
            "/d/frame-000060.txt",
            "/d/fill-trace.bin",
        ];
        let allowed = |level| files.iter().filter(|file| permitted_at(level, file)).count();
        assert_eq!(allowed(Logging::Off), 0);
        assert_eq!(allowed(Logging::Basic), 2);
        assert_eq!(allowed(Logging::Full), 5);
    }
}

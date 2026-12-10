//! Appends log lines on a worker thread, so the game thread and the global state lock never wait
//! for the disk. Lines are dropped when the queue is full.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::OnceLock;

const QUEUE_CAPACITY: usize = 4096;

type Line = (String, String);

fn sender() -> Option<&'static SyncSender<Line>> {
    static SENDER: OnceLock<Option<SyncSender<Line>>> = OnceLock::new();
    SENDER
        .get_or_init(|| {
            let (sender, receiver) = sync_channel::<Line>(QUEUE_CAPACITY);
            std::thread::Builder::new()
                .name("deckfg-log".into())
                .spawn(move || {
                    let mut files: HashMap<String, File> = HashMap::new();
                    for (path, text) in receiver {
                        if !files.contains_key(&path) {
                            match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                                Ok(file) => {
                                    files.insert(path.clone(), file);
                                }
                                Err(_) => continue,
                            }
                        }
                        if let Some(file) = files.get_mut(&path) {
                            let _ = file.write_all(text.as_bytes());
                        }
                    }
                })
                .ok()
                .map(|_| sender)
        })
        .as_ref()
}

pub(crate) fn append(path: String, text: &str) {
    match sender() {
        Some(sender) => {
            if let Err(TrySendError::Disconnected(_)) = sender.try_send((path, text.to_string())) {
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

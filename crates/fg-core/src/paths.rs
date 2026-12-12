//! Where the layer reads its switches from and writes its files to.

use std::collections::HashSet;

pub fn read_dump_frames() -> HashSet<u64> {
    let text = std::env::var("DECKFG_DUMP_FRAMES")
        .ok()
        .or_else(|| {
            let home = std::env::var("HOME").ok()?;
            std::fs::read_to_string(format!("{home}/.config/deck-framegen/dump_frames")).ok()
        })
        .unwrap_or_default();
    text.split(',').filter_map(|part| part.trim().parse().ok()).collect()
}

/// `$DECKFG_OUT`, or `~/.local/state/deck-framegen/logs`. No home directory means no logs.
pub fn log_base() -> Option<String> {
    std::env::var("DECKFG_OUT").ok().or_else(|| {
        std::env::var("HOME")
            .ok()
            .map(|home| format!("{home}/.local/state/deck-framegen/logs"))
    })
}

pub fn create_private_directory(path: &str) {
    use std::os::unix::fs::DirBuilderExt;
    let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path);
}

//! The live game profile: located on first use, reloaded every 60 frames.

use crate::state::lock;
use crate::sync::set_present_active;
use fg_core::config;

/// Reads the current profile, creating or reloading its file every 60 frames. `flush` runs when presenting is switched off.
pub(crate) fn profile(flush: impl FnOnce()) -> config::Profile {
    let mut state = lock();
    let refresh = state.frame.is_multiple_of(60);
    let mut new_header = None;
    let mut new_error = None;
    let file = state.profile.get_or_insert_with(|| {
        let home = std::env::var("HOME").unwrap_or_default();
        let process_name = std::fs::read_to_string("/proc/self/comm").unwrap_or_default();
        let path = config::profile_path(std::env::var("DECKFG_PROFILE").ok(), &home, &process_name);
        let header = format!(
            "layer build={} pid={} process={} profile={}\n",
            env!("DECKFG_BUILD"),
            std::process::id(),
            process_name.trim(),
            path.display(),
        );
        new_header = Some(header);
        config::ProfileFile::new(path)
    });
    if refresh {
        file.refresh();
    }
    new_error = new_error.or_else(|| file.take_error());
    let current = file.current().clone();
    if let Some(header) = new_header {
        state.append("layer.log", &header);
    }
    if let Some(error) = new_error {
        state.append("layer.log", &format!("profile error, generation off: {error}\n"));
    }
    drop(state);
    set_present_active(current.mode == config::Mode::Present, flush);
    current
}

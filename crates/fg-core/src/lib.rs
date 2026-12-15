//! Logic of the layer that makes no Vulkan calls: the profile, pacing and fill planning, timing and counters.
//! Nothing here touches the layer's global state, and `fg-gpu` is used for its constants only, so each module is tested on its own.

pub mod auto_mode;
pub mod config;
pub mod even;
pub mod fill;
#[cfg(test)]
mod fill_study;
pub mod frame_clock;
pub mod guard;
pub mod limiter;
pub mod overlay;
pub mod pacing;
pub mod paths;
pub mod presenter;
pub mod stats;
pub mod steam_limit;
pub mod thread_tuning;
pub mod timing;
pub mod trace;

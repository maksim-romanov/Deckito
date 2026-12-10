//! Vulkan implicit layer that finds a game's depth, velocity and HUD-less colour buffers and
//! presents generated frames between the real ones.

mod acquire;
mod auto_mode;
mod config;
mod copy_stage;
mod dump;
mod fill;
mod frame_report;
mod generate;
mod generate_stage;
mod guard;
mod lifetime;
mod limiter;
mod loader;
mod logger;
mod overlay;
mod pacing;
mod present;
mod presenter;
mod probe;
mod registry;
mod roles;
mod schedule;
mod state;
mod stats;
mod steam_limit;
mod store;
mod swapchain;
mod sync;
#[cfg(test)]
mod tests;
mod thread_tuning;
mod timing;
mod tracking;

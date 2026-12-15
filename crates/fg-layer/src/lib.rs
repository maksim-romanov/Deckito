//! Vulkan implicit layer that finds a game's depth, velocity and HUD-less colour buffers and
//! presents generated frames between the real ones.

mod copy_stage;
mod dump;
mod frame_clock_thread;
mod frame_report;
mod generate;
mod generate_stage;
mod lifetime;
mod loader;
mod logger;
mod output;
mod present;
mod probe;
mod profile;
mod record_session;
mod recorder;
mod registry;
mod retention;
mod roles;
mod schedule;
mod spare_pool;
mod state;
mod store;
mod swapchain;
mod sync;
#[cfg(test)]
mod tests;
mod tracking;

//! Diagnostic Vulkan layer: records which images a game renders into so depth,
//! velocity and HUD-less colour buffers can be identified.

mod config;
mod dump;
mod generate;
mod guard;
mod lifetime;
mod loader;
mod pacing;
mod present;
mod presenter;
mod registry;
mod probe;
mod roles;
mod state;
mod store;
mod swapchain;
mod sync;
#[cfg(test)]
mod tests;
mod timing;
mod tracking;

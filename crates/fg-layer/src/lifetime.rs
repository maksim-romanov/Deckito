//! Hooks that end the life of objects the presenter thread or the layer's GPU resources depend on.

use ash::vk;
use ash::vk::Handle;
use std::time::Duration;

use crate::registry::dispatch_key;
use crate::registry::{device_fns, unregister_device};
use crate::schedule::presenter;
use crate::state::lock;
use fg_core::guard;

const FLUSH_TIMEOUT: Duration = Duration::from_millis(500);

/// Runs every queued present now and waits until the presenter thread is idle.
pub(crate) fn flush_presents() {
    guard::observe(|| {
        if !presenter().flush(FLUSH_TIMEOUT) {
            lock().append("layer.log", "presenter did not go idle in time before a destroy\n");
        }
    });
}

pub(crate) unsafe extern "system" fn destroy_swapchain(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    let Some(destroy) = device_fns(device.as_raw()).destroy_swapchain else {
        return;
    };
    flush_presents();
    guard::observe(|| {
        let pool = {
            let mut state = lock();
            match &state.generation.spares {
                Some((owner, _)) if *owner == swapchain.as_raw() => state.generation.spares.take(),
                _ => None,
            }
        };
        if let Some((_, pool)) = pool {
            // SAFETY: `flush_presents` drained the presenter, and the pool was taken out of the state, so
            // nothing else uses or destroys it.
            unsafe { pool.destroy() };
        }
        let mut state = lock();
        state.devices.swapchains.remove(&swapchain.as_raw());
        state.devices.extended_swapchains.remove(&swapchain.as_raw());
        state.devices.swapchain_factors.remove(&swapchain.as_raw());
    });
    // SAFETY: `destroy` is the driver's `destroy_swapchain` for this device; the layer's use of the
    // swapchain ended above, and the arguments are the caller's.
    unsafe { destroy(device, swapchain, allocator) };
}

pub(crate) unsafe extern "system" fn device_wait_idle(device: vk::Device) -> vk::Result {
    let Some(wait) = device_fns(device.as_raw()).device_wait_idle else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    flush_presents();
    // SAFETY: `wait` is the driver's `device_wait_idle` for this device, which the caller passes as valid.
    unsafe { wait(device) }
}

pub(crate) unsafe extern "system" fn destroy_device(device: vk::Device, allocator: *const vk::AllocationCallbacks<'_>) {
    let key = dispatch_key(device.as_raw());
    let Some(destroy) = device_fns(device.as_raw()).destroy_device else {
        return;
    };
    flush_presents();
    guard::observe(|| {
        // SAFETY: the presenter is flushed and the device is still alive; it is destroyed only after this returns.
        unsafe { release_device_resources(key) }
    });
    // SAFETY: `destroy` is the driver's `destroy_device`; the layer released every resource it
    // created on this device just above.
    unsafe { destroy(device, allocator) };
    unregister_device(key);
}

unsafe fn release_device_resources(key: usize) {
    let (tools, store, generator, spares) = {
        let mut state = lock();
        let tools = state.devices.tools.remove(&key);
        (
            tools,
            state.copying.store.take(),
            state.generation.generator.take(),
            state.generation.spares.take(),
        )
    };
    let Some(tools) = tools else { return };
    if let Some((_, pool)) = spares {
        // SAFETY: the pool was taken out of the state, so this is its only owner, and the presenter is flushed.
        unsafe { pool.destroy() };
    }
    // SAFETY: `tools.device` is the live device the caller is destroying; no queue work is submitted concurrently.
    let _ = unsafe { tools.device.device_wait_idle() };
    if let Some(mut generator) = generator {
        // SAFETY: the generator was taken out of the state and the device is idle, so its resources are unused.
        unsafe { generator.destroy(&tools.device) };
    }
    if let Some(mut store) = store {
        // SAFETY: the store was taken out of the state and the device is idle, so its resources are unused.
        unsafe { store.destroy(&tools.device) };
    }
}

pub(crate) unsafe extern "system" fn destroy_instance(
    instance: vk::Instance,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    let key = dispatch_key(instance.as_raw());
    let next = lock()
        .devices
        .instances
        .get(&key)
        .map(|data| data.get_instance_proc_addr);
    let destroy = next
        .and_then(|get_instance_proc_addr| {
            // SAFETY: `get_instance_proc_addr` was recorded by the layer for this instance's chain and
            // the name is a NUL-terminated literal.
            unsafe { get_instance_proc_addr(instance, c"vkDestroyInstance".as_ptr()) }
        })
        .map(|function| {
            // SAFETY: the loader returns the `vkDestroyInstance` entry point for this name, whose
            // signature is `PFN_vkDestroyInstance`.
            unsafe { std::mem::transmute::<_, vk::PFN_vkDestroyInstance>(function) }
        });
    guard::observe(|| {
        lock().devices.instances.remove(&key);
    });
    if let Some(destroy) = destroy {
        // SAFETY: `destroy` is the next layer's `vkDestroyInstance`; the arguments are the caller's.
        unsafe { destroy(instance, allocator) };
    }
}

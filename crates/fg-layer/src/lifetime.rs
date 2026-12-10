//! Hooks that end the life of objects the presenter thread or the layer's GPU resources depend on.

use ash::vk;
use ash::vk::Handle;
use std::time::Duration;

use crate::guard;
use crate::registry::*;
use crate::schedule::presenter;
use crate::state::*;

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
        let mut state = lock();
        state.swapchains.remove(&swapchain.as_raw());
        state.extended_swapchains.remove(&swapchain.as_raw());
        state.swapchain_factors.remove(&swapchain.as_raw());
    });
    destroy(device, swapchain, allocator);
}

pub(crate) unsafe extern "system" fn device_wait_idle(device: vk::Device) -> vk::Result {
    let Some(wait) = device_fns(device.as_raw()).device_wait_idle else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    flush_presents();
    wait(device)
}

pub(crate) unsafe extern "system" fn destroy_device(device: vk::Device, allocator: *const vk::AllocationCallbacks<'_>) {
    let key = dispatch_key(device.as_raw());
    let Some(destroy) = device_fns(device.as_raw()).destroy_device else {
        return;
    };
    flush_presents();
    guard::observe(|| release_device_resources(key));
    destroy(device, allocator);
    unregister_device(key);
}

unsafe fn release_device_resources(key: usize) {
    let (tools, store, generator) = {
        let mut state = lock();
        let tools = state.tools.remove(&key);
        (tools, state.store.take(), state.generator.take())
    };
    let Some(tools) = tools else { return };
    let _ = tools.device.device_wait_idle();
    if let Some(mut generator) = generator {
        generator.destroy(&tools.device);
    }
    if let Some(mut store) = store {
        store.destroy(&tools.device);
    }
}

pub(crate) unsafe extern "system" fn destroy_instance(
    instance: vk::Instance,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    let key = dispatch_key(instance.as_raw());
    let next = lock().instances.get(&key).map(|data| data.get_instance_proc_addr);
    let destroy = next
        .and_then(|get_instance_proc_addr| get_instance_proc_addr(instance, c"vkDestroyInstance".as_ptr()))
        .map(|function| std::mem::transmute::<_, vk::PFN_vkDestroyInstance>(function));
    guard::observe(|| {
        lock().instances.remove(&key);
    });
    if let Some(destroy) = destroy {
        destroy(instance, allocator);
    }
}

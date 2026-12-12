//! Per-device function tables and the capture flag, readable without taking the global state lock.

use ash::vk;
use std::sync::atomic::AtomicBool;
use std::sync::RwLock;

#[derive(Clone, Copy, Default)]
pub(crate) struct DeviceFns {
    pub(crate) get_device_proc_addr: Option<vk::PFN_vkGetDeviceProcAddr>,
    pub(crate) create_image: Option<vk::PFN_vkCreateImage>,
    pub(crate) destroy_image: Option<vk::PFN_vkDestroyImage>,
    pub(crate) create_image_view: Option<vk::PFN_vkCreateImageView>,
    pub(crate) create_framebuffer: Option<vk::PFN_vkCreateFramebuffer>,
    pub(crate) create_swapchain: Option<vk::PFN_vkCreateSwapchainKHR>,
    pub(crate) queue_present: Option<vk::PFN_vkQueuePresentKHR>,
    pub(crate) begin_render_pass: Option<vk::PFN_vkCmdBeginRenderPass>,
    pub(crate) begin_render_pass2: Option<vk::PFN_vkCmdBeginRenderPass2>,
    pub(crate) begin_rendering: Option<vk::PFN_vkCmdBeginRendering>,
    pub(crate) draw: Option<vk::PFN_vkCmdDraw>,
    pub(crate) draw_indexed: Option<vk::PFN_vkCmdDrawIndexed>,
    pub(crate) draw_indirect: Option<vk::PFN_vkCmdDrawIndirect>,
    pub(crate) draw_indexed_indirect: Option<vk::PFN_vkCmdDrawIndexedIndirect>,
    pub(crate) draw_indirect_count: Option<vk::PFN_vkCmdDrawIndirectCount>,
    pub(crate) draw_indexed_indirect_count: Option<vk::PFN_vkCmdDrawIndexedIndirectCount>,
    pub(crate) dispatch: Option<vk::PFN_vkCmdDispatch>,
    pub(crate) dispatch_indirect: Option<vk::PFN_vkCmdDispatchIndirect>,
    pub(crate) create_render_pass: Option<vk::PFN_vkCreateRenderPass>,
    pub(crate) create_render_pass2: Option<vk::PFN_vkCreateRenderPass2>,
    pub(crate) pipeline_barrier: Option<vk::PFN_vkCmdPipelineBarrier>,
    pub(crate) pipeline_barrier2: Option<vk::PFN_vkCmdPipelineBarrier2>,
    pub(crate) get_device_queue: Option<vk::PFN_vkGetDeviceQueue>,
    pub(crate) get_device_queue2: Option<vk::PFN_vkGetDeviceQueue2>,
    pub(crate) get_swapchain_images: Option<vk::PFN_vkGetSwapchainImagesKHR>,
    pub(crate) queue_submit: Option<vk::PFN_vkQueueSubmit>,
    pub(crate) queue_submit2: Option<vk::PFN_vkQueueSubmit2>,
    pub(crate) queue_wait_idle: Option<vk::PFN_vkQueueWaitIdle>,
    pub(crate) queue_bind_sparse: Option<vk::PFN_vkQueueBindSparse>,
    pub(crate) acquire_next_image: Option<vk::PFN_vkAcquireNextImageKHR>,
    pub(crate) acquire_next_image2: Option<vk::PFN_vkAcquireNextImage2KHR>,
    pub(crate) destroy_swapchain: Option<vk::PFN_vkDestroySwapchainKHR>,
    pub(crate) device_wait_idle: Option<vk::PFN_vkDeviceWaitIdle>,
    pub(crate) destroy_device: Option<vk::PFN_vkDestroyDevice>,
}

/// Dispatchable Vulkan handles start with a pointer to the loader's dispatch table;
/// every object of one instance or device shares it.
pub(crate) fn dispatch_key(handle: u64) -> usize {
    // SAFETY: the Vulkan loader passes only live dispatchable handles to a layer, and their first word is the dispatch table pointer. The function is safe by that convention, not by its signature.
    unsafe { *(handle as usize as *const usize) }
}

static DEVICES: RwLock<Vec<(usize, DeviceFns)>> = RwLock::new(Vec::new());

/// Mirrors `State::capture` so draw and dispatch hooks can skip the state lock outside capture frames.
pub(crate) static CAPTURING: AtomicBool = AtomicBool::new(false);

pub(crate) fn register_device(key: usize, fns: DeviceFns) {
    let mut devices = DEVICES.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    devices.retain(|(existing, _)| *existing != key);
    devices.push((key, fns));
}

pub(crate) fn unregister_device(key: usize) {
    let mut devices = DEVICES.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    devices.retain(|(existing, _)| *existing != key);
}

pub(crate) fn device_fns_by_key(key: usize) -> Option<DeviceFns> {
    let devices = DEVICES.read().unwrap_or_else(std::sync::PoisonError::into_inner);
    devices
        .iter()
        .find(|(existing, _)| *existing == key)
        .map(|(_, fns)| *fns)
}

pub(crate) fn device_fns(handle: u64) -> DeviceFns {
    device_fns_by_key(dispatch_key(handle)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registering_a_key_again_replaces_it() {
        let key = 0xfeed_0001;
        register_device(key, DeviceFns::default());
        let fns = DeviceFns {
            // SAFETY: the pointer is never called; the test only checks that it is stored.
            queue_present: Some(unsafe { std::mem::transmute::<usize, ash::vk::PFN_vkQueuePresentKHR>(8) }),
            ..DeviceFns::default()
        };
        register_device(key, fns);
        assert!(device_fns_by_key(key).unwrap().queue_present.is_some());
        assert!(device_fns_by_key(0xfeed_0002).is_none());
    }
}

use ash::vk;
use ash::vk::Handle;
use fg_core::guard;
use std::sync::atomic::Ordering;

use crate::profile::profile;
use crate::registry::device_fns;
use crate::state::lock;
use crate::sync::LAST_PRESENT;
use fg_core::config;

pub(crate) unsafe extern "system" fn create_swapchain(
    device: vk::Device,
    info: *const vk::SwapchainCreateInfoKHR<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    swapchain: *mut vk::SwapchainKHR,
) -> vk::Result {
    let (mode, force_fifo, factor) = guard::guarded(
        || (config::Mode::Off, false, fg_core::pacing::Factor::SINGLE),
        || {
            let current = profile(crate::lifetime::flush_presents);
            (current.mode, current.force_fifo, current.factor())
        },
    );
    let Some(create) = device_fns(device.as_raw()).create_swapchain else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: the caller passes a valid `info`, as vkCreateSwapchainKHR requires.
    let mut widened = unsafe { *info };
    if mode != config::Mode::Off {
        widened.image_usage |= vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_SRC;
    }
    let mut extra_images = factor.extra_images();
    let mut extended = false;
    if mode == config::Mode::Present {
        widened.image_usage |= vk::ImageUsageFlags::TRANSFER_DST;
        widened.min_image_count += extra_images;
        if force_fifo {
            widened.present_mode = vk::PresentModeKHR::FIFO;
        }
        extended = true;
    }
    // SAFETY: `create` is the driver's `create_swapchain` for this device; `widened` outlives the call and `swapchain` is the caller's valid out-pointer.
    let mut result = unsafe { create(device, &raw const widened, allocator, swapchain) };
    if result != vk::Result::SUCCESS && extended && factor.minimum_extra_images() < extra_images {
        widened.min_image_count -= extra_images - factor.minimum_extra_images();
        extra_images = factor.minimum_extra_images();
        // SAFETY: `create` is the driver's `create_swapchain` for this device; `widened` outlives the call and `swapchain` is the caller's valid out-pointer.
        result = unsafe { create(device, &raw const widened, allocator, swapchain) };
    }
    if result != vk::Result::SUCCESS && extended {
        widened.min_image_count -= extra_images;
        // SAFETY: `info` is the caller's valid pointer for this call.
        let original_usage = unsafe { (*info).image_usage };
        widened.image_usage = original_usage | vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_SRC;
        extended = false;
        // SAFETY: `create` is the driver's `create_swapchain` for this device; `widened` outlives the call and `swapchain` is the caller's valid out-pointer.
        result = unsafe { create(device, &raw const widened, allocator, swapchain) };
    }
    if result != vk::Result::SUCCESS && mode != config::Mode::Off {
        // SAFETY: `info` is the caller's valid pointer for this call.
        widened = unsafe { *info };
        // SAFETY: `create` is the driver's `create_swapchain` for this device; `widened` outlives the call and `swapchain` is the caller's valid out-pointer.
        result = unsafe { create(device, &raw const widened, allocator, swapchain) };
    }
    let info = &widened;
    guard::observe(|| {
        let line = format!(
        "swapchain result={:?} {}x{} format={:?} colorspace={:?} images={} present_mode={:?} usage={:?} generated_frames={}\n",
        result,
        info.image_extent.width,
        info.image_extent.height,
        info.image_format,
        info.image_color_space,
        info.min_image_count,
        info.present_mode,
        info.image_usage,
        if extended { factor.generated() } else { 0 },
    );
        let mut state = lock();
        state.append("layer.log", &line);
        if result == vk::Result::SUCCESS {
            // SAFETY: `create` returned SUCCESS, so it wrote a handle through the caller's valid `swapchain`.
            let raw_swapchain = unsafe { (*swapchain).as_raw() };
            state
                .devices
                .swapchains
                .insert(raw_swapchain, (info.image_format, info.image_extent));
            if extended {
                state.devices.extended_swapchains.insert(raw_swapchain);
                state.devices.swapchain_factors.insert(raw_swapchain, factor);
            }
            LAST_PRESENT.store(0, Ordering::Relaxed);
        }
    });
    result
}

pub(crate) unsafe extern "system" fn get_swapchain_images(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    count: *mut u32,
    images: *mut vk::Image,
) -> vk::Result {
    let Some(get_images) = device_fns(device.as_raw()).get_swapchain_images else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: `get_images` is the driver's `get_swapchain_images` for this device; `count` and `images` are the caller's.
    let result = unsafe { get_images(device, swapchain, count, images) };
    if !images.is_null() && (result == vk::Result::SUCCESS || result == vk::Result::INCOMPLETE) {
        guard::observe(|| {
            let mut state = lock();
            // SAFETY: the call succeeded, so the driver wrote the image count through the caller's valid `count`.
            let image_count = unsafe { *count } as usize;
            // SAFETY: the driver filled `images` with `image_count` handles, and the caller keeps the array alive.
            for image in unsafe { std::slice::from_raw_parts(images, image_count) } {
                state.tracking.swapchain_images.insert(image.as_raw());
            }
        });
    }
    result
}

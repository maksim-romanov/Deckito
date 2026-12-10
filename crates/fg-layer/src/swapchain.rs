use crate::guard;
use ash::vk;
use ash::vk::Handle;
use std::sync::atomic::Ordering;

use crate::{config, dump};
use crate::present::*;
use crate::registry::*;
use crate::state::*;
use crate::sync::*;

pub(crate) const EXTRA_IMAGES: u32 = 5;

pub(crate) unsafe extern "system" fn create_swapchain(
    device: vk::Device,
    info: *const vk::SwapchainCreateInfoKHR<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    swapchain: *mut vk::SwapchainKHR,
) -> vk::Result {
    let (mode, force_fifo) = guard::guarded(
        || (config::Mode::Off, false),
        || {
            let current = profile();
            (current.mode, current.force_fifo)
        },
    );
    let Some(create) = device_fns(device.as_raw()).create_swapchain else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let mut widened = *info;
    if mode != config::Mode::Off {
        widened.image_usage |= vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_SRC;
    }
    let mut extended = false;
    if mode == config::Mode::Present {
        widened.image_usage |= vk::ImageUsageFlags::TRANSFER_DST;
        widened.min_image_count += EXTRA_IMAGES;
        if force_fifo {
            widened.present_mode = vk::PresentModeKHR::FIFO;
        }
        extended = true;
    }
    let mut result = create(device, &widened, allocator, swapchain);
    if result != vk::Result::SUCCESS && extended {
        widened.min_image_count -= EXTRA_IMAGES;
        widened.image_usage = (*info).image_usage | vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_SRC;
        extended = false;
        result = create(device, &widened, allocator, swapchain);
    }
    if result != vk::Result::SUCCESS && mode != config::Mode::Off {
        widened = *info;
        result = create(device, &widened, allocator, swapchain);
    }
    let info = &widened;
    guard::observe(|| {
        let line = format!(
            "swapchain result={:?} {}x{} format={:?} colorspace={:?} images={} present_mode={:?} usage={:?}\n",
            result, info.image_extent.width, info.image_extent.height, info.image_format,
            info.image_color_space, info.min_image_count, info.present_mode, info.image_usage,
        );
        let mut state = lock();
        state.append("layer.log", &line);
        if result == vk::Result::SUCCESS {
            state.swapchains.insert((*swapchain).as_raw(), (info.image_format, info.image_extent));
            if extended {
                state.extended_swapchains.insert((*swapchain).as_raw());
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
    let result = get_images(device, swapchain, count, images);
    if !images.is_null() && (result == vk::Result::SUCCESS || result == vk::Result::INCOMPLETE) {
        guard::observe(|| {
            let mut state = lock();
            for image in std::slice::from_raw_parts(images, *count as usize) {
                state.swapchain_images.insert(image.as_raw());
            }
        });
    }
    result
}

pub(crate) unsafe fn swapchain_extent(state: &State, info: *const vk::PresentInfoKHR<'_>) -> Option<(vk::Format, vk::Extent2D)> {
    if (*info).swapchain_count == 0 {
        return None;
    }
    state.swapchains.get(&(*(*info).p_swapchains).as_raw()).copied()
}

pub(crate) unsafe fn swapchain_images(tools: &dump::Tools, swapchain: vk::SwapchainKHR) -> Result<Vec<vk::Image>, String> {
    let get_images = tools.get_swapchain_images.ok_or("no vkGetSwapchainImagesKHR")?;
    let mut count = 0u32;
    let _ = get_images(tools.device.handle(), swapchain, &mut count, std::ptr::null_mut());
    let mut images = vec![vk::Image::null(); count as usize];
    let _ = get_images(tools.device.handle(), swapchain, &mut count, images.as_mut_ptr());
    images.truncate(count as usize);
    Ok(images)
}

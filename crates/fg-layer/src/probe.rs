use crate::registry::{device_fns, CAPTURING};
use ash::vk;
use ash::vk::Handle;
use fg_core::guard;
use std::collections::HashSet;
use std::sync::atomic::Ordering;

use crate::registry::{dispatch_key, DeviceFns};
use crate::state::{lock, State};
use crate::{dump, roles};

pub(crate) unsafe fn dump_frame(queue: vk::Queue, info: *const vk::PresentInfoKHR<'_>) {
    // SAFETY: `info` is the VkPresentInfoKHR of the hooked vkQueuePresentKHR, valid for the whole call.
    let present = unsafe { &*info };
    let key = dispatch_key(queue.as_raw());
    let (tools, family, mut targets, swapchain, directory, frame) = {
        let mut state = lock();
        let Some(tools) = state.devices.tools.get(&key).cloned() else {
            return;
        };
        let Some(family) = state.tracking.queue_families.get(&queue.as_raw()).copied() else {
            return;
        };
        let mut seen = HashSet::new();
        let mut targets = Vec::new();
        let copied_slot = state.copying.store.as_ref().and_then(|store| store.last_written);
        if let (Some(store), Some(slot)) = (state.copying.store.as_ref(), copied_slot) {
            let names = ["copy_velocity", "copy_depth", "copy_hudless"];
            for (input, image) in store.images_of_slot(slot).into_iter().enumerate() {
                targets.push(dump::Target {
                    name: names[input].into(),
                    image,
                    format: store.formats[input],
                    width: store.extent.width,
                    height: store.extent.height,
                    layout: store.layout_of(input),
                });
            }
        }
        if let (Some(generator), Some(store)) = (state.generation.generator.as_ref(), state.copying.store.as_ref()) {
            targets.push(dump::Target {
                name: "generated".into(),
                image: generator.output_image(),
                format: vk::Format::R8G8B8A8_UNORM,
                width: store.extent.width,
                height: store.extent.height,
                layout: vk::ImageLayout::GENERAL,
            });
        }
        for pass in state.analysis.passes.iter().filter(|_| copied_slot.is_none()) {
            for attachment in &pass.attachments {
                let Some(view) = state.tracking.views.get(&attachment.view) else {
                    continue;
                };
                let Some(image) = state.tracking.images.get(&view.image) else {
                    continue;
                };
                if image.extent.width < 640
                    || image.extent.height < 400
                    || image.array_layers != 1
                    || image.mip_levels != 1
                    || image.samples != vk::SampleCountFlags::TYPE_1
                    || dump::texel_size(image.format).is_none()
                    || !seen.insert(view.image)
                {
                    continue;
                }
                let default_layout = if dump::has_depth(image.format) {
                    vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
                } else {
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
                };
                targets.push(dump::Target {
                    name: format!("img{}_{:?}", image.serial, image.format),
                    image: vk::Image::from_raw(view.image),
                    format: image.format,
                    width: image.extent.width,
                    height: image.extent.height,
                    layout: state
                        .tracking
                        .layouts
                        .get(&view.image)
                        .copied()
                        .unwrap_or(default_layout),
                });
            }
        }
        let swapchain = if present.swapchain_count > 0 {
            // SAFETY: `swapchain_count > 0` (checked above), so `p_swapchains` points to at least one handle.
            Some(unsafe { *present.p_swapchains })
        } else {
            None
        };
        let frame = state.frame;
        let directory = state.directory();
        (tools, family, targets, swapchain, directory, frame)
    };
    if let Some(swapchain) = swapchain {
        let description = lock().devices.swapchains.get(&swapchain.as_raw()).copied();
        // SAFETY: `p_image_indices` points to `swapchain_count` indices and `swapchain` exists, so count > 0.
        let index = unsafe { *present.p_image_indices } as usize;
        let images = tools.get_swapchain_images.map(|get_images| {
            let mut count = 0u32;
            // SAFETY: `get_images` was loaded from this device's dispatch table; `count` is a live local and a null image array only queries the count.
            let _ = unsafe { get_images(tools.device.handle(), swapchain, &raw mut count, std::ptr::null_mut()) };
            let mut images = vec![vk::Image::null(); count as usize];
            // SAFETY: `images` holds `count` elements as returned by the query above, and `swapchain` belongs to this device.
            let _ = unsafe { get_images(tools.device.handle(), swapchain, &raw mut count, images.as_mut_ptr()) };
            images
        });
        if let (Some((format, extent)), Some(images)) = (description, images) {
            if let Some(image) = images.get(index) {
                targets.push(dump::Target {
                    name: "swapchain".into(),
                    image: *image,
                    format,
                    width: extent.width,
                    height: extent.height,
                    layout: vk::ImageLayout::PRESENT_SRC_KHR,
                });
            }
        }
    }
    let Some(directory) = directory else { return };
    // SAFETY: `tools` is this queue's device tools cloned from state, `targets` hold images of that device, and `queue` is the one being presented on.
    let capture = unsafe { dump::capture(&tools, queue, family, &targets, &directory, frame) };
    let line = match capture {
        Ok(index) => index,
        Err(error) => format!("dump failed at frame {frame}: {error}\n"),
    };
    lock().append("dump-index.txt", &line);
}

pub(crate) fn analysis_input(
    state: &State,
    extent: vk::Extent2D,
    swapchain_format: vk::Format,
) -> Vec<Vec<roles::Attachment>> {
    state
        .analysis
        .passes
        .iter()
        .map(|pass| {
            pass.attachments
                .iter()
                .filter_map(|attachment| {
                    let view = state.tracking.views.get(&attachment.view)?;
                    if state.tracking.swapchain_images.contains(&view.image) {
                        return Some(roles::Attachment {
                            image: view.image,
                            format: swapchain_format,
                            width: extent.width,
                            height: extent.height,
                            swapchain: true,
                        });
                    }
                    let image = state.tracking.images.get(&view.image)?;
                    Some(roles::Attachment {
                        image: view.image,
                        format: image.format,
                        width: image.extent.width,
                        height: image.extent.height,
                        swapchain: false,
                    })
                })
                .collect()
        })
        .collect()
}

pub(crate) fn count_draw(command_buffer: vk::CommandBuffer) -> DeviceFns {
    if CAPTURING.load(Ordering::Relaxed) {
        guard::observe(|| {
            let mut state = lock();
            if state.analysis.capture {
                if let Some(index) = state.analysis.open_pass.get(&command_buffer.as_raw()).copied() {
                    state.analysis.passes[index].draws += 1;
                }
            }
        });
    }
    device_fns(command_buffer.as_raw())
}

pub(crate) fn count_dispatch(command_buffer: vk::CommandBuffer) -> DeviceFns {
    if CAPTURING.load(Ordering::Relaxed) {
        guard::observe(|| {
            let mut state = lock();
            if state.analysis.capture {
                match state.analysis.open_pass.get(&command_buffer.as_raw()).copied() {
                    Some(index) => state.analysis.passes[index].dispatches += 1,
                    None => state.analysis.loose_dispatches += 1,
                }
            }
        });
    }
    device_fns(command_buffer.as_raw())
}

pub(crate) type Cb = vk::CommandBuffer;

pub(crate) unsafe extern "system" fn cmd_draw(
    cb: Cb,
    vertices: u32,
    instances: u32,
    first_vertex: u32,
    first_instance: u32,
) {
    if let Some(next) = count_draw(cb).draw {
        // SAFETY: `next` is the driver's draw entry saved at device creation; the arguments are forwarded unchanged from the caller.
        unsafe { next(cb, vertices, instances, first_vertex, first_instance) };
    }
}

pub(crate) unsafe extern "system" fn cmd_draw_indexed(
    cb: Cb,
    indices: u32,
    instances: u32,
    first_index: u32,
    vertex_offset: i32,
    first_instance: u32,
) {
    if let Some(next) = count_draw(cb).draw_indexed {
        // SAFETY: `next` is the driver's draw_indexed entry saved at device creation; the arguments are forwarded unchanged from the caller.
        unsafe { next(cb, indices, instances, first_index, vertex_offset, first_instance) };
    }
}

pub(crate) unsafe extern "system" fn cmd_draw_indirect(
    cb: Cb,
    buffer: vk::Buffer,
    offset: u64,
    count: u32,
    stride: u32,
) {
    if let Some(next) = count_draw(cb).draw_indirect {
        // SAFETY: `next` is the driver's draw_indirect entry saved at device creation; the arguments are forwarded unchanged from the caller.
        unsafe { next(cb, buffer, offset, count, stride) };
    }
}

pub(crate) unsafe extern "system" fn cmd_draw_indexed_indirect(
    cb: Cb,
    buffer: vk::Buffer,
    offset: u64,
    count: u32,
    stride: u32,
) {
    if let Some(next) = count_draw(cb).draw_indexed_indirect {
        // SAFETY: `next` is the driver's draw_indexed_indirect entry saved at device creation; the arguments are forwarded unchanged from the caller.
        unsafe { next(cb, buffer, offset, count, stride) };
    }
}

pub(crate) unsafe extern "system" fn cmd_draw_indirect_count(
    cb: Cb,
    buffer: vk::Buffer,
    offset: u64,
    count_buffer: vk::Buffer,
    count_offset: u64,
    max: u32,
    stride: u32,
) {
    if let Some(next) = count_draw(cb).draw_indirect_count {
        // SAFETY: `next` is the driver's draw_indirect_count entry saved at device creation; the arguments are forwarded unchanged from the caller.
        unsafe { next(cb, buffer, offset, count_buffer, count_offset, max, stride) };
    }
}

pub(crate) unsafe extern "system" fn cmd_draw_indexed_indirect_count(
    cb: Cb,
    buffer: vk::Buffer,
    offset: u64,
    count_buffer: vk::Buffer,
    count_offset: u64,
    max: u32,
    stride: u32,
) {
    if let Some(next) = count_draw(cb).draw_indexed_indirect_count {
        // SAFETY: `next` is the driver's draw_indexed_indirect_count entry saved at device creation; the arguments are forwarded unchanged from the caller.
        unsafe { next(cb, buffer, offset, count_buffer, count_offset, max, stride) };
    }
}

pub(crate) unsafe extern "system" fn cmd_dispatch(cb: Cb, x: u32, y: u32, z: u32) {
    if let Some(next) = count_dispatch(cb).dispatch {
        // SAFETY: `next` is the driver's dispatch entry saved at device creation; the arguments are forwarded unchanged from the caller.
        unsafe { next(cb, x, y, z) };
    }
}

pub(crate) unsafe extern "system" fn cmd_dispatch_indirect(cb: Cb, buffer: vk::Buffer, offset: u64) {
    if let Some(next) = count_dispatch(cb).dispatch_indirect {
        // SAFETY: `next` is the driver's dispatch_indirect entry saved at device creation; the arguments are forwarded unchanged from the caller.
        unsafe { next(cb, buffer, offset) };
    }
}

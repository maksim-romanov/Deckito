use ash::vk;
use ash::vk::Handle;
use std::collections::HashSet;
use std::ffi::c_void;

use crate::loader::Header;
use crate::registry::{device_fns, CAPTURING};
use crate::state::{lock, Attachment, ImageInfo, ImageShape, State, ViewInfo};
use fg_core::guard;

pub(crate) const RENDER_PASS_ATTACHMENT_BEGIN_INFO: i32 = 1_000_108_003;

pub(crate) const MIN_LOGGED_IMAGE_WIDTH: u32 = 256;

#[repr(C)]
pub(crate) struct AttachmentBeginInfo {
    pub(crate) s_type: i32,
    pub(crate) p_next: *const c_void,
    pub(crate) attachment_count: u32,
    pub(crate) p_attachments: *const vk::ImageView,
}

fn is_first_of_shape(logged: &mut HashSet<ImageShape>, image: &ImageInfo) -> bool {
    logged.insert(image.shape())
}

pub(crate) unsafe extern "system" fn create_image(
    device: vk::Device,
    info: *const vk::ImageCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    image: *mut vk::Image,
) -> vk::Result {
    let Some(next) = device_fns(device.as_raw()).create_image else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: `next` is the driver's vkCreateImage saved when this device was created; the caller passes pointers valid for the call.
    let result = unsafe { next(device, info, allocator, image) };
    if result == vk::Result::SUCCESS {
        guard::observe(|| {
            // SAFETY: `info` is the caller's VkImageCreateInfo, valid for the whole hook call.
            let info = unsafe { &*info };
            let mut state = lock();
            state.tracking.image_serial += 1;
            let record = ImageInfo {
                serial: state.tracking.image_serial,
                format: info.format,
                extent: info.extent,
                mip_levels: info.mip_levels,
                array_layers: info.array_layers,
                samples: info.samples,
                usage: info.usage,
            };
            if record.extent.width >= MIN_LOGGED_IMAGE_WIDTH
                && record.extent.height >= MIN_LOGGED_IMAGE_WIDTH / 2
                && is_first_of_shape(&mut state.tracking.logged_image_shapes, &record)
            {
                let line = format!(
                    "img#{} {:?} {}x{}x{} mips={} layers={} samples={:?} usage={:?}\n",
                    record.serial,
                    record.format,
                    record.extent.width,
                    record.extent.height,
                    record.extent.depth,
                    record.mip_levels,
                    record.array_layers,
                    record.samples,
                    record.usage,
                );
                state.append("images.log", &line);
            }
            // SAFETY: vkCreateImage returned SUCCESS, so the driver wrote a valid handle through `image`.
            let created = unsafe { *image };
            state.tracking.images.insert(created.as_raw(), record);
        });
    }
    result
}

pub(crate) unsafe extern "system" fn destroy_image(
    device: vk::Device,
    image: vk::Image,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    let Some(destroy) = device_fns(device.as_raw()).destroy_image else {
        return;
    };
    guard::observe(|| {
        let mut state = lock();
        state.tracking.images.remove(&image.as_raw());
        let raw = image.as_raw();
        if state
            .analysis
            .roles
            .is_some_and(|roles| roles.velocity == raw || roles.depth == raw || roles.hudless == raw)
        {
            state.analysis.roles = None;
        }
    });
    // SAFETY: `destroy` is the driver's vkDestroyImage saved at device creation; the caller owns `image` and passes `allocator` valid for the call.
    unsafe { destroy(device, image, allocator) };
}

pub(crate) unsafe extern "system" fn create_image_view(
    device: vk::Device,
    info: *const vk::ImageViewCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    view: *mut vk::ImageView,
) -> vk::Result {
    let Some(next) = device_fns(device.as_raw()).create_image_view else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: `next` is the driver's vkCreateImageView saved at device creation; the caller passes pointers valid for the call.
    let result = unsafe { next(device, info, allocator, view) };
    if result == vk::Result::SUCCESS {
        guard::observe(|| {
            // SAFETY: `info` is the caller's VkImageViewCreateInfo, valid for the whole hook call.
            let info = unsafe { &*info };
            // SAFETY: vkCreateImageView returned SUCCESS, so the driver wrote a valid handle through `view`.
            let created = unsafe { *view };
            lock().tracking.views.insert(
                created.as_raw(),
                ViewInfo {
                    image: info.image.as_raw(),
                    format: info.format,
                },
            );
        });
    }
    result
}

pub(crate) unsafe extern "system" fn create_framebuffer(
    device: vk::Device,
    info: *const vk::FramebufferCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    framebuffer: *mut vk::Framebuffer,
) -> vk::Result {
    let Some(next) = device_fns(device.as_raw()).create_framebuffer else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: `next` is the driver's vkCreateFramebuffer saved at device creation; the caller passes pointers valid for the call.
    let result = unsafe { next(device, info, allocator, framebuffer) };
    if result == vk::Result::SUCCESS {
        guard::observe(|| {
            // SAFETY: `info` is the caller's VkFramebufferCreateInfo, valid for the whole hook call.
            let info = unsafe { &*info };
            let views = if info.flags.contains(vk::FramebufferCreateFlags::IMAGELESS) || info.p_attachments.is_null() {
                Vec::new()
            } else {
                // SAFETY: `p_attachments` is non-null (checked above) and, for a non-imageless framebuffer, points to `attachment_count` views per Vulkan valid usage.
                let attachments =
                    unsafe { std::slice::from_raw_parts(info.p_attachments, info.attachment_count as usize) };
                attachments.iter().map(|view| view.as_raw()).collect()
            };
            // SAFETY: vkCreateFramebuffer returned SUCCESS, so the driver wrote a valid handle through `framebuffer`.
            let created = unsafe { *framebuffer };
            lock().tracking.framebuffers.insert(created.as_raw(), views);
        });
    }
    result
}

pub(crate) unsafe extern "system" fn create_render_pass(
    device: vk::Device,
    info: *const vk::RenderPassCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    render_pass: *mut vk::RenderPass,
) -> vk::Result {
    let Some(next) = device_fns(device.as_raw()).create_render_pass else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: `next` is the driver's vkCreateRenderPass saved at device creation; the caller passes pointers valid for the call.
    let result = unsafe { next(device, info, allocator, render_pass) };
    if result == vk::Result::SUCCESS {
        guard::observe(|| {
            // SAFETY: `info` is the caller's VkRenderPassCreateInfo, valid for the whole hook call.
            let info = unsafe { &*info };
            let finals = if info.p_attachments.is_null() {
                Vec::new()
            } else {
                // SAFETY: `p_attachments` is non-null (checked above) and points to `attachment_count` descriptions per Vulkan valid usage.
                let attachments =
                    unsafe { std::slice::from_raw_parts(info.p_attachments, info.attachment_count as usize) };
                attachments.iter().map(|attachment| attachment.final_layout).collect()
            };
            // SAFETY: vkCreateRenderPass returned SUCCESS, so the driver wrote a valid handle through `render_pass`.
            let created = unsafe { *render_pass };
            lock()
                .tracking
                .render_pass_final_layouts
                .insert(created.as_raw(), finals);
        });
    }
    result
}

pub(crate) unsafe extern "system" fn create_render_pass2(
    device: vk::Device,
    info: *const vk::RenderPassCreateInfo2<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    render_pass: *mut vk::RenderPass,
) -> vk::Result {
    let Some(next) = device_fns(device.as_raw()).create_render_pass2 else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: `next` is the driver's vkCreateRenderPass2 saved at device creation; the caller passes pointers valid for the call.
    let result = unsafe { next(device, info, allocator, render_pass) };
    if result == vk::Result::SUCCESS {
        guard::observe(|| {
            // SAFETY: `info` is the caller's VkRenderPassCreateInfo2, valid for the whole hook call.
            let info = unsafe { &*info };
            let finals = if info.p_attachments.is_null() {
                Vec::new()
            } else {
                // SAFETY: `p_attachments` is non-null (checked above) and points to `attachment_count` descriptions per Vulkan valid usage.
                let attachments =
                    unsafe { std::slice::from_raw_parts(info.p_attachments, info.attachment_count as usize) };
                attachments.iter().map(|attachment| attachment.final_layout).collect()
            };
            // SAFETY: vkCreateRenderPass2 returned SUCCESS, so the driver wrote a valid handle through `render_pass`.
            let created = unsafe { *render_pass };
            lock()
                .tracking
                .render_pass_final_layouts
                .insert(created.as_raw(), finals);
        });
    }
    result
}

pub(crate) fn note_layout(state: &mut State, image: u64, layout: vk::ImageLayout) {
    if layout == vk::ImageLayout::UNDEFINED || layout == vk::ImageLayout::PREINITIALIZED {
        return;
    }
    if state
        .tracking
        .images
        .get(&image)
        .is_some_and(|info| info.extent.width >= 640 && info.extent.height >= 400)
    {
        state.tracking.layouts.insert(image, layout);
    }
}

pub(crate) unsafe extern "system" fn cmd_pipeline_barrier(
    command_buffer: vk::CommandBuffer,
    source_stage: vk::PipelineStageFlags,
    destination_stage: vk::PipelineStageFlags,
    dependency: vk::DependencyFlags,
    memory_count: u32,
    memory_barriers: *const vk::MemoryBarrier<'_>,
    buffer_count: u32,
    buffer_barriers: *const vk::BufferMemoryBarrier<'_>,
    image_count: u32,
    image_barriers: *const vk::ImageMemoryBarrier<'_>,
) {
    let Some(next) = device_fns(command_buffer.as_raw()).pipeline_barrier else {
        return;
    };
    if image_count > 0 {
        guard::observe(|| {
            let mut state = fg_core::timing::sampled(&fg_core::timing::STATE_LOCK_WAIT, lock);
            // SAFETY: `image_count > 0` (checked above), so Vulkan valid usage makes `image_barriers` point to `image_count` barriers.
            let barriers = unsafe { std::slice::from_raw_parts(image_barriers, image_count as usize) };
            for barrier in barriers {
                note_layout(&mut state, barrier.image.as_raw(), barrier.new_layout);
            }
        });
    }
    // SAFETY: `next` is the driver's vkCmdPipelineBarrier saved at device creation; the arguments are forwarded unchanged from the caller.
    unsafe {
        next(
            command_buffer,
            source_stage,
            destination_stage,
            dependency,
            memory_count,
            memory_barriers,
            buffer_count,
            buffer_barriers,
            image_count,
            image_barriers,
        );
    }
}

pub(crate) unsafe extern "system" fn cmd_pipeline_barrier2(
    command_buffer: vk::CommandBuffer,
    info: *const vk::DependencyInfo<'_>,
) {
    let Some(next) = device_fns(command_buffer.as_raw()).pipeline_barrier2 else {
        return;
    };
    // SAFETY: `info` is the caller's VkDependencyInfo, valid for the whole hook call.
    let dependency = unsafe { &*info };
    if dependency.image_memory_barrier_count > 0 {
        guard::observe(|| {
            let mut state = fg_core::timing::sampled(&fg_core::timing::STATE_LOCK_WAIT, lock);
            // SAFETY: the count is non-zero (checked above), so Vulkan valid usage makes `p_image_memory_barriers` point to that many barriers.
            let barriers = unsafe {
                std::slice::from_raw_parts(
                    dependency.p_image_memory_barriers,
                    dependency.image_memory_barrier_count as usize,
                )
            };
            for barrier in barriers {
                note_layout(&mut state, barrier.image.as_raw(), barrier.new_layout);
            }
        });
    }
    // SAFETY: `next` is the driver's vkCmdPipelineBarrier2 saved at device creation; the arguments are forwarded unchanged from the caller.
    unsafe { next(command_buffer, info) };
}

pub(crate) unsafe extern "system" fn get_device_queue(
    device: vk::Device,
    family: u32,
    index: u32,
    queue: *mut vk::Queue,
) {
    let Some(next) = device_fns(device.as_raw()).get_device_queue else {
        return;
    };
    // SAFETY: `next` is the driver's vkGetDeviceQueue saved at device creation; the arguments are forwarded unchanged from the caller.
    unsafe { next(device, family, index, queue) };
    guard::observe(|| {
        // SAFETY: vkGetDeviceQueue just wrote a valid queue handle through `queue`.
        let fetched = unsafe { *queue };
        lock().tracking.queue_families.insert(fetched.as_raw(), family);
    });
}

pub(crate) unsafe extern "system" fn get_device_queue2(
    device: vk::Device,
    info: *const vk::DeviceQueueInfo2<'_>,
    queue: *mut vk::Queue,
) {
    let Some(next) = device_fns(device.as_raw()).get_device_queue2 else {
        return;
    };
    // SAFETY: `next` is the driver's vkGetDeviceQueue2 saved at device creation; the arguments are forwarded unchanged from the caller.
    unsafe { next(device, info, queue) };
    // SAFETY: vkGetDeviceQueue2 just wrote the queue handle (or null) through `queue`.
    let fetched = unsafe { *queue };
    if !fetched.is_null() {
        guard::observe(|| {
            // SAFETY: `info` is the caller's VkDeviceQueueInfo2, valid for the whole hook call.
            let family = unsafe { (*info).queue_family_index };
            lock().tracking.queue_families.insert(fetched.as_raw(), family);
        });
    }
}

pub(crate) unsafe fn begin_pass(
    command_buffer: vk::CommandBuffer,
    info: *const vk::RenderPassBeginInfo<'_>,
    kind: &'static str,
) {
    let mut state = lock();
    // SAFETY: the caller passes the VkRenderPassBeginInfo from the hooked command, valid for this call.
    let info = unsafe { &*info };
    let mut views: Vec<u64> = Vec::new();
    let mut node = info.p_next.cast::<Header>();
    while !node.is_null() {
        // SAFETY: `node` is non-null (loop condition) and every pNext node starts with sType and pNext, which `Header` mirrors.
        let node_type = unsafe { (*node).s_type };
        if node_type == RENDER_PASS_ATTACHMENT_BEGIN_INFO {
            // SAFETY: sType identifies this node as a VkRenderPassAttachmentBeginInfo, which `AttachmentBeginInfo` mirrors.
            let extra = unsafe { &*node.cast::<AttachmentBeginInfo>() };
            // SAFETY: `p_attachments` points to `attachment_count` views per the structure's valid usage.
            let attachments =
                unsafe { std::slice::from_raw_parts(extra.p_attachments, extra.attachment_count as usize) };
            views = attachments.iter().map(|view| view.as_raw()).collect();
        }
        // SAFETY: `node` is non-null and a valid pNext node (see above).
        node = unsafe { (*node).p_next };
    }
    if views.is_empty() {
        views = state
            .tracking
            .framebuffers
            .get(&info.framebuffer.as_raw())
            .cloned()
            .unwrap_or_default();
    }
    if let Some(finals) = state
        .tracking
        .render_pass_final_layouts
        .get(&info.render_pass.as_raw())
        .cloned()
    {
        for (view, layout) in views.iter().zip(finals) {
            if let Some(image) = state.tracking.views.get(view).map(|view_info| view_info.image) {
                note_layout(&mut state, image, layout);
            }
        }
    }
    if !state.analysis.capture {
        return;
    }
    let attachments = views
        .iter()
        .enumerate()
        .map(|(index, view)| Attachment {
            role: state.tracking.role_for(index, *view),
            view: *view,
        })
        .collect();
    state
        .analysis
        .open_pass(command_buffer.as_raw(), kind, info.render_area.extent, attachments);
}

pub(crate) unsafe extern "system" fn cmd_begin_render_pass(
    command_buffer: vk::CommandBuffer,
    info: *const vk::RenderPassBeginInfo<'_>,
    contents: vk::SubpassContents,
) {
    let Some(next) = device_fns(command_buffer.as_raw()).begin_render_pass else {
        return;
    };
    // SAFETY: `info` is the caller's VkRenderPassBeginInfo, valid for the whole hook call.
    guard::observe(|| unsafe { begin_pass(command_buffer, info, "renderpass") });
    // SAFETY: `next` is the driver's vkCmdBeginRenderPass saved at device creation; the arguments are forwarded unchanged from the caller.
    unsafe { next(command_buffer, info, contents) };
}

pub(crate) unsafe extern "system" fn cmd_begin_render_pass2(
    command_buffer: vk::CommandBuffer,
    info: *const vk::RenderPassBeginInfo<'_>,
    subpass: *const vk::SubpassBeginInfo<'_>,
) {
    let Some(next) = device_fns(command_buffer.as_raw()).begin_render_pass2 else {
        return;
    };
    // SAFETY: `info` is the caller's VkRenderPassBeginInfo, valid for the whole hook call.
    guard::observe(|| unsafe { begin_pass(command_buffer, info, "renderpass2") });
    // SAFETY: `next` is the driver's vkCmdBeginRenderPass2 saved at device creation; the arguments are forwarded unchanged from the caller.
    unsafe { next(command_buffer, info, subpass) };
}

pub(crate) unsafe extern "system" fn cmd_begin_rendering(
    command_buffer: vk::CommandBuffer,
    info: *const vk::RenderingInfo<'_>,
) {
    let Some(next) = device_fns(command_buffer.as_raw()).begin_rendering else {
        return;
    };
    if CAPTURING.load(std::sync::atomic::Ordering::Relaxed) {
        guard::observe(|| {
            let mut state = lock();
            if state.analysis.capture {
                // SAFETY: `info` is the caller's VkRenderingInfo, valid for the whole hook call.
                let info = unsafe { &*info };
                let mut attachments = Vec::new();
                if !info.p_color_attachments.is_null() {
                    // SAFETY: `p_color_attachments` is non-null (checked) and points to `color_attachment_count` entries per Vulkan valid usage.
                    let colors = unsafe {
                        std::slice::from_raw_parts(info.p_color_attachments, info.color_attachment_count as usize)
                    };
                    for (index, color) in colors.iter().enumerate() {
                        attachments.push(Attachment {
                            role: format!("C{index}"),
                            view: color.image_view.as_raw(),
                        });
                    }
                }
                if !info.p_depth_attachment.is_null() {
                    // SAFETY: `p_depth_attachment` is non-null (checked) and points to one valid attachment info.
                    let depth = unsafe { &*info.p_depth_attachment };
                    attachments.push(Attachment {
                        role: "D".into(),
                        view: depth.image_view.as_raw(),
                    });
                }
                if !info.p_stencil_attachment.is_null() {
                    // SAFETY: `p_stencil_attachment` is non-null (checked) and points to one valid attachment info.
                    let stencil = unsafe { &*info.p_stencil_attachment };
                    attachments.push(Attachment {
                        role: "S".into(),
                        view: stencil.image_view.as_raw(),
                    });
                }
                state.analysis.open_pass(
                    command_buffer.as_raw(),
                    "rendering",
                    info.render_area.extent,
                    attachments,
                );
            }
        });
    }
    // SAFETY: `next` is the driver's vkCmdBeginRendering saved at device creation; the arguments are forwarded unchanged from the caller.
    unsafe { next(command_buffer, info) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(serial: u64, width: u32) -> ImageInfo {
        ImageInfo {
            serial,
            format: vk::Format::B8G8R8A8_UNORM,
            extent: vk::Extent3D {
                width,
                height: 800,
                depth: 1,
            },
            mip_levels: 1,
            array_layers: 1,
            samples: vk::SampleCountFlags::TYPE_1,
            usage: vk::ImageUsageFlags::SAMPLED,
        }
    }

    #[test]
    fn only_the_first_image_of_a_shape_is_logged() {
        let mut logged = HashSet::new();
        assert!(is_first_of_shape(&mut logged, &image(1, 1280)));
        assert!(!is_first_of_shape(&mut logged, &image(2, 1280)));
        assert!(is_first_of_shape(&mut logged, &image(3, 1920)));
        assert!(!is_first_of_shape(&mut logged, &image(4, 1920)));
    }
}

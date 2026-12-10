use ash::vk;
use ash::vk::Handle;
use std::ffi::c_void;

use crate::guard;
use crate::loader::*;
use crate::registry::*;
use crate::state::*;

pub(crate) const RENDER_PASS_ATTACHMENT_BEGIN_INFO: i32 = 1_000_108_003;

pub(crate) const MIN_LOGGED_IMAGE_WIDTH: u32 = 256;

#[repr(C)]
pub(crate) struct AttachmentBeginInfo {
    pub(crate) s_type: i32,
    pub(crate) p_next: *const c_void,
    pub(crate) attachment_count: u32,
    pub(crate) p_attachments: *const vk::ImageView,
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
    let result = next(device, info, allocator, image);
    if result == vk::Result::SUCCESS {
        guard::observe(|| {
            let info = &*info;
            let mut state = lock();
            state.image_serial += 1;
            let record = ImageInfo {
                serial: state.image_serial,
                format: info.format,
                extent: info.extent,
                mip_levels: info.mip_levels,
                array_layers: info.array_layers,
                samples: info.samples,
                usage: info.usage,
            };
            if record.extent.width >= MIN_LOGGED_IMAGE_WIDTH && record.extent.height >= MIN_LOGGED_IMAGE_WIDTH / 2 {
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
            state.images.insert((*image).as_raw(), record);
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
        state.images.remove(&image.as_raw());
        let raw = image.as_raw();
        if state
            .roles
            .is_some_and(|roles| roles.velocity == raw || roles.depth == raw || roles.hudless == raw)
        {
            state.roles = None;
        }
    });
    destroy(device, image, allocator);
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
    let result = next(device, info, allocator, view);
    if result == vk::Result::SUCCESS {
        guard::observe(|| {
            let info = &*info;
            lock().views.insert(
                (*view).as_raw(),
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
    let result = next(device, info, allocator, framebuffer);
    if result == vk::Result::SUCCESS {
        guard::observe(|| {
            let info = &*info;
            let views = if info.flags.contains(vk::FramebufferCreateFlags::IMAGELESS) || info.p_attachments.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(info.p_attachments, info.attachment_count as usize)
                    .iter()
                    .map(|view| view.as_raw())
                    .collect()
            };
            lock().framebuffers.insert((*framebuffer).as_raw(), views);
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
    let result = next(device, info, allocator, render_pass);
    if result == vk::Result::SUCCESS {
        guard::observe(|| {
            let info = &*info;
            let finals = if info.p_attachments.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(info.p_attachments, info.attachment_count as usize)
                    .iter()
                    .map(|attachment| attachment.final_layout)
                    .collect()
            };
            lock().render_pass_final_layouts.insert((*render_pass).as_raw(), finals);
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
    let result = next(device, info, allocator, render_pass);
    if result == vk::Result::SUCCESS {
        guard::observe(|| {
            let info = &*info;
            let finals = if info.p_attachments.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(info.p_attachments, info.attachment_count as usize)
                    .iter()
                    .map(|attachment| attachment.final_layout)
                    .collect()
            };
            lock().render_pass_final_layouts.insert((*render_pass).as_raw(), finals);
        });
    }
    result
}

pub(crate) fn note_layout(state: &mut State, image: u64, layout: vk::ImageLayout) {
    if layout == vk::ImageLayout::UNDEFINED || layout == vk::ImageLayout::PREINITIALIZED {
        return;
    }
    if state
        .images
        .get(&image)
        .is_some_and(|info| info.extent.width >= 640 && info.extent.height >= 400)
    {
        state.layouts.insert(image, layout);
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
            let mut state = lock();
            for barrier in std::slice::from_raw_parts(image_barriers, image_count as usize) {
                note_layout(&mut state, barrier.image.as_raw(), barrier.new_layout);
            }
        });
    }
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
    )
}

pub(crate) unsafe extern "system" fn cmd_pipeline_barrier2(
    command_buffer: vk::CommandBuffer,
    info: *const vk::DependencyInfo<'_>,
) {
    let Some(next) = device_fns(command_buffer.as_raw()).pipeline_barrier2 else {
        return;
    };
    let dependency = &*info;
    if dependency.image_memory_barrier_count > 0 {
        guard::observe(|| {
            let mut state = lock();
            for barrier in std::slice::from_raw_parts(
                dependency.p_image_memory_barriers,
                dependency.image_memory_barrier_count as usize,
            ) {
                note_layout(&mut state, barrier.image.as_raw(), barrier.new_layout);
            }
        });
    }
    next(command_buffer, info)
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
    next(device, family, index, queue);
    guard::observe(|| {
        lock().queue_families.insert((*queue).as_raw(), family);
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
    next(device, info, queue);
    if !(*queue).is_null() {
        guard::observe(|| {
            lock()
                .queue_families
                .insert((*queue).as_raw(), (*info).queue_family_index);
        });
    }
}

pub(crate) unsafe fn begin_pass(
    command_buffer: vk::CommandBuffer,
    info: *const vk::RenderPassBeginInfo<'_>,
    kind: &'static str,
) {
    let mut state = lock();
    let info = &*info;
    let mut views: Vec<u64> = Vec::new();
    let mut node = info.p_next as *const Header;
    while !node.is_null() {
        if (*node).s_type == RENDER_PASS_ATTACHMENT_BEGIN_INFO {
            let extra = &*(node as *const AttachmentBeginInfo);
            views = std::slice::from_raw_parts(extra.p_attachments, extra.attachment_count as usize)
                .iter()
                .map(|view| view.as_raw())
                .collect();
        }
        node = (*node).p_next;
    }
    if views.is_empty() {
        views = state
            .framebuffers
            .get(&info.framebuffer.as_raw())
            .cloned()
            .unwrap_or_default();
    }
    if let Some(finals) = state.render_pass_final_layouts.get(&info.render_pass.as_raw()).cloned() {
        for (view, layout) in views.iter().zip(finals) {
            if let Some(image) = state.views.get(view).map(|view_info| view_info.image) {
                note_layout(&mut state, image, layout);
            }
        }
    }
    if !state.capture {
        return;
    }
    let attachments = views
        .iter()
        .enumerate()
        .map(|(index, view)| Attachment {
            role: state.role_for(index, *view),
            view: *view,
        })
        .collect();
    state.open_pass(command_buffer.as_raw(), kind, info.render_area.extent, attachments);
}

pub(crate) unsafe extern "system" fn cmd_begin_render_pass(
    command_buffer: vk::CommandBuffer,
    info: *const vk::RenderPassBeginInfo<'_>,
    contents: vk::SubpassContents,
) {
    let Some(next) = device_fns(command_buffer.as_raw()).begin_render_pass else {
        return;
    };
    guard::observe(|| begin_pass(command_buffer, info, "renderpass"));
    next(command_buffer, info, contents)
}

pub(crate) unsafe extern "system" fn cmd_begin_render_pass2(
    command_buffer: vk::CommandBuffer,
    info: *const vk::RenderPassBeginInfo<'_>,
    subpass: *const vk::SubpassBeginInfo<'_>,
) {
    let Some(next) = device_fns(command_buffer.as_raw()).begin_render_pass2 else {
        return;
    };
    guard::observe(|| begin_pass(command_buffer, info, "renderpass2"));
    next(command_buffer, info, subpass)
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
            if state.capture {
                let info = &*info;
                let mut attachments = Vec::new();
                if !info.p_color_attachments.is_null() {
                    let colors =
                        std::slice::from_raw_parts(info.p_color_attachments, info.color_attachment_count as usize);
                    for (index, color) in colors.iter().enumerate() {
                        attachments.push(Attachment {
                            role: format!("C{index}"),
                            view: color.image_view.as_raw(),
                        });
                    }
                }
                if !info.p_depth_attachment.is_null() {
                    attachments.push(Attachment {
                        role: "D".into(),
                        view: (*info.p_depth_attachment).image_view.as_raw(),
                    });
                }
                if !info.p_stencil_attachment.is_null() {
                    attachments.push(Attachment {
                        role: "S".into(),
                        view: (*info.p_stencil_attachment).image_view.as_raw(),
                    });
                }
                state.open_pass(
                    command_buffer.as_raw(),
                    "rendering",
                    info.render_area.extent,
                    attachments,
                );
            }
        });
    }
    next(command_buffer, info)
}

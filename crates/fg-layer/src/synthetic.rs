//! Test bed for the display path: with `synthetic = true` every present is preceded by a solid
//! red extra frame, so any Vulkan program can show whether extra presents reach the screen,
//! without needing the depth and velocity buffers of a real game.

use crate::present::{execute_present_job, mark_submitted, PresentJob};
use crate::state::*;
use crate::swapchain::swapchain_images;
use ash::vk;
use ash::vk::Handle;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

const FENCE_TIMEOUT_NS: u64 = 200_000_000;
const ACQUIRE_TIMEOUT_NS: u64 = 50_000_000;
const RING: usize = 3;

struct Resources {
    pool: vk::CommandPool,
    command_buffer: vk::CommandBuffer,
    fence: vk::Fence,
    submitted: bool,
    pairs: [[vk::Semaphore; 2]; RING],
    acquires: [vk::Semaphore; RING],
    next: usize,
}

// Only touched while the queue lock is held.
unsafe impl Send for Resources {}

static RESOURCES: Mutex<Option<Resources>> = Mutex::new(None);

impl Resources {
    unsafe fn new(device: &ash::Device, family: u32) -> Result<Resources, vk::Result> {
        let pool = device.create_command_pool(
            &vk::CommandPoolCreateInfo::default()
                .queue_family_index(family)
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
            None,
        )?;
        let command_buffer = device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(1),
        )?[0];
        let fence = device.create_fence(&vk::FenceCreateInfo::default(), None)?;
        let mut pairs = [[vk::Semaphore::null(); 2]; RING];
        let mut acquires = [vk::Semaphore::null(); RING];
        for ring in 0..RING {
            for slot in 0..2 {
                pairs[ring][slot] = device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?;
            }
            acquires[ring] = device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?;
        }
        Ok(Resources { pool, command_buffer, fence, submitted: false, pairs, acquires, next: 0 })
    }
}

/// Presents a red frame and then the real one. Returns `None` when the swapchain is not extended
/// or anything needed is missing, so the normal path runs instead.
pub(crate) unsafe fn present(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
    present_function: vk::PFN_vkQueuePresentKHR,
    profile: &crate::config::Profile,
) -> Option<vk::Result> {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    static FALLBACKS: AtomicU64 = AtomicU64::new(0);
    let calls = CALLS.fetch_add(1, Ordering::Relaxed) + 1;
    let outcome = present_inner(queue, info, present_function, profile);
    if let Err(reason) = outcome {
        let fallbacks = FALLBACKS.fetch_add(1, Ordering::Relaxed) + 1;
        if fallbacks <= 5 {
            lock().append("layer.log", &format!("synthetic fallback #{fallbacks} at call {calls}: {reason}\n"));
        }
    } else if calls % 300 == 0 {
        lock().append("layer.log", &format!("synthetic presents {calls}, fallbacks {}\n", FALLBACKS.load(Ordering::Relaxed)));
    }
    outcome.ok()
}

unsafe fn present_inner(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
    present_function: vk::PFN_vkQueuePresentKHR,
    profile: &crate::config::Profile,
) -> Result<vk::Result, &'static str> {
    if (*info).swapchain_count != 1 {
        return Err("swapchain count");
    }
    let swapchain = *(*info).p_swapchains;
    let image_index = *(*info).p_image_indices;
    let key = dispatch_key(queue.as_raw());
    let found = (|| {
        let state = lock();
        if !state.extended_swapchains.contains(&swapchain.as_raw()) {
            return Err("swapchain not extended");
        }
        Ok((
            state.tools.get(&key).cloned().ok_or("no tools")?,
            crate::registry::device_fns_by_key(key).ok_or("no device fns")?,
            state.queue_families.get(&queue.as_raw()).copied().ok_or("no queue family")?,
        ))
    })();
    let (tools, fns, family) = found?;
    let acquire = fns.acquire_next_image.ok_or("no acquire fn")?;
    let images = swapchain_images(&tools, swapchain).map_err(|_| "swapchain images")?;
    images.get(image_index as usize).ok_or("image index")?;

    let mut slot = RESOURCES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.is_none() {
        *slot = Some(Resources::new(&tools.device, family).map_err(|_| "resources")?);
    }
    let resources = slot.as_mut().ok_or("resources")?;
    let device = &tools.device;
    if resources.submitted {
        device.wait_for_fences(&[resources.fence], true, FENCE_TIMEOUT_NS).map_err(|_| "fence wait")?;
        device.reset_fences(&[resources.fence]).map_err(|_| "fence reset")?;
        resources.submitted = false;
    }

    let acquire_semaphore = resources.acquires[resources.next];
    let mut extra_index = image_index;
    if !profile.synthetic_paint_real {
        let acquired = acquire(device.handle(), swapchain, ACQUIRE_TIMEOUT_NS, acquire_semaphore, vk::Fence::null(), &mut extra_index);
        if !matches!(acquired, vk::Result::SUCCESS | vk::Result::SUBOPTIMAL_KHR) {
            return Err("acquire failed");
        }
    }
    let target = *images.get(extra_index as usize).ok_or("extra image")?;

    let color = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
    let barrier = |old: vk::ImageLayout, new: vk::ImageLayout, from: vk::AccessFlags, to: vk::AccessFlags| {
        vk::ImageMemoryBarrier::default()
            .src_access_mask(from)
            .dst_access_mask(to)
            .old_layout(old)
            .new_layout(new)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(target)
            .subresource_range(color)
    };
    let command_buffer = resources.command_buffer;
    device.begin_command_buffer(
        command_buffer,
        &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
    ).map_err(|_| "begin")?;
    device.cmd_pipeline_barrier(
        command_buffer, vk::PipelineStageFlags::ALL_COMMANDS, vk::PipelineStageFlags::TRANSFER,
        vk::DependencyFlags::empty(), &[], &[],
        &[barrier(vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::TRANSFER_WRITE)],
    );
    device.cmd_clear_color_image(
        command_buffer, target, vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        &vk::ClearColorValue { float32: [1.0, 0.0, 0.0, 1.0] }, &[color],
    );
    device.cmd_pipeline_barrier(
        command_buffer, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::BOTTOM_OF_PIPE,
        vk::DependencyFlags::empty(), &[], &[],
        &[barrier(vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::PRESENT_SRC_KHR, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::empty())],
    );
    device.end_command_buffer(command_buffer).map_err(|_| "end")?;

    let game_waits: &[vk::Semaphore] = if (*info).wait_semaphore_count == 0 || (*info).p_wait_semaphores.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts((*info).p_wait_semaphores, (*info).wait_semaphore_count as usize)
    };
    let mut waits: Vec<vk::Semaphore> = game_waits.to_vec();
    let mut stages: Vec<vk::PipelineStageFlags> = vec![vk::PipelineStageFlags::ALL_COMMANDS; waits.len()];
    if !profile.synthetic_paint_real {
        waits.push(acquire_semaphore);
        stages.push(vk::PipelineStageFlags::TRANSFER);
    }
    let pair = resources.pairs[resources.next];
    let buffers = [command_buffer];
    let submit = vk::SubmitInfo::default()
        .wait_semaphores(&waits)
        .wait_dst_stage_mask(&stages)
        .command_buffers(&buffers)
        .signal_semaphores(&pair);
    mark_submitted();
    device.queue_submit(queue, &[submit], resources.fence).map_err(|_| "submit")?;
    resources.submitted = true;
    resources.next = (resources.next + 1) % RING;

    let red = PresentJob {
        present: present_function,
        queue: queue.as_raw(),
        swapchain: swapchain.as_raw(),
        image_index: extra_index,
        wait: pair[0].as_raw(),
        present_mode: None,
    };
    let real = PresentJob { image_index, wait: pair[1].as_raw(), ..red };
    if profile.synthetic_paint_real {
        execute_present_job(real);
        return Ok(vk::Result::SUCCESS);
    }
    if profile.synthetic_red_only {
        execute_present_job(red);
        return Ok(vk::Result::SUCCESS);
    }
    let (first, second) = if profile.synthetic_red_last { (real, red) } else { (red, real) };
    if profile.synthetic_threaded {
        let now = std::time::Instant::now();
        let presenter = crate::present::presenter();
        presenter.schedule(now, first);
        presenter.schedule(now + std::time::Duration::from_micros(profile.synthetic_gap_micros as u64), second);
        return Ok(vk::Result::SUCCESS);
    }
    execute_present_job(first);
    if profile.synthetic_gap_micros > 0 {
        std::thread::sleep(std::time::Duration::from_micros(profile.synthetic_gap_micros as u64));
    }
    execute_present_job(second);
    Ok(vk::Result::SUCCESS)
}

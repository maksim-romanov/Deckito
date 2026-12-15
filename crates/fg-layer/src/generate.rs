//! Runs the fg-gpu passes on the layer's queue for the frame that was just copied.

use crate::store::{HostBuffer, Store, INPUTS};
use ash::vk;
use fg_core::config::Profile;
use std::time::{Duration, Instant};

const FENCE_TIMEOUT_NS: u64 = 200_000_000;
const MARKER_RADIUS: i32 = 24;
const MARKER_MARGIN: i32 = 16;

/// Semaphores signalled by one blit: one per generated frame plus one for the real frame.
pub const MAX_SEMAPHORES: usize = fg_gpu::MAX_SLOTS + 1;

struct Output {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

struct Lane {
    slots: usize,
    frame_gen: fg_gpu::FrameGen,
    pool: vk::CommandPool,
    command_buffer: vk::CommandBuffer,
    fence: vk::Fence,
    semaphores: [vk::Semaphore; 3],
    next_semaphore: usize,
    queries: vk::QueryPool,
    submitted: bool,
    outputs: Vec<Output>,
    slot_views: Vec<[vk::ImageView; INPUTS]>,
    swapchain_view: Option<vk::ImageView>,
    extent: vk::Extent2D,
    blit_buffer: vk::CommandBuffer,
    blit_fence: vk::Fence,
    blit_submitted: bool,
    pairs: [[vk::Semaphore; MAX_SEMAPHORES]; 3],
    next_pair: usize,
    marker: Option<HostBuffer>,
    gpu_nanos: f64,
    gpu_count: u64,
    gpu_frames: u64,
    submitted_frames: u64,
}

/// Average GPU cost of generation, per submitted job and per generated frame.
pub struct GpuAverage {
    pub per_job: Duration,
    pub per_frame: Duration,
}

/// Two independent sets of generation resources, used in turn: a lane is only reused once its GPU
/// work is done, so the game thread never waits for it; with both busy the frame goes out without
/// generated frames.
const LANES: usize = 2;

pub struct Generator {
    pub slots: usize,
    pub store_id: u64,
    lanes: Vec<Lane>,
    active: usize,
    next: usize,
}

/// The lane to use: the first idle one counting from `next`, `None` when all are busy.
fn pick_lane(next: usize, idle: &[bool]) -> Option<usize> {
    (0..idle.len())
        .map(|step| (next + step) % idle.len())
        .find(|&lane| idle[lane])
}

impl Generator {
    pub unsafe fn new(
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        family: u32,
        store: &Store,
        slots: usize,
        blend: Option<&fg_gpu::BlendWeights>,
    ) -> Result<Generator, String> {
        let mut generator = Generator {
            slots,
            store_id: store.id,
            lanes: Vec::with_capacity(LANES),
            active: 0,
            next: 0,
        };
        for _ in 0..LANES {
            // SAFETY: `device` is the live device the caller created the store on; `memory` and `family` describe it.
            let lane = unsafe { Lane::new(device, memory, family, store, slots, blend) };
            match lane {
                Ok(lane) => generator.lanes.push(lane),
                Err(error) => {
                    // SAFETY: only lanes that were fully created are in `generator.lanes`, all on `device`.
                    unsafe { generator.destroy(device) };
                    return Err(error);
                }
            }
        }
        Ok(generator)
    }

    /// Generates on an idle lane, or returns `None` when every lane is still busy (`wait` is then
    /// untouched).
    #[expect(
        clippy::too_many_arguments,
        reason = "Vulkan call context: device, queue, slots and timing travel together"
    )]
    pub unsafe fn generate(
        &mut self,
        device: &ash::Device,
        timestamp_period: f32,
        queue: vk::Queue,
        store: &Store,
        swapchain_image: vk::Image,
        swapchain_format: vk::Format,
        wait: vk::Semaphore,
        ts: &[f32],
        profile: &Profile,
    ) -> Result<Option<vk::Semaphore>, String> {
        let idle: Vec<bool> = self
            .lanes
            .iter()
            // SAFETY: every lane's fences were created on `device`, which the caller keeps alive.
            .map(|lane| unsafe { lane.idle(device) })
            .collect();
        let Some(lane) = pick_lane(self.next, &idle) else {
            return Ok(None);
        };
        self.active = lane;
        self.next = (lane + 1) % self.lanes.len();
        // SAFETY: the picked lane is idle (no GPU work in flight on its resources), and the caller holds the queue's external synchronisation.
        let generated = unsafe {
            self.lanes[lane].generate(
                device,
                timestamp_period,
                queue,
                store,
                swapchain_image,
                swapchain_format,
                wait,
                ts,
                profile,
            )
        };
        generated.map(Some)
    }

    pub fn output_image(&self) -> vk::Image {
        self.lanes[self.active].output_image()
    }

    /// Copies from the lane that generated the frame, see `Lane::blit_many`.
    pub unsafe fn blit_many(
        &mut self,
        device: &ash::Device,
        queue: vk::Queue,
        targets: &[(vk::Image, vk::Semaphore)],
        real: Option<(vk::Image, usize)>,
        wait: vk::Semaphore,
        marker: bool,
    ) -> Result<[vk::Semaphore; MAX_SEMAPHORES], String> {
        // SAFETY: `active` is the lane that just generated; the caller holds the queue's external synchronisation and passes images and semaphores from the current present.
        unsafe { self.lanes[self.active].blit_many(device, queue, targets, real, wait, marker) }
    }

    /// Mean GPU time of one generation job and of one generated frame in it.
    pub fn average_gpu(&self) -> Option<GpuAverage> {
        let (nanos, jobs, frames) = self.lanes.iter().fold((0.0, 0, 0), |(nanos, jobs, frames), lane| {
            (nanos + lane.gpu_nanos, jobs + lane.gpu_count, frames + lane.gpu_frames)
        });
        (jobs > 0 && frames > 0).then(|| GpuAverage {
            per_job: Duration::from_nanos((nanos / jobs as f64) as u64),
            per_frame: Duration::from_nanos((nanos / frames as f64) as u64),
        })
    }

    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        for mut lane in self.lanes.drain(..) {
            // SAFETY: each lane was created on `device` and is drained out of `self`, so it is destroyed once.
            unsafe { lane.destroy(device) };
        }
    }
}

fn describe(error: vk::Result) -> String {
    format!("{error:?}")
}

pub fn gpu_config(profile: &Profile) -> fg_gpu::Config {
    fg_gpu::Config {
        consistency_low: profile.consistency_low,
        consistency_high: profile.consistency_high,
        hud_tolerance: profile.hud_tolerance,
        occlusion_low: profile.occlusion_low,
        occlusion_high: profile.occlusion_high,
        vignette: profile.vignette,
        ..fg_gpu::Config::default()
    }
}

unsafe fn create_view(
    device: &ash::Device,
    image: vk::Image,
    format: vk::Format,
    aspect: vk::ImageAspectFlags,
) -> Result<vk::ImageView, String> {
    let info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(format)
        .subresource_range(
            vk::ImageSubresourceRange::default()
                .aspect_mask(aspect)
                .level_count(1)
                .layer_count(1),
        );
    // SAFETY: `device` is live and `image` was created on it; `info` is a local valid for the call.
    unsafe { device.create_image_view(&info, None) }.map_err(describe)
}

unsafe fn create_output(
    device: &ash::Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    extent: vk::Extent2D,
) -> Result<Output, String> {
    let image_info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(vk::Format::R8G8B8A8_UNORM)
        .extent(vk::Extent3D {
            width: extent.width,
            height: extent.height,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_SRC)
        .initial_layout(vk::ImageLayout::UNDEFINED);
    // SAFETY: `device` is live; `image_info` is a local valid for the call.
    let image = unsafe { device.create_image(&image_info, None) }.map_err(describe)?;
    // SAFETY: `image` was just created on `device`.
    let requirements = unsafe { device.get_image_memory_requirements(image) };
    let memory_type = (0..memory.memory_type_count)
        .find(|&index| {
            requirements.memory_type_bits & (1 << index) != 0
                && memory.memory_types[index as usize]
                    .property_flags
                    .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
        })
        .ok_or("no device local memory")?;
    let allocate_info = vk::MemoryAllocateInfo::default()
        .allocation_size(requirements.size)
        .memory_type_index(memory_type);
    // SAFETY: `device` is live; the size and memory type come from `image`'s requirements.
    let image_memory = unsafe { device.allocate_memory(&allocate_info, None) }.map_err(describe)?;
    // SAFETY: `image` is unbound and `image_memory` was allocated from its requirements, offset 0.
    unsafe { device.bind_image_memory(image, image_memory, 0) }.map_err(describe)?;
    // SAFETY: `image` is a live 2D colour image on `device` with the format requested here.
    let view = unsafe { create_view(device, image, vk::Format::R8G8B8A8_UNORM, vk::ImageAspectFlags::COLOR) }?;
    Ok(Output {
        image,
        memory: image_memory,
        view,
    })
}

impl Lane {
    unsafe fn new(
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        family: u32,
        store: &Store,
        slots: usize,
        blend: Option<&fg_gpu::BlendWeights>,
    ) -> Result<Lane, String> {
        // SAFETY: `device` and `memory` describe the live device the store was created on.
        let mut frame_gen = unsafe { fg_gpu::FrameGen::new(device, memory, store.extent, slots) }?;
        if let Some(weights) = blend {
            // SAFETY: `device` and `memory` are the ones `frame_gen` was created with.
            unsafe { frame_gen.enable_learned_blend(device, memory, weights) }?;
        }
        let mut generator = Lane {
            slots,
            frame_gen,
            pool: vk::CommandPool::null(),
            command_buffer: vk::CommandBuffer::null(),
            fence: vk::Fence::null(),
            semaphores: [vk::Semaphore::null(); 3],
            next_semaphore: 0,
            queries: vk::QueryPool::null(),
            submitted: false,
            outputs: Vec::new(),
            slot_views: Vec::new(),
            swapchain_view: None,
            extent: store.extent,
            blit_buffer: vk::CommandBuffer::null(),
            blit_fence: vk::Fence::null(),
            blit_submitted: false,
            pairs: [[vk::Semaphore::null(); MAX_SEMAPHORES]; 3],
            next_pair: 0,
            marker: None,
            gpu_nanos: 0.0,
            gpu_count: 0,
            gpu_frames: 0,
            submitted_frames: 0,
        };
        // SAFETY: `device`, `memory`, `family` and `store` belong to the same live device.
        let created = unsafe { generator.create_resources(device, memory, family, store) };
        if let Err(error) = created {
            // SAFETY: `destroy` skips null handles, so a partly created lane is safe to tear down; nothing is in flight.
            unsafe { generator.destroy(device) };
            return Err(error);
        }
        Ok(generator)
    }

    unsafe fn create_resources(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        family: u32,
        store: &Store,
    ) -> Result<(), String> {
        let pool_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        // SAFETY: `device` is live and `family` is a queue family of it; `pool_info` is a local valid for the call.
        self.pool = unsafe { device.create_command_pool(&pool_info, None) }.map_err(describe)?;
        let buffer_info = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        // SAFETY: `self.pool` was just created on `device`; `buffer_info` is a local valid for the call.
        self.command_buffer = unsafe { device.allocate_command_buffers(&buffer_info) }.map_err(describe)?[0];
        // SAFETY: `self.pool` is live and externally synchronised by `&mut self`; `buffer_info` is a local valid for the call.
        self.blit_buffer = unsafe { device.allocate_command_buffers(&buffer_info) }.map_err(describe)?[0];
        // SAFETY: `device` is live; the default fence info is valid.
        self.blit_fence = unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) }.map_err(describe)?;
        // SAFETY: `device` and `memory` describe the same live device.
        let marker_row = unsafe { HostBuffer::new(device, memory, 256) }?;
        let red_pixel = [0u8, 0, 255, 255];
        for pixel in 0..(2 * MARKER_RADIUS + 1) as usize {
            // SAFETY: the marker row is 256 bytes and the largest offset is (2 * MARKER_RADIUS) * 4 = 192 plus 4 written bytes, so it stays inside the mapping.
            let destination = unsafe { marker_row.pointer.add(pixel * 4) };
            // SAFETY: `red_pixel` is a local array of 4 bytes and `destination` has 4 writable bytes in the host-mapped row, which does not overlap it.
            unsafe { std::ptr::copy_nonoverlapping(red_pixel.as_ptr(), destination, 4) };
        }
        self.marker = Some(marker_row);
        for pair in self.pairs.iter_mut() {
            for semaphore in pair.iter_mut() {
                // SAFETY: `device` is live; the default semaphore info is valid.
                *semaphore =
                    unsafe { device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }.map_err(describe)?;
            }
        }
        // SAFETY: `device` is live; the default fence info is valid.
        self.fence = unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) }.map_err(describe)?;
        for semaphore in self.semaphores.iter_mut() {
            // SAFETY: `device` is live; the default semaphore info is valid.
            *semaphore =
                unsafe { device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }.map_err(describe)?;
        }
        let query_info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(2);
        // SAFETY: `device` is live; `query_info` is a local valid for the call.
        self.queries = unsafe { device.create_query_pool(&query_info, None) }.map_err(describe)?;

        for _ in 0..self.slots {
            // SAFETY: `device` and `memory` describe the same live device.
            let output = unsafe { create_output(device, memory, store.extent) }?;
            self.outputs.push(output);
        }

        for slot in 0..crate::store::SLOTS {
            let images = store.images_of_slot(slot);
            let mut views = [vk::ImageView::null(); INPUTS];
            for input in 0..INPUTS {
                let aspect = if input == 1 {
                    vk::ImageAspectFlags::DEPTH
                } else {
                    vk::ImageAspectFlags::COLOR
                };
                // SAFETY: the store's images and formats were created on `device` and match per input.
                views[input] = unsafe { create_view(device, images[input], store.formats[input], aspect) }?;
            }
            self.slot_views.push(views);
        }
        Ok(())
    }

    /// True when neither the last generation nor the last blit is still running on the GPU.
    unsafe fn idle(&self, device: &ash::Device) -> bool {
        let finished = |submitted: bool, fence: vk::Fence| {
            if !submitted {
                return true;
            }
            // SAFETY: `fence` is this lane's fence, created on `device` and live until `destroy`.
            let status = unsafe { device.get_fence_status(fence) };
            status.unwrap_or(false)
        };
        finished(self.submitted, self.fence) && finished(self.blit_submitted, self.blit_fence)
    }

    fn output_image(&self) -> vk::Image {
        self.outputs[0].image
    }

    /// Records and submits generation of the frame between the two newest copies. The
    /// returned semaphore replaces `wait` as what the present must wait on.
    #[expect(
        clippy::too_many_arguments,
        reason = "Vulkan call context: device, queue, slots and timing travel together"
    )]
    unsafe fn generate(
        &mut self,
        device: &ash::Device,
        timestamp_period: f32,
        queue: vk::Queue,
        store: &Store,
        swapchain_image: vk::Image,
        swapchain_format: vk::Format,
        wait: vk::Semaphore,
        ts: &[f32],
        profile: &Profile,
    ) -> Result<vk::Semaphore, String> {
        let current_slot = store.last_written.ok_or("nothing copied")?;
        let previous_slot = store.previous_slot().ok_or("no previous frame")?;

        let waiting = Instant::now();
        if self.blit_submitted {
            // SAFETY: `blit_fence` is this lane's fence on `device`, signalled by the blit submit that set `blit_submitted`.
            unsafe { device.wait_for_fences(&[self.blit_fence], true, FENCE_TIMEOUT_NS) }.map_err(describe)?;
            // SAFETY: the fence was just waited on, so no submit still uses it.
            unsafe { device.reset_fences(&[self.blit_fence]) }.map_err(describe)?;
            self.blit_submitted = false;
        }
        if self.submitted {
            // SAFETY: `fence` is this lane's fence on `device`, signalled by the generation submit that set `submitted`.
            unsafe { device.wait_for_fences(&[self.fence], true, FENCE_TIMEOUT_NS) }.map_err(describe)?;
            // SAFETY: the fence was just waited on, so no submit still uses it.
            unsafe { device.reset_fences(&[self.fence]) }.map_err(describe)?;
            self.submitted = false;
            fg_core::timing::push(&fg_core::timing::FENCE_WAIT, waiting);
            let mut stamps = [0u64; 2];
            // SAFETY: `queries` holds two timestamps written by the finished job, and `stamps` has room for both 64-bit results.
            let results =
                unsafe { device.get_query_pool_results(self.queries, 0, &mut stamps, vk::QueryResultFlags::TYPE_64) };
            if results.is_ok() {
                self.gpu_nanos += stamps[1].saturating_sub(stamps[0]) as f64 * f64::from(timestamp_period);
                self.gpu_count += 1;
                self.gpu_frames += self.submitted_frames;
            }
        }
        if let Some(view) = self.swapchain_view.take() {
            // SAFETY: `view` was created by this lane on `device` and its job finished (fence waited above), so nothing uses it.
            unsafe { device.destroy_image_view(view, None) };
        }
        // SAFETY: `swapchain_image` is the live swapchain image being presented, on `device`.
        let presented = unsafe { create_view(device, swapchain_image, swapchain_format, vk::ImageAspectFlags::COLOR) }?;
        self.swapchain_view = Some(presented);

        let previous = self.slot_views[previous_slot];
        let current = self.slot_views[current_slot];
        let inputs = fg_gpu::Inputs {
            previous: previous[2],
            current: current[2],
            velocity: current[0],
            presented,
            depth_previous: previous[1],
            depth_current: current[1],
            depth_layout: vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL,
            outputs: std::array::from_fn(|index| {
                self.outputs
                    .get(index)
                    .map_or(vk::ImageView::null(), |output| output.view)
            }),
        };
        // SAFETY: every view in `inputs` was created on `device` by this lane, and no job using the old descriptors is in flight (fences waited above).
        unsafe { self.frame_gen.bind(device, &inputs) };

        let command_buffer = self.command_buffer;
        let begin_info = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: `command_buffer` is this lane's buffer, idle after the fence wait and reset-able by its pool flag; only the present hook under QUEUE_LOCK records it.
        unsafe { device.begin_command_buffer(command_buffer, &begin_info) }.map_err(describe)?;
        let color = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        let barrier = |image: vk::Image,
                       old: vk::ImageLayout,
                       new: vk::ImageLayout,
                       from: vk::AccessFlags,
                       to: vk::AccessFlags| {
            vk::ImageMemoryBarrier::default()
                .src_access_mask(from)
                .dst_access_mask(to)
                .old_layout(old)
                .new_layout(new)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(color)
        };
        let mut before = vec![barrier(
            swapchain_image,
            vk::ImageLayout::PRESENT_SRC_KHR,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::AccessFlags::MEMORY_WRITE,
            vk::AccessFlags::SHADER_READ,
        )];
        for output in &self.outputs {
            before.push(barrier(
                output.image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::GENERAL,
                vk::AccessFlags::empty(),
                vk::AccessFlags::SHADER_WRITE,
            ));
        }
        // SAFETY: `command_buffer` is in the recording state (begun above) and `queries` is this lane's two-entry pool.
        unsafe { device.cmd_reset_query_pool(command_buffer, self.queries, 0, 2) };
        // SAFETY: `command_buffer` is recording; the barriers name live images on `device`.
        unsafe {
            device.cmd_pipeline_barrier(
                command_buffer,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &before,
            );
        }
        // SAFETY: `command_buffer` is recording; query 0 of the freshly reset pool.
        unsafe { device.cmd_write_timestamp(command_buffer, vk::PipelineStageFlags::COMPUTE_SHADER, self.queries, 0) };
        let config = gpu_config(profile);
        // SAFETY: `command_buffer` is recording and the inputs were bound above; `ts` holds one time per generated frame, at most the lane's slots.
        unsafe { self.frame_gen.record_many(device, command_buffer, ts, &config) };
        // SAFETY: `command_buffer` is recording; query 1 of the pool reset above.
        unsafe { device.cmd_write_timestamp(command_buffer, vk::PipelineStageFlags::COMPUTE_SHADER, self.queries, 1) };
        let after = barrier(
            swapchain_image,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::ImageLayout::PRESENT_SRC_KHR,
            vk::AccessFlags::SHADER_READ,
            vk::AccessFlags::empty(),
        );
        // SAFETY: `command_buffer` is recording; the barrier names the live swapchain image.
        unsafe {
            device.cmd_pipeline_barrier(
                command_buffer,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[after],
            );
        }
        // SAFETY: `command_buffer` is in the recording state and all commands above were valid.
        unsafe { device.end_command_buffer(command_buffer) }.map_err(describe)?;

        let waits = [wait];
        let stages = [vk::PipelineStageFlags::ALL_COMMANDS];
        let buffers = [command_buffer];
        let semaphore = self.semaphores[self.next_semaphore];
        self.next_semaphore = (self.next_semaphore + 1) % self.semaphores.len();
        let signals = [semaphore];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(&waits)
            .wait_dst_stage_mask(&stages)
            .command_buffers(&buffers)
            .signal_semaphores(&signals);
        // SAFETY: `queue` is externally synchronised (the present hook holds QUEUE_LOCK); `self.fence` was reset above or never used, and the arrays in `submit` outlive the call.
        unsafe { device.queue_submit(queue, &[submit], self.fence) }.map_err(describe)?;
        self.submitted = true;
        self.submitted_frames = ts.len() as u64;
        Ok(semaphore)
    }

    /// Copies generated frame `k` into acquired swapchain image `targets[k].0` once that image is
    /// available (`targets[k].1`). With `real`, the generated frame `real.1` also overwrites the
    /// game's own image `real.0`, which then shows it in the real frame's place. Returns
    /// semaphores signalled when the copies are done: entry `k` for presenting generated frame
    /// `k`, and entry `targets.len()` for the real frame's image.
    unsafe fn blit_many(
        &mut self,
        device: &ash::Device,
        queue: vk::Queue,
        targets: &[(vk::Image, vk::Semaphore)],
        real: Option<(vk::Image, usize)>,
        wait: vk::Semaphore,
        marker: bool,
    ) -> Result<[vk::Semaphore; MAX_SEMAPHORES], String> {
        let mut jobs: Vec<(usize, vk::Image, vk::Semaphore)> = targets
            .iter()
            .enumerate()
            .map(|(index, (image, acquired))| (index, *image, *acquired))
            .collect();
        if let Some((image, index)) = real {
            jobs.push((index, image, vk::Semaphore::null()));
        }
        assert!(jobs.iter().all(|(index, _, _)| *index < self.outputs.len()));
        let command_buffer = self.blit_buffer;
        let begin_info = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: `blit_buffer` is this lane's buffer, idle because `generate` waited on `blit_fence`; only the present hook under QUEUE_LOCK records it.
        unsafe { device.begin_command_buffer(command_buffer, &begin_info) }.map_err(describe)?;
        let color = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        let barrier = |image: vk::Image,
                       old: vk::ImageLayout,
                       new: vk::ImageLayout,
                       from: vk::AccessFlags,
                       to: vk::AccessFlags| {
            vk::ImageMemoryBarrier::default()
                .src_access_mask(from)
                .dst_access_mask(to)
                .old_layout(old)
                .new_layout(new)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(color)
        };
        let mut before = Vec::new();
        for (index, target, _) in &jobs {
            let output = &self.outputs[*index];
            before.push(barrier(
                output.image,
                vk::ImageLayout::GENERAL,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::AccessFlags::SHADER_WRITE,
                vk::AccessFlags::TRANSFER_READ,
            ));
            before.push(barrier(
                *target,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::AccessFlags::empty(),
                vk::AccessFlags::TRANSFER_WRITE,
            ));
        }
        // SAFETY: `command_buffer` is recording (begun above); the barriers name this lane's outputs and the caller's live swapchain images.
        unsafe {
            device.cmd_pipeline_barrier(
                command_buffer,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &before,
            );
        }
        let corner = vk::Offset3D {
            x: self.extent.width as i32,
            y: self.extent.height as i32,
            z: 1,
        };
        let layers = vk::ImageSubresourceLayers::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .layer_count(1);
        let region = vk::ImageBlit::default()
            .src_subresource(layers)
            .src_offsets([vk::Offset3D::default(), corner])
            .dst_subresource(layers)
            .dst_offsets([vk::Offset3D::default(), corner]);
        for (index, target, _) in &jobs {
            let output = &self.outputs[*index];
            // SAFETY: `command_buffer` is recording; source and destination were transitioned to the transfer layouts by the barrier above and have the swapchain's extent.
            unsafe {
                device.cmd_blit_image(
                    command_buffer,
                    output.image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    *target,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[region],
                    vk::Filter::NEAREST,
                );
            }
            if let (true, Some(row)) = (marker, self.marker.as_ref()) {
                let center_x = self.extent.width as i32 - MARKER_MARGIN - MARKER_RADIUS;
                let center_y = MARKER_MARGIN + MARKER_RADIUS;
                let regions: Vec<vk::BufferImageCopy> = (-MARKER_RADIUS..=MARKER_RADIUS)
                    .map(|offset_y| {
                        let half = ((MARKER_RADIUS * MARKER_RADIUS - offset_y * offset_y) as f32).sqrt() as i32;
                        vk::BufferImageCopy::default()
                            .image_subresource(layers)
                            .image_offset(vk::Offset3D {
                                x: center_x - half,
                                y: center_y + offset_y,
                                z: 0,
                            })
                            .image_extent(vk::Extent3D {
                                width: (2 * half + 1) as u32,
                                height: 1,
                                depth: 1,
                            })
                    })
                    .collect();
                // SAFETY: `command_buffer` is recording; `row.buffer` is the host buffer filled with red pixels at creation, and `*target` is in the transfer-destination layout.
                unsafe {
                    device.cmd_copy_buffer_to_image(
                        command_buffer,
                        row.buffer,
                        *target,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        &regions,
                    );
                }
            }
        }
        let mut after = Vec::new();
        for (index, target, _) in &jobs {
            let output = &self.outputs[*index];
            after.push(barrier(
                output.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::ImageLayout::GENERAL,
                vk::AccessFlags::TRANSFER_READ,
                vk::AccessFlags::empty(),
            ));
            after.push(barrier(
                *target,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::PRESENT_SRC_KHR,
                vk::AccessFlags::TRANSFER_WRITE,
                vk::AccessFlags::empty(),
            ));
        }
        // SAFETY: `command_buffer` is recording; the barriers return the images from the transfer layouts used above.
        unsafe {
            device.cmd_pipeline_barrier(
                command_buffer,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &after,
            );
        }
        // SAFETY: `command_buffer` is in the recording state and all commands above were valid.
        unsafe { device.end_command_buffer(command_buffer) }.map_err(describe)?;

        let signalled = self.pairs[self.next_pair];
        let mut waits = vec![wait];
        let mut stages = vec![vk::PipelineStageFlags::ALL_COMMANDS];
        for (_, _, acquired) in &jobs {
            if *acquired != vk::Semaphore::null() {
                waits.push(*acquired);
                stages.push(vk::PipelineStageFlags::TRANSFER);
            }
        }
        let buffers = [command_buffer];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(&waits)
            .wait_dst_stage_mask(&stages)
            .command_buffers(&buffers)
            .signal_semaphores(&signalled[..jobs.len() + 1]);
        // SAFETY: `queue` is externally synchronised (the present hook holds QUEUE_LOCK); `blit_fence` was reset in `generate`, and the arrays in `submit` outlive the call.
        unsafe { device.queue_submit(queue, &[submit], self.blit_fence) }.map_err(describe)?;
        self.blit_submitted = true;
        self.next_pair = (self.next_pair + 1) % self.pairs.len();
        Ok(signalled)
    }

    unsafe fn destroy(&mut self, device: &ash::Device) {
        if self.submitted {
            // SAFETY: `fence` is this lane's live fence on `device`.
            let _ = unsafe { device.wait_for_fences(&[self.fence], true, FENCE_TIMEOUT_NS) };
        }
        if self.blit_submitted {
            // SAFETY: `blit_fence` is this lane's live fence on `device`.
            let _ = unsafe { device.wait_for_fences(&[self.blit_fence], true, FENCE_TIMEOUT_NS) };
        }
        // SAFETY: both fences were waited on above, so the compute resources are idle; `destroy` runs once per lane.
        unsafe { self.frame_gen.destroy(device) };
        for pair in self.pairs {
            for semaphore in pair {
                if semaphore != vk::Semaphore::null() {
                    // SAFETY: the semaphore was created by this lane on `device` and its submit finished (fence waited above).
                    unsafe { device.destroy_semaphore(semaphore, None) };
                }
            }
        }
        if self.blit_fence != vk::Fence::null() {
            // SAFETY: the fence was created by this lane on `device` and is not in use after the wait above.
            unsafe { device.destroy_fence(self.blit_fence, None) };
        }
        if let Some(row) = self.marker.take() {
            // SAFETY: the host buffer was created on `device`; the blit that read it finished (fence waited above).
            unsafe { row.destroy(device) };
        }
        if let Some(view) = self.swapchain_view.take() {
            // SAFETY: the view was created by this lane on `device` and its job finished (fence waited above).
            unsafe { device.destroy_image_view(view, None) };
        }
        for views in self.slot_views.drain(..) {
            for view in views {
                if view != vk::ImageView::null() {
                    // SAFETY: the view was created by this lane on `device` and its job finished (fence waited above).
                    unsafe { device.destroy_image_view(view, None) };
                }
            }
        }
        for output in self.outputs.drain(..) {
            // SAFETY: the view was created by this lane on `device`; its job finished (fence waited above).
            unsafe { device.destroy_image_view(output.view, None) };
            // SAFETY: the image was created by this lane on `device` and its last use finished (fence waited above).
            unsafe { device.destroy_image(output.image, None) };
            // SAFETY: the memory was allocated by this lane for the image destroyed just above.
            unsafe { device.free_memory(output.memory, None) };
        }
        if self.queries != vk::QueryPool::null() {
            // SAFETY: the pool was created by this lane on `device` and its job finished (fence waited above).
            unsafe { device.destroy_query_pool(self.queries, None) };
        }
        for semaphore in self.semaphores {
            if semaphore != vk::Semaphore::null() {
                // SAFETY: the semaphore was created by this lane on `device` and its submit finished (fence waited above).
                unsafe { device.destroy_semaphore(semaphore, None) };
            }
        }
        if self.fence != vk::Fence::null() {
            // SAFETY: the fence was created by this lane on `device` and is not in use after the wait above.
            unsafe { device.destroy_fence(self.fence, None) };
        }
        if self.pool != vk::CommandPool::null() {
            // SAFETY: the pool was created by this lane on `device`; its command buffers are idle (fences waited above).
            unsafe { device.destroy_command_pool(self.pool, None) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lanes_are_used_in_turn() {
        assert_eq!(pick_lane(0, &[true, true]), Some(0));
        assert_eq!(pick_lane(1, &[true, true]), Some(1));
    }

    #[test]
    fn a_busy_lane_is_skipped_and_all_busy_gives_none() {
        assert_eq!(pick_lane(0, &[false, true]), Some(1));
        assert_eq!(pick_lane(1, &[true, false]), Some(0));
        assert_eq!(pick_lane(0, &[false, false]), None);
        assert_eq!(pick_lane(0, &[]), None);
    }
}

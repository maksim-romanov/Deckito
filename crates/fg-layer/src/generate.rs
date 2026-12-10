//! Runs the fg-gpu passes on the layer's queue for the frame that was just copied.

use crate::config::Profile;
use crate::store::{HostBuffer, Store, INPUTS};
use ash::vk;
use std::time::Duration;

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

pub struct Generator {
    pub slots: usize,
    pub store_id: u64,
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
    acquires: [vk::Semaphore; 3 * fg_gpu::MAX_SLOTS],
    next_acquire: usize,
    marker: Option<HostBuffer>,
    pub gpu_nanos: f64,
    pub gpu_count: u64,
}

fn describe(error: vk::Result) -> String {
    format!("{error:?}")
}

pub fn gpu_config(profile: &Profile) -> fg_gpu::Config {
    fg_gpu::Config {
        consistency_low: profile.consistency_low,
        consistency_high: profile.consistency_high,
        hud_threshold: profile.hud_threshold,
        occlusion_low: profile.occlusion_low,
        occlusion_high: profile.occlusion_high,
        vignette: profile.vignette,
        hold_circles: profile.hold_circles,
        ..fg_gpu::Config::default()
    }
}

unsafe fn create_view(
    device: &ash::Device,
    image: vk::Image,
    format: vk::Format,
    aspect: vk::ImageAspectFlags,
) -> Result<vk::ImageView, String> {
    device
        .create_image_view(
            &vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(
                    vk::ImageSubresourceRange::default()
                        .aspect_mask(aspect)
                        .level_count(1)
                        .layer_count(1),
                ),
            None,
        )
        .map_err(describe)
}

unsafe fn create_output(
    device: &ash::Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    extent: vk::Extent2D,
) -> Result<Output, String> {
    let image = device
        .create_image(
            &vk::ImageCreateInfo::default()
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
                .initial_layout(vk::ImageLayout::UNDEFINED),
            None,
        )
        .map_err(describe)?;
    let requirements = device.get_image_memory_requirements(image);
    let memory_type = (0..memory.memory_type_count)
        .find(|&index| {
            requirements.memory_type_bits & (1 << index) != 0
                && memory.memory_types[index as usize]
                    .property_flags
                    .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
        })
        .ok_or("no device local memory")?;
    let image_memory = device
        .allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(memory_type),
            None,
        )
        .map_err(describe)?;
    device.bind_image_memory(image, image_memory, 0).map_err(describe)?;
    let view = create_view(device, image, vk::Format::R8G8B8A8_UNORM, vk::ImageAspectFlags::COLOR)?;
    Ok(Output {
        image,
        memory: image_memory,
        view,
    })
}

impl Generator {
    pub unsafe fn new(
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        family: u32,
        store: &Store,
        slots: usize,
    ) -> Result<Generator, String> {
        let frame_gen = fg_gpu::FrameGen::new(device, memory, store.extent, slots)?;
        let mut generator = Generator {
            slots,
            store_id: store.id,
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
            acquires: [vk::Semaphore::null(); 3 * fg_gpu::MAX_SLOTS],
            next_acquire: 0,
            marker: None,
            gpu_nanos: 0.0,
            gpu_count: 0,
        };
        if let Err(error) = generator.create_resources(device, memory, family, store) {
            generator.destroy(device);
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
        self.pool = device
            .create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
            .map_err(describe)?;
        self.command_buffer = device
            .allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(self.pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )
            .map_err(describe)?[0];
        self.blit_buffer = device
            .allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(self.pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )
            .map_err(describe)?[0];
        self.blit_fence = device
            .create_fence(&vk::FenceCreateInfo::default(), None)
            .map_err(describe)?;
        let marker_row = HostBuffer::new(device, memory, 256)?;
        let red_pixel = [0u8, 0, 255, 255];
        for pixel in 0..(2 * MARKER_RADIUS + 1) as usize {
            std::ptr::copy_nonoverlapping(red_pixel.as_ptr(), marker_row.pointer.add(pixel * 4), 4);
        }
        self.marker = Some(marker_row);
        for semaphore in self.acquires.iter_mut() {
            *semaphore = device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                .map_err(describe)?;
        }
        for pair in self.pairs.iter_mut() {
            for semaphore in pair.iter_mut() {
                *semaphore = device
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                    .map_err(describe)?;
            }
        }
        self.fence = device
            .create_fence(&vk::FenceCreateInfo::default(), None)
            .map_err(describe)?;
        for semaphore in self.semaphores.iter_mut() {
            *semaphore = device
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                .map_err(describe)?;
        }
        self.queries = device
            .create_query_pool(
                &vk::QueryPoolCreateInfo::default()
                    .query_type(vk::QueryType::TIMESTAMP)
                    .query_count(2),
                None,
            )
            .map_err(describe)?;

        for _ in 0..self.slots {
            let output = create_output(device, memory, store.extent)?;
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
                views[input] = create_view(device, images[input], store.formats[input], aspect)?;
            }
            self.slot_views.push(views);
        }
        Ok(())
    }

    pub fn next_acquire_semaphore(&mut self) -> vk::Semaphore {
        let semaphore = self.acquires[self.next_acquire];
        self.next_acquire = (self.next_acquire + 1) % self.acquires.len();
        semaphore
    }

    pub fn output_image(&self) -> vk::Image {
        self.outputs[0].image
    }

    /// Records and submits generation of the frame between the two newest copies. The
    /// returned semaphore replaces `wait` as what the present must wait on.
    #[allow(clippy::too_many_arguments)]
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
    ) -> Result<vk::Semaphore, String> {
        let current_slot = store.last_written.ok_or("nothing copied")?;
        let previous_slot = store.previous_slot().ok_or("no previous frame")?;

        if self.blit_submitted {
            device
                .wait_for_fences(&[self.blit_fence], true, FENCE_TIMEOUT_NS)
                .map_err(describe)?;
            device.reset_fences(&[self.blit_fence]).map_err(describe)?;
            self.blit_submitted = false;
        }
        if self.submitted {
            device
                .wait_for_fences(&[self.fence], true, FENCE_TIMEOUT_NS)
                .map_err(describe)?;
            device.reset_fences(&[self.fence]).map_err(describe)?;
            self.submitted = false;
            let mut stamps = [0u64; 2];
            if device
                .get_query_pool_results(self.queries, 0, &mut stamps, vk::QueryResultFlags::TYPE_64)
                .is_ok()
            {
                self.gpu_nanos += stamps[1].saturating_sub(stamps[0]) as f64 * timestamp_period as f64;
                self.gpu_count += 1;
            }
        }
        if let Some(view) = self.swapchain_view.take() {
            device.destroy_image_view(view, None);
        }
        let presented = create_view(device, swapchain_image, swapchain_format, vk::ImageAspectFlags::COLOR)?;
        self.swapchain_view = Some(presented);

        let previous = self.slot_views[previous_slot];
        let current = self.slot_views[current_slot];
        self.frame_gen.bind(
            device,
            &fg_gpu::Inputs {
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
            },
        );

        let command_buffer = self.command_buffer;
        device
            .begin_command_buffer(
                command_buffer,
                &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .map_err(describe)?;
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
        device.cmd_reset_query_pool(command_buffer, self.queries, 0, 2);
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &before,
        );
        device.cmd_write_timestamp(command_buffer, vk::PipelineStageFlags::COMPUTE_SHADER, self.queries, 0);
        self.frame_gen
            .record_many(device, command_buffer, ts, &gpu_config(profile));
        device.cmd_write_timestamp(command_buffer, vk::PipelineStageFlags::COMPUTE_SHADER, self.queries, 1);
        let after = barrier(
            swapchain_image,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::ImageLayout::PRESENT_SRC_KHR,
            vk::AccessFlags::SHADER_READ,
            vk::AccessFlags::empty(),
        );
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::BOTTOM_OF_PIPE,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[after],
        );
        device.end_command_buffer(command_buffer).map_err(describe)?;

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
        device.queue_submit(queue, &[submit], self.fence).map_err(describe)?;
        self.submitted = true;
        Ok(semaphore)
    }

    /// Copies generated frame `k` into acquired swapchain image `targets[k].0` once that image is
    /// available (`targets[k].1`). Returns semaphores signalled when the copies are done: entry
    /// `k` for presenting generated frame `k`, and entry `targets.len()` for the real frame.
    pub unsafe fn blit_many(
        &mut self,
        device: &ash::Device,
        queue: vk::Queue,
        targets: &[(vk::Image, vk::Semaphore)],
        wait: vk::Semaphore,
        marker: bool,
    ) -> Result<[vk::Semaphore; MAX_SEMAPHORES], String> {
        assert!(targets.len() <= self.outputs.len());
        let command_buffer = self.blit_buffer;
        device
            .begin_command_buffer(
                command_buffer,
                &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .map_err(describe)?;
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
        for (output, (target, _)) in self.outputs.iter().zip(targets) {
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
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::PipelineStageFlags::TRANSFER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &before,
        );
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
        for (output, (target, _)) in self.outputs.iter().zip(targets) {
            device.cmd_blit_image(
                command_buffer,
                output.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                *target,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
                vk::Filter::NEAREST,
            );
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
                device.cmd_copy_buffer_to_image(
                    command_buffer,
                    row.buffer,
                    *target,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &regions,
                );
            }
        }
        let mut after = Vec::new();
        for (output, (target, _)) in self.outputs.iter().zip(targets) {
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
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::BOTTOM_OF_PIPE,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &after,
        );
        device.end_command_buffer(command_buffer).map_err(describe)?;

        let signalled = self.pairs[self.next_pair];
        let mut waits = vec![wait];
        let mut stages = vec![vk::PipelineStageFlags::ALL_COMMANDS];
        for (_, acquired) in targets {
            waits.push(*acquired);
            stages.push(vk::PipelineStageFlags::TRANSFER);
        }
        let buffers = [command_buffer];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(&waits)
            .wait_dst_stage_mask(&stages)
            .command_buffers(&buffers)
            .signal_semaphores(&signalled[..targets.len() + 1]);
        device
            .queue_submit(queue, &[submit], self.blit_fence)
            .map_err(describe)?;
        self.blit_submitted = true;
        self.next_pair = (self.next_pair + 1) % self.pairs.len();
        Ok(signalled)
    }

    pub fn average_gpu(&self) -> Option<Duration> {
        (self.gpu_count > 0).then(|| Duration::from_nanos((self.gpu_nanos / self.gpu_count as f64) as u64))
    }

    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        if self.submitted {
            let _ = device.wait_for_fences(&[self.fence], true, FENCE_TIMEOUT_NS);
        }
        if self.blit_submitted {
            let _ = device.wait_for_fences(&[self.blit_fence], true, FENCE_TIMEOUT_NS);
        }
        self.frame_gen.destroy(device);
        for semaphore in self.acquires {
            if semaphore != vk::Semaphore::null() {
                device.destroy_semaphore(semaphore, None);
            }
        }
        for pair in self.pairs {
            for semaphore in pair {
                if semaphore != vk::Semaphore::null() {
                    device.destroy_semaphore(semaphore, None);
                }
            }
        }
        if self.blit_fence != vk::Fence::null() {
            device.destroy_fence(self.blit_fence, None);
        }
        if let Some(row) = self.marker.take() {
            row.destroy(device);
        }
        if let Some(view) = self.swapchain_view.take() {
            device.destroy_image_view(view, None);
        }
        for views in self.slot_views.drain(..) {
            for view in views {
                if view != vk::ImageView::null() {
                    device.destroy_image_view(view, None);
                }
            }
        }
        for output in self.outputs.drain(..) {
            device.destroy_image_view(output.view, None);
            device.destroy_image(output.image, None);
            device.free_memory(output.memory, None);
        }
        if self.queries != vk::QueryPool::null() {
            device.destroy_query_pool(self.queries, None);
        }
        for semaphore in self.semaphores {
            if semaphore != vk::Semaphore::null() {
                device.destroy_semaphore(semaphore, None);
            }
        }
        if self.fence != vk::Fence::null() {
            device.destroy_fence(self.fence, None);
        }
        if self.pool != vk::CommandPool::null() {
            device.destroy_command_pool(self.pool, None);
        }
    }
}

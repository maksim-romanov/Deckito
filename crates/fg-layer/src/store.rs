//! Ring of per-frame copies of the three game inputs (velocity, depth, HUD-less colour).

use ash::vk;

pub const SLOTS: usize = 3;
pub const INPUTS: usize = 3;
const FENCE_TIMEOUT_NS: u64 = 200_000_000;

#[derive(Clone, Copy)]
pub struct Source {
    pub image: vk::Image,
    pub layout: vk::ImageLayout,
}

struct Slot {
    images: [vk::Image; INPUTS],
    command_buffer: vk::CommandBuffer,
    semaphore: vk::Semaphore,
    fence: vk::Fence,
    submitted: bool,
    generation: u64,
    completed: u64,
}

/// Where the same copy command buffer also writes the game inputs for the recorder.
#[derive(Clone, Copy)]
pub struct RecordTarget {
    pub buffer: vk::Buffer,
    pub offsets: [u64; crate::recorder::TARGETS],
    pub swapchain: Option<vk::Image>,
}

struct MappedBytes(*mut u8);

// SAFETY: the pointer is only used under the global state lock, one thread at a time.
unsafe impl Send for MappedBytes {}

/// Two halves of a host-visible buffer holding the FPS strip: the copy reads one half while the
/// next text is written into the other.
struct OverlayBuffer {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    mapped: MappedBytes,
    active: usize,
    width: u32,
    height: u32,
    visible: bool,
}

const OVERLAY_HALF_BYTES: u64 = (fg_core::overlay::MAX_WIDTH * fg_core::overlay::MAX_HEIGHT * 4) as u64;

/// Host-visible, coherent, persistently mapped transfer-source buffer.
pub struct HostBuffer {
    pub buffer: vk::Buffer,
    pub memory: vk::DeviceMemory,
    pub pointer: *mut u8,
}

// SAFETY: the mapped pointer is only used under the global state lock, one thread at a time.
unsafe impl Send for HostBuffer {}

impl HostBuffer {
    pub unsafe fn new(
        device: &ash::Device,
        memory_properties: &vk::PhysicalDeviceMemoryProperties,
        size: u64,
    ) -> Result<HostBuffer, String> {
        // SAFETY: `device` is a live device the caller owns; the create info is a valid local.
        let buffer = unsafe {
            device.create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(size)
                    .usage(vk::BufferUsageFlags::TRANSFER_SRC),
                None,
            )
        }
        .map_err(describe)?;
        // SAFETY: `buffer` was just created from `device`.
        let requirements = unsafe { device.get_buffer_memory_requirements(buffer) };
        let wanted = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let memory_type = (0..memory_properties.memory_type_count).find(|&candidate| {
            requirements.memory_type_bits & (1 << candidate) != 0
                && memory_properties.memory_types[candidate as usize]
                    .property_flags
                    .contains(wanted)
        });
        let Some(memory_type) = memory_type else {
            // SAFETY: `buffer` was created above from `device` and has no other owner yet.
            unsafe { device.destroy_buffer(buffer, None) };
            return Err("no host visible memory".into());
        };
        // SAFETY: `device` is live; `memory_type` is an index reported by its memory properties.
        let allocated = unsafe {
            device.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(requirements.size)
                    .memory_type_index(memory_type),
                None,
            )
        };
        let memory = match allocated {
            Ok(memory) => memory,
            Err(error) => {
                // SAFETY: `buffer` was created above from `device` and has no other owner yet.
                unsafe { device.destroy_buffer(buffer, None) };
                return Err(describe(error));
            }
        };
        // SAFETY: `buffer` and `memory` were created from `device`; the memory is unbound and
        // large enough for the buffer's requirements.
        let bound = unsafe { device.bind_buffer_memory(buffer, memory, 0) };
        let mapped = bound.and_then(|_| {
            // SAFETY: `memory` is host-visible, unmapped and not in use by the device.
            unsafe { device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()) }
        });
        match mapped {
            Ok(pointer) => Ok(HostBuffer {
                buffer,
                memory,
                pointer: pointer.cast::<u8>(),
            }),
            Err(error) => {
                // SAFETY: `buffer` was created above from `device`; the failed bind or map left it unused.
                unsafe { device.destroy_buffer(buffer, None) };
                // SAFETY: `memory` was allocated above from `device` and is not mapped or in use.
                unsafe { device.free_memory(memory, None) };
                Err(describe(error))
            }
        }
    }

    pub unsafe fn destroy(self, device: &ash::Device) {
        // SAFETY: the memory is mapped by `new` and unmapped only here; the caller guarantees the
        // device no longer uses the buffer.
        unsafe { device.unmap_memory(self.memory) };
        // SAFETY: `buffer` was created by `new` on this device and is destroyed only here.
        unsafe { device.destroy_buffer(self.buffer, None) };
        // SAFETY: `memory` was allocated by `new` on this device and is freed only here, after the buffer.
        unsafe { device.free_memory(self.memory, None) };
    }
}

pub struct Store {
    overlay: Option<OverlayBuffer>,
    pub id: u64,
    pool: vk::CommandPool,
    memory: Vec<vk::DeviceMemory>,
    slots: Vec<Slot>,
    pub formats: [vk::Format; INPUTS],
    pub extent: vk::Extent2D,
    next: usize,
    pub last_written: Option<usize>,
    pub frames_copied: u64,
}

fn aspect(format: vk::Format) -> vk::ImageAspectFlags {
    match format {
        vk::Format::D32_SFLOAT_S8_UINT | vk::Format::D24_UNORM_S8_UINT => {
            vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL
        }
        vk::Format::D32_SFLOAT => vk::ImageAspectFlags::DEPTH,
        _ => vk::ImageAspectFlags::COLOR,
    }
}

fn read_layout(format: vk::Format) -> vk::ImageLayout {
    if aspect(format) == vk::ImageAspectFlags::COLOR {
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
    } else {
        vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL
    }
}

fn record_region(offset: u64, aspect: vk::ImageAspectFlags, extent: vk::Extent2D) -> vk::BufferImageCopy {
    vk::BufferImageCopy::default()
        .buffer_offset(offset)
        .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(aspect).layer_count(1))
        .image_extent(vk::Extent3D {
            width: extent.width,
            height: extent.height,
            depth: 1,
        })
}

fn describe(error: vk::Result) -> String {
    format!("{error:?}")
}

impl Store {
    pub unsafe fn new(
        device: &ash::Device,
        memory_properties: &vk::PhysicalDeviceMemoryProperties,
        family: u32,
        formats: [vk::Format; INPUTS],
        extent: vk::Extent2D,
    ) -> Result<Store, String> {
        // SAFETY: `device` is a live device the caller owns; the create info is a valid local.
        let pool = unsafe {
            device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
        }
        .map_err(describe)?;
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mut store = Store {
            id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            overlay: None,
            pool,
            memory: Vec::new(),
            slots: Vec::new(),
            formats,
            extent,
            next: 0,
            last_written: None,
            frames_copied: 0,
        };
        // SAFETY: `device` and `memory_properties` come from the same device the caller owns.
        store.overlay = unsafe { store.create_overlay(device, memory_properties) }.ok();
        for _ in 0..SLOTS {
            // SAFETY: `store.pool` was created above from `device`; the caller serialises store use.
            let created = unsafe { store.create_slot(device, memory_properties) };
            match created {
                Ok(slot) => store.slots.push(slot),
                Err(error) => {
                    // SAFETY: nothing was submitted from this store, so the device is not using its objects.
                    unsafe { store.destroy(device) };
                    return Err(error);
                }
            }
        }
        Ok(store)
    }

    unsafe fn create_overlay(
        &mut self,
        device: &ash::Device,
        memory_properties: &vk::PhysicalDeviceMemoryProperties,
    ) -> Result<OverlayBuffer, String> {
        // SAFETY: `device` and `memory_properties` belong to the same live device (caller contract).
        let host = unsafe { HostBuffer::new(device, memory_properties, OVERLAY_HALF_BYTES * 2) }?;
        Ok(OverlayBuffer {
            buffer: host.buffer,
            memory: host.memory,
            mapped: MappedBytes(host.pointer),
            active: 0,
            width: 0,
            height: 0,
            visible: false,
        })
    }

    /// Replaces the strip drawn on the next frames.
    pub unsafe fn set_overlay(&mut self, bitmap: &fg_core::overlay::Bitmap) {
        let Some(overlay) = self.overlay.as_mut() else { return };
        let next = 1 - overlay.active;
        // SAFETY: the mapping holds two halves of OVERLAY_HALF_BYTES and `next` is 0 or 1.
        let target = unsafe { overlay.mapped.0.add(next * OVERLAY_HALF_BYTES as usize) };
        // SAFETY: `target` has room for one half, which bounds `bitmap.bgra.len()`; the source is a
        // live slice and cannot overlap the device mapping.
        unsafe { std::ptr::copy_nonoverlapping(bitmap.bgra.as_ptr(), target, bitmap.bgra.len()) };
        overlay.active = next;
        overlay.width = bitmap.width;
        overlay.height = bitmap.height;
        overlay.visible = true;
    }

    pub fn hide_overlay(&mut self) {
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.visible = false;
        }
    }

    unsafe fn create_slot(
        &mut self,
        device: &ash::Device,
        memory_properties: &vk::PhysicalDeviceMemoryProperties,
    ) -> Result<Slot, String> {
        let mut images = [vk::Image::null(); INPUTS];
        for (index, format) in self.formats.iter().enumerate() {
            let usage =
                vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::SAMPLED;
            // SAFETY: `device` is live; the create info is a valid local.
            let image = unsafe {
                device.create_image(
                    &vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(*format)
                        .extent(vk::Extent3D {
                            width: self.extent.width,
                            height: self.extent.height,
                            depth: 1,
                        })
                        .mip_levels(1)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(usage)
                        .initial_layout(vk::ImageLayout::UNDEFINED),
                    None,
                )
            }
            .map_err(describe)?;
            images[index] = image;
            // SAFETY: `image` was just created from `device`.
            let requirements = unsafe { device.get_image_memory_requirements(image) };
            let memory_type = (0..memory_properties.memory_type_count)
                .find(|&candidate| {
                    requirements.memory_type_bits & (1 << candidate) != 0
                        && memory_properties.memory_types[candidate as usize]
                            .property_flags
                            .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                })
                .ok_or_else(|| "no device local memory".to_string())?;
            // SAFETY: `device` is live; `memory_type` is an index reported by its memory properties.
            let memory = unsafe {
                device.allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(requirements.size)
                        .memory_type_index(memory_type),
                    None,
                )
            }
            .map_err(describe)?;
            self.memory.push(memory);
            // SAFETY: `image` and `memory` were created from `device`; the memory meets the image's requirements.
            unsafe { device.bind_image_memory(image, memory, 0) }.map_err(describe)?;
        }
        // SAFETY: `self.pool` was created from `device` and is externally synchronised by the caller.
        let command_buffer = unsafe {
            device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(self.pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )
        }
        .map_err(describe)?[0];
        // SAFETY: `device` is live; the create info is a valid local.
        let semaphore =
            unsafe { device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }.map_err(describe)?;
        // SAFETY: `device` is live; the create info is a valid local.
        let fence = unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) }.map_err(describe)?;
        Ok(Slot {
            images,
            command_buffer,
            semaphore,
            fence,
            submitted: false,
            generation: 0,
            completed: 0,
        })
    }

    pub fn matches(&self, formats: &[vk::Format; INPUTS], extent: vk::Extent2D) -> bool {
        self.formats == *formats && self.extent == extent
    }

    pub fn layout_of(&self, input: usize) -> vk::ImageLayout {
        read_layout(self.formats[input])
    }

    pub fn images_of_slot(&self, slot: usize) -> [vk::Image; INPUTS] {
        self.slots[slot].images
    }

    pub fn slot_generation(&self, slot: usize) -> u64 {
        self.slots[slot].generation
    }

    pub fn completed_generation(&self, slot: usize) -> u64 {
        self.slots[slot].completed
    }

    /// Notes which submitted copies the GPU has finished, without waiting.
    pub unsafe fn refresh_completion(&mut self, device: &ash::Device) {
        for slot in &mut self.slots {
            if !slot.submitted || slot.completed >= slot.generation {
                continue;
            }
            // SAFETY: `slot.fence` was created from `device` by `create_slot` and lives until `destroy`.
            let status = unsafe { device.get_fence_status(slot.fence) };
            if status == Ok(true) {
                slot.completed = slot.generation;
            }
        }
    }

    pub fn previous_slot(&self) -> Option<usize> {
        let current = self.last_written?;
        (self.frames_copied >= 2).then_some((current + SLOTS - 1) % SLOTS)
    }

    /// Records and submits the copy of all inputs into the next slot. Returns the semaphore
    /// that signals when the copy is done; the present must wait on it instead of `wait`.
    pub unsafe fn copy_frame(
        &mut self,
        device: &ash::Device,
        queue: vk::Queue,
        sources: &[Source; INPUTS],
        wait: &[vk::Semaphore],
        overlay_target: Option<vk::Image>,
        record: Option<&RecordTarget>,
    ) -> Result<vk::Semaphore, String> {
        let index = self.next;
        let slot = &mut self.slots[index];
        if slot.submitted {
            // SAFETY: `slot.fence` was created from `device` by `create_slot`.
            unsafe { device.wait_for_fences(&[slot.fence], true, FENCE_TIMEOUT_NS) }.map_err(describe)?;
            // SAFETY: the fence is signalled (waited above) and no queue is waiting on it.
            unsafe { device.reset_fences(&[slot.fence]) }.map_err(describe)?;
            slot.completed = slot.generation;
            slot.submitted = false;
        }
        let command_buffer = slot.command_buffer;
        // SAFETY: the slot's command buffer is idle (its fence was waited above) and the pool is
        // externally synchronised by the caller.
        unsafe {
            device.begin_command_buffer(
                command_buffer,
                &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
        }
        .map_err(describe)?;

        let range = |format: vk::Format| {
            vk::ImageSubresourceRange::default()
                .aspect_mask(aspect(format))
                .level_count(1)
                .layer_count(1)
        };
        let barrier = |image: vk::Image,
                       format: vk::Format,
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
                .subresource_range(range(format))
        };

        let mut before = Vec::new();
        for input in 0..INPUTS {
            let format = self.formats[input];
            before.push(barrier(
                sources[input].image,
                format,
                sources[input].layout,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::AccessFlags::MEMORY_WRITE,
                vk::AccessFlags::TRANSFER_READ,
            ));
            before.push(barrier(
                slot.images[input],
                format,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::AccessFlags::empty(),
                vk::AccessFlags::TRANSFER_WRITE,
            ));
        }
        let overlay_target = overlay_target.filter(|_| self.overlay.as_ref().is_some_and(|overlay| overlay.visible));
        let record_swapchain = record.and_then(|target| target.swapchain);
        if let Some(image) = record_swapchain {
            before.push(barrier(
                image,
                vk::Format::B8G8R8A8_UNORM,
                vk::ImageLayout::PRESENT_SRC_KHR,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::AccessFlags::MEMORY_WRITE,
                vk::AccessFlags::TRANSFER_READ,
            ));
        }
        if let Some(target) = overlay_target {
            before.push(barrier(
                target,
                vk::Format::B8G8R8A8_UNORM,
                vk::ImageLayout::PRESENT_SRC_KHR,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::AccessFlags::MEMORY_WRITE,
                vk::AccessFlags::TRANSFER_WRITE,
            ));
        }
        // SAFETY: the command buffer is in the recording state; `before` holds barriers for live images.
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

        for input in 0..INPUTS {
            let layers = vk::ImageSubresourceLayers::default()
                .aspect_mask(aspect(self.formats[input]))
                .layer_count(1);
            let region = vk::ImageCopy::default()
                .src_subresource(layers)
                .dst_subresource(layers)
                .extent(vk::Extent3D {
                    width: self.extent.width,
                    height: self.extent.height,
                    depth: 1,
                });
            // SAFETY: recording state; the barrier above moved the source to TRANSFER_SRC and the slot
            // image to TRANSFER_DST, and both have the same extent and format.
            unsafe {
                device.cmd_copy_image(
                    command_buffer,
                    sources[input].image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    slot.images[input],
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[region],
                );
            }
        }

        if let Some(target) = record {
            for input in 0..INPUTS {
                let aspect = if crate::dump::has_depth(self.formats[input]) {
                    vk::ImageAspectFlags::DEPTH
                } else {
                    vk::ImageAspectFlags::COLOR
                };
                // SAFETY: recording state; the source is in TRANSFER_SRC and `target.buffer` is a live
                // transfer-destination buffer sized for `target.offsets[input]` plus one image.
                unsafe {
                    device.cmd_copy_image_to_buffer(
                        command_buffer,
                        sources[input].image,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        target.buffer,
                        &[record_region(target.offsets[input], aspect, self.extent)],
                    );
                }
            }
            if let Some(image) = record_swapchain {
                // SAFETY: recording state; the swapchain image was moved to TRANSFER_SRC above and
                // `target.buffer` has a region at `target.offsets[INPUTS]`.
                unsafe {
                    device.cmd_copy_image_to_buffer(
                        command_buffer,
                        image,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        target.buffer,
                        &[record_region(
                            target.offsets[INPUTS],
                            vk::ImageAspectFlags::COLOR,
                            self.extent,
                        )],
                    );
                }
            }
        }

        let mut after = Vec::new();
        if let Some(image) = record_swapchain {
            after.push(barrier(
                image,
                vk::Format::B8G8R8A8_UNORM,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::ImageLayout::PRESENT_SRC_KHR,
                vk::AccessFlags::TRANSFER_READ,
                vk::AccessFlags::MEMORY_READ,
            ));
        }
        if let (Some(target), Some(overlay)) = (overlay_target, self.overlay.as_ref()) {
            let region = vk::BufferImageCopy::default()
                .buffer_offset(overlay.active as u64 * OVERLAY_HALF_BYTES)
                .buffer_row_length(overlay.width)
                .buffer_image_height(overlay.height)
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .layer_count(1),
                )
                .image_offset(vk::Offset3D {
                    x: fg_core::overlay::MARGIN,
                    y: fg_core::overlay::MARGIN,
                    z: 0,
                })
                .image_extent(vk::Extent3D {
                    width: overlay.width,
                    height: overlay.height,
                    depth: 1,
                });
            // SAFETY: recording state; `overlay.buffer` is the live overlay buffer and `target` was
            // moved to TRANSFER_DST above.
            unsafe {
                device.cmd_copy_buffer_to_image(
                    command_buffer,
                    overlay.buffer,
                    target,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[region],
                );
            }
            after.push(barrier(
                target,
                vk::Format::B8G8R8A8_UNORM,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::PRESENT_SRC_KHR,
                vk::AccessFlags::TRANSFER_WRITE,
                vk::AccessFlags::MEMORY_READ,
            ));
        }
        for input in 0..INPUTS {
            let format = self.formats[input];
            after.push(barrier(
                sources[input].image,
                format,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                sources[input].layout,
                vk::AccessFlags::TRANSFER_READ,
                vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE,
            ));
            after.push(barrier(
                slot.images[input],
                format,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                read_layout(format),
                vk::AccessFlags::TRANSFER_WRITE,
                vk::AccessFlags::SHADER_READ | vk::AccessFlags::TRANSFER_READ,
            ));
        }
        // SAFETY: the command buffer is in the recording state; `after` holds barriers for live images.
        unsafe {
            device.cmd_pipeline_barrier(
                command_buffer,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &after,
            );
        }
        // SAFETY: the command buffer is in the recording state begun above.
        unsafe { device.end_command_buffer(command_buffer) }.map_err(describe)?;

        let stages = vec![vk::PipelineStageFlags::TRANSFER; wait.len()];
        let command_buffers = [command_buffer];
        let signal = [slot.semaphore];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(wait)
            .wait_dst_stage_mask(&stages)
            .command_buffers(&command_buffers)
            .signal_semaphores(&signal);
        // SAFETY: `queue` belongs to `device` and is externally synchronised by the caller; the fence
        // was reset above and the submit info points at locals that outlive the call.
        unsafe { device.queue_submit(queue, &[submit], slot.fence) }.map_err(describe)?;
        slot.submitted = true;
        slot.generation += 1;
        self.last_written = Some(index);
        self.next = (index + 1) % SLOTS;
        self.frames_copied += 1;
        Ok(slot.semaphore)
    }

    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        if let Some(overlay) = self.overlay.take() {
            // SAFETY: the overlay memory was mapped by `HostBuffer::new` and is unmapped only here.
            unsafe { device.unmap_memory(overlay.memory) };
            // SAFETY: the overlay buffer was created from `device` and is destroyed only here.
            unsafe { device.destroy_buffer(overlay.buffer, None) };
            // SAFETY: the overlay memory was allocated from `device` and is freed after its buffer.
            unsafe { device.free_memory(overlay.memory, None) };
        }
        for slot in &self.slots {
            // SAFETY: the caller guarantees the device no longer uses the slot; the fence is destroyed only here.
            unsafe { device.destroy_fence(slot.fence, None) };
            // SAFETY: the semaphore was created from `device` and is destroyed only here.
            unsafe { device.destroy_semaphore(slot.semaphore, None) };
            for image in slot.images {
                if image != vk::Image::null() {
                    // SAFETY: the image was created from `device` by `create_slot` and is destroyed only here.
                    unsafe { device.destroy_image(image, None) };
                }
            }
        }
        // SAFETY: the pool was created from `device`; destroying it frees the slots' command buffers.
        unsafe { device.destroy_command_pool(self.pool, None) };
        for memory in self.memory.drain(..) {
            // SAFETY: the memory was allocated from `device` by `create_slot`; its images are destroyed above.
            unsafe { device.free_memory(memory, None) };
        }
        self.slots.clear();
    }
}

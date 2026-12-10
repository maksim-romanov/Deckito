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
}

struct MappedBytes(*mut u8);

// The pointer is only used under the global state lock, one thread at a time.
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

const OVERLAY_HALF_BYTES: u64 = (crate::overlay::MAX_WIDTH * crate::overlay::MAX_HEIGHT * 4) as u64;

/// Host-visible, coherent, persistently mapped transfer-source buffer.
pub struct HostBuffer {
    pub buffer: vk::Buffer,
    pub memory: vk::DeviceMemory,
    pub pointer: *mut u8,
}

// The mapped pointer is only used under the global state lock, one thread at a time.
unsafe impl Send for HostBuffer {}

impl HostBuffer {
    pub unsafe fn new(
        device: &ash::Device,
        memory_properties: &vk::PhysicalDeviceMemoryProperties,
        size: u64,
    ) -> Result<HostBuffer, String> {
        let buffer = device
            .create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(size)
                    .usage(vk::BufferUsageFlags::TRANSFER_SRC),
                None,
            )
            .map_err(describe)?;
        let requirements = device.get_buffer_memory_requirements(buffer);
        let wanted = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let memory_type = (0..memory_properties.memory_type_count).find(|&candidate| {
            requirements.memory_type_bits & (1 << candidate) != 0
                && memory_properties.memory_types[candidate as usize]
                    .property_flags
                    .contains(wanted)
        });
        let Some(memory_type) = memory_type else {
            device.destroy_buffer(buffer, None);
            return Err("no host visible memory".into());
        };
        let memory = match device.allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(memory_type),
            None,
        ) {
            Ok(memory) => memory,
            Err(error) => {
                device.destroy_buffer(buffer, None);
                return Err(describe(error));
            }
        };
        let mapped = device
            .bind_buffer_memory(buffer, memory, 0)
            .and_then(|_| device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()));
        match mapped {
            Ok(pointer) => Ok(HostBuffer {
                buffer,
                memory,
                pointer: pointer as *mut u8,
            }),
            Err(error) => {
                device.destroy_buffer(buffer, None);
                device.free_memory(memory, None);
                Err(describe(error))
            }
        }
    }

    pub unsafe fn destroy(self, device: &ash::Device) {
        device.unmap_memory(self.memory);
        device.destroy_buffer(self.buffer, None);
        device.free_memory(self.memory, None);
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
        let pool = device
            .create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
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
        store.overlay = store.create_overlay(device, memory_properties).ok();
        for _ in 0..SLOTS {
            match store.create_slot(device, memory_properties) {
                Ok(slot) => store.slots.push(slot),
                Err(error) => {
                    store.destroy(device);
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
        let host = HostBuffer::new(device, memory_properties, OVERLAY_HALF_BYTES * 2)?;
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
    pub unsafe fn set_overlay(&mut self, bitmap: &crate::overlay::Bitmap) {
        let Some(overlay) = self.overlay.as_mut() else { return };
        let next = 1 - overlay.active;
        let target = overlay.mapped.0.add(next * OVERLAY_HALF_BYTES as usize);
        std::ptr::copy_nonoverlapping(bitmap.bgra.as_ptr(), target, bitmap.bgra.len());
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
            let image = device
                .create_image(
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
                .map_err(describe)?;
            images[index] = image;
            let requirements = device.get_image_memory_requirements(image);
            let memory_type = (0..memory_properties.memory_type_count)
                .find(|&candidate| {
                    requirements.memory_type_bits & (1 << candidate) != 0
                        && memory_properties.memory_types[candidate as usize]
                            .property_flags
                            .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                })
                .ok_or_else(|| "no device local memory".to_string())?;
            let memory = device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(requirements.size)
                        .memory_type_index(memory_type),
                    None,
                )
                .map_err(describe)?;
            self.memory.push(memory);
            device.bind_image_memory(image, memory, 0).map_err(describe)?;
        }
        let command_buffer = device
            .allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(self.pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )
            .map_err(describe)?[0];
        let semaphore = device
            .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
            .map_err(describe)?;
        let fence = device
            .create_fence(&vk::FenceCreateInfo::default(), None)
            .map_err(describe)?;
        Ok(Slot {
            images,
            command_buffer,
            semaphore,
            fence,
            submitted: false,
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

    /// Records and submits the copy of all inputs into the next slot. Returns the semaphore
    /// that signals when the copy is done; the present must wait on it instead of `wait`.
    pub fn previous_slot(&self) -> Option<usize> {
        let current = self.last_written?;
        (self.frames_copied >= 2).then_some((current + SLOTS - 1) % SLOTS)
    }

    pub unsafe fn copy_frame(
        &mut self,
        device: &ash::Device,
        queue: vk::Queue,
        sources: &[Source; INPUTS],
        wait: &[vk::Semaphore],
        overlay_target: Option<vk::Image>,
    ) -> Result<vk::Semaphore, String> {
        let index = self.next;
        let slot = &mut self.slots[index];
        if slot.submitted {
            device
                .wait_for_fences(&[slot.fence], true, FENCE_TIMEOUT_NS)
                .map_err(describe)?;
            device.reset_fences(&[slot.fence]).map_err(describe)?;
            slot.submitted = false;
        }
        let command_buffer = slot.command_buffer;
        device
            .begin_command_buffer(
                command_buffer,
                &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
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
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::PipelineStageFlags::TRANSFER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &before,
        );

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
            device.cmd_copy_image(
                command_buffer,
                sources[input].image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                slot.images[input],
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
        }

        let mut after = Vec::new();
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
                    x: crate::overlay::MARGIN,
                    y: crate::overlay::MARGIN,
                    z: 0,
                })
                .image_extent(vk::Extent3D {
                    width: overlay.width,
                    height: overlay.height,
                    depth: 1,
                });
            device.cmd_copy_buffer_to_image(
                command_buffer,
                overlay.buffer,
                target,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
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
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &after,
        );
        device.end_command_buffer(command_buffer).map_err(describe)?;

        let stages = vec![vk::PipelineStageFlags::TRANSFER; wait.len()];
        let command_buffers = [command_buffer];
        let signal = [slot.semaphore];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(wait)
            .wait_dst_stage_mask(&stages)
            .command_buffers(&command_buffers)
            .signal_semaphores(&signal);
        device.queue_submit(queue, &[submit], slot.fence).map_err(describe)?;
        slot.submitted = true;
        self.last_written = Some(index);
        self.next = (index + 1) % SLOTS;
        self.frames_copied += 1;
        Ok(slot.semaphore)
    }

    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        if let Some(overlay) = self.overlay.take() {
            device.unmap_memory(overlay.memory);
            device.destroy_buffer(overlay.buffer, None);
            device.free_memory(overlay.memory, None);
        }
        for slot in &self.slots {
            device.destroy_fence(slot.fence, None);
            device.destroy_semaphore(slot.semaphore, None);
            for image in slot.images {
                if image != vk::Image::null() {
                    device.destroy_image(image, None);
                }
            }
        }
        device.destroy_command_pool(self.pool, None);
        for memory in self.memory.drain(..) {
            device.free_memory(memory, None);
        }
        self.slots.clear();
    }
}

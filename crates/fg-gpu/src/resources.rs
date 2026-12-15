//! Storage images and buffers the compute passes read and write, and the descriptor helpers around them.

use ash::vk;

pub(crate) fn describe(error: vk::Result) -> String {
    format!("{error:?}")
}

pub(crate) fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: the pointer comes from a live `&T`, so it is valid for `size_of::<T>()` bytes for the
    // lifetime of the borrow; `T: Copy` params are plain data and u8 has alignment 1.
    unsafe { std::slice::from_raw_parts(std::ptr::from_ref::<T>(value).cast::<u8>(), std::mem::size_of::<T>()) }
}

pub(crate) fn binding<'a>(
    index: u32,
    kind: vk::DescriptorType,
    samplers: Option<&'a [vk::Sampler]>,
) -> vk::DescriptorSetLayoutBinding<'a> {
    let mut binding = vk::DescriptorSetLayoutBinding::default()
        .binding(index)
        .descriptor_type(kind)
        .descriptor_count(1)
        .stage_flags(vk::ShaderStageFlags::COMPUTE);
    if let Some(samplers) = samplers {
        binding = binding.immutable_samplers(&samplers[index as usize..index as usize + 1]);
    }
    binding
}

pub(crate) fn write<'a>(
    set: vk::DescriptorSet,
    binding: u32,
    kind: vk::DescriptorType,
    info: &'a [vk::DescriptorImageInfo],
) -> vk::WriteDescriptorSet<'a> {
    vk::WriteDescriptorSet::default()
        .dst_set(set)
        .dst_binding(binding)
        .descriptor_type(kind)
        .image_info(info)
}

pub(crate) fn write_buffer<'a>(
    set: vk::DescriptorSet,
    binding: u32,
    info: &'a [vk::DescriptorBufferInfo],
) -> vk::WriteDescriptorSet<'a> {
    vk::WriteDescriptorSet::default()
        .dst_set(set)
        .dst_binding(binding)
        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
        .buffer_info(info)
}

pub(crate) fn buffer_info(buffer: &StorageBuffer) -> [vk::DescriptorBufferInfo; 1] {
    [vk::DescriptorBufferInfo::default()
        .buffer(buffer.buffer)
        .range(vk::WHOLE_SIZE)]
}

#[derive(Clone, Copy)]
pub(crate) enum Placement {
    DeviceLocal,
    /// Written by the CPU once and read by the GPU: memory that is both fast for the GPU and mappable when the device
    /// has it (an APU does), plain host-visible memory otherwise, which the GPU reads slowly.
    HostVisible,
}

const HOST_VISIBLE: vk::MemoryPropertyFlags = vk::MemoryPropertyFlags::from_raw(
    vk::MemoryPropertyFlags::HOST_VISIBLE.as_raw() | vk::MemoryPropertyFlags::HOST_COHERENT.as_raw(),
);
const HOST_VISIBLE_FAST: vk::MemoryPropertyFlags =
    vk::MemoryPropertyFlags::from_raw(HOST_VISIBLE.as_raw() | vk::MemoryPropertyFlags::DEVICE_LOCAL.as_raw());

impl Placement {
    fn preferences(self) -> &'static [vk::MemoryPropertyFlags] {
        match self {
            Placement::DeviceLocal => &[vk::MemoryPropertyFlags::DEVICE_LOCAL],
            Placement::HostVisible => &[HOST_VISIBLE_FAST, HOST_VISIBLE],
        }
    }
}

unsafe fn allocate(
    device: &ash::Device,
    memory_properties: &vk::PhysicalDeviceMemoryProperties,
    requirements: vk::MemoryRequirements,
    placement: Placement,
) -> Result<vk::DeviceMemory, String> {
    let memory_type = placement
        .preferences()
        .iter()
        .find_map(|wanted| {
            (0..memory_properties.memory_type_count).find(|&candidate| {
                requirements.memory_type_bits & (1 << candidate) != 0
                    && memory_properties.memory_types[candidate as usize]
                        .property_flags
                        .contains(*wanted)
            })
        })
        .ok_or("no suitable memory type")?;
    // SAFETY: `device` is live (caller contract) and `memory_type` is an index from its memory properties.
    unsafe {
        device.allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(memory_type),
            None,
        )
    }
    .map_err(describe)
}

pub(crate) struct StorageBuffer {
    pub buffer: vk::Buffer,
    memory: vk::DeviceMemory,
}

impl StorageBuffer {
    /// # Safety
    /// `device` must be live and `memory_properties` must belong to its physical device.
    pub unsafe fn create(
        device: &ash::Device,
        memory_properties: &vk::PhysicalDeviceMemoryProperties,
        size: u64,
        usage: vk::BufferUsageFlags,
        placement: Placement,
    ) -> Result<StorageBuffer, String> {
        // SAFETY: `device` is live (caller contract); the create info is a valid local.
        let buffer = unsafe {
            device.create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(size)
                    .usage(usage | vk::BufferUsageFlags::STORAGE_BUFFER)
                    .sharing_mode(vk::SharingMode::EXCLUSIVE),
                None,
            )
        }
        .map_err(describe)?;
        // SAFETY: `buffer` was just created from `device`.
        let requirements = unsafe { device.get_buffer_memory_requirements(buffer) };
        // SAFETY: `device` and `memory_properties` belong to the same live device (caller contract).
        let memory = unsafe { allocate(device, memory_properties, requirements, placement) }?;
        // SAFETY: the buffer is unbound and `memory` was allocated to its requirements.
        unsafe { device.bind_buffer_memory(buffer, memory, 0) }.map_err(describe)?;
        Ok(StorageBuffer { buffer, memory })
    }

    /// Copies `bytes` to the start of a host-visible buffer.
    ///
    /// # Safety
    /// The buffer must have been created `HostVisible` from `device` with at least `bytes.len()` bytes, and no
    /// submitted work may be using it.
    pub unsafe fn upload(&self, device: &ash::Device, bytes: &[u8]) -> Result<(), String> {
        // SAFETY: the memory is host visible and not mapped (caller contract).
        let mapped = unsafe { device.map_memory(self.memory, 0, bytes.len() as u64, vk::MemoryMapFlags::empty()) }
            .map_err(describe)?;
        // SAFETY: `mapped` points to `bytes.len()` writable bytes that do not overlap `bytes`.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped.cast::<u8>(), bytes.len()) };
        // SAFETY: the memory was mapped above and the coherent memory needs no flush.
        unsafe { device.unmap_memory(self.memory) };
        Ok(())
    }

    /// # Safety
    /// No recorded work may still use the buffer; `device` must be the one it was created from.
    pub unsafe fn destroy(&self, device: &ash::Device) {
        // SAFETY: created from `device`, unused by recorded work (caller contract).
        unsafe { device.destroy_buffer(self.buffer, None) };
        // SAFETY: allocated from `device`; its buffer is destroyed.
        unsafe { device.free_memory(self.memory, None) };
    }
}

pub(crate) struct StorageImage {
    pub image: vk::Image,
    pub view: vk::ImageView,
    memory: vk::DeviceMemory,
}

impl StorageImage {
    /// # Safety
    /// `device` must be live and `memory_properties` must belong to its physical device.
    pub unsafe fn create(
        device: &ash::Device,
        memory_properties: &vk::PhysicalDeviceMemoryProperties,
        extent: vk::Extent2D,
        format: vk::Format,
        extra_usage: vk::ImageUsageFlags,
    ) -> Result<StorageImage, String> {
        // SAFETY: `device` is live (caller contract); the create info is a valid local.
        let image = unsafe {
            device.create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(format)
                    .extent(vk::Extent3D {
                        width: extent.width,
                        height: extent.height,
                        depth: 1,
                    })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(vk::ImageUsageFlags::STORAGE | extra_usage)
                    .initial_layout(vk::ImageLayout::UNDEFINED),
                None,
            )
        }
        .map_err(describe)?;
        // SAFETY: `image` was just created from `device`.
        let requirements = unsafe { device.get_image_memory_requirements(image) };
        // SAFETY: `device` and `memory_properties` belong to the same live device (caller contract).
        let memory = unsafe { allocate(device, memory_properties, requirements, Placement::DeviceLocal) }?;
        // SAFETY: the image is unbound and `memory` was allocated to its requirements.
        unsafe { device.bind_image_memory(image, memory, 0) }.map_err(describe)?;
        // SAFETY: `image` is a live image of `device` with the view's format and one mip level.
        let view = unsafe {
            device.create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(format)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    ),
                None,
            )
        }
        .map_err(describe)?;
        Ok(StorageImage { image, view, memory })
    }

    /// # Safety
    /// No recorded work may still use the image; `device` must be the one it was created from.
    pub unsafe fn destroy(&self, device: &ash::Device) {
        // SAFETY: created from `device`, unused by recorded work (caller contract).
        unsafe { device.destroy_image_view(self.view, None) };
        // SAFETY: created from `device`; its view is destroyed.
        unsafe { device.destroy_image(self.image, None) };
        // SAFETY: allocated from `device`; its image is destroyed.
        unsafe { device.free_memory(self.memory, None) };
    }
}

/// Makes the writes of the previous compute dispatches visible to the next ones.
///
/// # Safety
/// `command_buffer` must be in the recording state on `device`.
pub(crate) unsafe fn compute_barrier(device: &ash::Device, command_buffer: vk::CommandBuffer) {
    let written = vk::MemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::SHADER_WRITE)
        .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
    // SAFETY: recording state (caller contract); a memory barrier references no resources.
    unsafe {
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::DependencyFlags::empty(),
            &[written],
            &[],
            &[],
        );
    }
}

/// Binds the pipeline and its set, pushes the constants and dispatches `groups` workgroups.
///
/// # Safety
/// `command_buffer` must be in the recording state on `device`; the pipeline, layout and set must belong to it and match.
pub(crate) unsafe fn dispatch(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    pipeline: vk::Pipeline,
    layout: vk::PipelineLayout,
    set: vk::DescriptorSet,
    push: &[u8],
    groups: [u32; 3],
) {
    // SAFETY: recording state (caller contract); the pipeline was created from `device`.
    unsafe { device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, pipeline) };
    // SAFETY: recording state; the set was allocated for this pipeline layout's set layout.
    unsafe {
        device.cmd_bind_descriptor_sets(command_buffer, vk::PipelineBindPoint::COMPUTE, layout, 0, &[set], &[]);
    }
    // SAFETY: recording state; `push` is the params struct whose size the layout's push range was built from.
    unsafe { device.cmd_push_constants(command_buffer, layout, vk::ShaderStageFlags::COMPUTE, 0, push) };
    // SAFETY: recording state; the compute pipeline and its descriptor set are bound above.
    unsafe { device.cmd_dispatch(command_buffer, groups[0], groups[1], groups[2]) };
}

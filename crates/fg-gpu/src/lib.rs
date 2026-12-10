//! Vulkan compute passes of the frame generator.
//!
//! This crate knows nothing about games, swapchains or layers. It takes the previous and
//! current frame, the game's velocity and the presented frame, and writes the frame at time
//! `t` into an output image, so the benchmark runner and the layer can both drive it.

use ash::vk;
use std::io::Cursor;

const SCATTER_SPIRV: &[u8] = include_bytes!("../shaders/scatter.spv");
const RESOLVE_SPIRV: &[u8] = include_bytes!("../shaders/resolve.spv");
const INTERPOLATE_SPIRV: &[u8] = include_bytes!("../shaders/interpolate.spv");

const PASSES: usize = 3;

const WORKGROUP: u32 = 8;

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub edge_threshold: f32,
    pub edge_consistency: f32,
    pub leak_threshold: f32,
    pub far_tolerance: f32,
    pub consistency_low: f32,
    pub consistency_high: f32,
    pub hud_threshold: f32,
    pub occlusion_low: f32,
    pub occlusion_high: f32,
    /// Runs only the first `passes` compute passes; for timing each pass in the benchmark.
    pub passes: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            edge_threshold: 0.15,
            edge_consistency: 0.10,
            leak_threshold: 0.30,
            far_tolerance: 0.15,
            consistency_low: 0.03,
            consistency_high: 0.12,
            hud_threshold: 0.05,
            occlusion_low: 0.10,
            occlusion_high: 0.30,
            passes: PASSES,
        }
    }
}

/// Views must be in `SHADER_READ_ONLY_OPTIMAL`, except `output` (`GENERAL`) and the depth
/// views (`depth_layout`).
#[derive(Clone, Copy)]
pub struct Inputs {
    pub previous: vk::ImageView,
    pub current: vk::ImageView,
    pub velocity: vk::ImageView,
    pub presented: vk::ImageView,
    pub depth_previous: vk::ImageView,
    pub depth_current: vk::ImageView,
    pub depth_layout: vk::ImageLayout,
    pub output: vk::ImageView,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ScatterParams {
    size: [i32; 2],
    t: f32,
    edge_threshold: f32,
    edge_consistency: f32,
    occlusion_low: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ResolveParams {
    size: [i32; 2],
    leak_threshold: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InterpolateParams {
    size: [i32; 2],
    t: f32,
    consistency_low: f32,
    consistency_high: f32,
    hud_threshold: f32,
    occlusion_low: f32,
    occlusion_high: f32,
    far_tolerance: f32,
}

pub struct FrameGen {
    extent: vk::Extent2D,
    samplers: [vk::Sampler; 2],
    set_layouts: [vk::DescriptorSetLayout; PASSES],
    pipeline_layouts: [vk::PipelineLayout; PASSES],
    modules: [vk::ShaderModule; PASSES],
    pipelines: [vk::Pipeline; PASSES],
    pool: vk::DescriptorPool,
    sets: [vk::DescriptorSet; PASSES],
    key_buffer: vk::Buffer,
    key_memory: vk::DeviceMemory,
    resolved_image: vk::Image,
    resolved_memory: vk::DeviceMemory,
    resolved_view: vk::ImageView,
}

fn binding<'a>(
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

fn write<'a>(
    set: vk::DescriptorSet,
    binding: u32,
    kind: vk::DescriptorType,
    info: &'a [vk::DescriptorImageInfo],
) -> vk::WriteDescriptorSet<'a> {
    vk::WriteDescriptorSet::default().dst_set(set).dst_binding(binding).descriptor_type(kind).image_info(info)
}

fn write_buffer<'a>(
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

fn describe(error: vk::Result) -> String {
    format!("{error:?}")
}

fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts(value as *const T as *const u8, std::mem::size_of::<T>()) }
}

unsafe fn allocate_device_local(
    device: &ash::Device,
    memory_properties: &vk::PhysicalDeviceMemoryProperties,
    requirements: vk::MemoryRequirements,
) -> Result<vk::DeviceMemory, String> {
    let memory_type = (0..memory_properties.memory_type_count)
        .find(|&candidate| {
            requirements.memory_type_bits & (1 << candidate) != 0
                && memory_properties.memory_types[candidate as usize]
                    .property_flags
                    .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
        })
        .ok_or("no device local memory")?;
    device
        .allocate_memory(
            &vk::MemoryAllocateInfo::default().allocation_size(requirements.size).memory_type_index(memory_type),
            None,
        )
        .map_err(describe)
}

impl FrameGen {
    pub unsafe fn new(
        device: &ash::Device,
        memory_properties: &vk::PhysicalDeviceMemoryProperties,
        extent: vk::Extent2D,
    ) -> Result<FrameGen, String> {
        if (extent.width as u64) * (extent.height as u64) >= 1 << 20 {
            return Err(format!("{}x{} does not fit the 20-bit pixel index of the scatter key", extent.width, extent.height));
        }
        let sampler = |filter: vk::Filter| {
            device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(filter)
                        .min_filter(filter)
                        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                    None,
                )
                .map_err(describe)
        };
        let linear = sampler(vk::Filter::LINEAR)?;
        let nearest = sampler(vk::Filter::NEAREST)?;

        let scatter_samplers = [linear, nearest, nearest, nearest, nearest];
        let resolve_samplers = [nearest, nearest, nearest];
        let interpolate_samplers = [linear, linear, nearest, nearest, nearest, nearest, nearest];
        let sampled = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
        let storage = vk::DescriptorType::STORAGE_IMAGE;
        let buffer = vk::DescriptorType::STORAGE_BUFFER;
        let scatter_bindings = [
            binding(0, sampled, Some(&scatter_samplers)),
            binding(1, sampled, Some(&scatter_samplers)),
            binding(2, sampled, Some(&scatter_samplers)),
            binding(3, sampled, Some(&scatter_samplers)),
            binding(4, sampled, Some(&scatter_samplers)),
            binding(5, buffer, None),
        ];
        let resolve_bindings = [
            binding(0, buffer, None),
            binding(1, sampled, Some(&resolve_samplers)),
            binding(2, storage, None),
        ];
        let interpolate_bindings = [
            binding(0, sampled, Some(&interpolate_samplers)),
            binding(1, sampled, Some(&interpolate_samplers)),
            binding(2, sampled, Some(&interpolate_samplers)),
            binding(3, storage, None),
            binding(4, storage, None),
            binding(5, sampled, Some(&interpolate_samplers)),
            binding(6, sampled, Some(&interpolate_samplers)),
        ];
        let mut set_layouts = [vk::DescriptorSetLayout::null(); PASSES];
        for (index, bindings) in [&scatter_bindings[..], &resolve_bindings[..], &interpolate_bindings[..]].into_iter().enumerate() {
            set_layouts[index] = device
                .create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(bindings), None)
                .map_err(describe)?;
        }

        let push_sizes = [
            std::mem::size_of::<ScatterParams>(),
            std::mem::size_of::<ResolveParams>(),
            std::mem::size_of::<InterpolateParams>(),
        ];
        let mut pipeline_layouts = [vk::PipelineLayout::null(); PASSES];
        for index in 0..PASSES {
            let ranges = [vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
                .size(push_sizes[index] as u32)];
            let layouts = [set_layouts[index]];
            pipeline_layouts[index] = device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&ranges),
                    None,
                )
                .map_err(describe)?;
        }

        let mut modules = [vk::ShaderModule::null(); PASSES];
        for (index, spirv) in [SCATTER_SPIRV, RESOLVE_SPIRV, INTERPOLATE_SPIRV].into_iter().enumerate() {
            let code = ash::util::read_spv(&mut Cursor::new(spirv)).map_err(|error| error.to_string())?;
            modules[index] = device
                .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None)
                .map_err(describe)?;
        }

        let stages: Vec<_> = modules
            .iter()
            .map(|module| vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(*module).name(c"main"))
            .collect();
        let infos: Vec<_> = (0..PASSES)
            .map(|index| vk::ComputePipelineCreateInfo::default().stage(stages[index]).layout(pipeline_layouts[index]))
            .collect();
        let created = device
            .create_compute_pipelines(vk::PipelineCache::null(), &infos, None)
            .map_err(|(_, error)| describe(error))?;
        let pipelines = [created[0], created[1], created[2]];

        let pool_sizes = [
            vk::DescriptorPoolSize::default().ty(sampled).descriptor_count(12),
            vk::DescriptorPoolSize::default().ty(storage).descriptor_count(3),
            vk::DescriptorPoolSize::default().ty(buffer).descriptor_count(2),
        ];
        let pool = device
            .create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default().max_sets(PASSES as u32).pool_sizes(&pool_sizes),
                None,
            )
            .map_err(describe)?;
        let allocated = device
            .allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&set_layouts))
            .map_err(describe)?;
        let sets = [allocated[0], allocated[1], allocated[2]];

        let key_buffer = device
            .create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(extent.width as u64 * extent.height as u64 * 4)
                    .usage(vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST)
                    .sharing_mode(vk::SharingMode::EXCLUSIVE),
                None,
            )
            .map_err(describe)?;
        let key_memory = allocate_device_local(device, memory_properties, device.get_buffer_memory_requirements(key_buffer))?;
        device.bind_buffer_memory(key_buffer, key_memory, 0).map_err(describe)?;

        let resolved_image = device
            .create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(vk::Format::R32G32_UINT)
                    .extent(vk::Extent3D { width: extent.width, height: extent.height, depth: 1 })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(vk::ImageUsageFlags::STORAGE)
                    .initial_layout(vk::ImageLayout::UNDEFINED),
                None,
            )
            .map_err(describe)?;
        let resolved_memory =
            allocate_device_local(device, memory_properties, device.get_image_memory_requirements(resolved_image))?;
        device.bind_image_memory(resolved_image, resolved_memory, 0).map_err(describe)?;
        let resolved_view = device
            .create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(resolved_image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk::Format::R32G32_UINT)
                    .subresource_range(
                        vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1),
                    ),
                None,
            )
            .map_err(describe)?;

        Ok(FrameGen {
            extent,
            samplers: [linear, nearest],
            set_layouts,
            pipeline_layouts,
            modules,
            pipelines,
            pool,
            sets,
            key_buffer,
            key_memory,
            resolved_image,
            resolved_memory,
            resolved_view,
        })
    }

    pub unsafe fn bind(&self, device: &ash::Device, inputs: &Inputs) {
        let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        let general = vk::ImageLayout::GENERAL;
        let image = |view: vk::ImageView, layout: vk::ImageLayout| {
            [vk::DescriptorImageInfo::default().image_view(view).image_layout(layout)]
        };
        let previous = image(inputs.previous, read);
        let current = image(inputs.current, read);
        let velocity = image(inputs.velocity, read);
        let presented = image(inputs.presented, read);
        let resolved = image(self.resolved_view, general);
        let depth_previous = image(inputs.depth_previous, inputs.depth_layout);
        let depth_current = image(inputs.depth_current, inputs.depth_layout);
        let output = image(inputs.output, general);
        let keys = [vk::DescriptorBufferInfo::default().buffer(self.key_buffer).range(vk::WHOLE_SIZE)];
        let sampled = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
        let storage = vk::DescriptorType::STORAGE_IMAGE;
        let [scatter, resolve, interpolate] = self.sets;
        device.update_descriptor_sets(
            &[
                write(scatter, 0, sampled, &previous),
                write(scatter, 1, sampled, &current),
                write(scatter, 2, sampled, &velocity),
                write(scatter, 3, sampled, &depth_previous),
                write(scatter, 4, sampled, &depth_current),
                write_buffer(scatter, 5, &keys),
                write_buffer(resolve, 0, &keys),
                write(resolve, 1, sampled, &velocity),
                write(resolve, 2, storage, &resolved),
                write(interpolate, 0, sampled, &previous),
                write(interpolate, 1, sampled, &current),
                write(interpolate, 2, sampled, &presented),
                write(interpolate, 3, storage, &resolved),
                write(interpolate, 4, storage, &output),
                write(interpolate, 5, sampled, &depth_previous),
                write(interpolate, 6, sampled, &depth_current),
            ],
            &[],
        );
    }

    pub unsafe fn record(&self, device: &ash::Device, command_buffer: vk::CommandBuffer, t: f32, config: &Config) {
        let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let to_general = vk::ImageMemoryBarrier::default()
            .dst_access_mask(vk::AccessFlags::SHADER_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::GENERAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(self.resolved_image)
            .subresource_range(range);
        let before_clear = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE)
            .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE);
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::TRANSFER,
            vk::DependencyFlags::empty(),
            &[before_clear],
            &[],
            &[to_general],
        );
        device.cmd_fill_buffer(command_buffer, self.key_buffer, 0, vk::WHOLE_SIZE, 0);
        let cleared = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::DependencyFlags::empty(),
            &[cleared],
            &[],
            &[],
        );

        let size = [self.extent.width as i32, self.extent.height as i32];
        let groups = (self.extent.width.div_ceil(WORKGROUP), self.extent.height.div_ceil(WORKGROUP));
        let written = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
        let pass = |index: usize, push: &[u8]| {
            device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, self.pipelines[index]);
            device.cmd_bind_descriptor_sets(
                command_buffer, vk::PipelineBindPoint::COMPUTE, self.pipeline_layouts[index], 0, &[self.sets[index]], &[],
            );
            device.cmd_push_constants(command_buffer, self.pipeline_layouts[index], vk::ShaderStageFlags::COMPUTE, 0, push);
            device.cmd_dispatch(command_buffer, groups.0, groups.1, 1);
        };
        let between = || {
            device.cmd_pipeline_barrier(
                command_buffer,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[written],
                &[],
                &[],
            );
        };

        let scatter = ScatterParams {
            size,
            t,
            edge_threshold: config.edge_threshold,
            edge_consistency: config.edge_consistency,
            occlusion_low: config.occlusion_low,
        };
        pass(0, bytes_of(&scatter));
        between();
        if config.passes < 2 {
            return;
        }
        let resolve = ResolveParams { size, leak_threshold: config.leak_threshold };
        pass(1, bytes_of(&resolve));
        between();
        if config.passes < 3 {
            return;
        }
        let interpolate = InterpolateParams {
            size,
            t,
            consistency_low: config.consistency_low,
            consistency_high: config.consistency_high,
            hud_threshold: config.hud_threshold,
            occlusion_low: config.occlusion_low,
            occlusion_high: config.occlusion_high,
            far_tolerance: config.far_tolerance,
        };
        pass(2, bytes_of(&interpolate));
    }

    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        device.destroy_image_view(self.resolved_view, None);
        device.destroy_image(self.resolved_image, None);
        device.free_memory(self.resolved_memory, None);
        device.destroy_buffer(self.key_buffer, None);
        device.free_memory(self.key_memory, None);
        device.destroy_descriptor_pool(self.pool, None);
        for pipeline in self.pipelines {
            device.destroy_pipeline(pipeline, None);
        }
        for module in self.modules {
            device.destroy_shader_module(module, None);
        }
        for layout in self.pipeline_layouts {
            device.destroy_pipeline_layout(layout, None);
        }
        for layout in self.set_layouts {
            device.destroy_descriptor_set_layout(layout, None);
        }
        for sampler in self.samplers {
            device.destroy_sampler(sampler, None);
        }
    }
}

//! Vulkan compute passes of the frame generator.
//!
//! This crate knows nothing about games, swapchains or layers. It takes the previous and
//! current frame, the game's velocity and the presented frame, and writes the frame at time
//! `t` into an output image, so the benchmark runner and the layer can both drive it.

use ash::vk;
use std::io::Cursor;

const DILATE_SPIRV: &[u8] = include_bytes!("../shaders/dilate.spv");
const INTERPOLATE_SPIRV: &[u8] = include_bytes!("../shaders/interpolate.spv");

const WORKGROUP: u32 = 8;

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub radius: u32,
    pub consistency_low: f32,
    pub consistency_high: f32,
    pub hud_threshold: f32,
    pub occlusion_low: f32,
    pub occlusion_high: f32,
}

impl Default for Config {
    fn default() -> Self {
        Config { radius: 2, consistency_low: 0.03, consistency_high: 0.12, hud_threshold: 0.05, occlusion_low: 0.10, occlusion_high: 0.30 }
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
struct DilateParams {
    size: [i32; 2],
    radius: i32,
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
}

pub struct FrameGen {
    extent: vk::Extent2D,
    samplers: [vk::Sampler; 2],
    set_layouts: [vk::DescriptorSetLayout; 2],
    pipeline_layouts: [vk::PipelineLayout; 2],
    modules: [vk::ShaderModule; 2],
    pipelines: [vk::Pipeline; 2],
    pool: vk::DescriptorPool,
    sets: [vk::DescriptorSet; 2],
    flow_image: vk::Image,
    flow_memory: vk::DeviceMemory,
    flow_view: vk::ImageView,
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

fn describe(error: vk::Result) -> String {
    format!("{error:?}")
}

fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts(value as *const T as *const u8, std::mem::size_of::<T>()) }
}

impl FrameGen {
    pub unsafe fn new(
        device: &ash::Device,
        memory_properties: &vk::PhysicalDeviceMemoryProperties,
        extent: vk::Extent2D,
    ) -> Result<FrameGen, String> {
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

        let dilate_samplers = [nearest, nearest, nearest];
        let interpolate_samplers = [linear, linear, nearest, nearest, nearest, nearest, nearest];
        let sampled = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
        let storage = vk::DescriptorType::STORAGE_IMAGE;
        let dilate_bindings = [
            binding(0, sampled, Some(&dilate_samplers)),
            binding(1, sampled, Some(&dilate_samplers)),
            binding(2, storage, None),
        ];
        let interpolate_bindings = [
            binding(0, sampled, Some(&interpolate_samplers)),
            binding(1, sampled, Some(&interpolate_samplers)),
            binding(2, sampled, Some(&interpolate_samplers)),
            binding(3, sampled, Some(&interpolate_samplers)),
            binding(4, storage, None),
            binding(5, sampled, Some(&interpolate_samplers)),
            binding(6, sampled, Some(&interpolate_samplers)),
        ];
        let set_layouts = [
            device
                .create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&dilate_bindings), None)
                .map_err(describe)?,
            device
                .create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&interpolate_bindings), None)
                .map_err(describe)?,
        ];

        let push_sizes = [std::mem::size_of::<DilateParams>(), std::mem::size_of::<InterpolateParams>()];
        let mut pipeline_layouts = [vk::PipelineLayout::null(); 2];
        for index in 0..2 {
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

        let mut modules = [vk::ShaderModule::null(); 2];
        for (index, spirv) in [DILATE_SPIRV, INTERPOLATE_SPIRV].into_iter().enumerate() {
            let code = ash::util::read_spv(&mut Cursor::new(spirv)).map_err(|error| error.to_string())?;
            modules[index] = device
                .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None)
                .map_err(describe)?;
        }

        let dilate_stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(modules[0])
            .name(c"main");
        let interpolate_stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(modules[1])
            .name(c"main");
        let created = device
            .create_compute_pipelines(
                vk::PipelineCache::null(),
                &[
                    vk::ComputePipelineCreateInfo::default().stage(dilate_stage).layout(pipeline_layouts[0]),
                    vk::ComputePipelineCreateInfo::default().stage(interpolate_stage).layout(pipeline_layouts[1]),
                ],
                None,
            )
            .map_err(|(_, error)| describe(error))?;
        let pipelines = [created[0], created[1]];

        let pool_sizes = [
            vk::DescriptorPoolSize::default().ty(sampled).descriptor_count(12),
            vk::DescriptorPoolSize::default().ty(storage).descriptor_count(2),
        ];
        let pool = device
            .create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default().max_sets(2).pool_sizes(&pool_sizes),
                None,
            )
            .map_err(describe)?;
        let allocated = device
            .allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&set_layouts))
            .map_err(describe)?;
        let sets = [allocated[0], allocated[1]];

        let flow_extent = vk::Extent3D { width: extent.width, height: extent.height, depth: 1 };
        let flow_image = device
            .create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(vk::Format::R16G16_SFLOAT)
                    .extent(flow_extent)
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .tiling(vk::ImageTiling::OPTIMAL)
                    .usage(vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED)
                    .initial_layout(vk::ImageLayout::UNDEFINED),
                None,
            )
            .map_err(describe)?;
        let requirements = device.get_image_memory_requirements(flow_image);
        let memory_type = (0..memory_properties.memory_type_count)
            .find(|&candidate| {
                requirements.memory_type_bits & (1 << candidate) != 0
                    && memory_properties.memory_types[candidate as usize]
                        .property_flags
                        .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
            })
            .ok_or("no device local memory")?;
        let flow_memory = device
            .allocate_memory(
                &vk::MemoryAllocateInfo::default().allocation_size(requirements.size).memory_type_index(memory_type),
                None,
            )
            .map_err(describe)?;
        device.bind_image_memory(flow_image, flow_memory, 0).map_err(describe)?;
        let flow_view = device
            .create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(flow_image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk::Format::R16G16_SFLOAT)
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
            flow_image,
            flow_memory,
            flow_view,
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
        let flow_storage = image(self.flow_view, general);
        let flow_sampled = image(self.flow_view, general);
        let depth_previous = image(inputs.depth_previous, inputs.depth_layout);
        let depth_current = image(inputs.depth_current, inputs.depth_layout);
        let output = image(inputs.output, general);
        let sampled = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
        let storage = vk::DescriptorType::STORAGE_IMAGE;
        let [dilate, interpolate] = self.sets;
        device.update_descriptor_sets(
            &[
                write(dilate, 0, sampled, &velocity),
                write(dilate, 1, sampled, &depth_current),
                write(dilate, 2, storage, &flow_storage),
                write(interpolate, 0, sampled, &previous),
                write(interpolate, 1, sampled, &current),
                write(interpolate, 2, sampled, &presented),
                write(interpolate, 3, sampled, &flow_sampled),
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
            .image(self.flow_image)
            .subresource_range(range);
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[to_general],
        );

        let size = [self.extent.width as i32, self.extent.height as i32];
        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, self.pipelines[0]);
        device.cmd_bind_descriptor_sets(
            command_buffer, vk::PipelineBindPoint::COMPUTE, self.pipeline_layouts[0], 0, &[self.sets[0]], &[],
        );
        let dilate = DilateParams { size, radius: config.radius as i32 };
        device.cmd_push_constants(command_buffer, self.pipeline_layouts[0], vk::ShaderStageFlags::COMPUTE, 0, bytes_of(&dilate));
        device.cmd_dispatch(command_buffer, self.extent.width.div_ceil(WORKGROUP), self.extent.height.div_ceil(WORKGROUP), 1);

        let written = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ);
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::DependencyFlags::empty(),
            &[written],
            &[],
            &[],
        );

        device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, self.pipelines[1]);
        device.cmd_bind_descriptor_sets(
            command_buffer, vk::PipelineBindPoint::COMPUTE, self.pipeline_layouts[1], 0, &[self.sets[1]], &[],
        );
        let interpolate = InterpolateParams {
            size,
            t,
            consistency_low: config.consistency_low,
            consistency_high: config.consistency_high,
            hud_threshold: config.hud_threshold,
            occlusion_low: config.occlusion_low,
            occlusion_high: config.occlusion_high,
        };
        device.cmd_push_constants(command_buffer, self.pipeline_layouts[1], vk::ShaderStageFlags::COMPUTE, 0, bytes_of(&interpolate));
        device.cmd_dispatch(command_buffer, self.extent.width.div_ceil(WORKGROUP), self.extent.height.div_ceil(WORKGROUP), 1);
    }

    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        device.destroy_image_view(self.flow_view, None);
        device.destroy_image(self.flow_image, None);
        device.free_memory(self.flow_memory, None);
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

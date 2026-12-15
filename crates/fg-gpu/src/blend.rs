//! The learned blend: replaces the last pass of the generator with four stages.
//!
//! The interpolation pass writes the generated frame, the flow and the network input per 8 x 8 cell, three
//! convolutions at cell resolution turn that into logits per candidate, and the apply pass weighs the previous tap,
//! the current tap and the generated frame per pixel before the shared border, vignette and HUD steps. All memory is
//! created once; recording allocates nothing on the device.

use crate::blend_weights::{BlendWeights, ConvolutionLayer, FEATURE_STRIDE};
use crate::resources::{
    binding, buffer_info, bytes_of, compute_barrier, describe, dispatch, write, write_buffer, Placement, StorageBuffer,
    StorageImage,
};
use crate::{Inputs, InterpolateParams, WORKGROUP};
use ash::vk;
use std::io::Cursor;

const INTERPOLATE_SPIRV: &[u8] = include_bytes!("../shaders/interpolate_learned.spv");
const CONVOLUTION_SPIRV: &[u8] = include_bytes!("../shaders/blend_conv.spv");
const APPLY_SPIRV: &[u8] = include_bytes!("../shaders/blend_apply.spv");

pub(crate) const STAGE_COUNT: usize = 5;
const STAGES: usize = 3;
const INTERPOLATE: usize = 0;
const CONVOLUTION: usize = 1;
const APPLY: usize = 2;
const PIPELINES: usize = 5;
const FIRST_CONVOLUTION_PIPELINE: usize = 1;
const APPLY_PIPELINE: usize = 4;
const LAYERS: usize = 3;
const FLOAT_BYTES: u64 = 4;
const HIDDEN_BUFFERS: usize = 2;
const SETS_PER_SLOT: u32 = 5;
const SAMPLED_PER_SLOT: u32 = 10;
const STORAGE_IMAGES_PER_SLOT: u32 = 10;
const BUFFERS_PER_SLOT: u32 = 10;

#[repr(C)]
#[derive(Clone, Copy)]
struct ConvolutionParams {
    cells: [i32; 2],
    weight_offset: i32,
}

/// Compile-time shape of one convolution pipeline (specialization constants of `blend_conv.comp`).
#[derive(Clone, Copy)]
struct ConvolutionShape {
    inputs: i32,
    outputs: i32,
    rectify: i32,
    write_image: i32,
    /// Threads along z: each computes four output channels (one for the image layer, which has three).
    groups_of_four: u32,
}

struct BlendSlot {
    generated: StorageImage,
    flow: StorageImage,
    features: StorageBuffer,
    hidden: [StorageBuffer; HIDDEN_BUFFERS],
    logits: StorageImage,
    interpolate_set: vk::DescriptorSet,
    convolution_sets: [vk::DescriptorSet; LAYERS],
    apply_set: vk::DescriptorSet,
}

pub(crate) struct Blend {
    cells: [u32; 2],
    convolutions: [ConvolutionParams; LAYERS],
    shapes: [ConvolutionShape; LAYERS],
    set_layouts: [vk::DescriptorSetLayout; STAGES],
    pipeline_layouts: [vk::PipelineLayout; STAGES],
    modules: [vk::ShaderModule; STAGES],
    pipelines: [vk::Pipeline; PIPELINES],
    pool: vk::DescriptorPool,
    weights: StorageBuffer,
    slots: Vec<BlendSlot>,
}

fn to_i32(value: u32) -> Result<i32, String> {
    i32::try_from(value).map_err(|error| error.to_string())
}

/// Input channels as the shaders see them: the first layer reads the network input padded to `FEATURE_STRIDE`.
fn padded_inputs(index: usize, layer: &ConvolutionLayer) -> u32 {
    if index == 0 {
        FEATURE_STRIDE
    } else {
        layer.inputs
    }
}

/// The layers' kernels and biases as float arrays; the first kernel gets a zero weight for the padding channel.
fn padded_layers(weights: &BlendWeights) -> Vec<Vec<f32>> {
    weights
        .layers
        .iter()
        .enumerate()
        .map(|(index, layer)| {
            let inputs = layer.inputs as usize;
            let kernel_length = layer.outputs as usize * 9 * inputs;
            let (kernel, bias) = layer.values.split_at(kernel_length);
            let padding = padded_inputs(index, layer) as usize - inputs;
            let mut values: Vec<f32> = kernel
                .chunks(inputs)
                .flat_map(|taps| taps.iter().copied().chain(std::iter::repeat_n(0.0, padding)))
                .collect();
            values.extend_from_slice(bias);
            values
        })
        .collect()
}

type ConvolutionPlan = ([ConvolutionParams; LAYERS], [ConvolutionShape; LAYERS]);

fn convolution_plan(weights: &BlendWeights, cells: [u32; 2]) -> Result<ConvolutionPlan, String> {
    let cells = [to_i32(cells[0])?, to_i32(cells[1])?];
    let padded = padded_layers(weights);
    let mut offset = 0;
    let mut params = [ConvolutionParams {
        cells,
        weight_offset: 0,
    }; LAYERS];
    let mut shapes = [ConvolutionShape {
        inputs: 0,
        outputs: 0,
        rectify: 0,
        write_image: 0,
        groups_of_four: 1,
    }; LAYERS];
    for (index, (layer, values)) in weights.layers.iter().zip(&padded).enumerate() {
        params[index].weight_offset = offset;
        shapes[index] = ConvolutionShape {
            inputs: to_i32(padded_inputs(index, layer))?,
            outputs: to_i32(layer.outputs)?,
            rectify: i32::from(index + 1 < LAYERS),
            write_image: i32::from(index + 1 == LAYERS),
            groups_of_four: layer.outputs.div_ceil(4),
        };
        offset += i32::try_from(values.len()).map_err(|error| error.to_string())?;
    }
    Ok((params, shapes))
}

unsafe fn set_layout(
    device: &ash::Device,
    bindings: &[vk::DescriptorSetLayoutBinding],
) -> Result<vk::DescriptorSetLayout, String> {
    // SAFETY: `device` is live (caller contract); `bindings` and the samplers they reference outlive the call.
    unsafe {
        device.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(bindings), None)
    }
    .map_err(describe)
}

unsafe fn device_buffer(
    device: &ash::Device,
    memory_properties: &vk::PhysicalDeviceMemoryProperties,
    floats: u64,
) -> Result<StorageBuffer, String> {
    // SAFETY: `device` and `memory_properties` belong to the same live device (caller contract).
    unsafe {
        StorageBuffer::create(
            device,
            memory_properties,
            floats * FLOAT_BYTES,
            vk::BufferUsageFlags::empty(),
            Placement::DeviceLocal,
        )
    }
}

struct Stages {
    layouts: [vk::PipelineLayout; STAGES],
    modules: [vk::ShaderModule; STAGES],
    pipelines: [vk::Pipeline; PIPELINES],
}

unsafe fn create_set_layouts(
    device: &ash::Device,
    samplers: [vk::Sampler; 2],
) -> Result<[vk::DescriptorSetLayout; STAGES], String> {
    let [linear, nearest] = samplers;
    let sampled = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
    let storage = vk::DescriptorType::STORAGE_IMAGE;
    let buffer = vk::DescriptorType::STORAGE_BUFFER;
    let interpolate_samplers = [linear, linear, nearest, nearest, nearest, nearest, nearest, nearest];
    let apply_samplers = [linear, linear, nearest, nearest, nearest, nearest, linear];
    let interpolate_bindings = [
        binding(0, sampled, Some(&interpolate_samplers)),
        binding(1, sampled, Some(&interpolate_samplers)),
        binding(2, sampled, Some(&interpolate_samplers)),
        binding(3, storage, None),
        binding(4, storage, None),
        binding(5, sampled, Some(&interpolate_samplers)),
        binding(6, sampled, Some(&interpolate_samplers)),
        binding(7, sampled, Some(&interpolate_samplers)),
        binding(8, storage, None),
        binding(9, storage, None),
        binding(10, buffer, None),
    ];
    let convolution_bindings = [
        binding(0, buffer, None),
        binding(1, buffer, None),
        binding(2, buffer, None),
        binding(3, storage, None),
    ];
    let apply_bindings = [
        binding(0, sampled, Some(&apply_samplers)),
        binding(1, sampled, Some(&apply_samplers)),
        binding(2, sampled, Some(&apply_samplers)),
        binding(3, storage, None),
        binding(4, storage, None),
        binding(5, storage, None),
        binding(6, sampled, Some(&apply_samplers)),
    ];
    // SAFETY: `device` is live (caller contract); the bindings and samplers outlive the call.
    let interpolate_layout = unsafe { set_layout(device, &interpolate_bindings) }?;
    // SAFETY: as above.
    let convolution_layout = unsafe { set_layout(device, &convolution_bindings) }?;
    // SAFETY: as above.
    let apply_layout = unsafe { set_layout(device, &apply_bindings) }?;
    let set_layouts = [interpolate_layout, convolution_layout, apply_layout];
    Ok(set_layouts)
}

unsafe fn create_stages(
    device: &ash::Device,
    set_layouts: [vk::DescriptorSetLayout; STAGES],
    shapes: &[ConvolutionShape; LAYERS],
) -> Result<Stages, String> {
    let push_sizes = [
        std::mem::size_of::<InterpolateParams>(),
        std::mem::size_of::<ConvolutionParams>(),
        std::mem::size_of::<InterpolateParams>(),
    ];
    let mut pipeline_layouts = [vk::PipelineLayout::null(); STAGES];
    for index in 0..STAGES {
        let ranges = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .size(u32::try_from(push_sizes[index]).map_err(|error| error.to_string())?)];
        let layouts = [set_layouts[index]];
        // SAFETY: `device` is live; `layouts` holds a set layout created above and `ranges` is a valid local.
        pipeline_layouts[index] = unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&layouts)
                    .push_constant_ranges(&ranges),
                None,
            )
        }
        .map_err(describe)?;
    }
    let mut modules = [vk::ShaderModule::null(); STAGES];
    for (index, spirv) in [INTERPOLATE_SPIRV, CONVOLUTION_SPIRV, APPLY_SPIRV]
        .into_iter()
        .enumerate()
    {
        let code = ash::util::read_spv(&mut Cursor::new(spirv)).map_err(|error| error.to_string())?;
        // SAFETY: `code` is SPIR-V words from `read_spv` of an embedded shader and outlives the call.
        modules[index] =
            unsafe { device.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None) }
                .map_err(describe)?;
    }
    let entries: Vec<vk::SpecializationMapEntry> = (0..4u32)
        .map(|id| {
            vk::SpecializationMapEntry::default()
                .constant_id(id)
                .offset(id * 4)
                .size(4)
        })
        .collect();
    let constants: Vec<Vec<u8>> = shapes
        .iter()
        .map(|shape| {
            [shape.inputs, shape.outputs, shape.rectify, shape.write_image]
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect()
        })
        .collect();
    let specializations: Vec<vk::SpecializationInfo> = constants
        .iter()
        .map(|data| vk::SpecializationInfo::default().map_entries(&entries).data(data))
        .collect();
    let stage = |module: vk::ShaderModule| {
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(module)
            .name(c"main")
    };
    let mut infos = vec![vk::ComputePipelineCreateInfo::default()
        .stage(stage(modules[INTERPOLATE]))
        .layout(pipeline_layouts[INTERPOLATE])];
    for specialization in &specializations {
        infos.push(
            vk::ComputePipelineCreateInfo::default()
                .stage(stage(modules[CONVOLUTION]).specialization_info(specialization))
                .layout(pipeline_layouts[CONVOLUTION]),
        );
    }
    infos.push(
        vk::ComputePipelineCreateInfo::default()
            .stage(stage(modules[APPLY]))
            .layout(pipeline_layouts[APPLY]),
    );
    // SAFETY: each info references a module, pipeline layout and specialization data created or held above.
    let created = unsafe { device.create_compute_pipelines(vk::PipelineCache::null(), &infos, None) }
        .map_err(|(_, error)| describe(error))?;
    let [interpolate_pipeline, first, second, third, apply_pipeline] = created[..] else {
        return Err(format!("{} pipelines created, {PIPELINES} expected", created.len()));
    };
    let pipelines = [interpolate_pipeline, first, second, third, apply_pipeline];

    Ok(Stages {
        layouts: pipeline_layouts,
        modules,
        pipelines,
    })
}

unsafe fn create_pool(device: &ash::Device, slots: usize) -> Result<vk::DescriptorPool, String> {
    let sampled = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
    let storage = vk::DescriptorType::STORAGE_IMAGE;
    let buffer = vk::DescriptorType::STORAGE_BUFFER;
    let count = u32::try_from(slots).map_err(|error| error.to_string())?;
    let pool_sizes = [
        vk::DescriptorPoolSize::default()
            .ty(sampled)
            .descriptor_count(SAMPLED_PER_SLOT * count),
        vk::DescriptorPoolSize::default()
            .ty(storage)
            .descriptor_count(STORAGE_IMAGES_PER_SLOT * count),
        vk::DescriptorPoolSize::default()
            .ty(buffer)
            .descriptor_count(BUFFERS_PER_SLOT * count),
    ];
    // SAFETY: `device` is live; `pool_sizes` is a valid local.
    unsafe {
        device.create_descriptor_pool(
            &vk::DescriptorPoolCreateInfo::default()
                .max_sets(SETS_PER_SLOT * count)
                .pool_sizes(&pool_sizes),
            None,
        )
    }
    .map_err(describe)
}

impl Blend {
    /// # Safety
    /// `device` must be live with `memory_properties` of its physical device; `samplers` are `[linear, nearest]`
    /// samplers of `device` that outlive the object.
    pub unsafe fn new(
        device: &ash::Device,
        memory_properties: &vk::PhysicalDeviceMemoryProperties,
        extent: vk::Extent2D,
        slots: usize,
        samplers: [vk::Sampler; 2],
        weights: &BlendWeights,
    ) -> Result<Blend, String> {
        if !extent.width.is_multiple_of(WORKGROUP) || !extent.height.is_multiple_of(WORKGROUP) {
            return Err(format!(
                "{}x{} is not a multiple of {WORKGROUP}, which the learned blend needs",
                extent.width, extent.height
            ));
        }
        let cells = [extent.width / WORKGROUP, extent.height / WORKGROUP];
        let (convolutions, shapes) = convolution_plan(weights, cells)?;
        // SAFETY: `device` is live and `samplers` belong to it (caller contract).
        let set_layouts = unsafe { create_set_layouts(device, samplers) }?;
        // SAFETY: `device` is live (caller contract); `set_layouts` were created above.
        let stages = unsafe { create_stages(device, set_layouts, &shapes) }?;
        // SAFETY: `device` is live (caller contract).
        let pool = unsafe { create_pool(device, slots) }?;

        let float_bytes: Vec<u8> = padded_layers(weights)
            .iter()
            .flat_map(|values| values.iter().flat_map(|value| value.to_le_bytes()))
            .collect();
        // SAFETY: `device` and `memory_properties` belong to the same live device (caller contract).
        let weights_buffer = unsafe {
            StorageBuffer::create(
                device,
                memory_properties,
                float_bytes.len() as u64,
                vk::BufferUsageFlags::empty(),
                Placement::HostVisible,
            )
        }?;
        // SAFETY: the buffer is host visible, unmapped, as large as `float_bytes`, and not yet used by any work.
        unsafe { weights_buffer.upload(device, &float_bytes) }?;

        let mut blend = Blend {
            cells,
            convolutions,
            shapes,
            set_layouts,
            pipeline_layouts: stages.layouts,
            modules: stages.modules,
            pipelines: stages.pipelines,
            pool,
            weights: weights_buffer,
            slots: Vec::with_capacity(slots),
        };
        for _ in 0..slots {
            // SAFETY: `device` and `memory_properties` belong to the same live device (caller contract).
            let slot = unsafe { blend.create_slot(device, memory_properties, extent) }?;
            blend.slots.push(slot);
        }
        Ok(blend)
    }

    unsafe fn create_slot(
        &self,
        device: &ash::Device,
        memory_properties: &vk::PhysicalDeviceMemoryProperties,
        extent: vk::Extent2D,
    ) -> Result<BlendSlot, String> {
        let cell_count = u64::from(self.cells[0]) * u64::from(self.cells[1]);
        let hidden_channels = |layer: usize| u64::try_from(self.shapes[layer].outputs).unwrap_or(0);
        let layouts = [
            self.set_layouts[INTERPOLATE],
            self.set_layouts[CONVOLUTION],
            self.set_layouts[CONVOLUTION],
            self.set_layouts[CONVOLUTION],
            self.set_layouts[APPLY],
        ];
        // SAFETY: `pool` was created with room for SETS_PER_SLOT sets per slot and these are its layouts.
        let sets = unsafe {
            device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(self.pool)
                    .set_layouts(&layouts),
            )
        }
        .map_err(describe)?;
        // SAFETY: `device` and `memory_properties` belong to the same live device (caller contract).
        let generated = unsafe {
            StorageImage::create(
                device,
                memory_properties,
                extent,
                vk::Format::R8G8B8A8_UNORM,
                vk::ImageUsageFlags::empty(),
            )
        }?;
        // SAFETY: as above.
        let flow = unsafe {
            StorageImage::create(
                device,
                memory_properties,
                extent,
                vk::Format::R32_UINT,
                vk::ImageUsageFlags::empty(),
            )
        }?;
        // SAFETY: as above.
        let features = unsafe { device_buffer(device, memory_properties, cell_count * u64::from(FEATURE_STRIDE)) }?;
        // SAFETY: as above.
        let first = unsafe { device_buffer(device, memory_properties, cell_count * hidden_channels(0)) }?;
        // SAFETY: as above.
        let second = unsafe { device_buffer(device, memory_properties, cell_count * hidden_channels(1)) }?;
        let cell_extent = vk::Extent2D {
            width: self.cells[0],
            height: self.cells[1],
        };
        // SAFETY: as above.
        let logits = unsafe {
            StorageImage::create(
                device,
                memory_properties,
                cell_extent,
                vk::Format::R16G16B16A16_SFLOAT,
                vk::ImageUsageFlags::SAMPLED,
            )
        }?;
        Ok(BlendSlot {
            generated,
            flow,
            features,
            hidden: [first, second],
            logits,
            interpolate_set: sets[0],
            convolution_sets: [sets[1], sets[2], sets[3]],
            apply_set: sets[4],
        })
    }

    /// The images that must be in `GENERAL` layout before recording.
    pub fn images(&self) -> impl Iterator<Item = vk::Image> + '_ {
        self.slots
            .iter()
            .flat_map(|slot| [slot.generated.image, slot.flow.image])
    }

    /// # Safety
    /// `device` must be the device the object was created with; `resolved` has one view per slot; the images in
    /// `inputs` must stay alive while it is bound.
    pub unsafe fn bind(&self, device: &ash::Device, inputs: &Inputs, resolved: &[vk::ImageView]) {
        let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        let general = vk::ImageLayout::GENERAL;
        let image = |view: vk::ImageView, layout: vk::ImageLayout| {
            [vk::DescriptorImageInfo::default().image_view(view).image_layout(layout)]
        };
        let previous = image(inputs.previous, read);
        let current = image(inputs.current, read);
        let velocity = image(inputs.velocity, read);
        let presented = image(inputs.presented, read);
        let depth_previous = image(inputs.depth_previous, inputs.depth_layout);
        let depth_current = image(inputs.depth_current, inputs.depth_layout);
        let sampled = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
        let storage = vk::DescriptorType::STORAGE_IMAGE;
        let weights = buffer_info(&self.weights);
        for (index, slot) in self.slots.iter().enumerate() {
            let resolved_info = image(resolved[index], general);
            let generated = image(slot.generated.view, general);
            let flow = image(slot.flow.view, general);
            let output = image(inputs.outputs[index], general);
            let features = buffer_info(&slot.features);
            let first = buffer_info(&slot.hidden[0]);
            let second = buffer_info(&slot.hidden[1]);
            let logits = image(slot.logits.view, general);
            let [layer_one, layer_two, layer_three] = slot.convolution_sets;
            // SAFETY: `device` is the creating device (caller contract); every write targets a set of this
            // object and references infos that live until the call returns.
            unsafe {
                device.update_descriptor_sets(
                    &[
                        write(slot.interpolate_set, 0, sampled, &previous),
                        write(slot.interpolate_set, 1, sampled, &current),
                        write(slot.interpolate_set, 2, sampled, &presented),
                        write(slot.interpolate_set, 3, storage, &resolved_info),
                        write(slot.interpolate_set, 4, storage, &output),
                        write(slot.interpolate_set, 5, sampled, &depth_previous),
                        write(slot.interpolate_set, 6, sampled, &depth_current),
                        write(slot.interpolate_set, 7, sampled, &velocity),
                        write(slot.interpolate_set, 8, storage, &generated),
                        write(slot.interpolate_set, 9, storage, &flow),
                        write_buffer(slot.interpolate_set, 10, &features),
                        write_buffer(layer_one, 0, &features),
                        write_buffer(layer_one, 1, &first),
                        write_buffer(layer_one, 2, &weights),
                        write_buffer(layer_two, 0, &first),
                        write_buffer(layer_two, 1, &second),
                        write_buffer(layer_two, 2, &weights),
                        write_buffer(layer_three, 0, &second),
                        write_buffer(layer_three, 1, &second),
                        write_buffer(layer_three, 2, &weights),
                        write(slot.apply_set, 0, sampled, &previous),
                        write(slot.apply_set, 1, sampled, &current),
                        write(slot.apply_set, 2, sampled, &presented),
                        write(slot.apply_set, 3, storage, &generated),
                        write(slot.apply_set, 4, storage, &flow),
                        write(slot.apply_set, 5, storage, &output),
                        write(slot.apply_set, 6, sampled, &logits),
                        write(layer_one, 3, storage, &logits),
                        write(layer_two, 3, storage, &logits),
                        write(layer_three, 3, storage, &logits),
                    ],
                    &[],
                );
            }
        }
    }

    /// Records the four stages for the first `ts.len()` slots; `params.t` is replaced per slot.
    ///
    /// # Safety
    /// `command_buffer` must be in the recording state on `device`, `bind` must have been called, and the images of
    /// [`Blend::images`] must be in `GENERAL` layout.
    pub unsafe fn record(
        &self,
        device: &ash::Device,
        command_buffer: vk::CommandBuffer,
        ts: &[f32],
        params: &InterpolateParams,
        stages: usize,
    ) {
        let cell_groups = [self.cells[0], self.cells[1], 1];
        let convolution_groups = [self.cells[0].div_ceil(WORKGROUP), self.cells[1].div_ceil(WORKGROUP)];
        for (slot, t) in self.slots.iter().zip(ts) {
            let slot_params = InterpolateParams { t: *t, ..*params };
            // SAFETY: recording state (caller contract); the set was written by `bind`.
            unsafe {
                dispatch(
                    device,
                    command_buffer,
                    self.pipelines[INTERPOLATE],
                    self.pipeline_layouts[INTERPOLATE],
                    slot.interpolate_set,
                    bytes_of(&slot_params),
                    cell_groups,
                );
            }
        }
        // SAFETY: recording state (caller contract).
        unsafe { compute_barrier(device, command_buffer) };
        for layer in 0..LAYERS.min(stages.saturating_sub(1)) {
            for slot in self.slots.iter().take(ts.len()) {
                // SAFETY: recording state (caller contract); the set was written by `bind`.
                unsafe {
                    dispatch(
                        device,
                        command_buffer,
                        self.pipelines[FIRST_CONVOLUTION_PIPELINE + layer],
                        self.pipeline_layouts[CONVOLUTION],
                        slot.convolution_sets[layer],
                        bytes_of(&self.convolutions[layer]),
                        [
                            convolution_groups[0],
                            convolution_groups[1],
                            self.shapes[layer].groups_of_four,
                        ],
                    );
                }
            }
            // SAFETY: recording state (caller contract).
            unsafe { compute_barrier(device, command_buffer) };
        }
        if stages < STAGE_COUNT {
            return;
        }
        for (slot, t) in self.slots.iter().zip(ts) {
            let slot_params = InterpolateParams { t: *t, ..*params };
            // SAFETY: recording state (caller contract); the set was written by `bind`.
            unsafe {
                dispatch(
                    device,
                    command_buffer,
                    self.pipelines[APPLY_PIPELINE],
                    self.pipeline_layouts[APPLY],
                    slot.apply_set,
                    bytes_of(&slot_params),
                    cell_groups,
                );
            }
        }
    }

    /// # Safety
    /// No recorded command buffer using this object may still be executing; `device` must be the one it was created with.
    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        for slot in self.slots.drain(..) {
            // SAFETY: the slot's objects were created from `device` and no recorded work uses them (caller contract).
            unsafe { slot.generated.destroy(device) };
            // SAFETY: as above.
            unsafe { slot.flow.destroy(device) };
            // SAFETY: as above.
            unsafe { slot.logits.destroy(device) };
            for buffer in [&slot.features, &slot.hidden[0], &slot.hidden[1]] {
                // SAFETY: as above.
                unsafe { buffer.destroy(device) };
            }
        }
        // SAFETY: the weights buffer was created from `device` and no recorded work uses it (caller contract).
        unsafe { self.weights.destroy(device) };
        // SAFETY: the pool's sets are no longer in use (caller contract).
        unsafe { device.destroy_descriptor_pool(self.pool, None) };
        for pipeline in self.pipelines {
            // SAFETY: created by `new` from `device`; no recorded work uses it (caller contract).
            unsafe { device.destroy_pipeline(pipeline, None) };
        }
        for module in self.modules {
            // SAFETY: created by `new` from `device`; the pipelines built from it are destroyed.
            unsafe { device.destroy_shader_module(module, None) };
        }
        for layout in self.pipeline_layouts {
            // SAFETY: created by `new` from `device`; the pipelines using it are destroyed.
            unsafe { device.destroy_pipeline_layout(layout, None) };
        }
        for layout in self.set_layouts {
            // SAFETY: created by `new` from `device`; the sets and pipeline layouts using it are destroyed.
            unsafe { device.destroy_descriptor_set_layout(layout, None) };
        }
    }
}

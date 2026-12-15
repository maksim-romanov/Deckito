//! Measures the GPU time of one 3x3 convolution pass at several resolutions and channel counts.
//!
//! conv_cost [--arithmetic single|half] [--width 1280 --height 800 --iterations 64]
//!
//! Prints one line per configuration: divisor, channels, milliseconds per pass. Weights and input
//! are fixed pseudo-random values; the numbers say what a learned blend would cost, not what it computes.

use ash::vk;
use fg_bench::context::{create_buffer, create_context, describe, submit_and_wait, Arithmetic, Context};

const DIVISORS: [u32; 2] = [4, 8];
const CHANNEL_COUNTS: [u32; 3] = [8, 16, 32];
const GROUP_SIZE: u32 = 8;
const TAPS: u64 = 9;
const TENSOR_COUNT: usize = 3;
const TENSOR_COUNT_U32: u32 = 3;
const PUSH_CONSTANT_BYTES: u32 = 8;
const NANOSECONDS_PER_MILLISECOND: f64 = 1.0e6;
const SEED: u32 = 0x9e37_79b9;
const LCG_MULTIPLIER: u32 = 1_664_525;
const LCG_INCREMENT: u32 = 1_013_904_223;
const WARMUP_PASSES: u32 = 8;

const SHADER_SINGLE: &[u8] = include_bytes!("../../shaders/conv3x3.spv");
const SHADER_HALF: &[u8] = include_bytes!("../../shaders/conv3x3_half.spv");

fn parse_number(name: &str, value: &str) -> Result<u32, String> {
    value.parse().map_err(|error| format!("bad {name}: {error}"))
}

struct Options {
    arithmetic: Arithmetic,
    extent: vk::Extent2D,
    passes: u32,
}

impl Options {
    fn parse() -> Result<Options, String> {
        let mut options = Options {
            arithmetic: Arithmetic::Single,
            extent: vk::Extent2D {
                width: 1280,
                height: 800,
            },
            passes: 64,
        };
        let mut arguments = std::env::args().skip(1);
        while let Some(name) = arguments.next() {
            let value = arguments.next().ok_or_else(|| format!("{name} needs a value"))?;
            match name.as_str() {
                "--arithmetic" => {
                    options.arithmetic = match value.as_str() {
                        "single" => Arithmetic::Single,
                        "half" => Arithmetic::Half,
                        other => return Err(format!("unknown arithmetic {other}")),
                    }
                }
                "--width" => options.extent.width = parse_number(&name, &value)?,
                "--height" => options.extent.height = parse_number(&name, &value)?,
                "--iterations" => options.passes = parse_number(&name, &value)?,
                other => return Err(format!("unknown argument {other}")),
            }
        }
        Ok(options)
    }

    fn element_bytes(&self) -> u64 {
        match self.arithmetic {
            Arithmetic::Single => 4,
            Arithmetic::Half => 2,
        }
    }

    fn shader(&self) -> &'static [u8] {
        match self.arithmetic {
            Arithmetic::Single => SHADER_SINGLE,
            Arithmetic::Half => SHADER_HALF,
        }
    }
}

/// Buffer with its memory; the queue is always idle when it drops because every submission waits.
struct Tensor<'a> {
    context: &'a Context,
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
}

impl<'a> Tensor<'a> {
    fn filled(context: &'a Context, bytes: u64) -> Result<Tensor<'a>, String> {
        // SAFETY: `context` holds the live device and memory properties of this bench.
        let (buffer, memory) = unsafe { create_buffer(context, bytes, vk::BufferUsageFlags::STORAGE_BUFFER) }?;
        let tensor = Tensor {
            context,
            buffer,
            memory,
        };
        let length = usize::try_from(bytes).map_err(|error| error.to_string())?;
        // SAFETY: `memory` is host-visible, at least `bytes` long, and not mapped yet.
        let pointer =
            unsafe { context.device.map_memory(memory, 0, bytes, vk::MemoryMapFlags::empty()) }.map_err(describe)?;
        // SAFETY: the mapping spans `bytes` bytes and nothing else refers to it.
        let contents = unsafe { std::slice::from_raw_parts_mut(pointer.cast::<u8>(), length) };
        let mut state = SEED;
        for byte in contents {
            state = state.wrapping_mul(LCG_MULTIPLIER).wrapping_add(LCG_INCREMENT);
            *byte = (state >> 24) as u8;
        }
        // SAFETY: `memory` is mapped above and the slice is no longer used.
        unsafe { context.device.unmap_memory(memory) };
        Ok(tensor)
    }
}

impl Drop for Tensor<'_> {
    fn drop(&mut self) {
        // SAFETY: the queue is idle, so the GPU no longer reads the buffer, which was created on this device.
        unsafe { self.context.device.destroy_buffer(self.buffer, None) };
        // SAFETY: the memory was allocated on this device and its buffer is destroyed.
        unsafe { self.context.device.free_memory(self.memory, None) };
    }
}

struct Convolution<'a> {
    context: &'a Context,
    descriptor_layout: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
    set: vk::DescriptorSet,
    module: vk::ShaderModule,
}

impl<'a> Convolution<'a> {
    fn new(
        context: &'a Context,
        shader: &[u8],
        channels: u32,
        tensors: &[&Tensor; TENSOR_COUNT],
    ) -> Result<Convolution<'a>, String> {
        let device = &context.device;
        let words: Vec<u32> = shader
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u32::from_le_bytes(*word))
            .collect();
        let module_info = vk::ShaderModuleCreateInfo::default().code(&words);
        // SAFETY: `words` is valid SPIR-V compiled from `conv3x3.comp`, and outlives the call.
        let module = unsafe { device.create_shader_module(&module_info, None) }.map_err(describe)?;
        let bindings: Vec<_> = (0..)
            .take(TENSOR_COUNT)
            .map(|binding| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(binding)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::COMPUTE)
            })
            .collect();
        let layout_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        // SAFETY: `layout_info` and `bindings` outlive the call.
        let descriptor_layout = unsafe { device.create_descriptor_set_layout(&layout_info, None) }.map_err(describe)?;
        let layouts = [descriptor_layout];
        let ranges = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .size(PUSH_CONSTANT_BYTES)];
        let pipeline_layout_info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&layouts)
            .push_constant_ranges(&ranges);
        // SAFETY: `pipeline_layout_info` and what it points to outlive the call.
        let pipeline_layout =
            unsafe { device.create_pipeline_layout(&pipeline_layout_info, None) }.map_err(describe)?;
        let channel_bytes = channels.to_le_bytes();
        let entries = [vk::SpecializationMapEntry::default().constant_id(0).offset(0).size(4)];
        let specialization = vk::SpecializationInfo::default()
            .map_entries(&entries)
            .data(&channel_bytes);
        let stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(module)
            .name(c"main")
            .specialization_info(&specialization);
        let pipeline_info = vk::ComputePipelineCreateInfo::default()
            .stage(stage)
            .layout(pipeline_layout);
        // SAFETY: `pipeline_info` and what it points to outlive the call.
        let pipeline = unsafe { device.create_compute_pipelines(vk::PipelineCache::null(), &[pipeline_info], None) }
            .map_err(|(_, error)| describe(error))?[0];
        let sizes = [vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::STORAGE_BUFFER)
            .descriptor_count(TENSOR_COUNT_U32)];
        let pool_info = vk::DescriptorPoolCreateInfo::default().max_sets(1).pool_sizes(&sizes);
        // SAFETY: `pool_info` and `sizes` outlive the call.
        let pool = unsafe { device.create_descriptor_pool(&pool_info, None) }.map_err(describe)?;
        let allocate_info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(pool)
            .set_layouts(&layouts);
        // SAFETY: `pool` has room for one set of `descriptor_layout`.
        let set = unsafe { device.allocate_descriptor_sets(&allocate_info) }.map_err(describe)?[0];
        let infos: Vec<[vk::DescriptorBufferInfo; 1]> = tensors
            .iter()
            .map(|tensor| {
                [vk::DescriptorBufferInfo::default()
                    .buffer(tensor.buffer)
                    .range(vk::WHOLE_SIZE)]
            })
            .collect();
        let writes: Vec<_> = infos
            .iter()
            .zip(0..)
            .map(|(info, binding)| {
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(binding)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(info)
            })
            .collect();
        // SAFETY: every buffer in `infos` is live and bound to memory, and `set` is not in use.
        unsafe { device.update_descriptor_sets(&writes, &[]) };
        Ok(Convolution {
            context,
            descriptor_layout,
            pipeline_layout,
            pipeline,
            pool,
            set,
            module,
        })
    }

    fn record_passes(&self, command_buffer: vk::CommandBuffer, size: [u32; 2], passes: u32) {
        let device = &self.context.device;
        let groups = [size[0].div_ceil(GROUP_SIZE), size[1].div_ceil(GROUP_SIZE)];
        let barrier = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ);
        let push_constants = [size[0].to_le_bytes(), size[1].to_le_bytes()].concat();
        // SAFETY: `command_buffer` is recording and the pipeline is a live compute pipeline of this device.
        unsafe { device.cmd_bind_pipeline(command_buffer, vk::PipelineBindPoint::COMPUTE, self.pipeline) };
        // SAFETY: `command_buffer` is recording, and the set matches the pipeline layout.
        unsafe {
            device.cmd_bind_descriptor_sets(
                command_buffer,
                vk::PipelineBindPoint::COMPUTE,
                self.pipeline_layout,
                0,
                &[self.set],
                &[],
            );
        }
        // SAFETY: `command_buffer` is recording, and the layout declares eight bytes of compute push constants.
        unsafe {
            device.cmd_push_constants(
                command_buffer,
                self.pipeline_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                &push_constants,
            );
        }
        for _ in 0..passes {
            // SAFETY: `command_buffer` is recording and the compute pipeline is bound above.
            unsafe { device.cmd_dispatch(command_buffer, groups[0], groups[1], 1) };
            // SAFETY: `command_buffer` is recording; the barrier orders each pass after the previous one.
            unsafe {
                device.cmd_pipeline_barrier(
                    command_buffer,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::DependencyFlags::empty(),
                    &[barrier],
                    &[],
                    &[],
                );
            }
        }
    }

    fn milliseconds_per_pass(&self, size: [u32; 2], passes: u32) -> Result<f64, String> {
        let context = self.context;
        let device = &context.device;
        let query_info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(2);
        // SAFETY: `query_info` outlives the call and the device is live.
        let queries = unsafe { device.create_query_pool(&query_info, None) }.map_err(describe)?;
        // SAFETY: the closure only records into the buffer it is given, on this thread.
        unsafe {
            submit_and_wait(context, |command_buffer| {
                self.record_passes(command_buffer, size, WARMUP_PASSES);
            })
        }?;
        let timed = |command_buffer: vk::CommandBuffer| {
            // SAFETY: `command_buffer` is recording and `queries` is a live pool of two queries.
            unsafe { device.cmd_reset_query_pool(command_buffer, queries, 0, 2) };
            // SAFETY: as above; query 0 was just reset.
            unsafe { device.cmd_write_timestamp(command_buffer, vk::PipelineStageFlags::TOP_OF_PIPE, queries, 0) };
            self.record_passes(command_buffer, size, passes);
            // SAFETY: as above; query 1 was just reset.
            unsafe { device.cmd_write_timestamp(command_buffer, vk::PipelineStageFlags::BOTTOM_OF_PIPE, queries, 1) };
        };
        // SAFETY: the closure only records into the buffer it is given, on this thread.
        unsafe { submit_and_wait(context, timed) }?;
        let mut timestamps = [0u64; 2];
        // SAFETY: `queries` holds two written timestamps, and `timestamps` has room for both 64-bit results.
        unsafe {
            device.get_query_pool_results(
                queries,
                0,
                &mut timestamps,
                vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT,
            )
        }
        .map_err(describe)?;
        // SAFETY: the queue is idle, so the pool is not in use.
        unsafe { device.destroy_query_pool(queries, None) };
        let ticks = u32::try_from(timestamps[1] - timestamps[0]).map_err(|error| error.to_string())?;
        let nanoseconds = f64::from(ticks) * f64::from(context.timestamp_period);
        Ok(nanoseconds / NANOSECONDS_PER_MILLISECOND / f64::from(passes))
    }
}

impl Drop for Convolution<'_> {
    fn drop(&mut self) {
        let device = &self.context.device;
        // SAFETY: the queue is idle, so none of these objects is in use; each was created on this device.
        unsafe { device.destroy_descriptor_pool(self.pool, None) };
        // SAFETY: as above.
        unsafe { device.destroy_pipeline(self.pipeline, None) };
        // SAFETY: as above.
        unsafe { device.destroy_pipeline_layout(self.pipeline_layout, None) };
        // SAFETY: as above.
        unsafe { device.destroy_descriptor_set_layout(self.descriptor_layout, None) };
        // SAFETY: as above.
        unsafe { device.destroy_shader_module(self.module, None) };
    }
}

fn measure(context: &Context, options: &Options, divisor: u32, channels: u32) -> Result<f64, String> {
    let size = [
        options.extent.width.div_ceil(divisor),
        options.extent.height.div_ceil(divisor),
    ];
    let element = options.element_bytes();
    let tensor_bytes = u64::from(size[0]) * u64::from(size[1]) * u64::from(channels) * element;
    let weight_bytes = u64::from(channels) * TAPS * u64::from(channels) * element;
    let input = Tensor::filled(context, tensor_bytes)?;
    let weights = Tensor::filled(context, weight_bytes)?;
    let output = Tensor::filled(context, tensor_bytes)?;
    let convolution = Convolution::new(context, options.shader(), channels, &[&input, &weights, &output])?;
    convolution.milliseconds_per_pass(size, options.passes)
}

fn run() -> Result<(), String> {
    let options = Options::parse()?;
    // SAFETY: the bench is single-threaded and keeps the instance alive until it exits.
    let (_instance, context, name) = unsafe { create_context(options.arithmetic) }?;
    println!("device: {name}");
    println!("divisor channels ms_per_pass");
    for divisor in DIVISORS {
        for channels in CHANNEL_COUNTS {
            let milliseconds = measure(&context, &options, divisor, channels)?;
            println!("{divisor:>7} {channels:>8} {milliseconds:>11.4}");
        }
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

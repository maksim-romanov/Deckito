//! Offline runner: loads recorded frames, runs the fg-gpu passes, writes the generated frame
//! and reports GPU time per frame.
//!
//! fg-bench --previous A.raw --current B.raw --velocity V.raw --presented S.raw
//!   --depth-previous DA.raw --depth-current DB.raw --output out.raw
//!   [--width 1280 --height 800 --t 0.5 | --ts 0.333,0.667 (writes out, out.1, out.2) --iterations 50 --warmup 0 --passes 3]

use ash::vk;
use fg_gpu::{Config, FrameGen, Inputs};
use std::collections::HashMap;
use std::ffi::CStr;

struct Arguments {
    values: HashMap<String, String>,
}

impl Arguments {
    fn parse() -> Arguments {
        let mut values = HashMap::new();
        let mut iterator = std::env::args().skip(1);
        while let Some(key) = iterator.next() {
            if let Some(name) = key.strip_prefix("--") {
                values.insert(name.to_string(), iterator.next().unwrap_or_default());
            }
        }
        Arguments { values }
    }

    fn text(&self, name: &str) -> Result<&str, String> {
        self.values
            .get(name)
            .map(String::as_str)
            .ok_or_else(|| format!("missing --{name}"))
    }

    fn number<T: std::str::FromStr>(&self, name: &str, default: T) -> T {
        self.values
            .get(name)
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    }
}

struct Texture {
    image: vk::Image,
    view: vk::ImageView,
    memory: vk::DeviceMemory,
}

struct Context {
    device: ash::Device,
    memory: vk::PhysicalDeviceMemoryProperties,
    queue: vk::Queue,
    pool: vk::CommandPool,
    timestamp_period: f32,
}

fn describe(error: vk::Result) -> String {
    format!("{error:?}")
}

fn find_memory(
    memory: &vk::PhysicalDeviceMemoryProperties,
    bits: u32,
    wanted: vk::MemoryPropertyFlags,
) -> Result<u32, String> {
    (0..memory.memory_type_count)
        .find(|&index| bits & (1 << index) != 0 && memory.memory_types[index as usize].property_flags.contains(wanted))
        .ok_or_else(|| "no suitable memory type".to_string())
}

unsafe fn create_buffer(
    context: &Context,
    size: u64,
    usage: vk::BufferUsageFlags,
) -> Result<(vk::Buffer, vk::DeviceMemory), String> {
    let device = &context.device;
    let buffer_info = vk::BufferCreateInfo::default().size(size).usage(usage);
    // SAFETY: `device` is the live device of `context`, and `buffer_info` outlives the call.
    let buffer = unsafe { device.create_buffer(&buffer_info, None) }.map_err(describe)?;
    // SAFETY: `buffer` was just created on this device.
    let requirements = unsafe { device.get_buffer_memory_requirements(buffer) };
    let memory_type = find_memory(
        &context.memory,
        requirements.memory_type_bits,
        vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
    )?;
    let allocate_info = vk::MemoryAllocateInfo::default()
        .allocation_size(requirements.size)
        .memory_type_index(memory_type);
    // SAFETY: `memory_type` was picked from this device's memory properties, and `allocate_info` outlives the call.
    let memory = unsafe { device.allocate_memory(&allocate_info, None) }.map_err(describe)?;
    // SAFETY: `memory` was allocated for `requirements` of `buffer`, and neither is bound yet.
    unsafe { device.bind_buffer_memory(buffer, memory, 0) }.map_err(describe)?;
    Ok((buffer, memory))
}

unsafe fn create_texture(
    context: &Context,
    format: vk::Format,
    extent: vk::Extent2D,
    usage: vk::ImageUsageFlags,
) -> Result<Texture, String> {
    let device = &context.device;
    let image_info = vk::ImageCreateInfo::default()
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
        .usage(usage)
        .initial_layout(vk::ImageLayout::UNDEFINED);
    // SAFETY: `device` is the live device of `context`, and `image_info` outlives the call.
    let image = unsafe { device.create_image(&image_info, None) }.map_err(describe)?;
    // SAFETY: `image` was just created on this device.
    let requirements = unsafe { device.get_image_memory_requirements(image) };
    let memory_type = find_memory(
        &context.memory,
        requirements.memory_type_bits,
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
    )?;
    let allocate_info = vk::MemoryAllocateInfo::default()
        .allocation_size(requirements.size)
        .memory_type_index(memory_type);
    // SAFETY: `memory_type` was picked from this device's memory properties, and `allocate_info` outlives the call.
    let memory = unsafe { device.allocate_memory(&allocate_info, None) }.map_err(describe)?;
    // SAFETY: `memory` was allocated for `requirements` of `image`, and neither is bound yet.
    unsafe { device.bind_image_memory(image, memory, 0) }.map_err(describe)?;
    let view_info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(format)
        .subresource_range(
            vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .level_count(1)
                .layer_count(1),
        );
    // SAFETY: `image` is bound to memory above, and `view_info` outlives the call.
    let view = unsafe { device.create_image_view(&view_info, None) }.map_err(describe)?;
    Ok(Texture { image, view, memory })
}

fn transition(
    image: vk::Image,
    old: vk::ImageLayout,
    new: vk::ImageLayout,
    from: vk::AccessFlags,
    to: vk::AccessFlags,
) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .src_access_mask(from)
        .dst_access_mask(to)
        .old_layout(old)
        .new_layout(new)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(
            vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .level_count(1)
                .layer_count(1),
        )
}

unsafe fn submit_and_wait(context: &Context, record: impl FnOnce(vk::CommandBuffer)) -> Result<(), String> {
    let device = &context.device;
    let buffer_allocate_info = vk::CommandBufferAllocateInfo::default()
        .command_pool(context.pool)
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_buffer_count(1);
    // SAFETY: `context.pool` is a live pool of this device, used by this thread only.
    let command_buffer = unsafe { device.allocate_command_buffers(&buffer_allocate_info) }.map_err(describe)?[0];
    let begin_info = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
    // SAFETY: `command_buffer` is freshly allocated and in the initial state.
    unsafe { device.begin_command_buffer(command_buffer, &begin_info) }.map_err(describe)?;
    record(command_buffer);
    // SAFETY: `command_buffer` is in the recording state, and this thread is its only recorder.
    unsafe { device.end_command_buffer(command_buffer) }.map_err(describe)?;
    let buffers = [command_buffer];
    let submit = vk::SubmitInfo::default().command_buffers(&buffers);
    // SAFETY: the bench is single-threaded, so nothing else uses `context.queue`; the buffer is fully recorded.
    unsafe { device.queue_submit(context.queue, &[submit], vk::Fence::null()) }.map_err(describe)?;
    // SAFETY: the bench is single-threaded, so `context.queue` is used by this thread only.
    unsafe { device.queue_wait_idle(context.queue) }.map_err(describe)?;
    // SAFETY: the queue is idle, so the command buffer is no longer pending.
    unsafe { device.free_command_buffers(context.pool, &buffers) };
    Ok(())
}

unsafe fn upload(context: &Context, texture: &Texture, extent: vk::Extent2D, path: &str) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
    let expected = extent.width as usize * extent.height as usize * 4;
    if data.len() != expected {
        return Err(format!("{path}: expected {expected} bytes, found {}", data.len()));
    }
    // SAFETY: `context` holds a live device and its memory properties.
    let (buffer, memory) = unsafe { create_buffer(context, expected as u64, vk::BufferUsageFlags::TRANSFER_SRC) }?;
    // SAFETY: `memory` is host-visible and coherent, large enough for `expected` bytes, and not mapped yet.
    let pointer = unsafe {
        context
            .device
            .map_memory(memory, 0, expected as u64, vk::MemoryMapFlags::empty())
    }
    .map_err(describe)?;
    // SAFETY: `data` holds exactly `expected` bytes, the mapping has room for them, and the two cannot overlap.
    unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), pointer.cast::<u8>(), expected) };
    // SAFETY: `memory` is mapped above and no pointer into it is used afterwards.
    unsafe { context.device.unmap_memory(memory) };
    let record = |command_buffer: vk::CommandBuffer| {
        let device = &context.device;
        let to_destination = transition(
            texture.image,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            vk::AccessFlags::empty(),
            vk::AccessFlags::TRANSFER_WRITE,
        );
        // SAFETY: `command_buffer` is recording, and `texture.image` is a live image of this device.
        unsafe {
            device.cmd_pipeline_barrier(
                command_buffer,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_destination],
            );
        }
        let region = vk::BufferImageCopy::default()
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1),
            )
            .image_extent(vk::Extent3D {
                width: extent.width,
                height: extent.height,
                depth: 1,
            });
        // SAFETY: the image is in TRANSFER_DST_OPTIMAL after the barrier above, and `buffer` holds `expected` bytes.
        unsafe {
            device.cmd_copy_buffer_to_image(
                command_buffer,
                buffer,
                texture.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
        }
        let to_read = transition(
            texture.image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::AccessFlags::TRANSFER_WRITE,
            vk::AccessFlags::SHADER_READ,
        );
        // SAFETY: `command_buffer` is still recording, and the barrier follows the copy above.
        unsafe {
            device.cmd_pipeline_barrier(
                command_buffer,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_read],
            );
        }
    };
    // SAFETY: `record` only records into the command buffer `submit_and_wait` hands it, on this thread.
    unsafe { submit_and_wait(context, record) }?;
    // SAFETY: `submit_and_wait` returned after the queue went idle, so the GPU no longer reads `buffer`.
    unsafe { context.device.destroy_buffer(buffer, None) };
    // SAFETY: `memory` was allocated on this device, is unmapped, and its buffer is destroyed.
    unsafe { context.device.free_memory(memory, None) };
    Ok(())
}

unsafe fn create_context() -> Result<(ash::Instance, Context, String), String> {
    // SAFETY: the loaded library is leaked below (`forget`), so it outlives every Vulkan handle made from it.
    let entry = match unsafe { ash::Entry::load() } {
        Ok(entry) => entry,
        Err(_) => {
            let path = std::env::var("FG_VULKAN_LIB").unwrap_or_else(|_| "/opt/homebrew/lib/libvulkan.dylib".into());
            // SAFETY: the loaded library is leaked below (`forget`), so it outlives every Vulkan handle made from it; loading it runs its initialisers, which the bench accepts.
            unsafe { ash::Entry::load_from(&path) }.map_err(|error| format!("cannot load Vulkan ({path}): {error}"))?
        }
    };
    // SAFETY: `entry` holds a valid loader, and a null layer name asks for the loader's own extensions.
    let available = unsafe { entry.enumerate_instance_extension_properties(None) }.map_err(describe)?;
    let has = |name: &CStr| {
        available
            .iter()
            .any(|extension| extension.extension_name_as_c_str().ok() == Some(name))
    };
    let mut extensions = Vec::new();
    let mut flags = vk::InstanceCreateFlags::empty();
    if has(c"VK_KHR_portability_enumeration") {
        extensions.push(c"VK_KHR_portability_enumeration".as_ptr());
        flags |= vk::InstanceCreateFlags::ENUMERATE_PORTABILITY_KHR;
    }
    let application = vk::ApplicationInfo::default().api_version(vk::make_api_version(0, 1, 1, 0));
    let instance_info = vk::InstanceCreateInfo::default()
        .application_info(&application)
        .enabled_extension_names(&extensions)
        .flags(flags);
    // SAFETY: `instance_info` and the extension names it points to outlive the call.
    let instance = unsafe { entry.create_instance(&instance_info, None) }.map_err(describe)?;
    // SAFETY: `instance` was just created and is alive.
    let physical_devices = unsafe { instance.enumerate_physical_devices() }.map_err(describe)?;
    let physical = *physical_devices.first().ok_or("no Vulkan device")?;
    // SAFETY: `physical` was enumerated from this instance.
    let properties = unsafe { instance.get_physical_device_properties(physical) };
    let name = properties
        .device_name_as_c_str()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    // SAFETY: `physical` was enumerated from this instance.
    let family_properties = unsafe { instance.get_physical_device_queue_family_properties(physical) };
    let family = family_properties
        .iter()
        .position(|family| family.queue_flags.contains(vk::QueueFlags::COMPUTE))
        .ok_or("no compute queue")? as u32;

    // SAFETY: `physical` was enumerated from this instance.
    let device_extensions = unsafe { instance.enumerate_device_extension_properties(physical) }.map_err(describe)?;
    let mut enabled = Vec::new();
    if device_extensions
        .iter()
        .any(|extension| extension.extension_name_as_c_str().ok() == Some(c"VK_KHR_portability_subset"))
    {
        enabled.push(c"VK_KHR_portability_subset".as_ptr());
    }
    let priorities = [1.0f32];
    let queue_info = [vk::DeviceQueueCreateInfo::default()
        .queue_family_index(family)
        .queue_priorities(&priorities)];
    let device_info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queue_info)
        .enabled_extension_names(&enabled);
    // SAFETY: `family` is a queue family of `physical`, and `device_info` and what it points to outlive the call.
    let device = unsafe { instance.create_device(physical, &device_info, None) }.map_err(describe)?;
    // SAFETY: queue 0 of `family` was requested in `queue_info`.
    let queue = unsafe { device.get_device_queue(family, 0) };
    let pool_info = vk::CommandPoolCreateInfo::default().queue_family_index(family);
    // SAFETY: `device` was just created, and `pool_info` outlives the call.
    let pool = unsafe { device.create_command_pool(&pool_info, None) }.map_err(describe)?;
    // SAFETY: `physical` was enumerated from this instance.
    let memory = unsafe { instance.get_physical_device_memory_properties(physical) };
    std::mem::forget(entry);
    Ok((
        instance,
        Context {
            device,
            memory,
            queue,
            pool,
            timestamp_period: properties.limits.timestamp_period,
        },
        name,
    ))
}

fn run() -> Result<(), String> {
    let arguments = Arguments::parse();
    let extent = vk::Extent2D {
        width: arguments.number("width", 1280),
        height: arguments.number("height", 800),
    };
    let ts: Vec<f32> = match arguments.values.get("ts") {
        Some(list) => list
            .split(',')
            .map(|part| part.trim().parse().map_err(|_| format!("bad --ts value {part}")))
            .collect::<Result<_, _>>()?,
        None => vec![arguments.number("t", 0.5)],
    };
    if ts.is_empty() || ts.len() > fg_gpu::MAX_SLOTS {
        return Err(format!("--ts takes 1..={} values", fg_gpu::MAX_SLOTS));
    }
    let iterations: u32 = arguments.number::<u32>("iterations", 50).max(1);
    let warmup: u32 = arguments.number::<u32>("warmup", 0);
    let mut hold_circles = [[0.0f32; 3]; fg_gpu::MAX_HOLD_CIRCLES];
    if let Some(list) = arguments.values.get("hold-circles") {
        for (slot, circle) in list.split(';').take(fg_gpu::MAX_HOLD_CIRCLES).enumerate() {
            let numbers: Vec<f32> = circle.split(',').filter_map(|part| part.trim().parse().ok()).collect();
            if numbers.len() != 3 {
                return Err(format!("bad --hold-circles entry {circle}"));
            }
            hold_circles[slot] = [numbers[0], numbers[1], numbers[2]];
        }
    }
    let config = Config {
        passes: arguments.number::<usize>("passes", 3),
        vignette: arguments.number::<f32>("vignette", 0.0),
        layer: arguments.number::<i32>("layer", 0),
        hold_circles,
        ..Config::default()
    };

    // SAFETY: the bench is single-threaded and creates the instance and device here, destroying them at the end.
    let (instance, context, name) = unsafe { create_context() }?;
    println!("device: {name}");
    let device = &context.device;
    let sampled = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
    // SAFETY: `context` holds the live device made above; the textures are destroyed before it.
    let previous = unsafe { create_texture(&context, vk::Format::B10G11R11_UFLOAT_PACK32, extent, sampled) }?;
    // SAFETY: `context` holds the live device made above; the texture is destroyed before it.
    let current = unsafe { create_texture(&context, vk::Format::B10G11R11_UFLOAT_PACK32, extent, sampled) }?;
    // SAFETY: `context` holds the live device made above; the texture is destroyed before it.
    let velocity = unsafe { create_texture(&context, vk::Format::R16G16_SFLOAT, extent, sampled) }?;
    // SAFETY: `context` holds the live device made above; the texture is destroyed before it.
    let presented = unsafe { create_texture(&context, vk::Format::B8G8R8A8_UNORM, extent, sampled) }?;
    // SAFETY: `context` holds the live device made above; the texture is destroyed before it.
    let depth_previous = unsafe { create_texture(&context, vk::Format::R32_SFLOAT, extent, sampled) }?;
    // SAFETY: `context` holds the live device made above; the texture is destroyed before it.
    let depth_current = unsafe { create_texture(&context, vk::Format::R32_SFLOAT, extent, sampled) }?;
    let mut outputs = Vec::new();
    for _ in 0..ts.len() {
        // SAFETY: `context` holds the live device made above; the texture is destroyed before it.
        let output = unsafe {
            create_texture(
                &context,
                vk::Format::R8G8B8A8_UNORM,
                extent,
                vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_SRC,
            )
        }?;
        outputs.push(output);
    }
    // SAFETY: the texture was created on `context`'s device above, and the queue is used by this thread only.
    unsafe { upload(&context, &previous, extent, arguments.text("previous")?) }?;
    // SAFETY: the texture was created on `context`'s device above, and the queue is used by this thread only.
    unsafe { upload(&context, &current, extent, arguments.text("current")?) }?;
    // SAFETY: the texture was created on `context`'s device above, and the queue is used by this thread only.
    unsafe { upload(&context, &velocity, extent, arguments.text("velocity")?) }?;
    // SAFETY: the texture was created on `context`'s device above, and the queue is used by this thread only.
    unsafe { upload(&context, &presented, extent, arguments.text("presented")?) }?;
    // SAFETY: the texture was created on `context`'s device above, and the queue is used by this thread only.
    unsafe { upload(&context, &depth_previous, extent, arguments.text("depth-previous")?) }?;
    // SAFETY: the texture was created on `context`'s device above, and the queue is used by this thread only.
    unsafe { upload(&context, &depth_current, extent, arguments.text("depth-current")?) }?;

    // SAFETY: `device` and `context.memory` belong together, and `extent` and the slot count match the textures above.
    let mut generator = unsafe { FrameGen::new(device, &context.memory, extent, ts.len()) }?;
    let inputs = Inputs {
        previous: previous.view,
        current: current.view,
        velocity: velocity.view,
        presented: presented.view,
        depth_previous: depth_previous.view,
        depth_current: depth_current.view,
        depth_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        outputs: std::array::from_fn(|index| outputs.get(index).map_or(vk::ImageView::null(), |output| output.view)),
    };
    // SAFETY: every view in `inputs` belongs to `device` and outlives `generator`.
    unsafe { generator.bind(device, &inputs) };

    let query_info = vk::QueryPoolCreateInfo::default()
        .query_type(vk::QueryType::TIMESTAMP)
        .query_count(2 * iterations);
    // SAFETY: `device` is live, and `query_info` outlives the call.
    let queries = unsafe { device.create_query_pool(&query_info, None) }.map_err(describe)?;
    let readback_size = u64::from(extent.width) * u64::from(extent.height) * 4;
    let mut readbacks = Vec::new();
    for _ in 0..ts.len() {
        // SAFETY: `context` holds the live device made above.
        let readback = unsafe { create_buffer(&context, readback_size, vk::BufferUsageFlags::TRANSFER_DST) }?;
        readbacks.push(readback);
    }

    let record = |command_buffer: vk::CommandBuffer| {
        for output in &outputs {
            let to_general = transition(
                output.image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::GENERAL,
                vk::AccessFlags::empty(),
                vk::AccessFlags::SHADER_WRITE,
            );
            // SAFETY: `command_buffer` is recording, and `output.image` is a live image of `device`.
            unsafe {
                device.cmd_pipeline_barrier(
                    command_buffer,
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_general],
                );
            }
        }
        // SAFETY: `queries` is a live pool of `iterations * 2` queries, reset before any use.
        unsafe { device.cmd_reset_query_pool(command_buffer, queries, 0, 2 * iterations) };
        let barrier = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
        let wait_for_previous = |command_buffer| {
            // SAFETY: `command_buffer` is still recording, and the barrier carries no resources.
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
        };
        for _ in 0..warmup {
            // SAFETY: `generator` was bound to live views above, and `command_buffer` is recording.
            unsafe { generator.record_many(device, command_buffer, &ts, &config) };
            wait_for_previous(command_buffer);
        }
        for iteration in 0..iterations {
            // SAFETY: `queries` holds `2 * iterations` queries, and index `2 * iteration` is in range.
            unsafe {
                device.cmd_write_timestamp(
                    command_buffer,
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    queries,
                    2 * iteration,
                );
            }
            // SAFETY: as in the warm-up loop.
            unsafe { generator.record_many(device, command_buffer, &ts, &config) };
            wait_for_previous(command_buffer);
            // SAFETY: index `2 * iteration + 1` is in range of the `2 * iterations` queries.
            unsafe {
                device.cmd_write_timestamp(
                    command_buffer,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    queries,
                    2 * iteration + 1,
                );
            }
        }
        for (output, (readback, _)) in outputs.iter().zip(&readbacks) {
            let to_source = transition(
                output.image,
                vk::ImageLayout::GENERAL,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::AccessFlags::SHADER_WRITE,
                vk::AccessFlags::TRANSFER_READ,
            );
            // SAFETY: `command_buffer` is recording, and `output.image` was written by the compute passes above.
            unsafe {
                device.cmd_pipeline_barrier(
                    command_buffer,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_source],
                );
            }
            let region = vk::BufferImageCopy::default()
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .layer_count(1),
                )
                .image_extent(vk::Extent3D {
                    width: extent.width,
                    height: extent.height,
                    depth: 1,
                });
            // SAFETY: the image is in TRANSFER_SRC_OPTIMAL after the barrier above, and `readback` holds its bytes.
            unsafe {
                device.cmd_copy_image_to_buffer(
                    command_buffer,
                    output.image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    *readback,
                    &[region],
                );
            }
        }
    };
    // SAFETY: `record` only records into the command buffer `submit_and_wait` hands it, on this thread.
    unsafe { submit_and_wait(&context, record) }?;

    let mut timestamps = vec![0u64; 2 * iterations as usize];
    // SAFETY: `queries` was written by the submission that `submit_and_wait` completed.
    unsafe {
        device.get_query_pool_results(
            queries,
            0,
            &mut timestamps,
            vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT,
        )
    }
    .map_err(describe)?;
    let mut per_iteration: Vec<f64> = timestamps
        .chunks(2)
        .map(|pair| (pair[1] - pair[0]) as f64 * f64::from(context.timestamp_period) / 1.0e6)
        .collect();
    let milliseconds: f64 = per_iteration.iter().sum();
    println!(
        "gpu time: {:.3} ms per generated frame ({} iterations, {:.3} ms total)",
        milliseconds / f64::from(iterations),
        iterations,
        milliseconds
    );
    per_iteration.sort_by(f64::total_cmp);
    let percentile = |fraction: f64| per_iteration[((per_iteration.len() - 1) as f64 * fraction).round() as usize];
    println!(
        "per iteration (warmup {warmup}): min {:.3} median {:.3} p95 {:.3} max {:.3} ms",
        per_iteration[0],
        percentile(0.5),
        percentile(0.95),
        per_iteration[per_iteration.len() - 1]
    );

    for (index, (_, readback_memory)) in readbacks.iter().enumerate() {
        // SAFETY: the memory is host-visible, unmapped, and its GPU writes finished when the queue went idle.
        let pointer = unsafe { device.map_memory(*readback_memory, 0, readback_size, vk::MemoryMapFlags::empty()) }
            .map_err(describe)?;
        // SAFETY: the mapping covers `readback_size` bytes and stays mapped until the unmap below.
        let bytes = unsafe { std::slice::from_raw_parts(pointer as *const u8, readback_size as usize) };
        let name = arguments.text("output")?;
        let path = if index == 0 {
            name.to_string()
        } else {
            format!("{name}.{index}")
        };
        std::fs::write(path, bytes).map_err(|error| error.to_string())?;
        // SAFETY: `readback_memory` is mapped above, and `bytes` is not used afterwards.
        unsafe { device.unmap_memory(*readback_memory) };
    }

    // SAFETY: `device` is live, and nothing else submits to its queue.
    unsafe { device.device_wait_idle() }.map_err(describe)?;
    // SAFETY: the device is idle, so no GPU work uses the generator's resources.
    unsafe { generator.destroy(device) };
    // SAFETY: the device is idle, so `queries` is no longer in use.
    unsafe { device.destroy_query_pool(queries, None) };
    for (readback, readback_memory) in &readbacks {
        // SAFETY: the device is idle, and the readback buffer is used by nothing else.
        unsafe { device.destroy_buffer(*readback, None) };
        // SAFETY: the memory is unmapped and its buffer destroyed.
        unsafe { device.free_memory(*readback_memory, None) };
    }
    for texture in [
        &previous,
        &current,
        &velocity,
        &presented,
        &depth_previous,
        &depth_current,
    ]
    .into_iter()
    .chain(outputs.iter())
    {
        // SAFETY: the device is idle, and the view is used by nothing else.
        unsafe { device.destroy_image_view(texture.view, None) };
        // SAFETY: the view was destroyed above, and the device is idle.
        unsafe { device.destroy_image(texture.image, None) };
        // SAFETY: the image was destroyed above, and its memory is unmapped.
        unsafe { device.free_memory(texture.memory, None) };
    }
    // SAFETY: every command buffer from this pool was freed, and the device is idle.
    unsafe { device.destroy_command_pool(context.pool, None) };
    // SAFETY: every child object of the device was destroyed above.
    unsafe { device.destroy_device(None) };
    // SAFETY: the only device of this instance was destroyed above.
    unsafe { instance.destroy_instance(None) };
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

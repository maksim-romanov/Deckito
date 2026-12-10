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
    let buffer = device
        .create_buffer(&vk::BufferCreateInfo::default().size(size).usage(usage), None)
        .map_err(describe)?;
    let requirements = device.get_buffer_memory_requirements(buffer);
    let memory_type = find_memory(
        &context.memory,
        requirements.memory_type_bits,
        vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
    )?;
    let memory = device
        .allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(memory_type),
            None,
        )
        .map_err(describe)?;
    device.bind_buffer_memory(buffer, memory, 0).map_err(describe)?;
    Ok((buffer, memory))
}

unsafe fn create_texture(
    context: &Context,
    format: vk::Format,
    extent: vk::Extent2D,
    usage: vk::ImageUsageFlags,
) -> Result<Texture, String> {
    let device = &context.device;
    let image = device
        .create_image(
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
                .usage(usage)
                .initial_layout(vk::ImageLayout::UNDEFINED),
            None,
        )
        .map_err(describe)?;
    let requirements = device.get_image_memory_requirements(image);
    let memory_type = find_memory(
        &context.memory,
        requirements.memory_type_bits,
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
    )?;
    let memory = device
        .allocate_memory(
            &vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(memory_type),
            None,
        )
        .map_err(describe)?;
    device.bind_image_memory(image, memory, 0).map_err(describe)?;
    let view = device
        .create_image_view(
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
        .map_err(describe)?;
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
    let command_buffer = device
        .allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(context.pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(1),
        )
        .map_err(describe)?[0];
    device
        .begin_command_buffer(
            command_buffer,
            &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
        )
        .map_err(describe)?;
    record(command_buffer);
    device.end_command_buffer(command_buffer).map_err(describe)?;
    let buffers = [command_buffer];
    device
        .queue_submit(
            context.queue,
            &[vk::SubmitInfo::default().command_buffers(&buffers)],
            vk::Fence::null(),
        )
        .map_err(describe)?;
    device.queue_wait_idle(context.queue).map_err(describe)?;
    device.free_command_buffers(context.pool, &buffers);
    Ok(())
}

unsafe fn upload(context: &Context, texture: &Texture, extent: vk::Extent2D, path: &str) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
    let expected = extent.width as usize * extent.height as usize * 4;
    if data.len() != expected {
        return Err(format!("{path}: expected {expected} bytes, found {}", data.len()));
    }
    let (buffer, memory) = create_buffer(context, expected as u64, vk::BufferUsageFlags::TRANSFER_SRC)?;
    let pointer = context
        .device
        .map_memory(memory, 0, expected as u64, vk::MemoryMapFlags::empty())
        .map_err(describe)?;
    std::ptr::copy_nonoverlapping(data.as_ptr(), pointer as *mut u8, expected);
    context.device.unmap_memory(memory);
    submit_and_wait(context, |command_buffer| {
        let device = &context.device;
        let to_destination = transition(
            texture.image,
            vk::ImageLayout::UNDEFINED,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            vk::AccessFlags::empty(),
            vk::AccessFlags::TRANSFER_WRITE,
        );
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::TOP_OF_PIPE,
            vk::PipelineStageFlags::TRANSFER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[to_destination],
        );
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
        device.cmd_copy_buffer_to_image(
            command_buffer,
            buffer,
            texture.image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            &[region],
        );
        let to_read = transition(
            texture.image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::AccessFlags::TRANSFER_WRITE,
            vk::AccessFlags::SHADER_READ,
        );
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[to_read],
        );
    })?;
    context.device.destroy_buffer(buffer, None);
    context.device.free_memory(memory, None);
    Ok(())
}

unsafe fn create_context() -> Result<(ash::Instance, Context, String), String> {
    let entry = match ash::Entry::load() {
        Ok(entry) => entry,
        Err(_) => {
            let path = std::env::var("FG_VULKAN_LIB").unwrap_or_else(|_| "/opt/homebrew/lib/libvulkan.dylib".into());
            ash::Entry::load_from(&path).map_err(|error| format!("cannot load Vulkan ({path}): {error}"))?
        }
    };
    let available = entry.enumerate_instance_extension_properties(None).map_err(describe)?;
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
    let instance = entry
        .create_instance(
            &vk::InstanceCreateInfo::default()
                .application_info(&application)
                .enabled_extension_names(&extensions)
                .flags(flags),
            None,
        )
        .map_err(describe)?;
    let physical = *instance
        .enumerate_physical_devices()
        .map_err(describe)?
        .first()
        .ok_or("no Vulkan device")?;
    let properties = instance.get_physical_device_properties(physical);
    let name = properties
        .device_name_as_c_str()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let family = instance
        .get_physical_device_queue_family_properties(physical)
        .iter()
        .position(|family| family.queue_flags.contains(vk::QueueFlags::COMPUTE))
        .ok_or("no compute queue")? as u32;

    let device_extensions = instance
        .enumerate_device_extension_properties(physical)
        .map_err(describe)?;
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
    let device = instance
        .create_device(
            physical,
            &vk::DeviceCreateInfo::default()
                .queue_create_infos(&queue_info)
                .enabled_extension_names(&enabled),
            None,
        )
        .map_err(describe)?;
    let queue = device.get_device_queue(family, 0);
    let pool = device
        .create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family), None)
        .map_err(describe)?;
    let memory = instance.get_physical_device_memory_properties(physical);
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

    unsafe {
        let (instance, context, name) = create_context()?;
        println!("device: {name}");
        let device = &context.device;
        let sampled = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
        let previous = create_texture(&context, vk::Format::B10G11R11_UFLOAT_PACK32, extent, sampled)?;
        let current = create_texture(&context, vk::Format::B10G11R11_UFLOAT_PACK32, extent, sampled)?;
        let velocity = create_texture(&context, vk::Format::R16G16_SFLOAT, extent, sampled)?;
        let presented = create_texture(&context, vk::Format::B8G8R8A8_UNORM, extent, sampled)?;
        let depth_previous = create_texture(&context, vk::Format::R32_SFLOAT, extent, sampled)?;
        let depth_current = create_texture(&context, vk::Format::R32_SFLOAT, extent, sampled)?;
        let mut outputs = Vec::new();
        for _ in 0..ts.len() {
            outputs.push(create_texture(
                &context,
                vk::Format::R8G8B8A8_UNORM,
                extent,
                vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_SRC,
            )?);
        }
        upload(&context, &previous, extent, arguments.text("previous")?)?;
        upload(&context, &current, extent, arguments.text("current")?)?;
        upload(&context, &velocity, extent, arguments.text("velocity")?)?;
        upload(&context, &presented, extent, arguments.text("presented")?)?;
        upload(&context, &depth_previous, extent, arguments.text("depth-previous")?)?;
        upload(&context, &depth_current, extent, arguments.text("depth-current")?)?;

        let mut generator = FrameGen::new(device, &context.memory, extent, ts.len())?;
        generator.bind(
            device,
            &Inputs {
                previous: previous.view,
                current: current.view,
                velocity: velocity.view,
                presented: presented.view,
                depth_previous: depth_previous.view,
                depth_current: depth_current.view,
                depth_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                outputs: std::array::from_fn(|index| {
                    outputs.get(index).map_or(vk::ImageView::null(), |output| output.view)
                }),
            },
        );

        let queries = device
            .create_query_pool(
                &vk::QueryPoolCreateInfo::default()
                    .query_type(vk::QueryType::TIMESTAMP)
                    .query_count(2 * iterations),
                None,
            )
            .map_err(describe)?;
        let readback_size = extent.width as u64 * extent.height as u64 * 4;
        let mut readbacks = Vec::new();
        for _ in 0..ts.len() {
            readbacks.push(create_buffer(
                &context,
                readback_size,
                vk::BufferUsageFlags::TRANSFER_DST,
            )?);
        }

        submit_and_wait(&context, |command_buffer| {
            for output in &outputs {
                let to_general = transition(
                    output.image,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::GENERAL,
                    vk::AccessFlags::empty(),
                    vk::AccessFlags::SHADER_WRITE,
                );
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
            device.cmd_reset_query_pool(command_buffer, queries, 0, 2 * iterations);
            let barrier = vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
            let wait_for_previous = |command_buffer| {
                device.cmd_pipeline_barrier(
                    command_buffer,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::DependencyFlags::empty(),
                    &[barrier],
                    &[],
                    &[],
                );
            };
            for _ in 0..warmup {
                generator.record_many(device, command_buffer, &ts, &config);
                wait_for_previous(command_buffer);
            }
            for iteration in 0..iterations {
                device.cmd_write_timestamp(
                    command_buffer,
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    queries,
                    2 * iteration,
                );
                generator.record_many(device, command_buffer, &ts, &config);
                wait_for_previous(command_buffer);
                device.cmd_write_timestamp(
                    command_buffer,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    queries,
                    2 * iteration + 1,
                );
            }
            for (output, (readback, _)) in outputs.iter().zip(&readbacks) {
                let to_source = transition(
                    output.image,
                    vk::ImageLayout::GENERAL,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    vk::AccessFlags::SHADER_WRITE,
                    vk::AccessFlags::TRANSFER_READ,
                );
                device.cmd_pipeline_barrier(
                    command_buffer,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_source],
                );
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
                device.cmd_copy_image_to_buffer(
                    command_buffer,
                    output.image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    *readback,
                    &[region],
                );
            }
        })?;

        let mut timestamps = vec![0u64; 2 * iterations as usize];
        device
            .get_query_pool_results(
                queries,
                0,
                &mut timestamps,
                vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT,
            )
            .map_err(describe)?;
        let mut per_iteration: Vec<f64> = timestamps
            .chunks(2)
            .map(|pair| (pair[1] - pair[0]) as f64 * context.timestamp_period as f64 / 1.0e6)
            .collect();
        let milliseconds: f64 = per_iteration.iter().sum();
        println!(
            "gpu time: {:.3} ms per generated frame ({} iterations, {:.3} ms total)",
            milliseconds / iterations as f64,
            iterations,
            milliseconds
        );
        per_iteration.sort_by(|first, second| first.total_cmp(second));
        let percentile = |fraction: f64| per_iteration[((per_iteration.len() - 1) as f64 * fraction).round() as usize];
        println!(
            "per iteration (warmup {warmup}): min {:.3} median {:.3} p95 {:.3} max {:.3} ms",
            per_iteration[0],
            percentile(0.5),
            percentile(0.95),
            per_iteration[per_iteration.len() - 1]
        );

        for (index, (_, readback_memory)) in readbacks.iter().enumerate() {
            let pointer = device
                .map_memory(*readback_memory, 0, readback_size, vk::MemoryMapFlags::empty())
                .map_err(describe)?;
            let bytes = std::slice::from_raw_parts(pointer as *const u8, readback_size as usize);
            let name = arguments.text("output")?;
            let path = if index == 0 {
                name.to_string()
            } else {
                format!("{name}.{index}")
            };
            std::fs::write(path, bytes).map_err(|error| error.to_string())?;
            device.unmap_memory(*readback_memory);
        }

        device.device_wait_idle().map_err(describe)?;
        generator.destroy(device);
        device.destroy_query_pool(queries, None);
        for (readback, readback_memory) in &readbacks {
            device.destroy_buffer(*readback, None);
            device.free_memory(*readback_memory, None);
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
            device.destroy_image_view(texture.view, None);
            device.destroy_image(texture.image, None);
            device.free_memory(texture.memory, None);
        }
        device.destroy_command_pool(context.pool, None);
        device.destroy_device(None);
        instance.destroy_instance(None);
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

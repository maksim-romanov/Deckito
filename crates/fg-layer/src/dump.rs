//! Copies selected game images to host memory and writes them as raw files.

use ash::vk;

pub struct Tools {
    pub device: ash::Device,
    pub get_swapchain_images: Option<vk::PFN_vkGetSwapchainImagesKHR>,
    pub memory: vk::PhysicalDeviceMemoryProperties,
    pub timestamp_period: f32,
}

pub struct Target {
    pub name: String,
    pub image: vk::Image,
    pub format: vk::Format,
    pub width: u32,
    pub height: u32,
    pub layout: vk::ImageLayout,
}

pub fn texel_size(format: vk::Format) -> Option<u64> {
    Some(match format {
        vk::Format::R8_UNORM => 1,
        vk::Format::R16_SFLOAT | vk::Format::R8G8_UNORM => 2,
        vk::Format::R8G8B8A8_UNORM
        | vk::Format::R8G8B8A8_SRGB
        | vk::Format::B8G8R8A8_UNORM
        | vk::Format::B8G8R8A8_SRGB
        | vk::Format::R16G16_SFLOAT
        | vk::Format::R32_SFLOAT
        | vk::Format::B10G11R11_UFLOAT_PACK32
        | vk::Format::A2B10G10R10_UNORM_PACK32
        | vk::Format::D32_SFLOAT
        | vk::Format::D32_SFLOAT_S8_UINT => 4,
        vk::Format::R16G16B16A16_SFLOAT => 8,
        _ => return None,
    })
}

pub fn has_depth(format: vk::Format) -> bool {
    matches!(format, vk::Format::D32_SFLOAT | vk::Format::D32_SFLOAT_S8_UINT)
}

struct Readback {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    size: u64,
}

unsafe fn find_memory_type(memory: &vk::PhysicalDeviceMemoryProperties, bits: u32) -> Option<u32> {
    let wanted = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
    (0..memory.memory_type_count)
        .find(|&index| bits & (1 << index) != 0 && memory.memory_types[index as usize].property_flags.contains(wanted))
}

/// Hands the bytes to a writer thread, so the game does not wait for the disk and a burst of
/// frames is captured close to real speed; the files appear a few seconds after the burst.
fn write_later(path: String, bytes: Vec<u8>) {
    static WRITER: std::sync::OnceLock<std::sync::mpsc::Sender<(String, Vec<u8>)>> = std::sync::OnceLock::new();
    let sender = WRITER.get_or_init(|| {
        let (sender, receiver) = std::sync::mpsc::channel::<(String, Vec<u8>)>();
        let _ = std::thread::Builder::new()
            .name("deckfg-dump-writer".into())
            .spawn(move || {
                for (path, bytes) in receiver {
                    let _ = std::fs::write(path, bytes);
                }
            });
        sender
    });
    let _ = sender.send((path, bytes));
}

pub unsafe fn capture(
    tools: &Tools,
    queue: vk::Queue,
    family: u32,
    targets: &[Target],
    directory: &str,
    frame: u64,
) -> Result<String, String> {
    let device = &tools.device;
    let describe = |error: vk::Result| format!("{error:?}");
    device.queue_wait_idle(queue).map_err(describe)?;

    let mut readbacks: Vec<Readback> = Vec::new();
    for target in targets {
        let size = target.width as u64 * target.height as u64 * texel_size(target.format).unwrap_or(0);
        let buffer = device
            .create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(size)
                    .usage(vk::BufferUsageFlags::TRANSFER_DST),
                None,
            )
            .map_err(describe)?;
        let requirements = device.get_buffer_memory_requirements(buffer);
        let memory_type = find_memory_type(&tools.memory, requirements.memory_type_bits)
            .ok_or_else(|| "no host visible memory".to_string())?;
        let memory = device
            .allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(requirements.size)
                    .memory_type_index(memory_type),
                None,
            )
            .map_err(describe)?;
        device.bind_buffer_memory(buffer, memory, 0).map_err(describe)?;
        readbacks.push(Readback { buffer, memory, size });
    }

    let pool = device
        .create_command_pool(
            &vk::CommandPoolCreateInfo::default()
                .queue_family_index(family)
                .flags(vk::CommandPoolCreateFlags::TRANSIENT),
            None,
        )
        .map_err(describe)?;
    let command_buffer = device
        .allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default()
                .command_pool(pool)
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

    for (target, readback) in targets.iter().zip(&readbacks) {
        let depth = has_depth(target.format);
        let barrier_aspect = if depth {
            vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL
        } else {
            vk::ImageAspectFlags::COLOR
        };
        let barrier_aspect = if target.format == vk::Format::D32_SFLOAT {
            vk::ImageAspectFlags::DEPTH
        } else {
            barrier_aspect
        };
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(barrier_aspect)
            .level_count(1)
            .layer_count(1);
        let to_transfer = vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
            .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
            .old_layout(target.layout)
            .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(target.image)
            .subresource_range(range);
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::PipelineStageFlags::TRANSFER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[to_transfer],
        );
        let copy = vk::BufferImageCopy::default()
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(if depth {
                        vk::ImageAspectFlags::DEPTH
                    } else {
                        vk::ImageAspectFlags::COLOR
                    })
                    .layer_count(1),
            )
            .image_extent(vk::Extent3D {
                width: target.width,
                height: target.height,
                depth: 1,
            });
        device.cmd_copy_image_to_buffer(
            command_buffer,
            target.image,
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            readback.buffer,
            &[copy],
        );
        let restore = to_transfer
            .src_access_mask(vk::AccessFlags::TRANSFER_READ)
            .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
            .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .new_layout(target.layout);
        device.cmd_pipeline_barrier(
            command_buffer,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[restore],
        );
    }
    device.end_command_buffer(command_buffer).map_err(describe)?;

    let fence = device
        .create_fence(&vk::FenceCreateInfo::default(), None)
        .map_err(describe)?;
    let buffers = [command_buffer];
    device
        .queue_submit(queue, &[vk::SubmitInfo::default().command_buffers(&buffers)], fence)
        .map_err(describe)?;
    device
        .wait_for_fences(&[fence], true, 10_000_000_000)
        .map_err(describe)?;

    let mut index = String::new();
    for (target, readback) in targets.iter().zip(&readbacks) {
        let pointer = device
            .map_memory(readback.memory, 0, readback.size, vk::MemoryMapFlags::empty())
            .map_err(describe)?;
        let bytes = std::slice::from_raw_parts(pointer as *const u8, readback.size as usize);
        let file = format!("dump-{frame:06}-{}.raw", target.name);
        write_later(format!("{directory}/{file}"), bytes.to_vec());
        device.unmap_memory(readback.memory);
        index.push_str(&format!(
            "{file} format={:?} {}x{} layout_assumed={:?}\n",
            target.format, target.width, target.height, target.layout
        ));
    }

    device.destroy_fence(fence, None);
    device.destroy_command_pool(pool, None);
    for readback in readbacks {
        device.destroy_buffer(readback.buffer, None);
        device.free_memory(readback.memory, None);
    }
    Ok(index)
}

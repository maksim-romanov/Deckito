//! Copies selected game images to host memory and writes them as raw files.

use ash::vk;
use ash::vk::Handle;

pub struct Tools {
    pub device: ash::Device,
    pub get_swapchain_images: Option<vk::PFN_vkGetSwapchainImagesKHR>,
    pub memory: vk::PhysicalDeviceMemoryProperties,
    pub timestamp_period: f32,
}

pub(crate) unsafe fn swapchain_images(tools: &Tools, swapchain: vk::SwapchainKHR) -> Result<Vec<vk::Image>, String> {
    let get_images = tools.get_swapchain_images.ok_or("no vkGetSwapchainImagesKHR")?;
    let mut count = 0u32;
    // SAFETY: `get_images` is the loader's `vkGetSwapchainImagesKHR` for `tools.device`; `count` is a live local.
    let _ = unsafe { get_images(tools.device.handle(), swapchain, &raw mut count, std::ptr::null_mut()) };
    let mut images = vec![vk::Image::null(); count as usize];
    // SAFETY: `get_images` is the loader's `vkGetSwapchainImagesKHR` for `tools.device`; `images` has room for the `count` handles the first call reported.
    let _ = unsafe { get_images(tools.device.handle(), swapchain, &raw mut count, images.as_mut_ptr()) };
    images.truncate(count as usize);
    Ok(images)
}

/// Format and size of the first swapchain of a present, from the table of swapchains the layer knows.
pub(crate) unsafe fn swapchain_extent(
    swapchains: &std::collections::HashMap<u64, (vk::Format, vk::Extent2D)>,
    info: *const vk::PresentInfoKHR<'_>,
) -> Option<(vk::Format, vk::Extent2D)> {
    // SAFETY: `info` is the caller's valid present info.
    let swapchain_count = unsafe { (*info).swapchain_count };
    if swapchain_count == 0 {
        return None;
    }
    // SAFETY: `info` is the caller's valid present info, read above with `swapchain_count` non-zero.
    let handles = unsafe { (*info).p_swapchains };
    // SAFETY: `swapchain_count` is non-zero, so `handles` points to at least one handle.
    let first = unsafe { *handles };
    swapchains.get(&first.as_raw()).copied()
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

/// Picks the first memory type that has all flags of the earliest matching preference.
pub fn find_memory_type(
    memory: &vk::PhysicalDeviceMemoryProperties,
    bits: u32,
    preferences: &[vk::MemoryPropertyFlags],
) -> Option<(u32, vk::MemoryPropertyFlags)> {
    preferences.iter().find_map(|wanted| {
        (0..memory.memory_type_count)
            .find(|&index| {
                bits & (1 << index) != 0 && memory.memory_types[index as usize].property_flags.contains(*wanted)
            })
            .map(|index| (index, memory.memory_types[index as usize].property_flags))
    })
}

const COHERENT: vk::MemoryPropertyFlags = vk::MemoryPropertyFlags::from_raw(
    vk::MemoryPropertyFlags::HOST_VISIBLE.as_raw() | vk::MemoryPropertyFlags::HOST_COHERENT.as_raw(),
);
const CACHED_COHERENT: vk::MemoryPropertyFlags =
    vk::MemoryPropertyFlags::from_raw(COHERENT.as_raw() | vk::MemoryPropertyFlags::HOST_CACHED.as_raw());
const CACHED: vk::MemoryPropertyFlags = vk::MemoryPropertyFlags::from_raw(
    vk::MemoryPropertyFlags::HOST_VISIBLE.as_raw() | vk::MemoryPropertyFlags::HOST_CACHED.as_raw(),
);

/// One host-visible block holding every slot of the recorder ring. Cached memory is preferred:
/// reading write-combined memory on the CPU is very slow.
pub struct RecordMemory {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    pointer: *mut u8,
    pub slot_bytes: u64,
    pub slot_count: usize,
    pub flags: vk::MemoryPropertyFlags,
}

// SAFETY: `pointer` addresses a host mapping owned by this value, and the writer thread only reads
// slots the ring has handed over.
unsafe impl Send for RecordMemory {}

impl RecordMemory {
    pub unsafe fn new(tools: &Tools, slot_count: usize, slot_bytes: u64) -> Result<RecordMemory, String> {
        let device = &tools.device;
        let describe = |error: vk::Result| format!("{error:?}");
        let buffer_info = vk::BufferCreateInfo::default()
            .size(slot_count as u64 * slot_bytes)
            .usage(vk::BufferUsageFlags::TRANSFER_DST);
        // SAFETY: `device` is the live device from `tools`, and `buffer_info` outlives the call.
        let buffer = unsafe { device.create_buffer(&buffer_info, None) }.map_err(describe)?;
        // SAFETY: `buffer` was just created on this device.
        let requirements = unsafe { device.get_buffer_memory_requirements(buffer) };
        let Some((memory_type, flags)) = find_memory_type(
            &tools.memory,
            requirements.memory_type_bits,
            &[CACHED_COHERENT, CACHED, COHERENT],
        ) else {
            // SAFETY: `buffer` was created above on this device and no GPU work uses it.
            unsafe { device.destroy_buffer(buffer, None) };
            return Err("no host visible memory".into());
        };
        let allocate_info = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(memory_type);
        // SAFETY: `memory_type` came from this device's memory properties, and `allocate_info` outlives the call.
        let memory = match unsafe { device.allocate_memory(&allocate_info, None) } {
            Ok(memory) => memory,
            Err(error) => {
                // SAFETY: `buffer` was created above on this device and no GPU work uses it.
                unsafe { device.destroy_buffer(buffer, None) };
                return Err(describe(error));
            }
        };
        // SAFETY: `memory` was allocated with the type bits `requirements` allows for `buffer`, and neither is bound yet.
        let bound = unsafe { device.bind_buffer_memory(buffer, memory, 0) };
        let mapped = bound.and_then(|_| {
            // SAFETY: `memory` is host-visible (chosen by `find_memory_type`) and not mapped yet.
            unsafe { device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()) }
        });
        match mapped {
            Ok(pointer) => Ok(RecordMemory {
                buffer,
                memory,
                pointer: pointer.cast::<u8>(),
                slot_bytes,
                slot_count,
                flags,
            }),
            Err(error) => {
                // SAFETY: `buffer` was created above on this device and no GPU work uses it.
                unsafe { device.destroy_buffer(buffer, None) };
                // SAFETY: `memory` was allocated above on this device, is not mapped, and no GPU work uses it.
                unsafe { device.free_memory(memory, None) };
                Err(describe(error))
            }
        }
    }

    pub fn buffer(&self) -> vk::Buffer {
        self.buffer
    }

    pub fn mapped(&self) -> crate::recorder::Mapped {
        crate::recorder::Mapped { pointer: self.pointer }
    }

    pub fn total_bytes(&self) -> u64 {
        self.slot_bytes * self.slot_count as u64
    }

    pub fn coherent(&self) -> bool {
        self.flags.contains(vk::MemoryPropertyFlags::HOST_COHERENT)
    }

    /// Makes the GPU writes of one slot visible to the CPU when the memory is not coherent.
    pub unsafe fn invalidate(&self, device: &ash::Device, slot: usize) {
        if self.coherent() {
            return;
        }
        let range = vk::MappedMemoryRange::default()
            .memory(self.memory)
            .offset(slot as u64 * self.slot_bytes)
            .size(self.slot_bytes);
        // SAFETY: `range` names this object's mapped, non-coherent memory, and `slot` lies within it.
        let _ = unsafe { device.invalidate_mapped_memory_ranges(&[range]) };
    }

    pub unsafe fn destroy(self, device: &ash::Device) {
        // SAFETY: `self` owns the mapping, buffer and memory, created on `device`; consuming `self` ends their use.
        unsafe { device.unmap_memory(self.memory) };
        // SAFETY: `self` owns the buffer, created on `device`; the caller guarantees no GPU work still uses it.
        unsafe { device.destroy_buffer(self.buffer, None) };
        // SAFETY: `self` owns the memory, created on `device`; it is unmapped and its buffer destroyed.
        unsafe { device.free_memory(self.memory, None) };
    }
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
    // SAFETY: the caller holds the queue lock, so no other thread uses `queue` meanwhile.
    unsafe { device.queue_wait_idle(queue) }.map_err(describe)?;

    let mut readbacks: Vec<Readback> = Vec::new();
    for target in targets {
        let size = u64::from(target.width) * u64::from(target.height) * texel_size(target.format).unwrap_or(0);
        let buffer_info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(vk::BufferUsageFlags::TRANSFER_DST);
        // SAFETY: `device` is the live device from `tools`, and `buffer_info` outlives the call.
        let buffer = unsafe { device.create_buffer(&buffer_info, None) }.map_err(describe)?;
        // SAFETY: `buffer` was just created on this device.
        let requirements = unsafe { device.get_buffer_memory_requirements(buffer) };
        let (memory_type, _) = find_memory_type(
            &tools.memory,
            requirements.memory_type_bits,
            &[CACHED_COHERENT, COHERENT],
        )
        .ok_or_else(|| "no host visible memory".to_string())?;
        let allocate_info = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(memory_type);
        // SAFETY: `memory_type` came from this device's memory properties, and `allocate_info` outlives the call.
        let memory = unsafe { device.allocate_memory(&allocate_info, None) }.map_err(describe)?;
        // SAFETY: `memory` fits `buffer` per `requirements`, and neither is bound yet.
        unsafe { device.bind_buffer_memory(buffer, memory, 0) }.map_err(describe)?;
        readbacks.push(Readback { buffer, memory, size });
    }

    let pool_info = vk::CommandPoolCreateInfo::default()
        .queue_family_index(family)
        .flags(vk::CommandPoolCreateFlags::TRANSIENT);
    // SAFETY: `family` is the queue family of `queue` on this device, and `pool_info` outlives the call.
    let pool = unsafe { device.create_command_pool(&pool_info, None) }.map_err(describe)?;
    let buffer_allocate_info = vk::CommandBufferAllocateInfo::default()
        .command_pool(pool)
        .level(vk::CommandBufferLevel::PRIMARY)
        .command_buffer_count(1);
    // SAFETY: `pool` was just created on this device and is used by this thread only.
    let command_buffer = unsafe { device.allocate_command_buffers(&buffer_allocate_info) }.map_err(describe)?[0];
    let begin_info = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
    // SAFETY: `command_buffer` is freshly allocated, in the initial state, and recorded by this thread only.
    unsafe { device.begin_command_buffer(command_buffer, &begin_info) }.map_err(describe)?;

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
        // SAFETY: `command_buffer` is in the recording state, and `to_transfer` names a live image of this device.
        unsafe {
            device.cmd_pipeline_barrier(
                command_buffer,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_transfer],
            );
        }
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
        // SAFETY: the image is in TRANSFER_SRC_OPTIMAL after the barrier above, and `readback.buffer` is
        // sized for the target's extent.
        unsafe {
            device.cmd_copy_image_to_buffer(
                command_buffer,
                target.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                readback.buffer,
                &[copy],
            );
        }
        let restore = to_transfer
            .src_access_mask(vk::AccessFlags::TRANSFER_READ)
            .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
            .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .new_layout(target.layout);
        // SAFETY: `command_buffer` is still recording, and `restore` returns the image to its original layout.
        unsafe {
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
    }
    // SAFETY: `command_buffer` is in the recording state and recorded by this thread only.
    unsafe { device.end_command_buffer(command_buffer) }.map_err(describe)?;

    // SAFETY: `device` is the live device from `tools`.
    let fence = unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) }.map_err(describe)?;
    let buffers = [command_buffer];
    let submit = vk::SubmitInfo::default().command_buffers(&buffers);
    // SAFETY: the queue lock held by the caller serialises `queue`; the recorded buffer and fence are unsignalled and unused.
    unsafe { device.queue_submit(queue, &[submit], fence) }.map_err(describe)?;
    // SAFETY: `fence` was created above on this device.
    unsafe { device.wait_for_fences(&[fence], true, 10_000_000_000) }.map_err(describe)?;

    let mut index = String::new();
    for (target, readback) in targets.iter().zip(&readbacks) {
        // SAFETY: `readback.memory` is host-visible, unmapped, and its GPU writes completed in the fence wait above.
        let pointer = unsafe { device.map_memory(readback.memory, 0, readback.size, vk::MemoryMapFlags::empty()) }
            .map_err(describe)?;
        // SAFETY: the mapping covers `readback.size` bytes and stays mapped until the unmap below.
        let bytes = unsafe { std::slice::from_raw_parts(pointer as *const u8, readback.size as usize) };
        let file = format!("dump-{frame:06}-{}.raw", target.name);
        write_later(format!("{directory}/{file}"), bytes.to_vec());
        // SAFETY: `readback.memory` is mapped above, and `bytes` was copied by `to_vec` before this point.
        unsafe { device.unmap_memory(readback.memory) };
        index.push_str(&format!(
            "{file} format={:?} {}x{} layout_assumed={:?}\n",
            target.format, target.width, target.height, target.layout
        ));
    }

    // SAFETY: the fence wait above completed the submission, so the fence is idle.
    unsafe { device.destroy_fence(fence, None) };
    // SAFETY: the submission is complete, so the pool and its command buffer are no longer in use.
    unsafe { device.destroy_command_pool(pool, None) };
    for readback in readbacks {
        // SAFETY: the submission is complete, and the buffer is created by this function and used by nothing else.
        unsafe { device.destroy_buffer(readback.buffer, None) };
        // SAFETY: the memory is unmapped and its buffer destroyed.
        unsafe { device.free_memory(readback.memory, None) };
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_swapchain_extent_comes_from_the_first_swapchain_of_a_present() {
        let extent = vk::Extent2D {
            width: 1280,
            height: 800,
        };
        let swapchains = std::collections::HashMap::from([(42, (vk::Format::B8G8R8A8_UNORM, extent))]);
        let empty = vk::PresentInfoKHR::default();
        // SAFETY: the present info is a local with no swapchains.
        assert_eq!(unsafe { swapchain_extent(&swapchains, &raw const empty) }, None);
        let handles = [<vk::SwapchainKHR as Handle>::from_raw(42)];
        let info = vk::PresentInfoKHR::default().swapchains(&handles);
        // SAFETY: the present info points at a live one-element array.
        let found = unsafe { swapchain_extent(&swapchains, &raw const info) };
        assert_eq!(found, Some((vk::Format::B8G8R8A8_UNORM, extent)));
    }
}

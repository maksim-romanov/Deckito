//! Vulkan device, queue and command pool shared by the offline bench binaries.

use ash::vk;
use std::ffi::CStr;

pub struct Context {
    pub device: ash::Device,
    pub memory: vk::PhysicalDeviceMemoryProperties,
    pub queue: vk::Queue,
    pub pool: vk::CommandPool,
    pub timestamp_period: f32,
}

pub fn describe(error: vk::Result) -> String {
    format!("{error:?}")
}

pub fn find_memory(
    memory: &vk::PhysicalDeviceMemoryProperties,
    bits: u32,
    wanted: vk::MemoryPropertyFlags,
) -> Result<u32, String> {
    (0..memory.memory_type_count)
        .find(|&index| bits & (1 << index) != 0 && memory.memory_types[index as usize].property_flags.contains(wanted))
        .ok_or_else(|| "no suitable memory type".to_string())
}

/// Creates a host-visible buffer with its own memory.
///
/// # Safety
/// `context` must hold a live device and its memory properties.
pub unsafe fn create_buffer(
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

/// Records one command buffer with `record`, submits it and waits for the queue to go idle.
///
/// # Safety
/// The queue and pool of `context` must be used by the calling thread only, and `record` must only record into the buffer it is given.
pub unsafe fn submit_and_wait(context: &Context, record: impl FnOnce(vk::CommandBuffer)) -> Result<(), String> {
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

/// Arithmetic the device must support; `Half` also enables 16-bit storage and shader fp16.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Arithmetic {
    Single,
    Half,
}

/// Creates the instance, device, queue and command pool.
///
/// # Safety
/// The caller keeps the returned instance and context alive for as long as any handle made from them is in use.
pub unsafe fn create_context(arithmetic: Arithmetic) -> Result<(ash::Instance, Context, String), String> {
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
    if arithmetic == Arithmetic::Half {
        enabled.push(c"VK_KHR_shader_float16_int8".as_ptr());
    }
    let mut storage_16_bit = vk::PhysicalDevice16BitStorageFeatures::default().storage_buffer16_bit_access(true);
    let mut float_16 = vk::PhysicalDeviceShaderFloat16Int8Features::default().shader_float16(true);
    let mut device_info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queue_info)
        .enabled_extension_names(&enabled);
    if arithmetic == Arithmetic::Half {
        device_info = device_info.push_next(&mut storage_16_bit).push_next(&mut float_16);
    }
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

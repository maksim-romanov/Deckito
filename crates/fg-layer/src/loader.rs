use ash::vk;
use ash::vk::Handle;
use std::ffi::{c_char, c_void, CStr};
use std::mem::transmute;

use crate::dump;
use crate::lifetime::{destroy_device, destroy_instance, destroy_swapchain, device_wait_idle};
use crate::present::queue_present;
use crate::probe::{
    cmd_dispatch, cmd_dispatch_indirect, cmd_draw, cmd_draw_indexed, cmd_draw_indexed_indirect,
    cmd_draw_indexed_indirect_count, cmd_draw_indirect, cmd_draw_indirect_count,
};
use crate::registry::{device_fns_by_key, register_device};
use crate::registry::{dispatch_key, DeviceFns};
use crate::state::{lock, InstanceData};
use crate::swapchain::{create_swapchain, get_swapchain_images};
use crate::sync::{
    acquire_next_image, acquire_next_image2, queue_bind_sparse, queue_submit, queue_submit2, queue_wait_idle,
};
use crate::tracking::{
    cmd_begin_render_pass, cmd_begin_render_pass2, cmd_begin_rendering, cmd_pipeline_barrier, cmd_pipeline_barrier2,
    create_framebuffer, create_image, create_image_view, create_render_pass, create_render_pass2, destroy_image,
    get_device_queue, get_device_queue2,
};

pub(crate) const LOADER_INSTANCE_CREATE_INFO: i32 = 47;

pub(crate) const LOADER_DEVICE_CREATE_INFO: i32 = 48;

#[repr(C)]
pub(crate) struct Header {
    pub(crate) s_type: i32,
    pub(crate) p_next: *const Header,
}

#[repr(C)]
pub(crate) struct NegotiateInterface {
    pub(crate) s_type: u32,
    pub(crate) p_next: *mut c_void,
    pub(crate) version: u32,
    pub(crate) get_instance_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
    pub(crate) get_device_proc_addr: Option<vk::PFN_vkGetDeviceProcAddr>,
    pub(crate) get_physical_device_proc_addr: *const c_void,
}

#[repr(C)]
pub(crate) struct InstanceLink {
    pub(crate) next: *mut InstanceLink,
    pub(crate) get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    pub(crate) get_physical_device_proc_addr: *const c_void,
}

#[repr(C)]
pub(crate) struct DeviceLink {
    pub(crate) next: *mut DeviceLink,
    pub(crate) get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    pub(crate) get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
}

#[repr(C)]
pub(crate) struct LayerCreateInfo<Link> {
    pub(crate) s_type: i32,
    pub(crate) p_next: *const c_void,
    pub(crate) function: u32,
    pub(crate) link: *mut Link,
}

pub(crate) unsafe fn find_link<Link>(mut node: *const Header, wanted: i32) -> *mut LayerCreateInfo<Link> {
    while !node.is_null() {
        // SAFETY: `node` is non-null and the caller passes a valid Vulkan `pNext` chain whose nodes all start with a `Header`.
        let header = unsafe { &*node };
        if header.s_type == wanted {
            // SAFETY: a node whose `sType` is `wanted` is a `LayerCreateInfo`, which the loader lays out as `Header` plus fields.
            let function = unsafe { (*node.cast::<LayerCreateInfo<Link>>()).function };
            if function == 0 {
                return node as *mut LayerCreateInfo<Link>;
            }
        }
        node = header.p_next;
    }
    std::ptr::null_mut()
}

pub(crate) unsafe fn fetch<T: Copy>(
    get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
    device: vk::Device,
    names: &[&CStr],
) -> Option<T> {
    for name in names {
        // SAFETY: `get_device_proc_addr` is the next layer's entry point (caller contract) and `name` is NUL-terminated.
        if let Some(function) = unsafe { get_device_proc_addr(device, name.as_ptr()) } {
            // SAFETY: the caller picks `T` as the function-pointer type of the named entry point, the same size as `function`.
            return Some(unsafe { std::mem::transmute_copy(&function) });
        }
    }
    None
}

pub(crate) unsafe fn erase(address: usize) -> unsafe extern "system" fn() {
    // SAFETY: `address` is the address of an `extern "system"` function pointer of equal size (caller contract).
    unsafe { transmute(address) }
}

#[repr(C)]
struct DlInfo {
    file_name: *const c_char,
    base: *mut c_void,
    symbol_name: *const c_char,
    symbol_address: *mut c_void,
}

extern "C" {
    fn dladdr(address: *const c_void, info: *mut DlInfo) -> i32;
}

/// Name of the shared object that contains `address`, for logging which layer sits below this one.
pub(crate) fn library_of(address: usize) -> String {
    let mut info = DlInfo {
        file_name: std::ptr::null(),
        base: std::ptr::null_mut(),
        symbol_name: std::ptr::null(),
        symbol_address: std::ptr::null_mut(),
    };
    // SAFETY: `info` is a live local the call fills in; `dladdr` accepts any address.
    let found = unsafe { dladdr(address as *const c_void, &raw mut info) } != 0;
    if found && !info.file_name.is_null() {
        // SAFETY: on success `dladdr` sets `file_name` to a NUL-terminated string owned by the loader, valid while the library is mapped.
        return unsafe { CStr::from_ptr(info.file_name) }.to_string_lossy().into_owned();
    }
    "unknown".into()
}

pub(crate) unsafe extern "system" fn create_instance(
    info: *const vk::InstanceCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    instance: *mut vk::Instance,
) -> vk::Result {
    fg_core::guard::install_panic_hook();
    // SAFETY: the loader passes a valid `info` (caller contract).
    let chain = unsafe { (*info).p_next }.cast::<Header>();
    // SAFETY: `chain` is the loader's `pNext` chain of valid structures.
    let link_info = unsafe { find_link::<InstanceLink>(chain, LOADER_INSTANCE_CREATE_INFO) };
    if link_info.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    // SAFETY: `link_info` is non-null and the loader keeps its `link` chain node alive for this call.
    let link = unsafe { (*link_info).link };
    // SAFETY: `link` is the loader's layer-chain node, valid for the duration of this call.
    let next_get_instance_proc_addr = unsafe { (*link).get_instance_proc_addr };
    // SAFETY: `link` is the loader's layer-chain node, valid for this call; reading `next` advances to the next layer, as the layer protocol requires.
    let next_link = unsafe { (*link).next };
    // SAFETY: `link_info` is non-null and only this thread touches the loader's create info.
    unsafe { (*link_info).link = next_link };

    // SAFETY: `next_get_instance_proc_addr` is the next layer's entry point and the name is NUL-terminated.
    let create = unsafe { next_get_instance_proc_addr(vk::Instance::null(), c"vkCreateInstance".as_ptr()) };
    let Some(create) = create else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: the next layer returns the `vkCreateInstance` entry point for that name.
    let create: vk::PFN_vkCreateInstance = unsafe { transmute(create) };
    // SAFETY: `info`, `allocator` and `instance` are the caller's arguments, forwarded unchanged.
    let result = unsafe { create(info, allocator, instance) };
    if result == vk::Result::SUCCESS {
        // SAFETY: on success the driver wrote a valid handle through the non-null `instance`.
        let created = unsafe { *instance };
        lock().devices.instances.insert(
            dispatch_key(created.as_raw()),
            InstanceData {
                instance: created,
                get_instance_proc_addr: next_get_instance_proc_addr,
            },
        );
    }
    result
}

pub(crate) unsafe extern "system" fn create_device(
    physical_device: vk::PhysicalDevice,
    info: *const vk::DeviceCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    device: *mut vk::Device,
) -> vk::Result {
    // SAFETY: the loader passes a valid `info` (caller contract).
    let chain = unsafe { (*info).p_next }.cast::<Header>();
    // SAFETY: `chain` is the loader's `pNext` chain of valid structures.
    let link_info = unsafe { find_link::<DeviceLink>(chain, LOADER_DEVICE_CREATE_INFO) };
    if link_info.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    // SAFETY: `link_info` is non-null and the loader keeps its `link` chain node alive for this call.
    let link = unsafe { (*link_info).link };
    // SAFETY: `link` is the loader's layer-chain node, valid for the duration of this call.
    let next_get_instance_proc_addr = unsafe { (*link).get_instance_proc_addr };
    let next_library = library_of(next_get_instance_proc_addr as usize);
    lock().append("layer.log", &format!("next layer below (device): {next_library}\n"));
    // SAFETY: `link` is the loader's layer-chain node, still valid for this call.
    let gdpa = unsafe { (*link).get_device_proc_addr };
    // SAFETY: `link` is the loader's layer-chain node, valid for this call; reading `next` advances to the next layer, as the layer protocol requires.
    let next_link = unsafe { (*link).next };
    // SAFETY: `link_info` is non-null and only this thread touches the loader's create info.
    unsafe { (*link_info).link = next_link };

    let instance = lock()
        .devices
        .instances
        .get(&dispatch_key(physical_device.as_raw()))
        .map(|data| data.instance);
    let Some(instance) = instance else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: `next_get_instance_proc_addr` is the next layer's entry point, `instance` was created through it and the name is NUL-terminated.
    let create = unsafe { next_get_instance_proc_addr(instance, c"vkCreateDevice".as_ptr()) };
    let Some(create) = create else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: the next layer returns the `vkCreateDevice` entry point for that name.
    let create: vk::PFN_vkCreateDevice = unsafe { transmute(create) };
    // SAFETY: the arguments are the caller's, forwarded unchanged.
    let result = unsafe { create(physical_device, info, allocator, device) };
    if result != vk::Result::SUCCESS {
        return result;
    }

    // SAFETY: on success the driver wrote a valid handle through the non-null `device`.
    let handle = unsafe { *device };
    macro_rules! fetch_function {
        ($($name:expr),+) => {
            // SAFETY: `gdpa` is the next layer's `vkGetDeviceProcAddr`, `handle` the device just created, and the field type is the PFN of the named entry points.
            unsafe { fetch(gdpa, handle, &[$($name),+]) }
        };
    }
    let fns = DeviceFns {
        get_device_proc_addr: Some(gdpa),
        create_image: fetch_function!(c"vkCreateImage"),
        destroy_image: fetch_function!(c"vkDestroyImage"),
        create_image_view: fetch_function!(c"vkCreateImageView"),
        create_framebuffer: fetch_function!(c"vkCreateFramebuffer"),
        create_swapchain: fetch_function!(c"vkCreateSwapchainKHR"),
        queue_present: fetch_function!(c"vkQueuePresentKHR"),
        begin_render_pass: fetch_function!(c"vkCmdBeginRenderPass"),
        begin_render_pass2: fetch_function!(c"vkCmdBeginRenderPass2", c"vkCmdBeginRenderPass2KHR"),
        begin_rendering: fetch_function!(c"vkCmdBeginRendering", c"vkCmdBeginRenderingKHR"),
        draw: fetch_function!(c"vkCmdDraw"),
        draw_indexed: fetch_function!(c"vkCmdDrawIndexed"),
        draw_indirect: fetch_function!(c"vkCmdDrawIndirect"),
        draw_indexed_indirect: fetch_function!(c"vkCmdDrawIndexedIndirect"),
        draw_indirect_count: fetch_function!(
            c"vkCmdDrawIndirectCount",
            c"vkCmdDrawIndirectCountKHR",
            c"vkCmdDrawIndirectCountAMD"
        ),
        draw_indexed_indirect_count: fetch_function!(
            c"vkCmdDrawIndexedIndirectCount",
            c"vkCmdDrawIndexedIndirectCountKHR",
            c"vkCmdDrawIndexedIndirectCountAMD"
        ),
        dispatch: fetch_function!(c"vkCmdDispatch"),
        dispatch_indirect: fetch_function!(c"vkCmdDispatchIndirect"),
        create_render_pass: fetch_function!(c"vkCreateRenderPass"),
        create_render_pass2: fetch_function!(c"vkCreateRenderPass2", c"vkCreateRenderPass2KHR"),
        pipeline_barrier: fetch_function!(c"vkCmdPipelineBarrier"),
        pipeline_barrier2: fetch_function!(c"vkCmdPipelineBarrier2", c"vkCmdPipelineBarrier2KHR"),
        get_device_queue: fetch_function!(c"vkGetDeviceQueue"),
        get_device_queue2: fetch_function!(c"vkGetDeviceQueue2"),
        get_swapchain_images: fetch_function!(c"vkGetSwapchainImagesKHR"),
        queue_submit: fetch_function!(c"vkQueueSubmit"),
        queue_submit2: fetch_function!(c"vkQueueSubmit2", c"vkQueueSubmit2KHR"),
        queue_wait_idle: fetch_function!(c"vkQueueWaitIdle"),
        queue_bind_sparse: fetch_function!(c"vkQueueBindSparse"),
        acquire_next_image: fetch_function!(c"vkAcquireNextImageKHR"),
        acquire_next_image2: fetch_function!(c"vkAcquireNextImage2KHR"),
        destroy_swapchain: fetch_function!(c"vkDestroySwapchainKHR"),
        device_wait_idle: fetch_function!(c"vkDeviceWaitIdle"),
        destroy_device: fetch_function!(c"vkDestroyDevice"),
    };

    let resolve = |name: &CStr| {
        // SAFETY: `gdpa` is the next layer's entry point and `name` is NUL-terminated.
        let function = unsafe { gdpa(handle, name.as_ptr()) };
        function.map_or(std::ptr::null(), |function| function as *const c_void)
    };
    // SAFETY: `resolve` returns entry points of the device behind `handle`.
    let ash_device = unsafe { ash::Device::load_with(resolve, handle) };
    let mut memory = vk::PhysicalDeviceMemoryProperties::default();
    // SAFETY: `next_get_instance_proc_addr` is the next layer's entry point, `instance` was created through it and the name is NUL-terminated.
    let memory_function =
        unsafe { next_get_instance_proc_addr(instance, c"vkGetPhysicalDeviceMemoryProperties".as_ptr()) };
    if let Some(function) = memory_function {
        // SAFETY: the next layer returns the `vkGetPhysicalDeviceMemoryProperties` entry point for that name.
        let function: vk::PFN_vkGetPhysicalDeviceMemoryProperties = unsafe { transmute(function) };
        // SAFETY: `physical_device` belongs to `instance` and `memory` is a live local.
        unsafe { function(physical_device, &raw mut memory) };
    }
    let mut properties = vk::PhysicalDeviceProperties::default();
    // SAFETY: `next_get_instance_proc_addr` is the next layer's entry point and the name is NUL-terminated.
    let properties_function =
        unsafe { next_get_instance_proc_addr(instance, c"vkGetPhysicalDeviceProperties".as_ptr()) };
    if let Some(function) = properties_function {
        // SAFETY: the next layer returns the `vkGetPhysicalDeviceProperties` entry point for that name.
        let function: vk::PFN_vkGetPhysicalDeviceProperties = unsafe { transmute(function) };
        // SAFETY: `physical_device` belongs to `instance` and `properties` is a live local.
        unsafe { function(physical_device, &raw mut properties) };
    }
    let tools = dump::Tools {
        get_swapchain_images: fetch_function!(c"vkGetSwapchainImagesKHR"),
        memory,
        timestamp_period: properties.limits.timestamp_period,
        device: ash_device,
    };
    let key = dispatch_key(handle.as_raw());
    register_device(key, fns);
    lock().devices.tools.insert(key, std::sync::Arc::new(tools));
    result
}

/// Calls that are hooked only to count draws and dispatches for the pass listings; without a
/// capture request the game calls the driver directly.
pub(crate) fn is_probe_only(name: &[u8]) -> bool {
    name.starts_with(b"vkCmdDraw") || name.starts_with(b"vkCmdDispatch") || name.starts_with(b"vkCmdBeginRendering")
}

fn probing_requested() -> bool {
    !lock().analysis.capture_frames.is_empty()
}

pub(crate) fn intercepted(name: &CStr, probing: bool) -> vk::PFN_vkVoidFunction {
    if !probing && is_probe_only(name.to_bytes()) {
        return None;
    }
    let address: usize = match name.to_bytes() {
        b"vkCreateImage" => create_image as *const () as usize,
        b"vkDestroyImage" => destroy_image as *const () as usize,
        b"vkCreateImageView" => create_image_view as *const () as usize,
        b"vkCreateFramebuffer" => create_framebuffer as *const () as usize,
        b"vkCreateSwapchainKHR" => create_swapchain as *const () as usize,
        b"vkQueuePresentKHR" => queue_present as *const () as usize,
        b"vkCmdBeginRenderPass" => cmd_begin_render_pass as *const () as usize,
        b"vkCmdBeginRenderPass2" | b"vkCmdBeginRenderPass2KHR" => cmd_begin_render_pass2 as *const () as usize,
        b"vkCmdBeginRendering" | b"vkCmdBeginRenderingKHR" => cmd_begin_rendering as *const () as usize,
        b"vkCmdDraw" => cmd_draw as *const () as usize,
        b"vkCmdDrawIndexed" => cmd_draw_indexed as *const () as usize,
        b"vkCmdDrawIndirect" => cmd_draw_indirect as *const () as usize,
        b"vkCmdDrawIndexedIndirect" => cmd_draw_indexed_indirect as *const () as usize,
        b"vkCmdDrawIndirectCount" | b"vkCmdDrawIndirectCountKHR" | b"vkCmdDrawIndirectCountAMD" => {
            cmd_draw_indirect_count as *const () as usize
        }
        b"vkCmdDrawIndexedIndirectCount"
        | b"vkCmdDrawIndexedIndirectCountKHR"
        | b"vkCmdDrawIndexedIndirectCountAMD" => cmd_draw_indexed_indirect_count as *const () as usize,
        b"vkCmdDispatch" => cmd_dispatch as *const () as usize,
        b"vkCmdDispatchIndirect" => cmd_dispatch_indirect as *const () as usize,
        b"vkCreateRenderPass" => create_render_pass as *const () as usize,
        b"vkCreateRenderPass2" | b"vkCreateRenderPass2KHR" => create_render_pass2 as *const () as usize,
        b"vkCmdPipelineBarrier" => cmd_pipeline_barrier as *const () as usize,
        b"vkCmdPipelineBarrier2" | b"vkCmdPipelineBarrier2KHR" => cmd_pipeline_barrier2 as *const () as usize,
        b"vkGetDeviceQueue" => get_device_queue as *const () as usize,
        b"vkGetDeviceQueue2" => get_device_queue2 as *const () as usize,
        b"vkGetSwapchainImagesKHR" => get_swapchain_images as *const () as usize,
        b"vkQueueSubmit" => queue_submit as *const () as usize,
        b"vkQueueSubmit2" | b"vkQueueSubmit2KHR" => queue_submit2 as *const () as usize,
        b"vkQueueBindSparse" => queue_bind_sparse as *const () as usize,
        b"vkQueueWaitIdle" => queue_wait_idle as *const () as usize,
        b"vkDestroySwapchainKHR" => destroy_swapchain as *const () as usize,
        b"vkDeviceWaitIdle" => device_wait_idle as *const () as usize,
        b"vkDestroyDevice" => destroy_device as *const () as usize,
        b"vkDestroyInstance" => destroy_instance as *const () as usize,
        b"vkAcquireNextImageKHR" => acquire_next_image as *const () as usize,
        b"vkAcquireNextImage2KHR" => acquire_next_image2 as *const () as usize,
        _ => return None,
    };
    // SAFETY: every address above is the address of an `extern "system"` hook of this layer.
    Some(unsafe { erase(address) })
}

pub(crate) unsafe extern "system" fn get_device_proc_addr(
    device: vk::Device,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    // SAFETY: the loader passes a NUL-terminated function name.
    let name = unsafe { CStr::from_ptr(name) };
    if name == c"vkGetDeviceProcAddr" {
        // SAFETY: `get_device_proc_addr` is an `extern "system"` function of this layer.
        return Some(unsafe { erase(get_device_proc_addr as *const () as usize) });
    }
    let next = device_fns_by_key(dispatch_key(device.as_raw())).and_then(|fns| fns.get_device_proc_addr)?;
    // SAFETY: `next` is the next layer's `vkGetDeviceProcAddr` for this device and `name` is NUL-terminated.
    let original = unsafe { next(device, name.as_ptr()) }?;
    Some(intercepted(name, probing_requested()).unwrap_or(original))
}

pub(crate) unsafe extern "system" fn get_instance_proc_addr(
    instance: vk::Instance,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    // SAFETY: the loader passes a NUL-terminated function name.
    let name = unsafe { CStr::from_ptr(name) };
    match name.to_bytes() {
        // SAFETY: `create_instance` is an `extern "system"` function of this layer.
        b"vkCreateInstance" => return Some(unsafe { erase(create_instance as *const () as usize) }),
        // SAFETY: `get_instance_proc_addr` is an `extern "system"` function of this layer.
        b"vkGetInstanceProcAddr" => return Some(unsafe { erase(get_instance_proc_addr as *const () as usize) }),
        // SAFETY: `get_device_proc_addr` is an `extern "system"` function of this layer.
        b"vkGetDeviceProcAddr" => return Some(unsafe { erase(get_device_proc_addr as *const () as usize) }),
        // SAFETY: `create_device` is an `extern "system"` function of this layer.
        b"vkCreateDevice" => return Some(unsafe { erase(create_device as *const () as usize) }),
        _ => {}
    }
    if instance == vk::Instance::null() {
        return None;
    }
    let next = lock()
        .devices
        .instances
        .get(&dispatch_key(instance.as_raw()))
        .map(|data| data.get_instance_proc_addr)?;
    // SAFETY: `next` is the next layer's `vkGetInstanceProcAddr` recorded for this instance and `name` is NUL-terminated.
    let original = unsafe { next(instance, name.as_ptr()) }?;
    Some(intercepted(name, probing_requested()).unwrap_or(original))
}

#[no_mangle]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(interface: *mut NegotiateInterface) -> vk::Result {
    // SAFETY: the loader passes a valid, exclusive `NegotiateInterface` (caller contract).
    let interface = unsafe { &mut *interface };
    interface.version = interface.version.min(2);
    interface.get_instance_proc_addr = Some(get_instance_proc_addr);
    interface.get_device_proc_addr = Some(get_device_proc_addr);
    interface.get_physical_device_proc_addr = std::ptr::null();
    vk::Result::SUCCESS
}

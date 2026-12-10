use ash::vk;
use ash::vk::Handle;
use std::ffi::{c_char, c_void, CStr};
use std::mem::transmute;

use crate::dump;
use crate::lifetime::*;
use crate::present::*;
use crate::probe::*;
use crate::registry::*;
use crate::state::*;
use crate::swapchain::*;
use crate::sync::*;
use crate::tracking::*;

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
        if (*node).s_type == wanted && (*(node as *const LayerCreateInfo<Link>)).function == 0 {
            return node as *mut LayerCreateInfo<Link>;
        }
        node = (*node).p_next;
    }
    std::ptr::null_mut()
}

pub(crate) unsafe fn fetch<T: Copy>(
    get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
    device: vk::Device,
    names: &[&CStr],
) -> Option<T> {
    for name in names {
        if let Some(function) = get_device_proc_addr(device, name.as_ptr()) {
            return Some(std::mem::transmute_copy(&function));
        }
    }
    None
}

pub(crate) unsafe fn erase(address: usize) -> unsafe extern "system" fn() {
    transmute(address)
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
    unsafe {
        if dladdr(address as *const c_void, &mut info) != 0 && !info.file_name.is_null() {
            return CStr::from_ptr(info.file_name).to_string_lossy().into_owned();
        }
    }
    "unknown".into()
}

pub(crate) unsafe extern "system" fn create_instance(
    info: *const vk::InstanceCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    instance: *mut vk::Instance,
) -> vk::Result {
    crate::guard::install_panic_hook();
    let link_info = find_link::<InstanceLink>((*info).p_next as *const Header, LOADER_INSTANCE_CREATE_INFO);
    if link_info.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let next_get_instance_proc_addr = (*(*link_info).link).get_instance_proc_addr;
    (*link_info).link = (*(*link_info).link).next;

    let Some(create) = next_get_instance_proc_addr(vk::Instance::null(), c"vkCreateInstance".as_ptr()) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let create: vk::PFN_vkCreateInstance = transmute(create);
    let result = create(info, allocator, instance);
    if result == vk::Result::SUCCESS {
        lock().instances.insert(
            dispatch_key((*instance).as_raw()),
            InstanceData {
                instance: *instance,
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
    let link_info = find_link::<DeviceLink>((*info).p_next as *const Header, LOADER_DEVICE_CREATE_INFO);
    if link_info.is_null() {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    }
    let next_get_instance_proc_addr = (*(*link_info).link).get_instance_proc_addr;
    let next_library = library_of(next_get_instance_proc_addr as usize);
    lock().append("layer.log", &format!("next layer below (device): {next_library}\n"));
    let gdpa = (*(*link_info).link).get_device_proc_addr;
    (*link_info).link = (*(*link_info).link).next;

    let instance = lock()
        .instances
        .get(&dispatch_key(physical_device.as_raw()))
        .map(|data| data.instance);
    let Some(instance) = instance else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let Some(create) = next_get_instance_proc_addr(instance, c"vkCreateDevice".as_ptr()) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    let create: vk::PFN_vkCreateDevice = transmute(create);
    let result = create(physical_device, info, allocator, device);
    if result != vk::Result::SUCCESS {
        return result;
    }

    let handle = *device;
    let fns = DeviceFns {
        get_device_proc_addr: Some(gdpa),
        create_image: fetch(gdpa, handle, &[c"vkCreateImage"]),
        destroy_image: fetch(gdpa, handle, &[c"vkDestroyImage"]),
        create_image_view: fetch(gdpa, handle, &[c"vkCreateImageView"]),
        create_framebuffer: fetch(gdpa, handle, &[c"vkCreateFramebuffer"]),
        create_swapchain: fetch(gdpa, handle, &[c"vkCreateSwapchainKHR"]),
        queue_present: fetch(gdpa, handle, &[c"vkQueuePresentKHR"]),
        begin_render_pass: fetch(gdpa, handle, &[c"vkCmdBeginRenderPass"]),
        begin_render_pass2: fetch(gdpa, handle, &[c"vkCmdBeginRenderPass2", c"vkCmdBeginRenderPass2KHR"]),
        begin_rendering: fetch(gdpa, handle, &[c"vkCmdBeginRendering", c"vkCmdBeginRenderingKHR"]),
        draw: fetch(gdpa, handle, &[c"vkCmdDraw"]),
        draw_indexed: fetch(gdpa, handle, &[c"vkCmdDrawIndexed"]),
        draw_indirect: fetch(gdpa, handle, &[c"vkCmdDrawIndirect"]),
        draw_indexed_indirect: fetch(gdpa, handle, &[c"vkCmdDrawIndexedIndirect"]),
        draw_indirect_count: fetch(
            gdpa,
            handle,
            &[
                c"vkCmdDrawIndirectCount",
                c"vkCmdDrawIndirectCountKHR",
                c"vkCmdDrawIndirectCountAMD",
            ],
        ),
        draw_indexed_indirect_count: fetch(
            gdpa,
            handle,
            &[
                c"vkCmdDrawIndexedIndirectCount",
                c"vkCmdDrawIndexedIndirectCountKHR",
                c"vkCmdDrawIndexedIndirectCountAMD",
            ],
        ),
        dispatch: fetch(gdpa, handle, &[c"vkCmdDispatch"]),
        dispatch_indirect: fetch(gdpa, handle, &[c"vkCmdDispatchIndirect"]),
        create_render_pass: fetch(gdpa, handle, &[c"vkCreateRenderPass"]),
        create_render_pass2: fetch(gdpa, handle, &[c"vkCreateRenderPass2", c"vkCreateRenderPass2KHR"]),
        pipeline_barrier: fetch(gdpa, handle, &[c"vkCmdPipelineBarrier"]),
        pipeline_barrier2: fetch(gdpa, handle, &[c"vkCmdPipelineBarrier2", c"vkCmdPipelineBarrier2KHR"]),
        get_device_queue: fetch(gdpa, handle, &[c"vkGetDeviceQueue"]),
        get_device_queue2: fetch(gdpa, handle, &[c"vkGetDeviceQueue2"]),
        get_swapchain_images: fetch(gdpa, handle, &[c"vkGetSwapchainImagesKHR"]),
        queue_submit: fetch(gdpa, handle, &[c"vkQueueSubmit"]),
        queue_submit2: fetch(gdpa, handle, &[c"vkQueueSubmit2", c"vkQueueSubmit2KHR"]),
        queue_wait_idle: fetch(gdpa, handle, &[c"vkQueueWaitIdle"]),
        queue_bind_sparse: fetch(gdpa, handle, &[c"vkQueueBindSparse"]),
        acquire_next_image: fetch(gdpa, handle, &[c"vkAcquireNextImageKHR"]),
        acquire_next_image2: fetch(gdpa, handle, &[c"vkAcquireNextImage2KHR"]),
        destroy_swapchain: fetch(gdpa, handle, &[c"vkDestroySwapchainKHR"]),
        device_wait_idle: fetch(gdpa, handle, &[c"vkDeviceWaitIdle"]),
        destroy_device: fetch(gdpa, handle, &[c"vkDestroyDevice"]),
    };

    let ash_device = ash::Device::load_with(
        |name| gdpa(handle, name.as_ptr()).map_or(std::ptr::null(), |f| f as *const c_void),
        handle,
    );
    let mut memory = vk::PhysicalDeviceMemoryProperties::default();
    if let Some(function) = next_get_instance_proc_addr(instance, c"vkGetPhysicalDeviceMemoryProperties".as_ptr()) {
        let function: vk::PFN_vkGetPhysicalDeviceMemoryProperties = transmute(function);
        function(physical_device, &mut memory);
    }
    let mut properties = vk::PhysicalDeviceProperties::default();
    if let Some(function) = next_get_instance_proc_addr(instance, c"vkGetPhysicalDeviceProperties".as_ptr()) {
        let function: vk::PFN_vkGetPhysicalDeviceProperties = transmute(function);
        function(physical_device, &mut properties);
    }
    let tools = dump::Tools {
        get_swapchain_images: fetch(gdpa, handle, &[c"vkGetSwapchainImagesKHR"]),
        memory,
        timestamp_period: properties.limits.timestamp_period,
        device: ash_device,
    };
    let key = dispatch_key(handle.as_raw());
    register_device(key, fns);
    lock().tools.insert(key, std::sync::Arc::new(tools));
    result
}

pub(crate) fn intercepted(name: &CStr) -> vk::PFN_vkVoidFunction {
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
    Some(unsafe { erase(address) })
}

pub(crate) unsafe extern "system" fn get_device_proc_addr(
    device: vk::Device,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    let name = CStr::from_ptr(name);
    if name == c"vkGetDeviceProcAddr" {
        return Some(erase(get_device_proc_addr as *const () as usize));
    }
    let next = device_fns_by_key(dispatch_key(device.as_raw())).and_then(|fns| fns.get_device_proc_addr)?;
    let original = next(device, name.as_ptr())?;
    Some(intercepted(name).unwrap_or(original))
}

pub(crate) unsafe extern "system" fn get_instance_proc_addr(
    instance: vk::Instance,
    name: *const c_char,
) -> vk::PFN_vkVoidFunction {
    let name = CStr::from_ptr(name);
    match name.to_bytes() {
        b"vkCreateInstance" => return Some(erase(create_instance as *const () as usize)),
        b"vkGetInstanceProcAddr" => return Some(erase(get_instance_proc_addr as *const () as usize)),
        b"vkGetDeviceProcAddr" => return Some(erase(get_device_proc_addr as *const () as usize)),
        b"vkCreateDevice" => return Some(erase(create_device as *const () as usize)),
        _ => {}
    }
    if instance == vk::Instance::null() {
        return None;
    }
    let next = lock()
        .instances
        .get(&dispatch_key(instance.as_raw()))
        .map(|data| data.get_instance_proc_addr)?;
    let original = next(instance, name.as_ptr())?;
    Some(intercepted(name).unwrap_or(original))
}

#[no_mangle]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(interface: *mut NegotiateInterface) -> vk::Result {
    let interface = &mut *interface;
    interface.version = interface.version.min(2);
    interface.get_instance_proc_addr = Some(get_instance_proc_addr);
    interface.get_device_proc_addr = Some(get_device_proc_addr);
    interface.get_physical_device_proc_addr = std::ptr::null();
    vk::Result::SUCCESS
}

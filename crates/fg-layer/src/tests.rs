//! Characterization tests: the layer is driven through the loader interface against a fake next
//! layer that records every call it receives. They pin the loader plumbing and the passthrough
//! behaviour so that restructuring the layer cannot change what the driver sees.

#![expect(
    clippy::undocumented_unsafe_blocks,
    clippy::multiple_unsafe_ops_per_block,
    reason = "the fake next layer is built from transmuted function pointers that are only called by the tests"
)]

use crate::loader::*;
use ash::vk;
use ash::vk::Handle;
use std::ffi::{c_char, c_void, CStr};
use std::mem::transmute;
use std::ptr;
use std::sync::Mutex;

const INSTANCE_KEY: usize = 0x1000;
const DEVICE_KEY: usize = 0x2000;

static TRACE: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn record(name: &'static str) {
    TRACE.lock().unwrap().push(name);
}

fn take_trace() -> Vec<&'static str> {
    std::mem::take(&mut *TRACE.lock().unwrap())
}

fn handle(key: usize) -> u64 {
    std::ptr::from_mut::<[usize; 2]>(Box::leak(Box::new([key, 0usize]))) as u64
}

unsafe extern "system" fn fake_create_instance(
    _: *const vk::InstanceCreateInfo<'_>,
    _: *const vk::AllocationCallbacks<'_>,
    instance: *mut vk::Instance,
) -> vk::Result {
    unsafe {
        record("vkCreateInstance");
        *instance = vk::Instance::from_raw(handle(INSTANCE_KEY));
        vk::Result::SUCCESS
    }
}

unsafe extern "system" fn fake_create_device(
    _: vk::PhysicalDevice,
    _: *const vk::DeviceCreateInfo<'_>,
    _: *const vk::AllocationCallbacks<'_>,
    device: *mut vk::Device,
) -> vk::Result {
    unsafe {
        record("vkCreateDevice");
        *device = vk::Device::from_raw(handle(DEVICE_KEY));
        vk::Result::SUCCESS
    }
}

unsafe extern "system" fn fake_memory_properties(_: vk::PhysicalDevice, _: *mut vk::PhysicalDeviceMemoryProperties) {
    record("vkGetPhysicalDeviceMemoryProperties");
}

unsafe extern "system" fn fake_properties(_: vk::PhysicalDevice, _: *mut vk::PhysicalDeviceProperties) {
    record("vkGetPhysicalDeviceProperties");
}

unsafe extern "system" fn fake_present(_: vk::Queue, _: *const vk::PresentInfoKHR<'_>) -> vk::Result {
    record("vkQueuePresentKHR");
    vk::Result::SUCCESS
}

unsafe extern "system" fn fake_submit(_: vk::Queue, _: u32, _: *const vk::SubmitInfo<'_>, _: vk::Fence) -> vk::Result {
    record("vkQueueSubmit");
    vk::Result::SUCCESS
}

unsafe extern "system" fn fake_create_image(
    _: vk::Device,
    _: *const vk::ImageCreateInfo<'_>,
    _: *const vk::AllocationCallbacks<'_>,
    image: *mut vk::Image,
) -> vk::Result {
    unsafe {
        record("vkCreateImage");
        *image = vk::Image::from_raw(0xabc);
        vk::Result::SUCCESS
    }
}

unsafe extern "system" fn fake_destroy_image(_: vk::Device, _: vk::Image, _: *const vk::AllocationCallbacks<'_>) {
    record("vkDestroyImage");
}

unsafe extern "system" fn fake_acquire(
    _: vk::Device,
    _: vk::SwapchainKHR,
    _: u64,
    _: vk::Semaphore,
    _: vk::Fence,
    index: *mut u32,
) -> vk::Result {
    unsafe {
        record("vkAcquireNextImageKHR");
        *index = 2;
        vk::Result::SUCCESS
    }
}

unsafe extern "system" fn fake_destroy_swapchain(
    _: vk::Device,
    _: vk::SwapchainKHR,
    _: *const vk::AllocationCallbacks<'_>,
) {
    record("vkDestroySwapchainKHR");
}

unsafe extern "system" fn fake_device_wait_idle(_: vk::Device) -> vk::Result {
    record("vkDeviceWaitIdle");
    vk::Result::SUCCESS
}

unsafe extern "system" fn fake_destroy_device(_: vk::Device, _: *const vk::AllocationCallbacks<'_>) {
    record("vkDestroyDevice");
}

unsafe extern "system" fn fake_destroy_instance(_: vk::Instance, _: *const vk::AllocationCallbacks<'_>) {
    record("vkDestroyInstance");
}

unsafe extern "system" fn fake_get_instance_proc_addr(_: vk::Instance, name: *const c_char) -> vk::PFN_vkVoidFunction {
    unsafe {
        let address: usize = match CStr::from_ptr(name).to_bytes() {
            b"vkCreateInstance" => fake_create_instance as *const () as usize,
            b"vkCreateDevice" => fake_create_device as *const () as usize,
            b"vkGetPhysicalDeviceMemoryProperties" => fake_memory_properties as *const () as usize,
            b"vkGetPhysicalDeviceProperties" => fake_properties as *const () as usize,
            b"vkDestroyInstance" => fake_destroy_instance as *const () as usize,
            _ => return None,
        };
        Some(erase(address))
    }
}

unsafe extern "system" fn fake_get_device_proc_addr(_: vk::Device, name: *const c_char) -> vk::PFN_vkVoidFunction {
    unsafe {
        let address: usize = match CStr::from_ptr(name).to_bytes() {
            b"vkQueuePresentKHR" => fake_present as *const () as usize,
            b"vkQueueSubmit" => fake_submit as *const () as usize,
            b"vkCreateImage" => fake_create_image as *const () as usize,
            b"vkDestroyImage" => fake_destroy_image as *const () as usize,
            b"vkAcquireNextImageKHR" => fake_acquire as *const () as usize,
            b"vkDestroySwapchainKHR" => fake_destroy_swapchain as *const () as usize,
            b"vkDeviceWaitIdle" => fake_device_wait_idle as *const () as usize,
            b"vkDestroyDevice" => fake_destroy_device as *const () as usize,
            _ => return None,
        };
        Some(erase(address))
    }
}

const HOOKED: &[&str] = &[
    "vkCreateImage",
    "vkDestroyImage",
    "vkCreateImageView",
    "vkCreateFramebuffer",
    "vkCreateSwapchainKHR",
    "vkQueuePresentKHR",
    "vkCmdBeginRenderPass",
    "vkCmdBeginRenderPass2",
    "vkCmdBeginRenderPass2KHR",
    "vkCmdBeginRendering",
    "vkCmdBeginRenderingKHR",
    "vkCmdDraw",
    "vkCmdDrawIndexed",
    "vkCmdDrawIndirect",
    "vkCmdDrawIndexedIndirect",
    "vkCmdDrawIndirectCount",
    "vkCmdDrawIndirectCountKHR",
    "vkCmdDrawIndirectCountAMD",
    "vkCmdDrawIndexedIndirectCount",
    "vkCmdDrawIndexedIndirectCountKHR",
    "vkCmdDrawIndexedIndirectCountAMD",
    "vkCmdDispatch",
    "vkCmdDispatchIndirect",
    "vkCreateRenderPass",
    "vkCreateRenderPass2",
    "vkCreateRenderPass2KHR",
    "vkCmdPipelineBarrier",
    "vkCmdPipelineBarrier2",
    "vkCmdPipelineBarrier2KHR",
    "vkGetDeviceQueue",
    "vkGetDeviceQueue2",
    "vkGetSwapchainImagesKHR",
    "vkQueueSubmit",
    "vkQueueSubmit2",
    "vkQueueSubmit2KHR",
    "vkQueueBindSparse",
    "vkQueueWaitIdle",
    "vkAcquireNextImageKHR",
    "vkAcquireNextImage2KHR",
    "vkDestroySwapchainKHR",
    "vkDeviceWaitIdle",
    "vkDestroyDevice",
    "vkDestroyInstance",
];

fn name_address(name: &str, probing: bool) -> usize {
    let name = std::ffi::CString::new(name).unwrap();
    intercepted(&name, probing).map_or(0, |function| function as usize)
}

#[test]
fn intercepted_names_are_pinned() {
    for name in HOOKED {
        assert_ne!(name_address(name, true), 0, "{name} must be intercepted");
    }
    for name in ["vkAllocateMemory", "vkCreateBuffer"] {
        assert_eq!(name_address(name, true), 0, "{name} is not intercepted");
    }
}

#[test]
fn draw_and_dispatch_are_hooked_only_when_a_capture_is_requested() {
    for name in HOOKED.iter().filter(|name| is_probe_only(name.as_bytes())) {
        assert_eq!(name_address(name, false), 0, "{name} must go straight to the driver");
    }
    for name in [
        "vkCmdDraw",
        "vkCmdDispatch",
        "vkCmdBeginRendering",
        "vkCmdDrawIndexedIndirectCountKHR",
    ] {
        assert!(is_probe_only(name.as_bytes()), "{name}");
    }
    for name in ["vkCmdBeginRenderPass", "vkCmdPipelineBarrier", "vkQueueSubmit"] {
        assert!(!is_probe_only(name.as_bytes()), "{name}");
        assert_ne!(name_address(name, false), 0, "{name} stays hooked");
    }
}

#[test]
fn find_link_matches_only_link_nodes() {
    unsafe {
        let mut link = InstanceLink {
            next: ptr::null_mut(),
            get_instance_proc_addr: fake_get_instance_proc_addr,
            get_physical_device_proc_addr: ptr::null(),
        };
        let mut callback = LayerCreateInfo::<InstanceLink> {
            s_type: LOADER_INSTANCE_CREATE_INFO,
            p_next: ptr::null(),
            function: 1,
            link: ptr::null_mut(),
        };
        let mut chain = LayerCreateInfo::<InstanceLink> {
            s_type: LOADER_INSTANCE_CREATE_INFO,
            p_next: &raw mut callback as *const c_void,
            function: 0,
            link: &raw mut link,
        };
        let found = find_link::<InstanceLink>(&raw mut chain as *const Header, LOADER_INSTANCE_CREATE_INFO);
        assert_eq!(found, &raw mut chain);
        let skipped = find_link::<InstanceLink>(&raw mut callback as *const Header, LOADER_INSTANCE_CREATE_INFO);
        assert!(skipped.is_null());
        let other_type = find_link::<InstanceLink>(&raw mut chain as *const Header, LOADER_DEVICE_CREATE_INFO);
        assert!(other_type.is_null());
    }
}

#[test]
fn loader_flow_and_passthrough_trace() {
    let profile = std::env::temp_dir().join("deckfg-test-profile.toml");
    std::fs::write(&profile, "mode = off\n").unwrap();
    std::env::set_var("DECKFG_PROFILE", &profile);
    take_trace();

    unsafe {
        let mut interface = NegotiateInterface {
            s_type: 1,
            p_next: ptr::null_mut(),
            version: 7,
            get_instance_proc_addr: None,
            get_device_proc_addr: None,
            get_physical_device_proc_addr: ptr::null(),
        };
        assert_eq!(
            vkNegotiateLoaderLayerInterfaceVersion(&raw mut interface),
            vk::Result::SUCCESS
        );
        assert_eq!(interface.version, 2);
        let layer_gipa = interface.get_instance_proc_addr.unwrap();

        let mut instance_link = InstanceLink {
            next: ptr::null_mut(),
            get_instance_proc_addr: fake_get_instance_proc_addr,
            get_physical_device_proc_addr: ptr::null(),
        };
        let instance_chain = LayerCreateInfo::<InstanceLink> {
            s_type: LOADER_INSTANCE_CREATE_INFO,
            p_next: ptr::null(),
            function: 0,
            link: &raw mut instance_link,
        };
        let instance_info = vk::InstanceCreateInfo {
            p_next: (&raw const instance_chain).cast::<c_void>(),
            ..Default::default()
        };
        let create_instance: vk::PFN_vkCreateInstance =
            transmute(layer_gipa(vk::Instance::null(), c"vkCreateInstance".as_ptr()).unwrap());
        let mut instance = vk::Instance::null();
        assert_eq!(
            create_instance(&raw const instance_info, ptr::null(), &raw mut instance),
            vk::Result::SUCCESS
        );

        let mut device_link = DeviceLink {
            next: ptr::null_mut(),
            get_instance_proc_addr: fake_get_instance_proc_addr,
            get_device_proc_addr: fake_get_device_proc_addr,
        };
        let device_chain = LayerCreateInfo::<DeviceLink> {
            s_type: LOADER_DEVICE_CREATE_INFO,
            p_next: ptr::null(),
            function: 0,
            link: &raw mut device_link,
        };
        let device_info = vk::DeviceCreateInfo {
            p_next: (&raw const device_chain).cast::<c_void>(),
            ..Default::default()
        };
        let physical_device = vk::PhysicalDevice::from_raw(handle(INSTANCE_KEY));
        let create_device: vk::PFN_vkCreateDevice =
            transmute(layer_gipa(instance, c"vkCreateDevice".as_ptr()).unwrap());
        let mut device = vk::Device::null();
        assert_eq!(
            create_device(physical_device, &raw const device_info, ptr::null(), &raw mut device),
            vk::Result::SUCCESS
        );
        assert!(std::ptr::eq(device_chain.link, &raw mut device_link) || device_chain.link.is_null());

        assert_eq!(
            take_trace(),
            [
                "vkCreateInstance",
                "vkCreateDevice",
                "vkGetPhysicalDeviceMemoryProperties",
                "vkGetPhysicalDeviceProperties",
            ]
        );

        let device_proc: vk::PFN_vkGetDeviceProcAddr =
            transmute(layer_gipa(instance, c"vkGetDeviceProcAddr".as_ptr()).unwrap());
        let hooked = device_proc(device, c"vkQueuePresentKHR".as_ptr()).unwrap() as usize;
        assert_ne!(hooked, fake_present as *const () as usize);
        assert!(device_proc(device, c"vkAllocateMemory".as_ptr()).is_none());

        let queue = vk::Queue::from_raw(handle(DEVICE_KEY));
        let present: vk::PFN_vkQueuePresentKHR = transmute(hooked);
        assert_eq!(present(queue, &vk::PresentInfoKHR::default()), vk::Result::SUCCESS);

        let submit: vk::PFN_vkQueueSubmit = transmute(device_proc(device, c"vkQueueSubmit".as_ptr()).unwrap());
        assert_eq!(submit(queue, 0, ptr::null(), vk::Fence::null()), vk::Result::SUCCESS);

        let create_image: vk::PFN_vkCreateImage = transmute(device_proc(device, c"vkCreateImage".as_ptr()).unwrap());
        let image_info = vk::ImageCreateInfo {
            extent: vk::Extent3D {
                width: 16,
                height: 16,
                depth: 1,
            },
            ..Default::default()
        };
        let mut image = vk::Image::null();
        assert_eq!(
            create_image(device, &raw const image_info, ptr::null(), &raw mut image),
            vk::Result::SUCCESS
        );
        assert_eq!(image.as_raw(), 0xabc);
        let destroy_image: vk::PFN_vkDestroyImage = transmute(device_proc(device, c"vkDestroyImage".as_ptr()).unwrap());
        destroy_image(device, image, ptr::null());

        let acquire: vk::PFN_vkAcquireNextImageKHR =
            transmute(device_proc(device, c"vkAcquireNextImageKHR".as_ptr()).unwrap());
        let mut index = 0u32;
        assert_eq!(
            acquire(
                device,
                vk::SwapchainKHR::null(),
                5,
                vk::Semaphore::null(),
                vk::Fence::null(),
                &raw mut index
            ),
            vk::Result::SUCCESS
        );
        assert_eq!(index, 2);
        assert_eq!(
            take_trace(),
            [
                "vkQueuePresentKHR",
                "vkQueueSubmit",
                "vkCreateImage",
                "vkDestroyImage",
                "vkAcquireNextImageKHR"
            ]
        );

        let wait_idle: vk::PFN_vkDeviceWaitIdle = transmute(device_proc(device, c"vkDeviceWaitIdle".as_ptr()).unwrap());
        assert_eq!(wait_idle(device), vk::Result::SUCCESS);
        let destroy_swapchain: vk::PFN_vkDestroySwapchainKHR =
            transmute(device_proc(device, c"vkDestroySwapchainKHR".as_ptr()).unwrap());
        destroy_swapchain(device, vk::SwapchainKHR::from_raw(7), ptr::null());
        let destroy_device: vk::PFN_vkDestroyDevice =
            transmute(device_proc(device, c"vkDestroyDevice".as_ptr()).unwrap());
        destroy_device(device, ptr::null());
        assert!(crate::registry::device_fns_by_key(DEVICE_KEY).is_none());
        let destroy_instance: vk::PFN_vkDestroyInstance =
            transmute(layer_gipa(instance, c"vkDestroyInstance".as_ptr()).unwrap());
        destroy_instance(instance, ptr::null());
    }

    assert_eq!(
        take_trace(),
        [
            "vkDeviceWaitIdle",
            "vkDestroySwapchainKHR",
            "vkDeviceWaitIdle",
            "vkDestroyDevice",
            "vkDestroyInstance"
        ]
    );
}

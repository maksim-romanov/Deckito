//! Diagnostic Vulkan layer: records which images a game renders into so depth,
//! velocity and HUD-less colour buffers can be identified.

mod config;
mod dump;
mod generate;
mod pacing;
mod presenter;
mod roles;
mod store;
#[cfg(test)]
mod tests;

use ash::vk;
use ash::vk::Handle;
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_void, CStr};
use std::fmt::Write as _;
use std::mem::transmute;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const LOADER_INSTANCE_CREATE_INFO: i32 = 47;
const LOADER_DEVICE_CREATE_INFO: i32 = 48;
const RENDER_PASS_ATTACHMENT_BEGIN_INFO: i32 = 1_000_108_003;
const MIN_LOGGED_IMAGE_WIDTH: u32 = 256;

#[repr(C)]
struct Header {
    s_type: i32,
    p_next: *const Header,
}

#[repr(C)]
struct NegotiateInterface {
    s_type: u32,
    p_next: *mut c_void,
    version: u32,
    get_instance_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
    get_device_proc_addr: Option<vk::PFN_vkGetDeviceProcAddr>,
    get_physical_device_proc_addr: *const c_void,
}

#[repr(C)]
struct InstanceLink {
    next: *mut InstanceLink,
    get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    get_physical_device_proc_addr: *const c_void,
}

#[repr(C)]
struct DeviceLink {
    next: *mut DeviceLink,
    get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
}

#[repr(C)]
struct LayerCreateInfo<Link> {
    s_type: i32,
    p_next: *const c_void,
    function: u32,
    link: *mut Link,
}

#[repr(C)]
struct AttachmentBeginInfo {
    s_type: i32,
    p_next: *const c_void,
    attachment_count: u32,
    p_attachments: *const vk::ImageView,
}

#[derive(Clone, Copy, Default)]
struct DeviceFns {
    get_device_proc_addr: Option<vk::PFN_vkGetDeviceProcAddr>,
    create_image: Option<vk::PFN_vkCreateImage>,
    destroy_image: Option<vk::PFN_vkDestroyImage>,
    create_image_view: Option<vk::PFN_vkCreateImageView>,
    create_framebuffer: Option<vk::PFN_vkCreateFramebuffer>,
    create_swapchain: Option<vk::PFN_vkCreateSwapchainKHR>,
    queue_present: Option<vk::PFN_vkQueuePresentKHR>,
    begin_render_pass: Option<vk::PFN_vkCmdBeginRenderPass>,
    begin_render_pass2: Option<vk::PFN_vkCmdBeginRenderPass2>,
    begin_rendering: Option<vk::PFN_vkCmdBeginRendering>,
    draw: Option<vk::PFN_vkCmdDraw>,
    draw_indexed: Option<vk::PFN_vkCmdDrawIndexed>,
    draw_indirect: Option<vk::PFN_vkCmdDrawIndirect>,
    draw_indexed_indirect: Option<vk::PFN_vkCmdDrawIndexedIndirect>,
    draw_indirect_count: Option<vk::PFN_vkCmdDrawIndirectCount>,
    draw_indexed_indirect_count: Option<vk::PFN_vkCmdDrawIndexedIndirectCount>,
    dispatch: Option<vk::PFN_vkCmdDispatch>,
    dispatch_indirect: Option<vk::PFN_vkCmdDispatchIndirect>,
    create_render_pass: Option<vk::PFN_vkCreateRenderPass>,
    create_render_pass2: Option<vk::PFN_vkCreateRenderPass2>,
    pipeline_barrier: Option<vk::PFN_vkCmdPipelineBarrier>,
    pipeline_barrier2: Option<vk::PFN_vkCmdPipelineBarrier2>,
    get_device_queue: Option<vk::PFN_vkGetDeviceQueue>,
    get_device_queue2: Option<vk::PFN_vkGetDeviceQueue2>,
    get_swapchain_images: Option<vk::PFN_vkGetSwapchainImagesKHR>,
    queue_submit: Option<vk::PFN_vkQueueSubmit>,
    queue_submit2: Option<vk::PFN_vkQueueSubmit2>,
    queue_wait_idle: Option<vk::PFN_vkQueueWaitIdle>,
    queue_bind_sparse: Option<vk::PFN_vkQueueBindSparse>,
    acquire_next_image: Option<vk::PFN_vkAcquireNextImageKHR>,
    acquire_next_image2: Option<vk::PFN_vkAcquireNextImage2KHR>,
}

struct ImageInfo {
    serial: u64,
    format: vk::Format,
    extent: vk::Extent3D,
    mip_levels: u32,
    array_layers: u32,
    samples: vk::SampleCountFlags,
    usage: vk::ImageUsageFlags,
}

struct ViewInfo {
    image: u64,
    format: vk::Format,
}

struct Attachment {
    role: String,
    view: u64,
}

struct PassRecord {
    kind: &'static str,
    width: u32,
    height: u32,
    attachments: Vec<Attachment>,
    draws: u64,
    dispatches: u64,
}

struct InstanceData {
    instance: vk::Instance,
    get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
}

#[derive(Default)]
struct State {
    instances: HashMap<usize, InstanceData>,
    devices: HashMap<usize, DeviceFns>,
    images: HashMap<u64, ImageInfo>,
    views: HashMap<u64, ViewInfo>,
    framebuffers: HashMap<u64, Vec<u64>>,
    image_serial: u64,
    frame: u64,
    capture: bool,
    capture_frames: HashSet<u64>,
    passes: Vec<PassRecord>,
    open_pass: HashMap<u64, usize>,
    loose_dispatches: u64,
    output_directory: Option<String>,
    dump_frames: HashSet<u64>,
    layouts: HashMap<u64, vk::ImageLayout>,
    render_pass_final_layouts: HashMap<u64, Vec<vk::ImageLayout>>,
    queue_families: HashMap<u64, u32>,
    swapchains: HashMap<u64, (vk::Format, vk::Extent2D)>,
    tools: HashMap<usize, std::sync::Arc<dump::Tools>>,
    swapchain_images: HashSet<u64>,
    roles: Option<roles::Roles>,
    store: Option<store::Store>,
    copy_disabled: bool,
    copy_failures: u32,
    copy_nanos: u128,
    copy_count: u64,
    profile: Option<config::ProfileFile>,
    generator: Option<generate::Generator>,
    generate_failures: u32,
    generate_disabled: bool,
    extended_swapchains: HashSet<u64>,
    pacer: Option<pacing::Pacer>,
    limiter: pacing::FrameLimiter,
}

fn read_dump_frames() -> HashSet<u64> {
    let text = std::env::var("DECKFG_DUMP_FRAMES")
        .ok()
        .or_else(|| {
            let home = std::env::var("HOME").ok()?;
            std::fs::read_to_string(format!("{home}/.config/deck-framegen/dump_frames")).ok()
        })
        .unwrap_or_default();
    text.split(',').filter_map(|part| part.trim().parse().ok()).collect()
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        let mut initial = State::default();
        let frames = std::env::var("DECKFG_FRAMES").unwrap_or_else(|_| "900,2400,4200".into());
        initial.capture_frames = frames.split(',').filter_map(|part| part.trim().parse().ok()).collect();
        initial.dump_frames = read_dump_frames();
        initial.capture_frames.extend(initial.dump_frames.iter().copied());
        initial.capture = initial.capture_frames.contains(&0);
        Mutex::new(initial)
    })
}

fn lock() -> MutexGuard<'static, State> {
    state().lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Dispatchable Vulkan handles start with a pointer to the loader's dispatch table;
/// every object of one instance or device shares it.
fn dispatch_key(handle: u64) -> usize {
    unsafe { *(handle as usize as *const usize) }
}

fn is_depth_format(format: vk::Format) -> bool {
    matches!(
        format,
        vk::Format::D16_UNORM
            | vk::Format::D32_SFLOAT
            | vk::Format::D24_UNORM_S8_UINT
            | vk::Format::D32_SFLOAT_S8_UINT
            | vk::Format::D16_UNORM_S8_UINT
            | vk::Format::X8_D24_UNORM_PACK32
    )
}

impl State {
    fn directory(&mut self) -> String {
        if let Some(directory) = &self.output_directory {
            return directory.clone();
        }
        let base = std::env::var("DECKFG_OUT")
            .or_else(|_| std::env::var("HOME").map(|home| format!("{home}/deckfg-diag")))
            .unwrap_or_else(|_| "/tmp/deckfg-diag".into());
        let directory = format!("{base}/{}", std::process::id());
        let _ = std::fs::create_dir_all(&directory);
        self.output_directory = Some(directory.clone());
        directory
    }

    fn append(&mut self, file: &str, text: &str) {
        use std::io::Write;
        let path = format!("{}/{file}", self.directory());
        if let Ok(mut handle) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = handle.write_all(text.as_bytes());
        }
    }

    fn describe_view(&self, view: u64) -> String {
        let Some(view_info) = self.views.get(&view) else {
            return format!("view#{view:x} (unknown)");
        };
        match self.images.get(&view_info.image) {
            Some(image) => format!(
                "img#{} {:?} {}x{} mips={} layers={} samples={:?} viewfmt={:?} usage={:?}",
                image.serial, image.format, image.extent.width, image.extent.height,
                image.mip_levels, image.array_layers, image.samples, view_info.format, image.usage,
            ),
            None => format!("view#{view:x} -> image#{:x} (not created here, e.g. swapchain)", view_info.image),
        }
    }

    fn role_for(&self, index: usize, view: u64) -> String {
        let depth = self.views.get(&view).map(|info| is_depth_format(info.format)).unwrap_or(false);
        if depth { format!("A{index}(depth)") } else { format!("A{index}") }
    }

    fn open_pass(&mut self, command_buffer: u64, kind: &'static str, area: vk::Extent2D, attachments: Vec<Attachment>) {
        self.passes.push(PassRecord {
            kind, width: area.width, height: area.height, attachments, draws: 0, dispatches: 0,
        });
        let index = self.passes.len() - 1;
        self.open_pass.insert(command_buffer, index);
    }

    fn write_frame_report(&mut self) {
        let mut report = String::new();
        let _ = writeln!(report, "frame {}  passes {}  dispatches outside passes {}",
            self.frame, self.passes.len(), self.loose_dispatches);
        for (index, pass) in self.passes.iter().enumerate() {
            let _ = writeln!(report, "pass {index:3} {} area={}x{} draws={} dispatches={}",
                pass.kind, pass.width, pass.height, pass.draws, pass.dispatches);
            for attachment in &pass.attachments {
                let _ = writeln!(report, "     {} {}", attachment.role, self.describe_view(attachment.view));
            }
        }
        let file = format!("frame-{:06}.txt", self.frame);
        self.append(&file, &report);
    }
}

unsafe fn find_link<Link>(mut node: *const Header, wanted: i32) -> *mut LayerCreateInfo<Link> {
    while !node.is_null() {
        if (*node).s_type == wanted && (*(node as *const LayerCreateInfo<Link>)).function == 0 {
            return node as *mut LayerCreateInfo<Link>;
        }
        node = (*node).p_next;
    }
    std::ptr::null_mut()
}

unsafe fn fetch<T: Copy>(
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

unsafe fn erase(address: usize) -> unsafe extern "system" fn() {
    transmute(address)
}

unsafe extern "system" fn create_instance(
    info: *const vk::InstanceCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    instance: *mut vk::Instance,
) -> vk::Result {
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
            InstanceData { instance: *instance, get_instance_proc_addr: next_get_instance_proc_addr },
        );
    }
    result
}

unsafe extern "system" fn create_device(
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
    let gdpa = (*(*link_info).link).get_device_proc_addr;
    (*link_info).link = (*(*link_info).link).next;

    let instance = lock().instances.get(&dispatch_key(physical_device.as_raw())).map(|data| data.instance);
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
        draw_indirect_count: fetch(gdpa, handle, &[
            c"vkCmdDrawIndirectCount", c"vkCmdDrawIndirectCountKHR", c"vkCmdDrawIndirectCountAMD"]),
        draw_indexed_indirect_count: fetch(gdpa, handle, &[
            c"vkCmdDrawIndexedIndirectCount", c"vkCmdDrawIndexedIndirectCountKHR",
            c"vkCmdDrawIndexedIndirectCountAMD"]),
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
    let mut state = lock();
    state.devices.insert(key, fns);
    state.tools.insert(key, std::sync::Arc::new(tools));
    result
}

const EXTRA_IMAGES: u32 = 3;

/// Serialises every use of the game's queue and swapchain between the game's threads and the
/// presenter thread; only taken while presentation is on.
static QUEUE_LOCK: Mutex<()> = Mutex::new(());
static PRESENT_ACTIVE: AtomicBool = AtomicBool::new(false);
static LAST_PRESENT: AtomicI32 = AtomicI32::new(0);

#[derive(Default)]
struct PresentStats {
    calls: AtomicU64,
    direct_not_eligible: AtomicU64,
    no_generation: AtomicU64,
    pacer_plain: AtomicU64,
    acquire_failed: AtomicU64,
    paired: AtomicU64,
    first_next_type: AtomicI32,
    reason_count: AtomicU64,
    reason_chain: AtomicU64,
    reason_extended: AtomicU64,
    detail_logged: AtomicU64,
    limited_frames: AtomicU64,
    late_frames: AtomicU64,
    worst_late_micros: AtomicU64,
}

fn stats() -> &'static PresentStats {
    static STATS: OnceLock<PresentStats> = OnceLock::new();
    STATS.get_or_init(PresentStats::default)
}

fn bump(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

/// Holds the game thread so real frames come out at `real_fps_limit`. Runs before the queue
/// lock is taken, so the presenter thread is never blocked by the wait.
fn limit_frame(profile: &config::Profile) {
    let delay = {
        let mut state = lock();
        if profile.mode != config::Mode::Present || profile.real_fps_limit == 0 {
            state.limiter.reset();
            return;
        }
        let period = Duration::from_secs_f64(1.0 / profile.real_fps_limit as f64);
        let now = Instant::now();
        let waited = state.limiter.delay(now, period);
        bump(&stats().limited_frames);
        if waited.is_zero() {
            bump(&stats().late_frames);
        }
        waited
    };
    let until = Instant::now() + delay;
    if delay > Duration::from_micros(1500) {
        std::thread::sleep(delay - Duration::from_micros(1200));
    }
    while Instant::now() < until {
        std::hint::spin_loop();
    }
}

fn queue_guard() -> Option<MutexGuard<'static, ()>> {
    PRESENT_ACTIVE
        .load(Ordering::Relaxed)
        .then(|| QUEUE_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
}

fn profile() -> config::Profile {
    let mut state = lock();
    let refresh = state.frame % 60 == 0;
    let file = state.profile.get_or_insert_with(|| {
        let path = std::env::var("DECKFG_PROFILE").ok().map(std::path::PathBuf::from).unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_default();
            std::path::PathBuf::from(format!("{home}/.config/deck-framegen/profiles/rdr2.toml"))
        });
        config::ProfileFile::new(path)
    });
    if refresh {
        file.refresh();
    }
    let current = file.current().clone();
    PRESENT_ACTIVE.store(current.mode == config::Mode::Present, Ordering::Relaxed);
    current
}

fn device_fns(handle: u64) -> DeviceFns {
    lock().devices.get(&dispatch_key(handle)).copied().unwrap_or_default()
}

unsafe extern "system" fn create_image(
    device: vk::Device,
    info: *const vk::ImageCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    image: *mut vk::Image,
) -> vk::Result {
    let result = (device_fns(device.as_raw()).create_image.unwrap())(device, info, allocator, image);
    if result == vk::Result::SUCCESS {
        let info = &*info;
        let mut state = lock();
        state.image_serial += 1;
        let record = ImageInfo {
            serial: state.image_serial,
            format: info.format,
            extent: info.extent,
            mip_levels: info.mip_levels,
            array_layers: info.array_layers,
            samples: info.samples,
            usage: info.usage,
        };
        if record.extent.width >= MIN_LOGGED_IMAGE_WIDTH && record.extent.height >= MIN_LOGGED_IMAGE_WIDTH / 2 {
            let line = format!(
                "img#{} {:?} {}x{}x{} mips={} layers={} samples={:?} usage={:?}\n",
                record.serial, record.format, record.extent.width, record.extent.height,
                record.extent.depth, record.mip_levels, record.array_layers, record.samples, record.usage,
            );
            state.append("images.log", &line);
        }
        state.images.insert((*image).as_raw(), record);
    }
    result
}

unsafe extern "system" fn destroy_image(
    device: vk::Device,
    image: vk::Image,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    let destroy = device_fns(device.as_raw()).destroy_image.unwrap();
    {
        let mut state = lock();
        state.images.remove(&image.as_raw());
        let raw = image.as_raw();
        if state.roles.is_some_and(|roles| roles.velocity == raw || roles.depth == raw || roles.hudless == raw) {
            state.roles = None;
        }
    }
    destroy(device, image, allocator);
}

unsafe extern "system" fn create_image_view(
    device: vk::Device,
    info: *const vk::ImageViewCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    view: *mut vk::ImageView,
) -> vk::Result {
    let result = (device_fns(device.as_raw()).create_image_view.unwrap())(device, info, allocator, view);
    if result == vk::Result::SUCCESS {
        let info = &*info;
        lock().views.insert((*view).as_raw(), ViewInfo { image: info.image.as_raw(), format: info.format });
    }
    result
}

unsafe extern "system" fn create_framebuffer(
    device: vk::Device,
    info: *const vk::FramebufferCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    framebuffer: *mut vk::Framebuffer,
) -> vk::Result {
    let result = (device_fns(device.as_raw()).create_framebuffer.unwrap())(device, info, allocator, framebuffer);
    if result == vk::Result::SUCCESS {
        let info = &*info;
        let views = if info.flags.contains(vk::FramebufferCreateFlags::IMAGELESS) || info.p_attachments.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(info.p_attachments, info.attachment_count as usize)
                .iter()
                .map(|view| view.as_raw())
                .collect()
        };
        lock().framebuffers.insert((*framebuffer).as_raw(), views);
    }
    result
}

unsafe extern "system" fn create_swapchain(
    device: vk::Device,
    info: *const vk::SwapchainCreateInfoKHR<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    swapchain: *mut vk::SwapchainKHR,
) -> vk::Result {
    let mode = profile().mode;
    let create = device_fns(device.as_raw()).create_swapchain.unwrap();
    let mut widened = *info;
    if mode != config::Mode::Off {
        widened.image_usage |= vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_SRC;
    }
    let mut extended = false;
    if mode == config::Mode::Present {
        widened.image_usage |= vk::ImageUsageFlags::TRANSFER_DST;
        widened.min_image_count += EXTRA_IMAGES;
        extended = true;
    }
    let mut result = create(device, &widened, allocator, swapchain);
    if result != vk::Result::SUCCESS && extended {
        widened.min_image_count -= EXTRA_IMAGES;
        widened.image_usage = (*info).image_usage | vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_SRC;
        extended = false;
        result = create(device, &widened, allocator, swapchain);
    }
    let info = &widened;
    let line = format!(
        "swapchain result={:?} {}x{} format={:?} colorspace={:?} images={} present_mode={:?} usage={:?}\n",
        result, info.image_extent.width, info.image_extent.height, info.image_format,
        info.image_color_space, info.min_image_count, info.present_mode, info.image_usage,
    );
    let mut state = lock();
    state.append("layer.log", &line);
    if result == vk::Result::SUCCESS {
        state.swapchains.insert((*swapchain).as_raw(), (info.image_format, info.image_extent));
        if extended {
            state.extended_swapchains.insert((*swapchain).as_raw());
        }
        LAST_PRESENT.store(0, Ordering::Relaxed);
    }
    result
}

unsafe extern "system" fn create_render_pass(
    device: vk::Device,
    info: *const vk::RenderPassCreateInfo<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    render_pass: *mut vk::RenderPass,
) -> vk::Result {
    let result = (device_fns(device.as_raw()).create_render_pass.unwrap())(device, info, allocator, render_pass);
    if result == vk::Result::SUCCESS {
        let info = &*info;
        let finals = if info.p_attachments.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(info.p_attachments, info.attachment_count as usize)
                .iter()
                .map(|attachment| attachment.final_layout)
                .collect()
        };
        lock().render_pass_final_layouts.insert((*render_pass).as_raw(), finals);
    }
    result
}

unsafe extern "system" fn create_render_pass2(
    device: vk::Device,
    info: *const vk::RenderPassCreateInfo2<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    render_pass: *mut vk::RenderPass,
) -> vk::Result {
    let result = (device_fns(device.as_raw()).create_render_pass2.unwrap())(device, info, allocator, render_pass);
    if result == vk::Result::SUCCESS {
        let info = &*info;
        let finals = if info.p_attachments.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(info.p_attachments, info.attachment_count as usize)
                .iter()
                .map(|attachment| attachment.final_layout)
                .collect()
        };
        lock().render_pass_final_layouts.insert((*render_pass).as_raw(), finals);
    }
    result
}

fn note_layout(state: &mut State, image: u64, layout: vk::ImageLayout) {
    if layout == vk::ImageLayout::UNDEFINED || layout == vk::ImageLayout::PREINITIALIZED {
        return;
    }
    if state.images.get(&image).is_some_and(|info| info.extent.width >= 640 && info.extent.height >= 400) {
        state.layouts.insert(image, layout);
    }
}

unsafe extern "system" fn cmd_pipeline_barrier(
    command_buffer: vk::CommandBuffer,
    source_stage: vk::PipelineStageFlags,
    destination_stage: vk::PipelineStageFlags,
    dependency: vk::DependencyFlags,
    memory_count: u32,
    memory_barriers: *const vk::MemoryBarrier<'_>,
    buffer_count: u32,
    buffer_barriers: *const vk::BufferMemoryBarrier<'_>,
    image_count: u32,
    image_barriers: *const vk::ImageMemoryBarrier<'_>,
) {
    let next = device_fns(command_buffer.as_raw()).pipeline_barrier.unwrap();
    if image_count > 0 {
        let mut state = lock();
        for barrier in std::slice::from_raw_parts(image_barriers, image_count as usize) {
            note_layout(&mut state, barrier.image.as_raw(), barrier.new_layout);
        }
    }
    next(command_buffer, source_stage, destination_stage, dependency, memory_count, memory_barriers,
        buffer_count, buffer_barriers, image_count, image_barriers)
}

unsafe extern "system" fn cmd_pipeline_barrier2(
    command_buffer: vk::CommandBuffer,
    info: *const vk::DependencyInfo<'_>,
) {
    let next = device_fns(command_buffer.as_raw()).pipeline_barrier2.unwrap();
    let dependency = &*info;
    if dependency.image_memory_barrier_count > 0 {
        let mut state = lock();
        for barrier in std::slice::from_raw_parts(
            dependency.p_image_memory_barriers, dependency.image_memory_barrier_count as usize)
        {
            note_layout(&mut state, barrier.image.as_raw(), barrier.new_layout);
        }
    }
    next(command_buffer, info)
}

unsafe extern "system" fn get_device_queue(device: vk::Device, family: u32, index: u32, queue: *mut vk::Queue) {
    (device_fns(device.as_raw()).get_device_queue.unwrap())(device, family, index, queue);
    lock().queue_families.insert((*queue).as_raw(), family);
}

unsafe extern "system" fn get_device_queue2(
    device: vk::Device,
    info: *const vk::DeviceQueueInfo2<'_>,
    queue: *mut vk::Queue,
) {
    (device_fns(device.as_raw()).get_device_queue2.unwrap())(device, info, queue);
    if !(*queue).is_null() {
        lock().queue_families.insert((*queue).as_raw(), (*info).queue_family_index);
    }
}

unsafe fn dump_frame(queue: vk::Queue, info: *const vk::PresentInfoKHR<'_>) {
    let key = dispatch_key(queue.as_raw());
    let (tools, family, mut targets, swapchain, directory, frame) = {
        let mut state = lock();
        let Some(tools) = state.tools.get(&key).cloned() else { return };
        let Some(family) = state.queue_families.get(&queue.as_raw()).copied() else { return };
        let mut seen = HashSet::new();
        let mut targets = Vec::new();
        let copied_slot = state.store.as_ref().and_then(|store| store.last_written);
        if let (Some(store), Some(slot)) = (state.store.as_ref(), copied_slot) {
            let names = ["copy_velocity", "copy_depth", "copy_hudless"];
            for (input, image) in store.images_of_slot(slot).into_iter().enumerate() {
                targets.push(dump::Target {
                    name: names[input].into(),
                    image,
                    format: store.formats[input],
                    width: store.extent.width,
                    height: store.extent.height,
                    layout: store.layout_of(input),
                });
            }
        }
        if let (Some(generator), Some(store)) = (state.generator.as_ref(), state.store.as_ref()) {
            targets.push(dump::Target {
                name: "generated".into(),
                image: generator.output_image(),
                format: vk::Format::R8G8B8A8_UNORM,
                width: store.extent.width,
                height: store.extent.height,
                layout: vk::ImageLayout::GENERAL,
            });
        }
        for pass in state.passes.iter().filter(|_| copied_slot.is_none()) {
            for attachment in &pass.attachments {
                let Some(view) = state.views.get(&attachment.view) else { continue };
                let Some(image) = state.images.get(&view.image) else { continue };
                if image.extent.width < 640 || image.extent.height < 400 || image.array_layers != 1
                    || image.mip_levels != 1 || image.samples != vk::SampleCountFlags::TYPE_1
                    || dump::texel_size(image.format).is_none() || !seen.insert(view.image)
                {
                    continue;
                }
                let default_layout = if dump::has_depth(image.format) {
                    vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
                } else {
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
                };
                targets.push(dump::Target {
                    name: format!("img{}_{:?}", image.serial, image.format),
                    image: vk::Image::from_raw(view.image),
                    format: image.format,
                    width: image.extent.width,
                    height: image.extent.height,
                    layout: state.layouts.get(&view.image).copied().unwrap_or(default_layout),
                });
            }
        }
        let swapchain = if (*info).swapchain_count > 0 { Some(*(*info).p_swapchains) } else { None };
        let frame = state.frame;
        let directory = state.directory();
        (tools, family, targets, swapchain, directory, frame)
    };
    if let Some(swapchain) = swapchain {
        let description = lock().swapchains.get(&swapchain.as_raw()).copied();
        let index = *(*info).p_image_indices as usize;
        let images = tools.get_swapchain_images.and_then(|get_images| {
            let mut count = 0u32;
            get_images(tools.device.handle(), swapchain, &mut count, std::ptr::null_mut());
            let mut images = vec![vk::Image::null(); count as usize];
            get_images(tools.device.handle(), swapchain, &mut count, images.as_mut_ptr());
            Some(images)
        });
        if let (Some((format, extent)), Some(images)) = (description, images) {
            if let Some(image) = images.get(index) {
                targets.push(dump::Target {
                    name: "swapchain".into(),
                    image: *image,
                    format,
                    width: extent.width,
                    height: extent.height,
                    layout: vk::ImageLayout::PRESENT_SRC_KHR,
                });
            }
        }
    }
    let line = match dump::capture(&tools, queue, family, &targets, &directory, frame) {
        Ok(index) => index,
        Err(error) => format!("dump failed at frame {frame}: {error}\n"),
    };
    lock().append("dump-index.txt", &line);
}

unsafe extern "system" fn get_swapchain_images(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    count: *mut u32,
    images: *mut vk::Image,
) -> vk::Result {
    let result = (device_fns(device.as_raw()).get_swapchain_images.unwrap())(device, swapchain, count, images);
    if !images.is_null() && (result == vk::Result::SUCCESS || result == vk::Result::INCOMPLETE) {
        let mut state = lock();
        for image in std::slice::from_raw_parts(images, *count as usize) {
            state.swapchain_images.insert(image.as_raw());
        }
    }
    result
}

unsafe fn swapchain_extent(state: &State, info: *const vk::PresentInfoKHR<'_>) -> Option<(vk::Format, vk::Extent2D)> {
    if (*info).swapchain_count == 0 {
        return None;
    }
    state.swapchains.get(&(*(*info).p_swapchains).as_raw()).copied()
}

fn analysis_input(state: &State, extent: vk::Extent2D, swapchain_format: vk::Format) -> Vec<Vec<roles::Attachment>> {
    state
        .passes
        .iter()
        .map(|pass| {
            pass.attachments
                .iter()
                .filter_map(|attachment| {
                    let view = state.views.get(&attachment.view)?;
                    if state.swapchain_images.contains(&view.image) {
                        return Some(roles::Attachment {
                            image: view.image,
                            format: swapchain_format,
                            width: extent.width,
                            height: extent.height,
                            swapchain: true,
                        });
                    }
                    let image = state.images.get(&view.image)?;
                    Some(roles::Attachment {
                        image: view.image,
                        format: image.format,
                        width: image.extent.width,
                        height: image.extent.height,
                        swapchain: false,
                    })
                })
                .collect()
        })
        .collect()
}

/// Copies the three inputs into the store. Returns the semaphore the present must wait on.
unsafe fn copy_inputs(queue: vk::Queue, info: *const vk::PresentInfoKHR<'_>) -> Option<vk::Semaphore> {
    let key = dispatch_key(queue.as_raw());
    let (tools, family, formats, extent, sources, mut store) = {
        let mut state = lock();
        if state.copy_disabled {
            return None;
        }
        let tools = state.tools.get(&key).cloned()?;
        let family = state.queue_families.get(&queue.as_raw()).copied()?;
        let Some(roles) = state.roles else {
            if let Some(mut stale) = state.store.take() {
                drop(state);
                let _ = tools.device.queue_wait_idle(queue);
                stale.destroy(&tools.device);
            }
            return None;
        };
        let (_, extent) = swapchain_extent(&state, info)?;
        let format_of = |raw: u64| state.images.get(&raw).map(|image| image.format);
        let formats = [format_of(roles.velocity)?, format_of(roles.depth)?, format_of(roles.hudless)?];
        let layout_of = |raw: u64, format: vk::Format| {
            state.layouts.get(&raw).copied().unwrap_or(if dump::has_depth(format) {
                vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
            } else {
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
            })
        };
        let sources = [
            store::Source { image: vk::Image::from_raw(roles.velocity), layout: layout_of(roles.velocity, formats[0]) },
            store::Source { image: vk::Image::from_raw(roles.depth), layout: layout_of(roles.depth, formats[1]) },
            store::Source { image: vk::Image::from_raw(roles.hudless), layout: layout_of(roles.hudless, formats[2]) },
        ];
        let store = state.store.take();
        (tools, family, formats, extent, sources, store)
    };

    if store.as_ref().is_some_and(|existing| !existing.matches(&formats, extent)) {
        let _ = tools.device.queue_wait_idle(queue);
        if let Some(mut stale) = store.take() {
            stale.destroy(&tools.device);
        }
    }
    if store.is_none() {
        match store::Store::new(&tools.device, &tools.memory, family, formats, extent) {
            Ok(created) => store = Some(created),
            Err(error) => {
                let mut state = lock();
                state.copy_disabled = true;
                state.append("layer.log", &format!("store creation failed: {error}\n"));
                return None;
            }
        }
    }

    let waits: &[vk::Semaphore] = if (*info).wait_semaphore_count == 0 || (*info).p_wait_semaphores.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts((*info).p_wait_semaphores, (*info).wait_semaphore_count as usize)
    };
    let started = std::time::Instant::now();
    let outcome = store.as_mut().unwrap().copy_frame(&tools.device, queue, &sources, waits);
    let elapsed = started.elapsed().as_nanos();
    let mut state = lock();
    state.store = store;
    match outcome {
        Ok(semaphore) => {
            state.copy_nanos += elapsed;
            state.copy_count += 1;
            Some(semaphore)
        }
        Err(error) => {
            state.copy_failures += 1;
            let failures = state.copy_failures;
            state.append("layer.log", &format!("copy failed ({failures}): {error}\n"));
            if failures >= 5 {
                state.copy_disabled = true;
            }
            None
        }
    }
}

unsafe fn swapchain_images(tools: &dump::Tools, swapchain: vk::SwapchainKHR) -> Result<Vec<vk::Image>, String> {
    let get_images = tools.get_swapchain_images.ok_or("no vkGetSwapchainImagesKHR")?;
    let mut count = 0u32;
    let _ = get_images(tools.device.handle(), swapchain, &mut count, std::ptr::null_mut());
    let mut images = vec![vk::Image::null(); count as usize];
    let _ = get_images(tools.device.handle(), swapchain, &mut count, images.as_mut_ptr());
    images.truncate(count as usize);
    Ok(images)
}

struct PresentJob {
    present: vk::PFN_vkQueuePresentKHR,
    queue: u64,
    swapchain: u64,
    image_index: u32,
    wait: u64,
    present_mode: Option<vk::PresentModeKHR>,
}

fn run_present_job(job: PresentJob) {
    let _guard = QUEUE_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let semaphores = [vk::Semaphore::from_raw(job.wait)];
    let swapchains = [vk::SwapchainKHR::from_raw(job.swapchain)];
    let indices = [job.image_index];
    let modes = [job.present_mode.unwrap_or(vk::PresentModeKHR::FIFO)];
    let mut mode_info = vk::SwapchainPresentModeInfoEXT::default().present_modes(&modes);
    let mut info = vk::PresentInfoKHR::default().wait_semaphores(&semaphores).swapchains(&swapchains).image_indices(&indices);
    if job.present_mode.is_some() {
        info = info.push_next(&mut mode_info);
    }
    let result = unsafe { (job.present)(vk::Queue::from_raw(job.queue), &info) };
    LAST_PRESENT.store(result.as_raw(), Ordering::Relaxed);
}

fn presenter() -> &'static presenter::Presenter<PresentJob> {
    static PRESENTER: OnceLock<presenter::Presenter<PresentJob>> = OnceLock::new();
    PRESENTER.get_or_init(|| presenter::Presenter::new(run_present_job))
}

/// Queues the presents of this frame: the generated frame now and the real one half an
/// interval later, or just the real one. Returns `None` when the present must go the direct way.
unsafe fn present_scheduled(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
    wait: vk::Semaphore,
    generated: bool,
    profile: &config::Profile,
) -> Option<vk::Result> {
    let last = vk::Result::from_raw(LAST_PRESENT.load(Ordering::Relaxed));
    if matches!(last, vk::Result::ERROR_OUT_OF_DATE_KHR | vk::Result::ERROR_SURFACE_LOST_KHR | vk::Result::SUBOPTIMAL_KHR) {
        return Some(last);
    }
    let request = &*info;
    bump(&stats().calls);
    let swapchain_raw = if request.swapchain_count > 0 { (*request.p_swapchains).as_raw() } else { 0 };
    let mut present_mode = None;
    let mut chain_supported = request.swapchain_count == 1;
    let mut node = request.p_next as *const Header;
    while !node.is_null() && chain_supported {
        if (*node).s_type == vk::StructureType::SWAPCHAIN_PRESENT_MODE_INFO_EXT.as_raw() {
            let mode_info = &*(node as *const vk::SwapchainPresentModeInfoEXT<'_>);
            present_mode = (mode_info.swapchain_count == 1 && !mode_info.p_present_modes.is_null())
                .then(|| *mode_info.p_present_modes);
        } else if (*node).s_type != vk::StructureType::DEVICE_GROUP_PRESENT_INFO_KHR.as_raw() {
            stats().first_next_type.store((*node).s_type, Ordering::Relaxed);
            chain_supported = false;
        }
        node = (*node).p_next as *const Header;
    }
    if stats().detail_logged.fetch_add(1, Ordering::Relaxed) < 3 {
        let known = lock().extended_swapchains.contains(&swapchain_raw);
        let line = format!(
            "present detail: swapchain_count={} chain_supported={} present_mode={:?} extended={} handle={:#x}\n",
            request.swapchain_count, chain_supported, present_mode, known, swapchain_raw,
        );
        lock().append("layer.log", &line);
    }
    if !chain_supported {
        bump(&stats().reason_chain);
        bump(&stats().direct_not_eligible);
        return None;
    }
    let swapchain = *request.p_swapchains;
    let image_index = *request.p_image_indices;
    let key = dispatch_key(queue.as_raw());
    let now = Instant::now();
    let (tools, fns, schedule, mut generator) = {
        let mut state = lock();
        if !state.extended_swapchains.contains(&swapchain.as_raw()) {
            bump(&stats().reason_extended);
            bump(&stats().direct_not_eligible);
            return None;
        }
        let tools = state.tools.get(&key).cloned()?;
        let fns = state.devices.get(&key).copied()?;
        let pacer = state.pacer.get_or_insert_with(|| {
            pacing::Pacer::new(
                Duration::from_millis(profile.shortest_interval_ms),
                Duration::from_millis(profile.longest_interval_ms),
            )
        });
        let schedule = pacer.on_real_frame(now);
        (tools, fns, schedule, state.generator.take())
    };
    let present = fns.queue_present?;
    let real_job = |wait: vk::Semaphore| PresentJob {
        present,
        queue: queue.as_raw(),
        swapchain: swapchain.as_raw(),
        image_index,
        wait: wait.as_raw(),
        present_mode,
    };

    if !generated {
        bump(&stats().no_generation);
    } else if !schedule.show_generated_now {
        bump(&stats().pacer_plain);
    }
    let mut paired = None;
    if let (true, true, Some(active), Some(acquire)) =
        (generated, schedule.show_generated_now, generator.as_mut(), fns.acquire_next_image)
    {
        let semaphore = active.next_acquire_semaphore();
        let mut extra_index = 0u32;
        let mut result = vk::Result::NOT_READY;
        for _ in 0..4 {
            result = acquire(tools.device.handle(), swapchain, 0, semaphore, vk::Fence::null(), &mut extra_index);
            if matches!(result, vk::Result::SUCCESS | vk::Result::SUBOPTIMAL_KHR) {
                break;
            }
            std::thread::sleep(Duration::from_micros(500));
        }
        if !matches!(result, vk::Result::SUCCESS | vk::Result::SUBOPTIMAL_KHR) {
            bump(&stats().acquire_failed);
        }
        if matches!(result, vk::Result::SUCCESS | vk::Result::SUBOPTIMAL_KHR) {
            let blitted = swapchain_images(&tools, swapchain).and_then(|images| {
                let target = *images.get(extra_index as usize).ok_or("extra image index out of range")?;
                active.blit_to(&tools.device, queue, target, semaphore, wait).map(|pair| (extra_index, pair))
            });
            match blitted {
                Ok(found) => {
                    bump(&stats().paired);
                    paired = Some(found);
                }
                Err(error) => {
                    let mut state = lock();
                    state.generate_disabled = true;
                    state.append("layer.log", &format!("blit failed, generation disabled: {error}\n"));
                }
            }
        }
    }
    lock().generator = generator;

    let presenter = presenter();
    match paired {
        Some((extra_index, [generated_done, real_done])) => {
            presenter.schedule(
                now,
                PresentJob { image_index: extra_index, wait: generated_done.as_raw(), ..real_job(wait) },
            );
            presenter.schedule(schedule.show_real_at, real_job(real_done));
        }
        None => presenter.schedule(now, real_job(wait)),
    }
    Some(vk::Result::SUCCESS)
}

/// Generates the frame between the two newest copies. Returns the semaphore the present must
/// wait on instead of `wait`, or `None` when nothing was generated (`wait` is then untouched).
unsafe fn generate_frame(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
    wait: vk::Semaphore,
    profile: &config::Profile,
) -> Option<vk::Semaphore> {
    let key = dispatch_key(queue.as_raw());
    let (tools, family, format, store, generator) = {
        let mut state = lock();
        if state.generate_disabled {
            return None;
        }
        let tools = state.tools.get(&key).cloned()?;
        let family = state.queue_families.get(&queue.as_raw()).copied()?;
        let (format, _) = swapchain_extent(&state, info)?;
        let store = state.store.take()?;
        let generator = state.generator.take();
        (tools, family, format, store, generator)
    };
    let mut generator = generator;
    let outcome = (|| -> Result<Option<vk::Semaphore>, String> {
        if format != vk::Format::B8G8R8A8_UNORM {
            return Err(format!("unsupported swapchain format {format:?}"));
        }
        if store.previous_slot().is_none() {
            return Ok(None);
        }
        if generator.as_ref().is_some_and(|existing| existing.store_id != store.id) {
            let _ = tools.device.queue_wait_idle(queue);
            if let Some(mut stale) = generator.take() {
                stale.destroy(&tools.device);
            }
        }
        if generator.is_none() {
            generator = Some(generate::Generator::new(&tools.device, &tools.memory, family, &store)?);
        }
        let images = swapchain_images(&tools, *(*info).p_swapchains)?;
        let image = *images.get(*(*info).p_image_indices as usize).ok_or("swapchain image index out of range")?;
        generator
            .as_mut()
            .unwrap()
            .generate(&tools.device, tools.timestamp_period, queue, &store, image, format, wait, 0.5, profile)
            .map(Some)
    })();
    let mut state = lock();
    state.store = Some(store);
    state.generator = generator;
    match outcome {
        Ok(semaphore) => semaphore,
        Err(error) => {
            state.generate_failures += 1;
            let failures = state.generate_failures;
            state.append("layer.log", &format!("generate failed ({failures}): {error}\n"));
            if failures >= 5 {
                state.generate_disabled = true;
            }
            None
        }
    }
}

unsafe extern "system" fn queue_present(queue: vk::Queue, info: *const vk::PresentInfoKHR<'_>) -> vk::Result {
    let present = device_fns(queue.as_raw()).queue_present.unwrap();
    let profile = profile();
    limit_frame(&profile);
    let _guard = queue_guard();
    let copy_done = copy_inputs(queue, info);
    let generated = match copy_done {
        Some(copied) if profile.mode != config::Mode::Off => generate_frame(queue, info, copied, &profile),
        _ => None,
    };
    let copy_done = generated.or(copy_done);

    let dump_now = {
        let state = lock();
        state.capture && state.dump_frames.contains(&state.frame)
    };
    if dump_now {
        dump_frame(queue, info);
    }
    {
        let mut state = lock();
        if state.capture {
            state.write_frame_report();
        }
        if state.capture && state.roles.is_none() && !state.copy_disabled {
            if let Some((format, extent)) = swapchain_extent(&state, info) {
                let input = analysis_input(&state, extent, format);
                if let Some(found) = roles::identify(&input, extent.width, extent.height) {
                    let serial = |raw: u64| state.images.get(&raw).map(|image| image.serial).unwrap_or(0);
                    let line = format!(
                        "frame {}: roles velocity=img#{} depth=img#{} hudless=img#{}\n",
                        state.frame, serial(found.velocity), serial(found.depth), serial(found.hudless),
                    );
                    state.append("layer.log", &line);
                    state.roles = Some(found);
                }
            }
        }
        if state.frame % 120 == 0 {
            let fresh = read_dump_frames();
            let upcoming = state.frame;
            state.capture_frames.retain(|frame| *frame <= upcoming);
            state.capture_frames.extend(fresh.iter().copied().filter(|frame| *frame > upcoming));
            state.dump_frames = fresh;
        }
        state.frame += 1;
        let analyse = state.roles.is_none() && !state.copy_disabled && state.frame % 120 == 60;
        state.capture = state.capture_frames.contains(&state.frame) || analyse;
        state.passes.clear();
        state.open_pass.clear();
        state.loose_dispatches = 0;
        if state.frame % 600 == 0 && state.copy_count > 0 {
            let line = format!(
                "frame {}: copied {} frames, average cpu cost {} us\n",
                state.frame, state.copy_count, state.copy_nanos / state.copy_count as u128 / 1000,
            );
            state.append("layer.log", &line);
        }
        if state.frame % 600 == 0 && PRESENT_ACTIVE.load(Ordering::Relaxed) {
            let counters = stats();
            let line = format!(
                "frame {}: present calls {} paired {} direct {} no-generation {} pacer-plain {} acquire-failed {} next-type {} last-result {} reasons chain {} extended {} limited {} late {}\n",
                state.frame,
                counters.calls.load(Ordering::Relaxed),
                counters.paired.load(Ordering::Relaxed),
                counters.direct_not_eligible.load(Ordering::Relaxed),
                counters.no_generation.load(Ordering::Relaxed),
                counters.pacer_plain.load(Ordering::Relaxed),
                counters.acquire_failed.load(Ordering::Relaxed),
                counters.first_next_type.load(Ordering::Relaxed),
                LAST_PRESENT.load(Ordering::Relaxed),
                counters.reason_chain.load(Ordering::Relaxed),
                counters.reason_extended.load(Ordering::Relaxed),
                counters.limited_frames.load(Ordering::Relaxed),
                counters.late_frames.load(Ordering::Relaxed),
            );
            state.append("layer.log", &line);
        }
        if state.frame % 600 == 0 {
            if let Some(average) = state.generator.as_ref().and_then(|generator| generator.average_gpu()) {
                let line = format!("frame {}: generation gpu {:.3} ms average\n", state.frame, average.as_secs_f64() * 1000.0);
                state.append("layer.log", &line);
            }
        }
    }
    if profile.mode == config::Mode::Present {
        if let Some(wait) = copy_done {
            if let Some(result) = present_scheduled(queue, info, wait, generated.is_some(), &profile) {
                return result;
            }
        }
    }
    match copy_done {
        Some(semaphore) => {
            let waits = [semaphore];
            let mut modified = *info;
            modified.wait_semaphore_count = 1;
            modified.p_wait_semaphores = waits.as_ptr();
            present(queue, &modified)
        }
        None => present(queue, info),
    }
}

unsafe fn begin_pass(command_buffer: vk::CommandBuffer, info: *const vk::RenderPassBeginInfo<'_>, kind: &'static str) {
    let mut state = lock();
    let info = &*info;
    let mut views: Vec<u64> = Vec::new();
    let mut node = info.p_next as *const Header;
    while !node.is_null() {
        if (*node).s_type == RENDER_PASS_ATTACHMENT_BEGIN_INFO {
            let extra = &*(node as *const AttachmentBeginInfo);
            views = std::slice::from_raw_parts(extra.p_attachments, extra.attachment_count as usize)
                .iter()
                .map(|view| view.as_raw())
                .collect();
        }
        node = (*node).p_next;
    }
    if views.is_empty() {
        views = state.framebuffers.get(&info.framebuffer.as_raw()).cloned().unwrap_or_default();
    }
    if let Some(finals) = state.render_pass_final_layouts.get(&info.render_pass.as_raw()).cloned() {
        for (view, layout) in views.iter().zip(finals) {
            if let Some(image) = state.views.get(view).map(|view_info| view_info.image) {
                note_layout(&mut state, image, layout);
            }
        }
    }
    if !state.capture {
        return;
    }
    let attachments = views
        .iter()
        .enumerate()
        .map(|(index, view)| Attachment { role: state.role_for(index, *view), view: *view })
        .collect();
    state.open_pass(command_buffer.as_raw(), kind, info.render_area.extent, attachments);
}

unsafe extern "system" fn cmd_begin_render_pass(
    command_buffer: vk::CommandBuffer,
    info: *const vk::RenderPassBeginInfo<'_>,
    contents: vk::SubpassContents,
) {
    let next = device_fns(command_buffer.as_raw()).begin_render_pass.unwrap();
    begin_pass(command_buffer, info, "renderpass");
    next(command_buffer, info, contents)
}

unsafe extern "system" fn cmd_begin_render_pass2(
    command_buffer: vk::CommandBuffer,
    info: *const vk::RenderPassBeginInfo<'_>,
    subpass: *const vk::SubpassBeginInfo<'_>,
) {
    let next = device_fns(command_buffer.as_raw()).begin_render_pass2.unwrap();
    begin_pass(command_buffer, info, "renderpass2");
    next(command_buffer, info, subpass)
}

unsafe extern "system" fn cmd_begin_rendering(command_buffer: vk::CommandBuffer, info: *const vk::RenderingInfo<'_>) {
    let next = device_fns(command_buffer.as_raw()).begin_rendering.unwrap();
    {
        let mut state = lock();
        if state.capture {
            let info = &*info;
            let mut attachments = Vec::new();
            if !info.p_color_attachments.is_null() {
                let colors = std::slice::from_raw_parts(info.p_color_attachments, info.color_attachment_count as usize);
                for (index, color) in colors.iter().enumerate() {
                    attachments.push(Attachment { role: format!("C{index}"), view: color.image_view.as_raw() });
                }
            }
            if !info.p_depth_attachment.is_null() {
                attachments.push(Attachment { role: "D".into(), view: (*info.p_depth_attachment).image_view.as_raw() });
            }
            if !info.p_stencil_attachment.is_null() {
                attachments.push(Attachment { role: "S".into(), view: (*info.p_stencil_attachment).image_view.as_raw() });
            }
            state.open_pass(command_buffer.as_raw(), "rendering", info.render_area.extent, attachments);
        }
    }
    next(command_buffer, info)
}

fn count_draw(command_buffer: vk::CommandBuffer) -> DeviceFns {
    let mut state = lock();
    if state.capture {
        if let Some(index) = state.open_pass.get(&command_buffer.as_raw()).copied() {
            state.passes[index].draws += 1;
        }
    }
    state.devices.get(&dispatch_key(command_buffer.as_raw())).copied().unwrap_or_default()
}

fn count_dispatch(command_buffer: vk::CommandBuffer) -> DeviceFns {
    let mut state = lock();
    if state.capture {
        match state.open_pass.get(&command_buffer.as_raw()).copied() {
            Some(index) => state.passes[index].dispatches += 1,
            None => state.loose_dispatches += 1,
        }
    }
    state.devices.get(&dispatch_key(command_buffer.as_raw())).copied().unwrap_or_default()
}

type Cb = vk::CommandBuffer;

unsafe extern "system" fn queue_submit(
    queue: vk::Queue,
    count: u32,
    submits: *const vk::SubmitInfo<'_>,
    fence: vk::Fence,
) -> vk::Result {
    let function = device_fns(queue.as_raw()).queue_submit.unwrap();
    let _guard = queue_guard();
    function(queue, count, submits, fence)
}

unsafe extern "system" fn queue_submit2(
    queue: vk::Queue,
    count: u32,
    submits: *const vk::SubmitInfo2<'_>,
    fence: vk::Fence,
) -> vk::Result {
    let function = device_fns(queue.as_raw()).queue_submit2.unwrap();
    let _guard = queue_guard();
    function(queue, count, submits, fence)
}

unsafe extern "system" fn queue_bind_sparse(
    queue: vk::Queue,
    count: u32,
    binds: *const vk::BindSparseInfo<'_>,
    fence: vk::Fence,
) -> vk::Result {
    let function = device_fns(queue.as_raw()).queue_bind_sparse.unwrap();
    let _guard = queue_guard();
    function(queue, count, binds, fence)
}

unsafe extern "system" fn queue_wait_idle(queue: vk::Queue) -> vk::Result {
    let function = device_fns(queue.as_raw()).queue_wait_idle.unwrap();
    let _guard = queue_guard();
    function(queue)
}

/// While presentation is on, a blocking acquire must not hold the queue lock, or the presenter
/// thread could never release the image the game is waiting for.
fn poll_acquire(timeout: u64, mut attempt: impl FnMut() -> vk::Result) -> vk::Result {
    let deadline = (timeout != u64::MAX).then(|| Instant::now() + Duration::from_nanos(timeout));
    loop {
        let result = attempt();
        if result != vk::Result::NOT_READY && result != vk::Result::TIMEOUT {
            return result;
        }
        if timeout == 0 {
            return vk::Result::NOT_READY;
        }
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
            return vk::Result::TIMEOUT;
        }
        std::thread::sleep(Duration::from_micros(300));
    }
}

unsafe extern "system" fn acquire_next_image(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    timeout: u64,
    semaphore: vk::Semaphore,
    fence: vk::Fence,
    index: *mut u32,
) -> vk::Result {
    let function = device_fns(device.as_raw()).acquire_next_image.unwrap();
    if !PRESENT_ACTIVE.load(Ordering::Relaxed) {
        return function(device, swapchain, timeout, semaphore, fence, index);
    }
    poll_acquire(timeout, || {
        let _guard = queue_guard();
        function(device, swapchain, 0, semaphore, fence, index)
    })
}

unsafe extern "system" fn acquire_next_image2(
    device: vk::Device,
    info: *const vk::AcquireNextImageInfoKHR<'_>,
    index: *mut u32,
) -> vk::Result {
    let function = device_fns(device.as_raw()).acquire_next_image2.unwrap();
    if !PRESENT_ACTIVE.load(Ordering::Relaxed) {
        return function(device, info, index);
    }
    let timeout = (*info).timeout;
    let mut polled = *info;
    polled.timeout = 0;
    poll_acquire(timeout, || {
        let _guard = queue_guard();
        function(device, &polled, index)
    })
}

unsafe extern "system" fn cmd_draw(cb: Cb, vertices: u32, instances: u32, first_vertex: u32, first_instance: u32) {
    (count_draw(cb).draw.unwrap())(cb, vertices, instances, first_vertex, first_instance)
}

unsafe extern "system" fn cmd_draw_indexed(
    cb: Cb, indices: u32, instances: u32, first_index: u32, vertex_offset: i32, first_instance: u32,
) {
    (count_draw(cb).draw_indexed.unwrap())(cb, indices, instances, first_index, vertex_offset, first_instance)
}

unsafe extern "system" fn cmd_draw_indirect(cb: Cb, buffer: vk::Buffer, offset: u64, count: u32, stride: u32) {
    (count_draw(cb).draw_indirect.unwrap())(cb, buffer, offset, count, stride)
}

unsafe extern "system" fn cmd_draw_indexed_indirect(cb: Cb, buffer: vk::Buffer, offset: u64, count: u32, stride: u32) {
    (count_draw(cb).draw_indexed_indirect.unwrap())(cb, buffer, offset, count, stride)
}

unsafe extern "system" fn cmd_draw_indirect_count(
    cb: Cb, buffer: vk::Buffer, offset: u64, count_buffer: vk::Buffer, count_offset: u64, max: u32, stride: u32,
) {
    (count_draw(cb).draw_indirect_count.unwrap())(cb, buffer, offset, count_buffer, count_offset, max, stride)
}

unsafe extern "system" fn cmd_draw_indexed_indirect_count(
    cb: Cb, buffer: vk::Buffer, offset: u64, count_buffer: vk::Buffer, count_offset: u64, max: u32, stride: u32,
) {
    (count_draw(cb).draw_indexed_indirect_count.unwrap())(cb, buffer, offset, count_buffer, count_offset, max, stride)
}

unsafe extern "system" fn cmd_dispatch(cb: Cb, x: u32, y: u32, z: u32) {
    (count_dispatch(cb).dispatch.unwrap())(cb, x, y, z)
}

unsafe extern "system" fn cmd_dispatch_indirect(cb: Cb, buffer: vk::Buffer, offset: u64) {
    (count_dispatch(cb).dispatch_indirect.unwrap())(cb, buffer, offset)
}

fn intercepted(name: &CStr) -> vk::PFN_vkVoidFunction {
    let address: usize = match name.to_bytes() {
        b"vkCreateImage" => create_image as usize,
        b"vkDestroyImage" => destroy_image as usize,
        b"vkCreateImageView" => create_image_view as usize,
        b"vkCreateFramebuffer" => create_framebuffer as usize,
        b"vkCreateSwapchainKHR" => create_swapchain as usize,
        b"vkQueuePresentKHR" => queue_present as usize,
        b"vkCmdBeginRenderPass" => cmd_begin_render_pass as usize,
        b"vkCmdBeginRenderPass2" | b"vkCmdBeginRenderPass2KHR" => cmd_begin_render_pass2 as usize,
        b"vkCmdBeginRendering" | b"vkCmdBeginRenderingKHR" => cmd_begin_rendering as usize,
        b"vkCmdDraw" => cmd_draw as usize,
        b"vkCmdDrawIndexed" => cmd_draw_indexed as usize,
        b"vkCmdDrawIndirect" => cmd_draw_indirect as usize,
        b"vkCmdDrawIndexedIndirect" => cmd_draw_indexed_indirect as usize,
        b"vkCmdDrawIndirectCount" | b"vkCmdDrawIndirectCountKHR" | b"vkCmdDrawIndirectCountAMD" => {
            cmd_draw_indirect_count as usize
        }
        b"vkCmdDrawIndexedIndirectCount"
        | b"vkCmdDrawIndexedIndirectCountKHR"
        | b"vkCmdDrawIndexedIndirectCountAMD" => cmd_draw_indexed_indirect_count as usize,
        b"vkCmdDispatch" => cmd_dispatch as usize,
        b"vkCmdDispatchIndirect" => cmd_dispatch_indirect as usize,
        b"vkCreateRenderPass" => create_render_pass as usize,
        b"vkCreateRenderPass2" | b"vkCreateRenderPass2KHR" => create_render_pass2 as usize,
        b"vkCmdPipelineBarrier" => cmd_pipeline_barrier as usize,
        b"vkCmdPipelineBarrier2" | b"vkCmdPipelineBarrier2KHR" => cmd_pipeline_barrier2 as usize,
        b"vkGetDeviceQueue" => get_device_queue as usize,
        b"vkGetDeviceQueue2" => get_device_queue2 as usize,
        b"vkGetSwapchainImagesKHR" => get_swapchain_images as usize,
        b"vkQueueSubmit" => queue_submit as usize,
        b"vkQueueSubmit2" | b"vkQueueSubmit2KHR" => queue_submit2 as usize,
        b"vkQueueBindSparse" => queue_bind_sparse as usize,
        b"vkQueueWaitIdle" => queue_wait_idle as usize,
        b"vkAcquireNextImageKHR" => acquire_next_image as usize,
        b"vkAcquireNextImage2KHR" => acquire_next_image2 as usize,
        _ => return None,
    };
    Some(unsafe { erase(address) })
}

unsafe extern "system" fn get_device_proc_addr(device: vk::Device, name: *const c_char) -> vk::PFN_vkVoidFunction {
    let name = CStr::from_ptr(name);
    if name == c"vkGetDeviceProcAddr" {
        return Some(erase(get_device_proc_addr as usize));
    }
    let next = lock().devices.get(&dispatch_key(device.as_raw())).and_then(|fns| fns.get_device_proc_addr)?;
    let original = next(device, name.as_ptr())?;
    Some(intercepted(name).unwrap_or(original))
}

unsafe extern "system" fn get_instance_proc_addr(instance: vk::Instance, name: *const c_char) -> vk::PFN_vkVoidFunction {
    let name = CStr::from_ptr(name);
    match name.to_bytes() {
        b"vkCreateInstance" => return Some(erase(create_instance as usize)),
        b"vkGetInstanceProcAddr" => return Some(erase(get_instance_proc_addr as usize)),
        b"vkGetDeviceProcAddr" => return Some(erase(get_device_proc_addr as usize)),
        b"vkCreateDevice" => return Some(erase(create_device as usize)),
        _ => {}
    }
    if instance == vk::Instance::null() {
        return None;
    }
    let next = lock().instances.get(&dispatch_key(instance.as_raw())).map(|data| data.get_instance_proc_addr)?;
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

use crate::registry::*;
use ash::vk;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::{config, dump, generate, pacing, roles, store};

#[derive(Clone, Copy, Default)]
pub(crate) struct DeviceFns {
    pub(crate) get_device_proc_addr: Option<vk::PFN_vkGetDeviceProcAddr>,
    pub(crate) create_image: Option<vk::PFN_vkCreateImage>,
    pub(crate) destroy_image: Option<vk::PFN_vkDestroyImage>,
    pub(crate) create_image_view: Option<vk::PFN_vkCreateImageView>,
    pub(crate) create_framebuffer: Option<vk::PFN_vkCreateFramebuffer>,
    pub(crate) create_swapchain: Option<vk::PFN_vkCreateSwapchainKHR>,
    pub(crate) queue_present: Option<vk::PFN_vkQueuePresentKHR>,
    pub(crate) begin_render_pass: Option<vk::PFN_vkCmdBeginRenderPass>,
    pub(crate) begin_render_pass2: Option<vk::PFN_vkCmdBeginRenderPass2>,
    pub(crate) begin_rendering: Option<vk::PFN_vkCmdBeginRendering>,
    pub(crate) draw: Option<vk::PFN_vkCmdDraw>,
    pub(crate) draw_indexed: Option<vk::PFN_vkCmdDrawIndexed>,
    pub(crate) draw_indirect: Option<vk::PFN_vkCmdDrawIndirect>,
    pub(crate) draw_indexed_indirect: Option<vk::PFN_vkCmdDrawIndexedIndirect>,
    pub(crate) draw_indirect_count: Option<vk::PFN_vkCmdDrawIndirectCount>,
    pub(crate) draw_indexed_indirect_count: Option<vk::PFN_vkCmdDrawIndexedIndirectCount>,
    pub(crate) dispatch: Option<vk::PFN_vkCmdDispatch>,
    pub(crate) dispatch_indirect: Option<vk::PFN_vkCmdDispatchIndirect>,
    pub(crate) create_render_pass: Option<vk::PFN_vkCreateRenderPass>,
    pub(crate) create_render_pass2: Option<vk::PFN_vkCreateRenderPass2>,
    pub(crate) pipeline_barrier: Option<vk::PFN_vkCmdPipelineBarrier>,
    pub(crate) pipeline_barrier2: Option<vk::PFN_vkCmdPipelineBarrier2>,
    pub(crate) get_device_queue: Option<vk::PFN_vkGetDeviceQueue>,
    pub(crate) get_device_queue2: Option<vk::PFN_vkGetDeviceQueue2>,
    pub(crate) get_swapchain_images: Option<vk::PFN_vkGetSwapchainImagesKHR>,
    pub(crate) queue_submit: Option<vk::PFN_vkQueueSubmit>,
    pub(crate) queue_submit2: Option<vk::PFN_vkQueueSubmit2>,
    pub(crate) queue_wait_idle: Option<vk::PFN_vkQueueWaitIdle>,
    pub(crate) queue_bind_sparse: Option<vk::PFN_vkQueueBindSparse>,
    pub(crate) acquire_next_image: Option<vk::PFN_vkAcquireNextImageKHR>,
    pub(crate) acquire_next_image2: Option<vk::PFN_vkAcquireNextImage2KHR>,
    pub(crate) destroy_swapchain: Option<vk::PFN_vkDestroySwapchainKHR>,
    pub(crate) device_wait_idle: Option<vk::PFN_vkDeviceWaitIdle>,
    pub(crate) destroy_device: Option<vk::PFN_vkDestroyDevice>,
}

pub(crate) struct ImageInfo {
    pub(crate) serial: u64,
    pub(crate) format: vk::Format,
    pub(crate) extent: vk::Extent3D,
    pub(crate) mip_levels: u32,
    pub(crate) array_layers: u32,
    pub(crate) samples: vk::SampleCountFlags,
    pub(crate) usage: vk::ImageUsageFlags,
}

pub(crate) struct ViewInfo {
    pub(crate) image: u64,
    pub(crate) format: vk::Format,
}

pub(crate) struct Attachment {
    pub(crate) role: String,
    pub(crate) view: u64,
}

pub(crate) struct PassRecord {
    pub(crate) kind: &'static str,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) attachments: Vec<Attachment>,
    pub(crate) draws: u64,
    pub(crate) dispatches: u64,
}

pub(crate) struct InstanceData {
    pub(crate) instance: vk::Instance,
    pub(crate) get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) instances: HashMap<usize, InstanceData>,
    pub(crate) images: HashMap<u64, ImageInfo>,
    pub(crate) views: HashMap<u64, ViewInfo>,
    pub(crate) framebuffers: HashMap<u64, Vec<u64>>,
    pub(crate) image_serial: u64,
    pub(crate) frame: u64,
    pub(crate) capture: bool,
    pub(crate) capture_frames: HashSet<u64>,
    pub(crate) analysis_attempts: u32,
    pub(crate) passes: Vec<PassRecord>,
    pub(crate) open_pass: HashMap<u64, usize>,
    pub(crate) loose_dispatches: u64,
    pub(crate) output_directory: Option<String>,
    pub(crate) dump_frames: HashSet<u64>,
    pub(crate) layouts: HashMap<u64, vk::ImageLayout>,
    pub(crate) render_pass_final_layouts: HashMap<u64, Vec<vk::ImageLayout>>,
    pub(crate) queue_families: HashMap<u64, u32>,
    pub(crate) swapchains: HashMap<u64, (vk::Format, vk::Extent2D)>,
    pub(crate) tools: HashMap<usize, std::sync::Arc<dump::Tools>>,
    pub(crate) swapchain_images: HashSet<u64>,
    pub(crate) roles: Option<roles::Roles>,
    pub(crate) store: Option<store::Store>,
    pub(crate) copy_disabled: bool,
    pub(crate) copy_failures: u32,
    pub(crate) copy_nanos: u128,
    pub(crate) copy_count: u64,
    pub(crate) profile: Option<config::ProfileFile>,
    pub(crate) generator: Option<generate::Generator>,
    pub(crate) generate_failures: u32,
    pub(crate) generate_disabled: bool,
    pub(crate) extended_swapchains: HashSet<u64>,
    /// How many generated frames each extended swapchain was given the images for.
    pub(crate) swapchain_factors: HashMap<u64, crate::pacing::Factor>,
    pub(crate) pacer: Option<pacing::Pacer>,
    pub(crate) filler: Option<crate::fill::FillPlanner>,
    pub(crate) limiter: pacing::FrameLimiter,
}

pub(crate) fn read_dump_frames() -> HashSet<u64> {
    let text = std::env::var("DECKFG_DUMP_FRAMES")
        .ok()
        .or_else(|| {
            let home = std::env::var("HOME").ok()?;
            std::fs::read_to_string(format!("{home}/.config/deck-framegen/dump_frames")).ok()
        })
        .unwrap_or_default();
    text.split(',').filter_map(|part| part.trim().parse().ok()).collect()
}

pub(crate) fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        let mut initial = State::default();
        let frames = std::env::var("DECKFG_FRAMES").unwrap_or_default();
        initial.capture_frames = frames.split(',').filter_map(|part| part.trim().parse().ok()).collect();
        initial.dump_frames = read_dump_frames();
        initial.capture_frames.extend(initial.dump_frames.iter().copied());
        initial.capture = initial.capture_frames.contains(&0);
        CAPTURING.store(initial.capture, Ordering::Relaxed);
        Mutex::new(initial)
    })
}

pub(crate) fn lock() -> MutexGuard<'static, State> {
    state().lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Dispatchable Vulkan handles start with a pointer to the loader's dispatch table;
/// every object of one instance or device shares it.
pub(crate) fn dispatch_key(handle: u64) -> usize {
    unsafe { *(handle as usize as *const usize) }
}

pub(crate) fn is_depth_format(format: vk::Format) -> bool {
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

/// `$DECKFG_OUT`, or `~/.local/state/deck-framegen/logs`. No home directory means no logs.
pub(crate) fn log_base() -> Option<String> {
    std::env::var("DECKFG_OUT").ok().or_else(|| {
        std::env::var("HOME")
            .ok()
            .map(|home| format!("{home}/.local/state/deck-framegen/logs"))
    })
}

pub(crate) fn create_private_directory(path: &str) {
    use std::os::unix::fs::DirBuilderExt;
    let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path);
}

impl State {
    pub(crate) fn directory(&mut self) -> Option<String> {
        if let Some(directory) = &self.output_directory {
            return Some(directory.clone());
        }
        let directory = format!("{}/{}", log_base()?, std::process::id());
        create_private_directory(&directory);
        self.output_directory = Some(directory.clone());
        Some(directory)
    }

    pub(crate) fn append(&mut self, file: &str, text: &str) {
        let Some(directory) = self.directory() else { return };
        crate::logger::append(format!("{directory}/{file}"), text);
    }

    pub(crate) fn describe_view(&self, view: u64) -> String {
        let Some(view_info) = self.views.get(&view) else {
            return format!("view#{view:x} (unknown)");
        };
        match self.images.get(&view_info.image) {
            Some(image) => format!(
                "img#{} {:?} {}x{} mips={} layers={} samples={:?} viewfmt={:?} usage={:?}",
                image.serial,
                image.format,
                image.extent.width,
                image.extent.height,
                image.mip_levels,
                image.array_layers,
                image.samples,
                view_info.format,
                image.usage,
            ),
            None => format!(
                "view#{view:x} -> image#{:x} (not created here, e.g. swapchain)",
                view_info.image
            ),
        }
    }

    pub(crate) fn role_for(&self, index: usize, view: u64) -> String {
        let depth = self
            .views
            .get(&view)
            .map(|info| is_depth_format(info.format))
            .unwrap_or(false);
        if depth {
            format!("A{index}(depth)")
        } else {
            format!("A{index}")
        }
    }

    pub(crate) fn open_pass(
        &mut self,
        command_buffer: u64,
        kind: &'static str,
        area: vk::Extent2D,
        attachments: Vec<Attachment>,
    ) {
        self.passes.push(PassRecord {
            kind,
            width: area.width,
            height: area.height,
            attachments,
            draws: 0,
            dispatches: 0,
        });
        let index = self.passes.len() - 1;
        self.open_pass.insert(command_buffer, index);
    }

    pub(crate) fn write_frame_report(&mut self) {
        let mut report = String::new();
        let _ = writeln!(
            report,
            "frame {}  passes {}  dispatches outside passes {}",
            self.frame,
            self.passes.len(),
            self.loose_dispatches
        );
        for (index, pass) in self.passes.iter().enumerate() {
            let _ = writeln!(
                report,
                "pass {index:3} {} area={}x{} draws={} dispatches={}",
                pass.kind, pass.width, pass.height, pass.draws, pass.dispatches
            );
            for attachment in &pass.attachments {
                let _ = writeln!(
                    report,
                    "     {} {}",
                    attachment.role,
                    self.describe_view(attachment.view)
                );
            }
        }
        let file = format!("frame-{:06}.txt", self.frame);
        self.append(&file, &report);
    }
}

use crate::output::Sink;
use crate::registry::CAPTURING;
use ash::vk;
use fg_core::paths::read_dump_frames;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::{dump, generate, roles, store};
use fg_core::{config, pacing};

pub(crate) struct ImageInfo {
    pub(crate) serial: u64,
    pub(crate) format: vk::Format,
    pub(crate) extent: vk::Extent3D,
    pub(crate) mip_levels: u32,
    pub(crate) array_layers: u32,
    pub(crate) samples: vk::SampleCountFlags,
    pub(crate) usage: vk::ImageUsageFlags,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ImageShape {
    format: i32,
    extent: [u32; 3],
    mip_levels: u32,
    array_layers: u32,
    samples: u32,
    usage: u32,
}

impl ImageInfo {
    pub(crate) fn shape(&self) -> ImageShape {
        ImageShape {
            format: self.format.as_raw(),
            extent: [self.extent.width, self.extent.height, self.extent.depth],
            mip_levels: self.mip_levels,
            array_layers: self.array_layers,
            samples: self.samples.as_raw(),
            usage: self.usage.as_raw(),
        }
    }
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

/// Resources the game created, followed through the create and destroy hooks.
#[derive(Default)]
pub(crate) struct Tracking {
    pub(crate) images: HashMap<u64, ImageInfo>,
    pub(crate) views: HashMap<u64, ViewInfo>,
    pub(crate) framebuffers: HashMap<u64, Vec<u64>>,
    pub(crate) image_serial: u64,
    pub(crate) logged_image_shapes: HashSet<ImageShape>,
    pub(crate) layouts: HashMap<u64, vk::ImageLayout>,
    pub(crate) render_pass_final_layouts: HashMap<u64, Vec<vk::ImageLayout>>,
    pub(crate) queue_families: HashMap<u64, u32>,
    pub(crate) swapchain_images: HashSet<u64>,
}

impl Tracking {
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
}

/// Frame analysis and capture: which frames are examined and what their passes touched.
#[derive(Default)]
pub(crate) struct Analysis {
    pub(crate) capture: bool,
    pub(crate) capture_frames: HashSet<u64>,
    pub(crate) analysis_attempts: u32,
    pub(crate) passes: Vec<PassRecord>,
    pub(crate) open_pass: HashMap<u64, usize>,
    pub(crate) loose_dispatches: u64,
    pub(crate) dump_frames: HashSet<u64>,
    pub(crate) roles: Option<roles::Roles>,
}

impl Analysis {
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
}

/// Instances, device tools and the swapchains the layer extended.
#[derive(Default)]
pub(crate) struct Devices {
    pub(crate) instances: HashMap<usize, InstanceData>,
    pub(crate) tools: HashMap<usize, std::sync::Arc<dump::Tools>>,
    pub(crate) swapchains: HashMap<u64, (vk::Format, vk::Extent2D)>,
    pub(crate) extended_swapchains: HashSet<u64>,
    /// How many generated frames each extended swapchain was given the images for.
    pub(crate) swapchain_factors: HashMap<u64, fg_core::pacing::Factor>,
}

/// The copy stage: the store of copied inputs and its failure counters.
#[derive(Default)]
pub(crate) struct Copying {
    pub(crate) store: Option<store::Store>,
    pub(crate) copy_disabled: bool,
    pub(crate) copy_failures: u32,
    pub(crate) copy_nanos: u128,
    pub(crate) copy_count: u64,
}

/// The generator, its failure state and the spare swapchain images.
#[derive(Default)]
pub(crate) struct Generation {
    pub(crate) generator: Option<generate::Generator>,
    pub(crate) generate_failures: u32,
    pub(crate) generate_disabled: bool,
    pub(crate) spares: Option<(u64, std::sync::Arc<crate::spare_pool::SparePool>)>,
}

/// Presentation pacing: the schedule builder, the fill planner and the frame limiter.
#[derive(Default)]
pub(crate) struct Cadence {
    pub(crate) pacer: Option<pacing::Pacer>,
    pub(crate) filler: Option<fg_core::fill::Filler>,
    pub(crate) limiter: pacing::FrameLimiter,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) frame: u64,
    pub(crate) output: crate::output::Output,
    pub(crate) profile: Option<config::ProfileFile>,
    pub(crate) recorder: Option<crate::record_session::Session>,
    pub(crate) tracking: Tracking,
    pub(crate) analysis: Analysis,
    pub(crate) devices: Devices,
    pub(crate) copying: Copying,
    pub(crate) generation: Generation,
    pub(crate) cadence: Cadence,
}

pub(crate) fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        let mut initial = State::default();
        let frames = std::env::var("DECKFG_FRAMES").unwrap_or_default();
        initial.analysis.capture_frames = frames.split(',').filter_map(|part| part.trim().parse().ok()).collect();
        initial.analysis.dump_frames = read_dump_frames();
        initial
            .analysis
            .capture_frames
            .extend(initial.analysis.dump_frames.iter().copied());
        initial.analysis.capture = initial.analysis.capture_frames.contains(&0);
        CAPTURING.store(initial.analysis.capture, Ordering::Relaxed);
        Mutex::new(initial)
    })
}

pub(crate) fn lock() -> MutexGuard<'static, State> {
    state().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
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

impl State {
    pub(crate) fn directory(&mut self) -> Option<String> {
        self.output.directory()
    }

    pub(crate) fn append(&mut self, file: &str, text: &str) {
        self.output.append(file, text);
    }

    pub(crate) fn append_built(&mut self, file: &str, build: impl FnOnce() -> String + Send + 'static) {
        self.output.append_built(file, build);
    }

    pub(crate) fn append_bytes_built(&mut self, file: &str, build: impl FnOnce() -> Vec<u8> + Send + 'static) {
        self.output.append_bytes_built(file, build);
    }

    pub(crate) fn recording(&mut self) -> crate::record_session::Host<'_> {
        crate::record_session::Host {
            frame: self.frame,
            recorder: &mut self.recorder,
            store: &mut self.copying.store,
            tools: &self.devices.tools,
            swapchains: &self.devices.swapchains,
            output: &mut self.output,
        }
    }

    pub(crate) fn write_frame_report(&mut self) {
        let mut report = String::new();
        let _ = writeln!(
            report,
            "frame {}  passes {}  dispatches outside passes {}",
            self.frame,
            self.analysis.passes.len(),
            self.analysis.loose_dispatches
        );
        for (index, pass) in self.analysis.passes.iter().enumerate() {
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
                    self.tracking.describe_view(attachment.view)
                );
            }
        }
        let file = format!("frame-{:06}.txt", self.frame);
        self.append(&file, &report);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(image: u64, format: vk::Format) -> ViewInfo {
        ViewInfo { image, format }
    }

    #[test]
    fn a_depth_view_is_named_as_depth() {
        let mut tracking = Tracking::default();
        tracking.views.insert(7, view(1, vk::Format::D32_SFLOAT));
        tracking.views.insert(8, view(2, vk::Format::R16G16_SFLOAT));
        assert_eq!(tracking.role_for(0, 7), "A0(depth)");
        assert_eq!(tracking.role_for(1, 8), "A1");
        assert_eq!(tracking.role_for(2, 99), "A2");
    }

    #[test]
    fn a_view_is_described_by_its_image_or_as_foreign() {
        let mut tracking = Tracking::default();
        assert_eq!(tracking.describe_view(0xa), "view#a (unknown)");
        tracking.views.insert(0xa, view(0xb, vk::Format::R16G16_SFLOAT));
        assert!(tracking.describe_view(0xa).contains("not created here"));
        tracking.images.insert(
            0xb,
            ImageInfo {
                serial: 3,
                format: vk::Format::R16G16_SFLOAT,
                extent: vk::Extent3D {
                    width: 1280,
                    height: 800,
                    depth: 1,
                },
                mip_levels: 1,
                array_layers: 1,
                samples: vk::SampleCountFlags::TYPE_1,
                usage: vk::ImageUsageFlags::SAMPLED,
            },
        );
        assert!(tracking.describe_view(0xa).starts_with("img#3 "));
    }

    #[test]
    fn opening_a_pass_remembers_it_for_its_command_buffer() {
        let mut analysis = Analysis::default();
        let area = vk::Extent2D {
            width: 1280,
            height: 800,
        };
        analysis.open_pass(5, "render", area, Vec::new());
        analysis.open_pass(6, "render", area, Vec::new());
        assert_eq!(analysis.passes.len(), 2);
        assert_eq!(analysis.open_pass.get(&5), Some(&0));
        assert_eq!(analysis.open_pass.get(&6), Some(&1));
        assert_eq!(analysis.passes[1].width, 1280);
    }
}

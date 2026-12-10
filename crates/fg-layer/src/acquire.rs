use ash::vk;
use std::sync::MutexGuard;
use std::time::{Duration, Instant};

use crate::generate::Generator;
use crate::schedule::presenter;
use crate::state::lock;
use crate::stats::{bump_count, stats};
use crate::sync::queue_guard;

const POLL_INTERVAL: Duration = Duration::from_micros(300);

pub(crate) struct Spares {
    pub(crate) images: [(u32, vk::Semaphore); fg_gpu::MAX_SLOTS],
    pub(crate) count: usize,
}

fn is_busy(result: vk::Result) -> bool {
    matches!(result, vk::Result::NOT_READY | vk::Result::TIMEOUT)
}

/// Takes up to `wanted` spare swapchain images for generated frames. The queue lock is released
/// while waiting, so the presenter can show the frames that free the images, and each retry
/// takes it again: an acquire must never overlap a present on the same swapchain.
pub(crate) struct Swapchain {
    pub(crate) acquire: vk::PFN_vkAcquireNextImageKHR,
    pub(crate) device: vk::Device,
    pub(crate) handle: vk::SwapchainKHR,
}

pub(crate) unsafe fn acquire_spares(
    target: &Swapchain,
    generator: &mut Generator,
    wanted: usize,
    started: Instant,
    patience: Duration,
    guard: &mut Option<MutexGuard<'static, ()>>,
) -> Spares {
    let Swapchain {
        acquire,
        device,
        handle: swapchain,
    } = *target;
    let deadline = started + patience;
    let mut spares = Spares {
        images: [(0, vk::Semaphore::null()); fg_gpu::MAX_SLOTS],
        count: 0,
    };
    for _ in 0..wanted.min(generator.slots) {
        let semaphore = generator.next_acquire_semaphore();
        let mut index = 0u32;
        let mut result = acquire(device, swapchain, 0, semaphore, vk::Fence::null(), &mut index);
        if is_busy(result) {
            drop(guard.take());
            while Instant::now() < deadline {
                std::thread::sleep(POLL_INTERVAL);
                let _attempt = queue_guard();
                result = acquire(device, swapchain, 0, semaphore, vk::Fence::null(), &mut index);
                if !is_busy(result) {
                    break;
                }
            }
            *guard = queue_guard();
        }
        if !matches!(result, vk::Result::SUCCESS | vk::Result::SUBOPTIMAL_KHR) {
            let failed = bump_count(&stats().acquire_failed);
            if failed <= 40 {
                let line = format!(
                    "acquire failed #{failed} result={result:?} waited_ms={:.1} presenter_pending={}\n",
                    started.elapsed().as_secs_f64() * 1000.0,
                    presenter().pending(),
                );
                lock().append("layer.log", &line);
            }
            break;
        }
        spares.images[spares.count] = (index, semaphore);
        spares.count += 1;
    }
    spares
}

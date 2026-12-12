//! Spare swapchain images for generated frames, taken ahead of time by a worker thread so the
//! game's present call only collects what is ready and never waits for the display.

use ash::vk;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::sync::{try_queue_guard, TryGuard};
use fg_core::stats::{bump_count, stats};

const BUSY_POLL: Duration = Duration::from_micros(300);
const FULL_POLL: Duration = Duration::from_millis(4);
const FAILED_POLL: Duration = Duration::from_millis(50);
const RING: usize = 4 * fg_gpu::MAX_SLOTS;

/// Images kept ready between frames. The extra images of the swapchain leave room for this and
/// for the frames in flight; holding more would starve the game's own acquire.
pub(crate) const READY_TARGET: usize = 3;

pub(crate) struct Spares {
    pub(crate) images: [(u32, vk::Semaphore); fg_gpu::MAX_SLOTS],
    pub(crate) count: usize,
}

pub(crate) struct Swapchain {
    pub(crate) acquire: vk::PFN_vkAcquireNextImageKHR,
    pub(crate) device: vk::Device,
    pub(crate) handle: vk::SwapchainKHR,
}

enum Attempt {
    Image(u32),
    Busy,
    Idle,
    Failed(vk::Result),
}

struct Shared {
    ready: Mutex<Vec<(u32, vk::Semaphore)>>,
    stop: AtomicBool,
}

fn ready_images(shared: &Shared) -> MutexGuard<'_, Vec<(u32, vk::Semaphore)>> {
    shared.ready.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) struct SparePool {
    shared: Arc<Shared>,
    worker: Mutex<Option<JoinHandle<()>>>,
    semaphores: Vec<vk::Semaphore>,
    device: ash::Device,
}

impl SparePool {
    pub(crate) unsafe fn start(
        device: ash::Device,
        target: Swapchain,
        log: impl Fn(&str) + Send + 'static,
    ) -> Result<SparePool, String> {
        let mut semaphores = Vec::with_capacity(RING);
        for _ in 0..RING {
            // SAFETY: the caller passes a live device that outlives this call.
            match unsafe { device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) } {
                Ok(semaphore) => semaphores.push(semaphore),
                Err(error) => {
                    for semaphore in semaphores {
                        // SAFETY: the semaphore was created above on this device and was never used.
                        unsafe { device.destroy_semaphore(semaphore, None) };
                    }
                    return Err(format!("{error:?}"));
                }
            }
        }
        let shared = Arc::new(Shared {
            ready: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
        });
        let Swapchain {
            acquire,
            device: device_handle,
            handle,
        } = target;
        let worker = spawn_worker(shared.clone(), semaphores.clone(), log, move |semaphore| {
            let guard = match try_queue_guard() {
                TryGuard::Held(guard) => guard,
                TryGuard::Contended => return Attempt::Busy,
                TryGuard::Off => return Attempt::Idle,
            };
            let _hold = fg_core::timing::hold_timer(&fg_core::timing::QUEUE_HOLD_POOL);
            let mut index = 0u32;
            // SAFETY: the swapchain and device handles stay valid until destroy() joins this worker, and
            // the queue guard held here serialises the acquire with the game's queue use.
            let result = unsafe { acquire(device_handle, handle, 0, semaphore, vk::Fence::null(), &raw mut index) };
            drop(guard);
            match result {
                vk::Result::SUCCESS | vk::Result::SUBOPTIMAL_KHR => Attempt::Image(index),
                vk::Result::NOT_READY | vk::Result::TIMEOUT => Attempt::Busy,
                failed => Attempt::Failed(failed),
            }
        });
        Ok(SparePool {
            shared,
            worker: Mutex::new(worker),
            semaphores,
            device,
        })
    }

    /// Hands out up to `wanted` images that are ready now; never waits.
    pub(crate) fn take(&self, wanted: usize) -> Spares {
        take_from(&self.shared, wanted)
    }

    /// Stops the worker and frees the semaphores; the caller has finished every present.
    pub(crate) unsafe fn destroy(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = worker.join();
        }
        // SAFETY: the device outlives the pool; the caller has finished every present.
        let _ = unsafe { self.device.device_wait_idle() };
        for semaphore in &self.semaphores {
            // SAFETY: the semaphores were created by start() on this device, the worker is joined and
            // the device is idle, so none is in use.
            unsafe { self.device.destroy_semaphore(*semaphore, None) };
        }
    }
}

fn take_from(shared: &Shared, wanted: usize) -> Spares {
    let mut spares = Spares {
        images: [(0, vk::Semaphore::null()); fg_gpu::MAX_SLOTS],
        count: 0,
    };
    let mut ready = ready_images(shared);
    let count = wanted.min(fg_gpu::MAX_SLOTS).min(ready.len());
    for (slot, image) in ready.drain(..count).enumerate() {
        spares.images[slot] = image;
    }
    spares.count = count;
    spares
}

fn spawn_worker(
    shared: Arc<Shared>,
    ring: Vec<vk::Semaphore>,
    log: impl Fn(&str) + Send + 'static,
    mut attempt: impl FnMut(vk::Semaphore) -> Attempt + Send + 'static,
) -> Option<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("deckfg-spares".into())
        .spawn(move || {
            crate::recorder::lower_priority();
            let mut next = 0;
            while !shared.stop.load(Ordering::Relaxed) {
                if ready_images(&shared).len() >= READY_TARGET {
                    std::thread::sleep(FULL_POLL);
                    continue;
                }
                match attempt(ring[next]) {
                    Attempt::Image(index) => {
                        ready_images(&shared).push((index, ring[next]));
                        next = (next + 1) % ring.len();
                    }
                    Attempt::Busy => std::thread::sleep(BUSY_POLL),
                    Attempt::Idle => std::thread::sleep(FULL_POLL),
                    Attempt::Failed(result) => {
                        let failed = bump_count(&stats().acquire_failed);
                        if failed <= 40 {
                            log(&format!("acquire failed #{failed} result={result:?}\n"));
                        }
                        std::thread::sleep(FAILED_POLL);
                    }
                }
            }
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ash::vk::Handle;
    use std::sync::atomic::AtomicU32;
    use std::time::Instant;

    fn shared() -> Arc<Shared> {
        Arc::new(Shared {
            ready: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
        })
    }

    fn ring() -> Vec<vk::Semaphore> {
        (1..=RING as u64).map(vk::Semaphore::from_raw).collect()
    }

    fn wait_for(shared: &Shared, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while ready_images(shared).len() < count && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn the_worker_fills_the_pool_to_its_target_and_stops_there() {
        let shared = shared();
        let counter = Arc::new(AtomicU32::new(0));
        let source = counter.clone();
        let worker = spawn_worker(
            shared.clone(),
            ring(),
            |_| {},
            move |_| Attempt::Image(source.fetch_add(1, Ordering::Relaxed)),
        );
        wait_for(&shared, READY_TARGET);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(ready_images(&shared).len(), READY_TARGET);
        assert_eq!(counter.load(Ordering::Relaxed) as usize, READY_TARGET);
        shared.stop.store(true, Ordering::Relaxed);
        worker.unwrap().join().unwrap();
    }

    #[test]
    fn taking_hands_out_what_is_ready_without_waiting() {
        let shared = shared();
        let semaphores = ring();
        ready_images(&shared).extend([(4, semaphores[0]), (7, semaphores[1])]);
        let started = Instant::now();
        let spares = take_from(&shared, 4);
        assert!(started.elapsed() < Duration::from_millis(1));
        assert_eq!(spares.count, 2);
        assert_eq!((spares.images[0].0, spares.images[1].0), (4, 7));
        assert_eq!(take_from(&shared, 4).count, 0);
    }

    #[test]
    fn a_busy_display_leaves_the_pool_empty_and_the_worker_polling() {
        let shared = shared();
        let attempts = Arc::new(AtomicU32::new(0));
        let counted = attempts.clone();
        let worker = spawn_worker(
            shared.clone(),
            ring(),
            |_| {},
            move |_| {
                counted.fetch_add(1, Ordering::Relaxed);
                Attempt::Busy
            },
        );
        std::thread::sleep(Duration::from_millis(30));
        assert!(ready_images(&shared).is_empty());
        assert!(attempts.load(Ordering::Relaxed) > 3);
        shared.stop.store(true, Ordering::Relaxed);
        worker.unwrap().join().unwrap();
    }

    #[test]
    fn a_failed_acquire_is_reported_through_the_log() {
        let shared = shared();
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&lines);
        let worker = spawn_worker(
            Arc::clone(&shared),
            ring(),
            move |line| sink.lock().unwrap().push(line.to_owned()),
            |_| Attempt::Failed(vk::Result::ERROR_OUT_OF_DATE_KHR),
        );
        std::thread::sleep(Duration::from_millis(30));
        shared.stop.store(true, Ordering::Relaxed);
        worker.unwrap().join().unwrap();
        let lines = lines.lock().unwrap();
        assert!(lines.iter().any(|line| line.contains("ERROR_OUT_OF_DATE_KHR")));
    }
}

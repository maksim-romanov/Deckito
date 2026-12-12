use ash::vk;
use ash::vk::Handle;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::dump::swapchain_images;
use crate::generate;
use crate::loader::Header;
use crate::registry::device_fns_by_key;
use crate::registry::dispatch_key;
use crate::spare_pool::{SparePool, Swapchain};
use crate::state::lock;
use crate::sync::mark_submitted;
use crate::sync::{LAST_PRESENT, QUEUE_LOCK};
use fg_core::stats::{bump, stats, SHOWN_TOTAL};
use fg_core::{config, pacing, presenter};

pub(crate) struct PresentJob {
    pub(crate) present: vk::PFN_vkQueuePresentKHR,
    pub(crate) queue: u64,
    pub(crate) swapchain: u64,
    pub(crate) image_index: u32,
    pub(crate) wait: u64,
    pub(crate) present_mode: Option<vk::PresentModeKHR>,
    pub(crate) due: Instant,
    /// Number of the frame this real present completes, 0 for generated presents.
    pub(crate) frame: u64,
}

static SCHEDULED_FRAMES: AtomicU64 = AtomicU64::new(0);
static COMPLETED_FRAMES: AtomicU64 = AtomicU64::new(0);

/// Frames whose real present is queued or running. The per-frame semaphore rings hold three
/// entries, so a new frame may only start while at most two are in flight.
pub(crate) fn frames_in_flight() -> u64 {
    SCHEDULED_FRAMES
        .load(Ordering::Acquire)
        .saturating_sub(COMPLETED_FRAMES.load(Ordering::Acquire))
}

static PRESENT_STARTED_MILLIS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn millis_since_start() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Logs once when a present has not returned for over a second: the game then looks frozen and
/// the log says which side is stuck.
pub(crate) fn start_watchdog() {
    let _ = std::thread::Builder::new().name("deckfg-watchdog".into()).spawn(|| {
        let mut reported_for = 0;
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let started = PRESENT_STARTED_MILLIS.load(Ordering::Relaxed);
            if started != 0 && millis_since_start().saturating_sub(started) > 1000 && reported_for != started {
                reported_for = started;
                let pending = presenter().pending();
                let line = format!(
                    "present stuck for over 1 s: pending={pending} shown={} calls={} degraded={}\n",
                    SHOWN_TOTAL.load(Ordering::Relaxed),
                    stats().calls.load(Ordering::Relaxed),
                    stats().degraded.load(Ordering::Relaxed),
                );
                lock().append("layer.log", &line);
            }
        }
    });
}

pub(crate) fn run_present_job(job: PresentJob) {
    let _guard = QUEUE_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let _hold = fg_core::timing::hold_timer(&fg_core::timing::QUEUE_HOLD_PRESENTER);
    execute_present_job(job);
}

/// Presents without taking `QUEUE_LOCK`: the caller already holds it (the present hook does).
pub(crate) fn execute_present_job(job: PresentJob) {
    PRESENT_STARTED_MILLIS.store(millis_since_start().max(1), Ordering::Relaxed);
    if fg_core::timing::enabled() {
        fg_core::timing::account(|| {
            fg_core::timing::LATENESS.push(Instant::now().saturating_duration_since(job.due).as_micros() as u64);
        });
    }
    let semaphores = [vk::Semaphore::from_raw(job.wait)];
    let swapchains = [vk::SwapchainKHR::from_raw(job.swapchain)];
    let indices = [job.image_index];
    let modes = [job.present_mode.unwrap_or(vk::PresentModeKHR::FIFO)];
    let mut mode_info = vk::SwapchainPresentModeInfoEXT::default().present_modes(&modes);
    let mut info = vk::PresentInfoKHR::default()
        .wait_semaphores(&semaphores)
        .swapchains(&swapchains)
        .image_indices(&indices);
    if job.present_mode.is_some() {
        info = info.push_next(&mut mode_info);
    }
    // SAFETY: job.present is the device's vkQueuePresentKHR; the queue, swapchain and semaphores of the job stay
    // alive until this present completes, and the presenter thread is the only user of the queue here.
    let result = unsafe { (job.present)(vk::Queue::from_raw(job.queue), &raw const info) };
    PRESENT_STARTED_MILLIS.store(0, Ordering::Relaxed);
    fg_core::timing::record_interval(&fg_core::timing::SHOWN_INTERVAL, &fg_core::overlay::SHOWN_FRAMES);
    LAST_PRESENT.store(result.as_raw(), Ordering::Relaxed);
    SHOWN_TOTAL.fetch_add(1, Ordering::Relaxed);
    if job.frame != 0 {
        COMPLETED_FRAMES.fetch_max(job.frame, Ordering::Release);
    }
}

const MAX_LEAD: Duration = Duration::from_millis(80);

/// Moves `wanted` later when needed so two scheduled presents are at least `gap` apart. A
/// previous time further ahead than `MAX_LEAD` is treated as a backlog and not followed.
fn spaced_after(wanted: Instant, previous: Option<Instant>, gap: Duration, now: Instant) -> Instant {
    match previous {
        Some(previous) => wanted.max(previous.min(now + MAX_LEAD) + gap),
        None => wanted,
    }
}

pub(crate) fn spaced(wanted: Instant, gap: Duration) -> Instant {
    static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let at = spaced_after(wanted, *last, gap, Instant::now());
    *last = Some(at);
    at
}

pub(crate) fn presenter() -> &'static presenter::Presenter<PresentJob> {
    static PRESENTER: OnceLock<presenter::Presenter<PresentJob>> = OnceLock::new();
    PRESENTER.get_or_init(|| {
        start_watchdog();
        presenter::Presenter::with_thread_init(fg_core::thread_tuning::reduce_timer_slack, run_present_job)
    })
}

/// Whether this present can go through the scheduler: one swapchain the layer extended, a chain
/// of structures it understands and the device functions it needs. Checked before any copy so a
/// present that has to go direct never advances the semaphore rings.
pub(crate) unsafe fn can_schedule(queue: vk::Queue, info: *const vk::PresentInfoKHR<'_>) -> bool {
    // SAFETY: the caller passes the game's present info, valid for this call.
    let request = unsafe { &*info };
    if request.swapchain_count != 1 {
        return false;
    }
    let mut node = request.p_next.cast::<Header>();
    while !node.is_null() {
        // SAFETY: node is non-null and walks the caller's pNext chain; every structure starts with Header.
        let kind = unsafe { (*node).s_type };
        if kind != vk::StructureType::SWAPCHAIN_PRESENT_MODE_INFO_EXT.as_raw()
            && kind != vk::StructureType::DEVICE_GROUP_PRESENT_INFO_KHR.as_raw()
        {
            return false;
        }
        // SAFETY: same non-null node of the pNext chain.
        node = unsafe { (*node).p_next };
    }
    let key = dispatch_key(queue.as_raw());
    let state = lock();
    // SAFETY: swapchain_count == 1, so p_swapchains points to one handle.
    let swapchain = unsafe { *request.p_swapchains };
    state.devices.extended_swapchains.contains(&swapchain.as_raw())
        && state.devices.tools.contains_key(&key)
        && device_fns_by_key(key).is_some_and(|fns| fns.queue_present.is_some())
}

/// Plans when this frame and the frames generated before it are shown.
pub(crate) fn plan_frame(
    profile: &config::Profile,
    fill_slot: Option<Duration>,
    factor: pacing::Factor,
    arrival: Instant,
) -> pacing::Schedule {
    let shortest = Duration::from_millis(profile.shortest_interval_ms);
    let longest = Duration::from_millis(profile.longest_interval_ms);
    let mut state = lock();
    if let Some(slot) = fill_slot {
        let even = profile.fill_even;
        let filler = state
            .cadence
            .filler
            .get_or_insert_with(|| fg_core::fill::Filler::new(even, shortest, longest));
        if filler.is_even() != even {
            *filler = fg_core::fill::Filler::new(even, shortest, longest);
        }
        return filler.on_real_frame(arrival, slot).limit(factor.generated());
    }
    let pacer = state
        .cadence
        .pacer
        .get_or_insert_with(|| pacing::Pacer::new(shortest, longest));
    pacer.on_real_frame(arrival, factor)
}

/// The pool of spare images of this swapchain, started on first use; a pool left over from an
/// older swapchain is destroyed.
unsafe fn spare_pool(
    tools: &std::sync::Arc<crate::dump::Tools>,
    swapchain: vk::SwapchainKHR,
    acquire: vk::PFN_vkAcquireNextImageKHR,
) -> Option<std::sync::Arc<SparePool>> {
    let stale = {
        let mut state = lock();
        match &state.generation.spares {
            Some((owner, pool)) if *owner == swapchain.as_raw() => return Some(pool.clone()),
            _ => state.generation.spares.take(),
        }
    };
    if let Some((_, pool)) = stale {
        // SAFETY: the pool belongs to an older swapchain and no present uses it any more.
        unsafe { pool.destroy() };
    }
    let target = Swapchain {
        acquire,
        device: tools.device.handle(),
        handle: swapchain,
    };
    // SAFETY: the device and the swapchain handles in target are live and outlive the pool, which is destroyed before them.
    match unsafe { SparePool::start(tools.device.clone(), target, |line| lock().append("layer.log", line)) } {
        Ok(pool) => {
            let pool = std::sync::Arc::new(pool);
            lock().generation.spares = Some((swapchain.as_raw(), pool.clone()));
            Some(pool)
        }
        Err(error) => {
            lock().append("layer.log", &format!("spare pool failed: {error}\n"));
            None
        }
    }
}

/// Queues the presents of this frame: the generated frame now and the real one half an
/// interval later, or just the real one. Returns `None` when the present must go the direct way.
pub(crate) unsafe fn present_scheduled(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
    wait: vk::Semaphore,
    generated: bool,
    schedule: pacing::Schedule,
    profile: &config::Profile,
) -> Option<vk::Result> {
    let last = vk::Result::from_raw(LAST_PRESENT.load(Ordering::Relaxed));
    let mut report = vk::Result::SUCCESS;
    match last {
        vk::Result::ERROR_OUT_OF_DATE_KHR | vk::Result::ERROR_SURFACE_LOST_KHR => return Some(last),
        vk::Result::SUBOPTIMAL_KHR => {
            LAST_PRESENT.store(0, Ordering::Relaxed);
            report = last;
        }
        _ => {}
    }
    // SAFETY: the caller passes the game's present info, valid for this call.
    let request = unsafe { &*info };
    bump(&stats().calls);
    let swapchain_raw = if request.swapchain_count > 0 {
        // SAFETY: swapchain_count > 0, so p_swapchains points to at least one handle.
        let first = unsafe { *request.p_swapchains };
        first.as_raw()
    } else {
        0
    };
    let mut present_mode = None;
    let mut chain_supported = request.swapchain_count == 1;
    let mut node = request.p_next.cast::<Header>();
    while !node.is_null() && chain_supported {
        // SAFETY: node is non-null and walks the caller's pNext chain; every structure starts with Header.
        let node_type = unsafe { (*node).s_type };
        if node_type == vk::StructureType::SWAPCHAIN_PRESENT_MODE_INFO_EXT.as_raw() {
            // SAFETY: s_type identifies this node as a SwapchainPresentModeInfoEXT.
            let mode_info = unsafe { &*node.cast::<vk::SwapchainPresentModeInfoEXT<'_>>() };
            present_mode = (mode_info.swapchain_count == 1 && !mode_info.p_present_modes.is_null()).then(|| {
                // SAFETY: p_present_modes is non-null and holds swapchain_count == 1 entries.
                unsafe { *mode_info.p_present_modes }
            });
        } else if node_type != vk::StructureType::DEVICE_GROUP_PRESENT_INFO_KHR.as_raw() {
            stats().first_next_type.store(node_type, Ordering::Relaxed);
            chain_supported = false;
        }
        // SAFETY: same non-null node of the pNext chain.
        node = unsafe { (*node).p_next };
    }
    if stats().detail_logged.fetch_add(1, Ordering::Relaxed) < 3 {
        let known = lock().devices.extended_swapchains.contains(&swapchain_raw);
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
    // SAFETY: chain_supported implies swapchain_count == 1, so p_swapchains holds one handle.
    let swapchain = unsafe { *request.p_swapchains };
    // SAFETY: p_image_indices holds one index per swapchain.
    let image_index = unsafe { *request.p_image_indices };
    let key = dispatch_key(queue.as_raw());
    let now = Instant::now();
    let (tools, fns, present, mut generator) = {
        let mut state = lock();
        if !state.devices.extended_swapchains.contains(&swapchain.as_raw()) {
            bump(&stats().reason_extended);
            bump(&stats().direct_not_eligible);
            return None;
        }
        let tools = state.devices.tools.get(&key).cloned()?;
        let fns = device_fns_by_key(key)?;
        let present = fns.queue_present?;
        (tools, fns, present, state.generation.generator.take())
    };
    let real_job = |wait: vk::Semaphore| PresentJob {
        present,
        queue: queue.as_raw(),
        swapchain: swapchain.as_raw(),
        image_index,
        wait: wait.as_raw(),
        present_mode,
        due: now,
        frame: 0,
    };

    if !generated {
        bump(&stats().no_generation);
    }
    let mut paired: Option<(
        usize,
        [u32; fg_gpu::MAX_SLOTS],
        [vk::Semaphore; generate::MAX_SEMAPHORES],
    )> = None;
    let replace = schedule.replace_real.is_some();
    if let (true, true, Some(active), Some(acquire)) = (
        generated,
        schedule.generated > 0 || replace,
        generator.as_mut(),
        fns.acquire_next_image,
    ) {
        let acquire_started = Instant::now();
        // SAFETY: tools and acquire belong to this swapchain's device, fetched from the registry above.
        let spare_images = unsafe { spare_pool(&tools, swapchain, acquire) };
        let spares = spare_images.map(|pool| pool.take(schedule.generated));
        let (acquired, count) = spares.map_or(([(0, vk::Semaphore::null()); fg_gpu::MAX_SLOTS], 0), |spares| {
            (spares.images, spares.count)
        });
        fg_core::timing::push(&fg_core::timing::ACQUIRE_WAIT, acquire_started);
        fg_core::trace::note_acquire(count, acquire_started.elapsed());
        if count > 0 || replace {
            // SAFETY: the swapchain belongs to the device the tools were created for.
            let images = unsafe { swapchain_images(&tools, swapchain) };
            let blitted = images.and_then(|images| {
                let mut targets = [(vk::Image::null(), vk::Semaphore::null()); fg_gpu::MAX_SLOTS];
                for (slot, (index, semaphore)) in acquired[..count].iter().enumerate() {
                    let image = *images.get(*index as usize).ok_or("extra image index out of range")?;
                    targets[slot] = (image, *semaphore);
                }
                let real = if replace {
                    let image = *images
                        .get(image_index as usize)
                        .ok_or("real image index out of range")?;
                    Some((image, schedule.generated))
                } else {
                    None
                };
                // SAFETY: the caller holds QUEUE_LOCK; the target images and their acquire semaphores come from the spare pool and are not in use elsewhere.
                unsafe {
                    active.blit_many(
                        &tools.device,
                        queue,
                        &targets[..count],
                        real,
                        wait,
                        profile.generated_marker,
                    )
                }
            });
            match blitted {
                Ok(signals) => {
                    bump(&stats().paired);
                    if count < schedule.generated {
                        bump(&stats().degraded);
                    }
                    paired = Some((count, std::array::from_fn(|slot| acquired[slot].0), signals));
                }
                Err(error) => {
                    let mut state = lock();
                    state.generation.generate_disabled = true;
                    state.append("layer.log", &format!("blit failed, generation disabled: {error}\n"));
                }
            }
        }
    }
    lock().generation.generator = generator;

    mark_submitted();
    let presenter = presenter();
    match paired {
        Some((count, indices, signals)) => {
            let real_at = schedule.real_at;
            let mut times = [now; generate::MAX_SEMAPHORES];
            times[..count].copy_from_slice(&schedule.generated_at[..count]);
            times[count] = real_at;
            let gap = Duration::from_micros(u64::from(profile.min_present_gap_micros));
            let mut earliest = now;
            for time in times[..=count].iter_mut() {
                *time = spaced((*time).max(earliest), gap);
                earliest = *time;
            }
            for slot in 0..count {
                let job = PresentJob {
                    image_index: indices[slot],
                    wait: signals[slot].as_raw(),
                    due: times[slot],
                    ..real_job(wait)
                };
                presenter.schedule(times[slot], job);
            }
            presenter.schedule(
                times[count],
                PresentJob {
                    due: times[count],
                    frame: SCHEDULED_FRAMES.fetch_add(1, Ordering::AcqRel) + 1,
                    ..real_job(signals[count])
                },
            );
        }
        None => {
            let due = spaced(now, Duration::from_micros(u64::from(profile.min_present_gap_micros)));
            presenter.schedule(
                due,
                PresentJob {
                    due,
                    frame: SCHEDULED_FRAMES.fetch_add(1, Ordering::AcqRel) + 1,
                    ..real_job(wait)
                },
            );
        }
    }
    Some(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacing_follows_the_previous_present_but_not_a_runaway_backlog() {
        let now = Instant::now();
        let gap = Duration::from_millis(11);
        assert_eq!(spaced_after(now, None, gap, now), now);
        let previous = now + Duration::from_millis(5);
        assert_eq!(spaced_after(now, Some(previous), gap, now), previous + gap);
        let runaway = now + Duration::from_secs(5);
        assert_eq!(spaced_after(now, Some(runaway), gap, now), now + MAX_LEAD + gap);
    }
}

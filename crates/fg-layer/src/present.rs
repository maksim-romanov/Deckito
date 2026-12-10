use crate::guard;
use ash::vk;
use ash::vk::Handle;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering, AtomicBool};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::{config, dump, generate, pacing, presenter, roles, store};
use crate::loader::*;
use crate::registry::*;
use crate::probe::*;
use crate::state::*;
use crate::swapchain::*;
use crate::sync::*;

#[derive(Default)]
pub(crate) struct PresentStats {
    pub(crate) calls: AtomicU64,
    pub(crate) direct_not_eligible: AtomicU64,
    pub(crate) no_generation: AtomicU64,
    pub(crate) pacer_plain: AtomicU64,
    pub(crate) acquire_failed: AtomicU64,
    pub(crate) acquire_waited: AtomicU64,
    pub(crate) paired: AtomicU64,
    pub(crate) flashed: AtomicU64,
    pub(crate) first_next_type: AtomicI32,
    pub(crate) reason_count: AtomicU64,
    pub(crate) reason_chain: AtomicU64,
    pub(crate) reason_extended: AtomicU64,
    pub(crate) detail_logged: AtomicU64,
    pub(crate) limited_frames: AtomicU64,
    pub(crate) late_frames: AtomicU64,
    pub(crate) worst_late_micros: AtomicU64,
}

pub(crate) fn stats() -> &'static PresentStats {
    static STATS: OnceLock<PresentStats> = OnceLock::new();
    STATS.get_or_init(PresentStats::default)
}

pub(crate) fn bump_count(counter: &AtomicU64) -> u64 {
    counter.fetch_add(1, Ordering::Relaxed) + 1
}

pub(crate) fn bump(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

/// Holds the game thread so real frames come out at `real_fps_limit`. Runs before the queue
/// lock is taken, so the presenter thread is never blocked by the wait.
pub(crate) fn limit_frame(profile: &config::Profile) {
    let delay = {
        let mut state = lock();
        let cap = if profile.real_fps_limit > 0 { Some(profile.real_fps_limit) } else { crate::steam_limit::current_real_cap() };
        let Some(cap) = cap.filter(|_| profile.mode == config::Mode::Present) else {
            state.limiter.reset();
            return;
        };
        let period = Duration::from_secs_f64(1.0 / cap as f64);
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

static LAST_SOURCE_LAYOUTS: std::sync::Mutex<Option<[i32; 3]>> = std::sync::Mutex::new(None);

/// The layouts of the three source images are inferred from the barriers seen while the game
/// records; a change between frames means that inference is unreliable for this game.
fn log_source_layouts(sources: &[store::Source; 3]) {
    let current = sources.map(|source| source.layout.as_raw());
    let mut last = LAST_SOURCE_LAYOUTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if *last == Some(current) {
        return;
    }
    let line = format!(
        "source layouts velocity={:?} depth={:?} hudless={:?}{}\n",
        sources[0].layout, sources[1].layout, sources[2].layout,
        if last.is_some() { " (CHANGED)" } else { "" },
    );
    *last = Some(current);
    drop(last);
    lock().append("layer.log", &line);
}

pub(crate) fn profile() -> config::Profile {
    let mut state = lock();
    let refresh = state.frame % 60 == 0;
    let mut new_header = None;
    let mut new_error = None;
    let file = state.profile.get_or_insert_with(|| {
        let home = std::env::var("HOME").unwrap_or_default();
        let process_name = std::fs::read_to_string("/proc/self/comm").unwrap_or_default();
        let path = config::profile_path(std::env::var("DECKFG_PROFILE").ok(), &home, &process_name);
        let header = format!(
            "layer build={} pid={} process={} profile={}\n",
            env!("DECKFG_BUILD"), std::process::id(), process_name.trim(), path.display(),
        );
        new_header = Some(header);
        config::ProfileFile::new(path)
    });
    if refresh {
        file.refresh();
    }
    new_error = new_error.or_else(|| file.take_error());
    let current = file.current().clone();
    if let Some(header) = new_header {
        state.append("layer.log", &header);
    }
    if let Some(error) = new_error {
        state.append("layer.log", &format!("profile error, generation off: {error}\n"));
    }
    drop(state);
    set_present_active(current.mode == config::Mode::Present, crate::lifetime::flush_presents);
    current
}

/// Copies the three inputs into the store. Returns the semaphore the present must wait on.
pub(crate) unsafe fn copy_inputs(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
    show_overlay: bool,
) -> Option<vk::Semaphore> {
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
    log_source_layouts(&sources);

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
    mark_submitted();
    let overlay_target = overlay_image(&tools, store.as_mut().unwrap(), info, show_overlay);
    let outcome = store.as_mut().unwrap().copy_frame(&tools.device, queue, &sources, waits, overlay_target);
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

/// Refreshes the FPS strip when due and returns the swapchain image it is drawn on.
unsafe fn overlay_image(
    tools: &dump::Tools,
    store: &mut store::Store,
    info: *const vk::PresentInfoKHR<'_>,
    show: bool,
) -> Option<vk::Image> {
    if !show || (*info).swapchain_count != 1 {
        store.hide_overlay();
        return None;
    }
    if crate::overlay::refresh_due() {
        let real = crate::overlay::rate(&crate::overlay::REAL_EMA_MICROS);
        let shown = crate::overlay::rate(&crate::overlay::SHOWN_EMA_MICROS);
        store.set_overlay(&crate::overlay::render(&crate::overlay::lines(real, shown)));
    }
    let images = swapchain_images(tools, *(*info).p_swapchains).ok()?;
    images.get(*(*info).p_image_indices as usize).copied()
}

static VIA_TOP: AtomicBool = AtomicBool::new(false);
pub(crate) static SHOWN_TOTAL: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static PASS_THROUGH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

extern "C" {
    fn dlopen(name: *const std::ffi::c_char, flags: i32) -> *mut std::ffi::c_void;
    fn dlsym(handle: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
}

/// The loader's own `vkQueuePresentKHR`, which enters the layer chain at the top so layers above
/// this one (the gamescope WSI) see the present too.
fn top_present() -> Option<vk::PFN_vkQueuePresentKHR> {
    static TOP: OnceLock<Option<usize>> = OnceLock::new();
    let address = TOP.get_or_init(|| unsafe {
        let library = dlopen(c"libvulkan.so.1".as_ptr(), 1 | 4);
        if library.is_null() {
            return None;
        }
        let symbol = dlsym(library, c"vkQueuePresentKHR".as_ptr());
        (!symbol.is_null()).then_some(symbol as usize)
    });
    address.map(|address| unsafe { std::mem::transmute::<usize, vk::PFN_vkQueuePresentKHR>(address) })
}

pub(crate) struct PresentJob {
    pub(crate) present: vk::PFN_vkQueuePresentKHR,
    pub(crate) queue: u64,
    pub(crate) swapchain: u64,
    pub(crate) image_index: u32,
    pub(crate) wait: u64,
    pub(crate) present_mode: Option<vk::PresentModeKHR>,
}

pub(crate) fn run_present_job(job: PresentJob) {
    let _guard = QUEUE_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    execute_present_job(job);
}

/// Presents without taking `QUEUE_LOCK`: the caller already holds it (the present hook does).
pub(crate) fn execute_present_job(job: PresentJob) {
    let semaphores = [vk::Semaphore::from_raw(job.wait)];
    let swapchains = [vk::SwapchainKHR::from_raw(job.swapchain)];
    let indices = [job.image_index];
    let modes = [job.present_mode.unwrap_or(vk::PresentModeKHR::FIFO)];
    let mut mode_info = vk::SwapchainPresentModeInfoEXT::default().present_modes(&modes);
    let mut info = vk::PresentInfoKHR::default().wait_semaphores(&semaphores).swapchains(&swapchains).image_indices(&indices);
    if job.present_mode.is_some() {
        info = info.push_next(&mut mode_info);
    }
    let result = unsafe {
        match top_present().filter(|_| VIA_TOP.load(Ordering::Relaxed)) {
            Some(top) => {
                PASS_THROUGH.with(|flag| flag.set(true));
                let result = top(vk::Queue::from_raw(job.queue), &info);
                PASS_THROUGH.with(|flag| flag.set(false));
                result
            }
            None => (job.present)(vk::Queue::from_raw(job.queue), &info),
        }
    };
    crate::timing::record_interval(&crate::timing::SHOWN_INTERVAL, &crate::timing::LAST_SHOWN, &crate::overlay::SHOWN_EMA_MICROS);
    LAST_PRESENT.store(result.as_raw(), Ordering::Relaxed);
    SHOWN_TOTAL.fetch_add(1, Ordering::Relaxed);
}

/// Moves `wanted` later when needed so two scheduled presents are at least `gap` apart.
fn spaced(wanted: Instant, gap: Duration) -> Instant {
    static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let at = match *last {
        Some(previous) => wanted.max(previous + gap),
        None => wanted,
    };
    *last = Some(at);
    at
}

pub(crate) fn presenter() -> &'static presenter::Presenter<PresentJob> {
    static PRESENTER: OnceLock<presenter::Presenter<PresentJob>> = OnceLock::new();
    PRESENTER.get_or_init(|| presenter::Presenter::new(run_present_job))
}

/// Queues the presents of this frame: the generated frame now and the real one half an
/// interval later, or just the real one. Returns `None` when the present must go the direct way.
pub(crate) unsafe fn present_scheduled(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
    wait: vk::Semaphore,
    generated: bool,
    profile: &config::Profile,
    guard: &mut Option<std::sync::MutexGuard<'static, ()>>,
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
        let fns = device_fns_by_key(key)?;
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
        let acquire_timeout = if profile.immediate_present { 100_000_000 } else { 0 };
        let deadline = now + Duration::from_micros(profile.acquire_wait_micros as u64);
        result = acquire(tools.device.handle(), swapchain, acquire_timeout, semaphore, vk::Fence::null(), &mut extra_index);
        if matches!(result, vk::Result::NOT_READY | vk::Result::TIMEOUT) {
            // The presenter needs the queue lock to present the frames whose images we are waiting for.
            drop(guard.take());
            while Instant::now() < deadline {
                std::thread::sleep(Duration::from_micros(300));
                result = acquire(tools.device.handle(), swapchain, acquire_timeout, semaphore, vk::Fence::null(), &mut extra_index);
                if !matches!(result, vk::Result::NOT_READY | vk::Result::TIMEOUT) {
                    break;
                }
            }
            *guard = queue_guard();
        }
        if !matches!(result, vk::Result::SUCCESS | vk::Result::SUBOPTIMAL_KHR) {
            let failed = bump_count(&stats().acquire_failed);
            if failed <= 40 {
                let pending = presenter().pending();
                lock().append("layer.log", &format!("acquire failed #{failed} result={result:?} waited_ms={:.1} presenter_pending={pending}\n", now.elapsed().as_secs_f64() * 1000.0));
            }
        } else if now.elapsed() > Duration::from_micros(500) {
            bump(&stats().acquire_waited);
        }
        if matches!(result, vk::Result::SUCCESS | vk::Result::SUBOPTIMAL_KHR) {
            let blitted = swapchain_images(&tools, swapchain).and_then(|images| {
                let target = *images.get(extra_index as usize).ok_or("extra image index out of range")?;
                let flash_real = if profile.debug_flash_real { images.get(image_index as usize).copied() } else { None };
                active.blit_to(&tools.device, queue, target, semaphore, wait, profile.debug_flash, flash_real, profile.generated_marker).map(|pair| (extra_index, pair))
            });
            match blitted {
                Ok(found) => {
                    bump(&stats().paired);
                    if profile.debug_flash {
                        bump(&stats().flashed);
                    }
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

    mark_submitted();
    let presenter = presenter();
    match paired {
        Some((extra_index, [generated_done, real_done])) => {
            let generated_job = PresentJob { image_index: extra_index, wait: generated_done.as_raw(), ..real_job(wait) };
            if profile.immediate_present {
                execute_present_job(generated_job);
                execute_present_job(real_job(real_done));
                return Some(report);
            }
            let hold = Duration::from_millis(30);
            let (generated_at, real_at) = if profile.debug_generated_late {
                (now + hold, now)
            } else if profile.debug_flash || profile.debug_flash_real {
                (now, now + hold)
            } else {
                let real_at = match profile.real_delay_micros {
                    0 => schedule.show_real_at,
                    micros => now + Duration::from_micros(micros as u64),
                };
                (now, real_at)
            };
            let (generated_at, real_at) = if profile.min_present_gap_micros > 0 {
                let gap = Duration::from_micros(profile.min_present_gap_micros as u64);
                let generated_at = spaced(generated_at, gap);
                (generated_at, spaced(real_at.max(generated_at), gap))
            } else {
                (generated_at, real_at)
            };
            presenter.schedule(generated_at, generated_job);
            presenter.schedule(real_at, real_job(real_done));
        }
        None => presenter.schedule(now, real_job(wait)),
    }
    Some(report)
}

/// Generates the frame between the two newest copies. Returns the semaphore the present must
/// wait on instead of `wait`, or `None` when nothing was generated (`wait` is then untouched).
pub(crate) unsafe fn generate_frame(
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

/// Set once the layer has submitted work that consumed the game's present wait semaphores or has
/// queued a present; from then on the game's original present can no longer be issued safely.
static LAYER_SUBMITTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn mark_submitted() {
    LAYER_SUBMITTED.store(true, Ordering::Relaxed);
}

pub(crate) unsafe extern "system" fn queue_present(queue: vk::Queue, info: *const vk::PresentInfoKHR<'_>) -> vk::Result {
    let Some(present) = device_fns(queue.as_raw()).queue_present else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    if guard::disabled() {
        return present(queue, info);
    }
    if PASS_THROUGH.with(|flag| flag.get()) {
        let mut plain = *info;
        plain.p_next = std::ptr::null();
        return present(queue, &plain);
    }
    LAYER_SUBMITTED.store(false, Ordering::Relaxed);
    crate::timing::record_interval(&crate::timing::REAL_INTERVAL, &crate::timing::LAST_REAL, &crate::overlay::REAL_EMA_MICROS);
    let entered = Instant::now();
    let result = guard::guarded(
        || {
            if LAYER_SUBMITTED.load(Ordering::Relaxed) {
                let mut plain = *info;
                plain.p_next = std::ptr::null();
                plain.wait_semaphore_count = 0;
                plain.p_wait_semaphores = std::ptr::null();
                return present(queue, &plain);
            }
            present(queue, info)
        },
        || present_with_layer(present, queue, info),
    );
    crate::timing::HOOK_COST.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(entered.elapsed().as_micros() as u64);
    result
}

unsafe fn present_with_layer(
    present: vk::PFN_vkQueuePresentKHR,
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
) -> vk::Result {
    let profile = profile();
    VIA_TOP.store(profile.present_via_top, Ordering::Relaxed);
    if profile.mode == config::Mode::Present {
        crate::steam_limit::start();
    }
    limit_frame(&profile);
    let last = vk::Result::from_raw(LAST_PRESENT.load(Ordering::Relaxed));
    if matches!(last, vk::Result::ERROR_OUT_OF_DATE_KHR | vk::Result::ERROR_SURFACE_LOST_KHR) {
        return last;
    }
    let mut guard = queue_guard();
    if profile.mode == config::Mode::Present && profile.synthetic {
        if let Some(result) = crate::synthetic::present(queue, info, present, &profile) {
            return result;
        }
    }
    let copy_done = copy_inputs(queue, info, profile.overlay);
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
        if state.frame % 60 == 0 {
            let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.as_millis()).unwrap_or(0);
            let line = format!("counters frame={} shown={} ms={}\n", state.frame, SHOWN_TOTAL.load(Ordering::Relaxed), millis);
            state.append("counters.log", &line);
        }
        let analyse = state.roles.is_none() && !state.copy_disabled && state.frame % 120 == 60;
        state.capture = state.capture_frames.contains(&state.frame) || analyse;
        CAPTURING.store(state.capture, Ordering::Relaxed);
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
                "frame {}: present calls {} paired {} flashed {} direct {} no-generation {} pacer-plain {} acquire-failed {} acquire-waited {} next-type {} last-result {} reasons chain {} extended {} limited {} late {}\n",
                state.frame,
                counters.calls.load(Ordering::Relaxed),
                counters.paired.load(Ordering::Relaxed),
                counters.flashed.load(Ordering::Relaxed),
                counters.direct_not_eligible.load(Ordering::Relaxed),
                counters.no_generation.load(Ordering::Relaxed),
                counters.pacer_plain.load(Ordering::Relaxed),
                counters.acquire_failed.load(Ordering::Relaxed),
                counters.acquire_waited.load(Ordering::Relaxed),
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
            for (name, samples) in [
                ("real interval", &crate::timing::REAL_INTERVAL),
                ("shown interval", &crate::timing::SHOWN_INTERVAL),
                ("present hook cost", &crate::timing::HOOK_COST),
            ] {
                if let Some(line) = crate::timing::report(name, samples) {
                    let line = format!("frame {}: {line}\n", state.frame);
                    state.append("layer.log", &line);
                }
            }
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
            if let Some(result) = present_scheduled(queue, info, wait, generated.is_some(), &profile, &mut guard) {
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

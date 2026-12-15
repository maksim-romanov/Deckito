use ash::vk;
use ash::vk::Handle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::dump::swapchain_images;
use crate::dump::{swapchain_extent, Tools};
use crate::generate;
use crate::registry::dispatch_key;
use crate::state::lock;
use crate::store::Store;
use fg_core::config::Profile;
use fg_core::stats::{bump, stats};
use fg_core::{config, pacing};

/// The generated frames per real frame this swapchain can serve: what the profile asks for,
/// limited by the images the swapchain was created with.
pub(crate) unsafe fn created_factor(info: *const vk::PresentInfoKHR<'_>) -> pacing::Factor {
    // SAFETY: the caller passes the present info it received from the game, valid for this call.
    let swapchain_count = unsafe { (*info).swapchain_count };
    if swapchain_count == 0 {
        return pacing::Factor::SINGLE;
    }
    // SAFETY: the same present info is valid and swapchain_count > 0.
    let swapchains = unsafe { (*info).p_swapchains };
    // SAFETY: swapchain_count > 0, so p_swapchains points to at least one handle.
    let swapchain = unsafe { *swapchains };
    lock()
        .devices
        .swapchain_factors
        .get(&swapchain.as_raw())
        .copied()
        .unwrap_or(pacing::Factor::SINGLE)
}

pub(crate) unsafe fn effective_factor(
    profile: &config::Profile,
    info: *const vk::PresentInfoKHR<'_>,
) -> pacing::Factor {
    let requested = profile.factor();
    // SAFETY: the caller's present info is valid for this call, as created_factor requires.
    let created = unsafe { created_factor(info) };
    if created.generated() < requested.generated() {
        created
    } else {
        requested
    }
}

/// Generates the frame between the two newest copies. Returns the semaphore the present must
/// wait on instead of `wait`, or `None` when nothing was generated (`wait` is then untouched).
/// The first swapchain of a present info and its image index.
///
/// # Safety
/// `info` must be valid and carry at least one swapchain.
unsafe fn first_target(info: *const vk::PresentInfoKHR<'_>) -> (vk::SwapchainKHR, u32) {
    // SAFETY: `info` is valid for this call.
    let swapchains = unsafe { (*info).p_swapchains };
    // SAFETY: swapchain_count > 0, so p_swapchains points to at least one handle.
    let swapchain = unsafe { *swapchains };
    // SAFETY: `info` is valid for this call.
    let image_indices = unsafe { (*info).p_image_indices };
    // SAFETY: p_image_indices holds one index per swapchain, and there is at least one.
    let image_index = unsafe { *image_indices };
    (swapchain, image_index)
}

pub(crate) unsafe fn generate_frame(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
    wait: vk::Semaphore,
    schedule: &pacing::Schedule,
    profile: &config::Profile,
) -> Option<vk::Semaphore> {
    let needed = schedule.generated + usize::from(schedule.replace_real.is_some());
    if needed == 0 {
        return None;
    }
    let key = dispatch_key(queue.as_raw());
    let (tools, family, format, store, generator) = {
        let mut state = lock();
        if state.generation.generate_disabled {
            return None;
        }
        let tools = state.devices.tools.get(&key).cloned()?;
        let family = state.tracking.queue_families.get(&queue.as_raw()).copied()?;
        // SAFETY: the caller's present info is valid for this call and the state lock is held.
        let (format, _) = unsafe { swapchain_extent(&state.devices.swapchains, info) }?;
        let store = state.copying.store.take()?;
        let generator = state.generation.generator.take();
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
        if generator
            .as_ref()
            .is_some_and(|existing| existing.store_id != store.id || existing.slots < needed)
        {
            // SAFETY: the caller holds QUEUE_LOCK, so nothing else submits to this queue.
            let _ = unsafe { tools.device.queue_wait_idle(queue) };
            if let Some(mut stale) = generator.take() {
                // SAFETY: the queue is idle, so the stale generator's resources are not in use.
                unsafe { stale.destroy(&tools.device) };
            }
        }
        if generator.is_none() {
            let started = Instant::now();
            // SAFETY: the caller's present info is valid for this call.
            let created = unsafe { created_factor(info) };
            let slots = (created.generated() + usize::from(profile.fill_even)).max(needed);
            // SAFETY: device, memory and family come from the tools of this queue's device.
            let created_generator = unsafe { create_generator(&tools, family, &store, slots, profile) }?;
            generator = Some(created_generator);
            let line = format!(
                "generator created in {:.1} ms\n",
                started.elapsed().as_secs_f64() * 1000.0
            );
            lock().append("layer.log", &line);
        }
        // SAFETY: the present info is valid and carries at least one swapchain here.
        let (swapchain, image_index) = unsafe { first_target(info) };
        // SAFETY: the swapchain belongs to the device the tools were created for.
        let images = unsafe { swapchain_images(&tools, swapchain) }?;
        let image = *images
            .get(image_index as usize)
            .ok_or("swapchain image index out of range")?;
        static FIRST_LOGGED: AtomicBool = AtomicBool::new(false);
        let mut positions = [0.0f32; fg_gpu::MAX_SLOTS];
        positions[..schedule.generated].copy_from_slice(&schedule.t[..schedule.generated]);
        if let Some(t) = schedule.replace_real {
            positions[schedule.generated] = t;
        }
        let started = Instant::now();
        // SAFETY: the caller holds QUEUE_LOCK; the store, image and wait semaphore are live for this present.
        let generated = unsafe {
            generator.as_mut().expect("created above").generate(
                &tools.device,
                tools.timestamp_period,
                queue,
                &store,
                image,
                format,
                wait,
                &positions[..needed],
                profile,
            )
        };
        if !FIRST_LOGGED.swap(true, Ordering::Relaxed) {
            let line = format!(
                "first generation took {:.1} ms\n",
                started.elapsed().as_secs_f64() * 1000.0
            );
            lock().append("layer.log", &line);
        }
        if matches!(generated, Ok(None)) {
            bump(&stats().generation_skipped);
        }
        generated
    })();
    let mut state = lock();
    state.copying.store = Some(store);
    state.generation.generator = generator;
    match outcome {
        Ok(semaphore) => semaphore,
        Err(error) => {
            state.generation.generate_failures += 1;
            let failures = state.generation.generate_failures;
            state.append("layer.log", &format!("generate failed ({failures}): {error}\n"));
            if failures >= 5 {
                state.generation.generate_disabled = true;
            }
            None
        }
    }
}

fn load_blend_weights(profile: &Profile) -> Option<fg_gpu::BlendWeights> {
    let path = profile.learned_blend.as_ref()?;
    let loaded = std::fs::read(path)
        .map_err(|error| error.to_string())
        .and_then(|bytes| fg_gpu::BlendWeights::parse(&bytes));
    match loaded {
        Ok(weights) => Some(weights),
        Err(error) => {
            lock().append(
                "layer.log",
                &format!("learned blend off: {}: {error}\n", path.display()),
            );
            None
        }
    }
}

/// Creates the generator with the learned blend when the profile names a usable weights file, otherwise without it.
///
/// # Safety
/// `tools`, `family` and `store` must belong to the same live device.
unsafe fn create_generator(
    tools: &Tools,
    family: u32,
    store: &Store,
    slots: usize,
    profile: &Profile,
) -> Result<generate::Generator, String> {
    let weights = load_blend_weights(profile);
    // SAFETY: device, memory and family come from the tools of this queue's device (caller contract).
    let created =
        unsafe { generate::Generator::new(&tools.device, &tools.memory, family, store, slots, weights.as_ref()) };
    match created {
        Err(error) if weights.is_some() => {
            lock().append("layer.log", &format!("learned blend off: {error}\n"));
            // SAFETY: as above.
            unsafe { generate::Generator::new(&tools.device, &tools.memory, family, store, slots, None) }
        }
        other => other,
    }
}

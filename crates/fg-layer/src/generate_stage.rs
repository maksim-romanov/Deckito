use ash::vk;
use ash::vk::Handle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::state::*;
use crate::swapchain::*;
use crate::{config, generate, pacing};

/// The generated frames per real frame this swapchain can serve: what the profile asks for,
/// limited by the images the swapchain was created with.
pub(crate) unsafe fn created_factor(info: *const vk::PresentInfoKHR<'_>) -> pacing::Factor {
    if (*info).swapchain_count == 0 {
        return pacing::Factor::SINGLE;
    }
    lock()
        .swapchain_factors
        .get(&(*(*info).p_swapchains).as_raw())
        .copied()
        .unwrap_or(pacing::Factor::SINGLE)
}

pub(crate) unsafe fn effective_factor(
    profile: &config::Profile,
    info: *const vk::PresentInfoKHR<'_>,
) -> pacing::Factor {
    let requested = profile.factor();
    let created = created_factor(info);
    if created.generated() < requested.generated() {
        created
    } else {
        requested
    }
}

/// Generates the frame between the two newest copies. Returns the semaphore the present must
/// wait on instead of `wait`, or `None` when nothing was generated (`wait` is then untouched).
pub(crate) unsafe fn generate_frame(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
    wait: vk::Semaphore,
    schedule: &pacing::Schedule,
    profile: &config::Profile,
) -> Option<vk::Semaphore> {
    if schedule.generated == 0 {
        return None;
    }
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
        if generator
            .as_ref()
            .is_some_and(|existing| existing.store_id != store.id || existing.slots < schedule.generated)
        {
            let _ = tools.device.queue_wait_idle(queue);
            if let Some(mut stale) = generator.take() {
                stale.destroy(&tools.device);
            }
        }
        if generator.is_none() {
            let started = Instant::now();
            generator = Some(generate::Generator::new(
                &tools.device,
                &tools.memory,
                family,
                &store,
                created_factor(info).generated().max(schedule.generated),
            )?);
            let line = format!(
                "generator created in {:.1} ms\n",
                started.elapsed().as_secs_f64() * 1000.0
            );
            lock().append("layer.log", &line);
        }
        let images = swapchain_images(&tools, *(*info).p_swapchains)?;
        let image = *images
            .get(*(*info).p_image_indices as usize)
            .ok_or("swapchain image index out of range")?;
        static FIRST_LOGGED: AtomicBool = AtomicBool::new(false);
        let started = Instant::now();
        let generated = generator.as_mut().unwrap().generate(
            &tools.device,
            tools.timestamp_period,
            queue,
            &store,
            image,
            format,
            wait,
            &schedule.t[..schedule.generated],
            profile,
        );
        if !FIRST_LOGGED.swap(true, Ordering::Relaxed) {
            let line = format!(
                "first generation took {:.1} ms\n",
                started.elapsed().as_secs_f64() * 1000.0
            );
            lock().append("layer.log", &line);
        }
        generated.map(Some)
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

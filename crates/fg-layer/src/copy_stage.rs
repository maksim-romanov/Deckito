use ash::vk;
use ash::vk::Handle;
use std::time::Instant;

use crate::dump::swapchain_extent;
use crate::dump::swapchain_images;
use crate::registry::dispatch_key;
use crate::state::lock;
use crate::sync::mark_submitted;
use crate::{dump, store};

static LAST_SOURCE_LAYOUTS: std::sync::Mutex<Option<[i32; 3]>> = std::sync::Mutex::new(None);

/// The layouts of the three source images are inferred from the barriers seen while the game
/// records; a change between frames means that inference is unreliable for this game.
pub(crate) fn log_source_layouts(sources: &[store::Source; 3]) {
    let current = sources.map(|source| source.layout.as_raw());
    let mut last = LAST_SOURCE_LAYOUTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *last == Some(current) {
        return;
    }
    let line = format!(
        "source layouts velocity={:?} depth={:?} hudless={:?}{}\n",
        sources[0].layout,
        sources[1].layout,
        sources[2].layout,
        if last.is_some() { " (CHANGED)" } else { "" },
    );
    *last = Some(current);
    drop(last);
    lock().append("layer.log", &line);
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
        if state.copying.copy_disabled {
            return None;
        }
        let tools = state.devices.tools.get(&key).cloned()?;
        let family = state.tracking.queue_families.get(&queue.as_raw()).copied()?;
        let Some(roles) = state.analysis.roles else {
            if let Some(mut stale) = state.copying.store.take() {
                drop(state);
                // SAFETY: the caller holds QUEUE_LOCK, so nothing else submits to this queue.
                let _ = unsafe { tools.device.queue_wait_idle(queue) };
                // SAFETY: the queue is idle, so the stale store's resources are not in use.
                unsafe { stale.destroy(&tools.device) };
            }
            return None;
        };
        // SAFETY: the caller's present info is valid for this call and the state lock is held.
        let (_, extent) = unsafe { swapchain_extent(&state.devices.swapchains, info) }?;
        let format_of = |raw: u64| state.tracking.images.get(&raw).map(|image| image.format);
        let formats = [
            format_of(roles.velocity)?,
            format_of(roles.depth)?,
            format_of(roles.hudless)?,
        ];
        let layout_of = |raw: u64, format: vk::Format| {
            state
                .tracking
                .layouts
                .get(&raw)
                .copied()
                .unwrap_or(if dump::has_depth(format) {
                    vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
                } else {
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
                })
        };
        let sources = [
            store::Source {
                image: vk::Image::from_raw(roles.velocity),
                layout: layout_of(roles.velocity, formats[0]),
            },
            store::Source {
                image: vk::Image::from_raw(roles.depth),
                layout: layout_of(roles.depth, formats[1]),
            },
            store::Source {
                image: vk::Image::from_raw(roles.hudless),
                layout: layout_of(roles.hudless, formats[2]),
            },
        ];
        let store = state.copying.store.take();
        (tools, family, formats, extent, sources, store)
    };
    log_source_layouts(&sources);

    if store
        .as_ref()
        .is_some_and(|existing| !existing.matches(&formats, extent))
    {
        // SAFETY: the caller holds QUEUE_LOCK, so nothing else submits to this queue.
        let _ = unsafe { tools.device.queue_wait_idle(queue) };
        if let Some(mut stale) = store.take() {
            // SAFETY: the queue is idle, so the stale store's resources are not in use.
            unsafe { stale.destroy(&tools.device) };
        }
    }
    if store.is_none() {
        let started = Instant::now();
        // SAFETY: device, memory and family come from the tools of this queue's device.
        let created = unsafe { store::Store::new(&tools.device, &tools.memory, family, formats, extent) };
        match created {
            Ok(created) => {
                store = Some(created);
                let line = format!("store created in {:.1} ms\n", started.elapsed().as_secs_f64() * 1000.0);
                lock().append("layer.log", &line);
            }
            Err(error) => {
                let mut state = lock();
                state.copying.copy_disabled = true;
                state.append("layer.log", &format!("store creation failed: {error}\n"));
                return None;
            }
        }
    }

    // SAFETY: the caller's present info is valid for this call.
    let wait_count = unsafe { (*info).wait_semaphore_count };
    // SAFETY: same present info.
    let wait_pointer = unsafe { (*info).p_wait_semaphores };
    let waits: &[vk::Semaphore] = if wait_count == 0 || wait_pointer.is_null() {
        &[]
    } else {
        // SAFETY: the present info holds wait_count semaphores at the non-null wait_pointer for this call.
        unsafe { std::slice::from_raw_parts(wait_pointer, wait_count as usize) }
    };
    let started = std::time::Instant::now();
    mark_submitted();
    let granted = if crate::record_session::RECORDER_ACTIVE.load(std::sync::atomic::Ordering::Relaxed) {
        // SAFETY: the caller's present info is valid for this call.
        let swapchain_image = unsafe { current_swapchain_image(&tools, info) };
        crate::record_session::request(
            &mut lock().recording(),
            store.as_ref().expect("the store was created or kept above").id,
            swapchain_image,
        )
    } else {
        None
    };
    // SAFETY: the caller's present info is valid for this call.
    let overlay_target = unsafe {
        overlay_image(
            &tools,
            store.as_mut().expect("the store was created or kept above"),
            info,
            show_overlay && granted.is_none(),
        )
    };
    // SAFETY: the caller holds QUEUE_LOCK; sources are live game images and waits are the present's own semaphores.
    let outcome = unsafe {
        store.as_mut().expect("the store was created or kept above").copy_frame(
            &tools.device,
            queue,
            &sources,
            waits,
            overlay_target,
            granted.as_ref().map(|granted| &granted.target),
        )
    };
    let elapsed = started.elapsed().as_nanos();
    let recorded_slot = store
        .as_ref()
        .and_then(|store| store.last_written.map(|slot| (slot, store.slot_generation(slot))));
    let mut state = lock();
    state.copying.store = store;
    if let Some(granted) = &granted {
        match (&outcome, recorded_slot) {
            (Ok(_), Some((slot, generation))) => {
                crate::record_session::submitted(
                    &mut state.recording(),
                    granted,
                    slot,
                    generation,
                    (elapsed / 1000) as u64,
                );
            }
            _ => crate::record_session::failed(&mut state.recording(), granted),
        }
    }
    match outcome {
        Ok(semaphore) => {
            state.copying.copy_nanos += elapsed;
            state.copying.copy_count += 1;
            Some(semaphore)
        }
        Err(error) => {
            state.copying.copy_failures += 1;
            let failures = state.copying.copy_failures;
            state.append("layer.log", &format!("copy failed ({failures}): {error}\n"));
            if failures >= 5 {
                state.copying.copy_disabled = true;
            }
            None
        }
    }
}

/// Refreshes the FPS strip when due and returns the swapchain image it is drawn on.
pub(crate) unsafe fn overlay_image(
    tools: &dump::Tools,
    store: &mut store::Store,
    info: *const vk::PresentInfoKHR<'_>,
    show: bool,
) -> Option<vk::Image> {
    // SAFETY: the caller's present info is valid for this call.
    let swapchain_count = unsafe { (*info).swapchain_count };
    if !show || swapchain_count != 1 {
        store.hide_overlay();
        return None;
    }
    if fg_core::overlay::refresh_due() {
        let now = fg_core::overlay::now_micros();
        let real = fg_core::overlay::REAL_FRAMES.rates(now);
        let shown = fg_core::overlay::SHOWN_FRAMES.rates(now);
        let bitmap = fg_core::overlay::render(&fg_core::overlay::lines(real, shown));
        // SAFETY: the caller holds QUEUE_LOCK, so the overlay buffer is not in use by the GPU while it is rewritten.
        unsafe { store.set_overlay(&bitmap) };
    }
    // SAFETY: the caller's present info is valid for this call.
    unsafe { current_swapchain_image(tools, info) }
}

pub(crate) unsafe fn current_swapchain_image(
    tools: &dump::Tools,
    info: *const vk::PresentInfoKHR<'_>,
) -> Option<vk::Image> {
    // SAFETY: the caller's present info is valid for this call.
    let swapchain_count = unsafe { (*info).swapchain_count };
    if swapchain_count != 1 {
        return None;
    }
    // SAFETY: the present info is valid and swapchain_count == 1.
    let swapchains = unsafe { (*info).p_swapchains };
    // SAFETY: p_swapchains points to one handle.
    let swapchain = unsafe { *swapchains };
    // SAFETY: the swapchain belongs to the device the tools were created for.
    let images = unsafe { swapchain_images(tools, swapchain) }.ok()?;
    // SAFETY: the present info is valid and p_image_indices holds one index per swapchain.
    let image_indices = unsafe { (*info).p_image_indices };
    // SAFETY: p_image_indices points to one index.
    let image_index = unsafe { *image_indices };
    images.get(image_index as usize).copied()
}

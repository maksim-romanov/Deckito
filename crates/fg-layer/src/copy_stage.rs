use ash::vk;
use ash::vk::Handle;
use std::time::Instant;

use crate::present::mark_submitted;
use crate::state::*;
use crate::swapchain::*;
use crate::{dump, store};

static LAST_SOURCE_LAYOUTS: std::sync::Mutex<Option<[i32; 3]>> = std::sync::Mutex::new(None);

/// The layouts of the three source images are inferred from the barriers seen while the game
/// records; a change between frames means that inference is unreliable for this game.
pub(crate) fn log_source_layouts(sources: &[store::Source; 3]) {
    let current = sources.map(|source| source.layout.as_raw());
    let mut last = LAST_SOURCE_LAYOUTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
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
        let formats = [
            format_of(roles.velocity)?,
            format_of(roles.depth)?,
            format_of(roles.hudless)?,
        ];
        let layout_of = |raw: u64, format: vk::Format| {
            state.layouts.get(&raw).copied().unwrap_or(if dump::has_depth(format) {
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
        let store = state.store.take();
        (tools, family, formats, extent, sources, store)
    };
    log_source_layouts(&sources);

    if store
        .as_ref()
        .is_some_and(|existing| !existing.matches(&formats, extent))
    {
        let _ = tools.device.queue_wait_idle(queue);
        if let Some(mut stale) = store.take() {
            stale.destroy(&tools.device);
        }
    }
    if store.is_none() {
        let started = Instant::now();
        match store::Store::new(&tools.device, &tools.memory, family, formats, extent) {
            Ok(created) => {
                store = Some(created);
                let line = format!("store created in {:.1} ms\n", started.elapsed().as_secs_f64() * 1000.0);
                lock().append("layer.log", &line);
            }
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
    let outcome = store
        .as_mut()
        .unwrap()
        .copy_frame(&tools.device, queue, &sources, waits, overlay_target);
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
pub(crate) unsafe fn overlay_image(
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

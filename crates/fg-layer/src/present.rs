use ash::vk;
use ash::vk::Handle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::copy_stage::copy_inputs;
use crate::frame_report::finish_frame;
use crate::generate_stage::{effective_factor, generate_frame};
use crate::guard;
use crate::limiter::limit_frame;
use crate::registry::*;
use crate::schedule::{present_scheduled, presenter};
use crate::state::*;
use crate::stats::{bump, stats};
use crate::sync::*;
use crate::{config, pacing};

pub(crate) fn profile() -> config::Profile {
    let mut state = lock();
    let refresh = state.frame.is_multiple_of(60);
    let mut new_header = None;
    let mut new_error = None;
    let file = state.profile.get_or_insert_with(|| {
        let home = std::env::var("HOME").unwrap_or_default();
        let process_name = std::fs::read_to_string("/proc/self/comm").unwrap_or_default();
        let path = config::profile_path(std::env::var("DECKFG_PROFILE").ok(), &home, &process_name);
        let header = format!(
            "layer build={} pid={} process={} profile={}\n",
            env!("DECKFG_BUILD"),
            std::process::id(),
            process_name.trim(),
            path.display(),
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

/// Set once the layer has submitted work that consumed the game's present wait semaphores or has
/// queued a present; from then on the game's original present can no longer be issued safely.
static LAYER_SUBMITTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn mark_submitted() {
    LAYER_SUBMITTED.store(true, Ordering::Relaxed);
}

/// Generated frames of the previous present: after a factor change the queue still holds jobs of
/// the old shape, so the backlog limit follows the smaller of the two.
static PREVIOUS_GENERATED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

static PASSTHROUGH: AtomicBool = AtomicBool::new(false);

const MAX_FRAMES_IN_FLIGHT: u64 = 2;

const BACKLOG_PATIENCE: Duration = Duration::from_millis(100);

pub(crate) unsafe extern "system" fn queue_present(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
) -> vk::Result {
    let Some(present) = device_fns(queue.as_raw()).queue_present else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    if guard::disabled() {
        let _serialised = queue_guard();
        return present(queue, info);
    }
    LAYER_SUBMITTED.store(false, Ordering::Relaxed);
    crate::timing::record_interval(
        &crate::timing::REAL_INTERVAL,
        &crate::timing::LAST_REAL,
        &crate::overlay::REAL_EMA_MICROS,
    );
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
    let hook_time = entered.elapsed();
    crate::timing::HOOK_COST
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(hook_time.as_micros() as u64);
    if hook_time > Duration::from_millis(100) {
        let mut state = lock();
        let line = format!(
            "slow present hook: {:.0} ms at frame {}\n",
            hook_time.as_secs_f64() * 1000.0,
            state.frame
        );
        state.append("layer.log", &line);
    }
    result
}

pub(crate) unsafe fn present_with_layer(
    present: vk::PFN_vkQueuePresentKHR,
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
) -> vk::Result {
    let entered = Instant::now();
    let mut profile = profile();
    let mut resolved = crate::auto_mode::Resolved::default();
    if profile.mode == config::Mode::Present {
        crate::steam_limit::start();
        let extended =
            (*info).swapchain_count > 0 && lock().extended_swapchains.contains(&(*(*info).p_swapchains).as_raw());
        if extended {
            let most_generated = crate::generate_stage::created_factor(info).generated();
            resolved = crate::auto_mode::resolve(&mut profile, entered, most_generated);
            if let Some(line) = &resolved.log {
                lock().append("layer.log", line);
            }
            profile.generated_frames = profile.generated_frames.min(most_generated);
            if resolved.fill {
                let slot_micros = 1_000_000 / profile.real_fps_limit.max(1);
                profile.min_present_gap_micros = profile.min_present_gap_micros.min(slot_micros * 9 / 10);
            }
        } else {
            profile.auto = false;
        }
    }
    let limiter_started = Instant::now();
    limit_frame(&profile);
    crate::timing::push(&crate::timing::LIMITER_WAIT, limiter_started);
    crate::auto_mode::note_waited(limiter_started.elapsed());
    let last = vk::Result::from_raw(LAST_PRESENT.load(Ordering::Relaxed));
    if matches!(
        last,
        vk::Result::ERROR_OUT_OF_DATE_KHR | vk::Result::ERROR_SURFACE_LOST_KHR
    ) {
        return last;
    }
    if resolved.passthrough {
        if !PASSTHROUGH.swap(true, Ordering::Relaxed) {
            presenter().flush(Duration::from_millis(100));
        }
        let _serialised = queue_guard();
        let identify_roles = lock().roles.is_none();
        finish_frame(queue, info, identify_roles);
        return present(queue, info);
    }
    PASSTHROUGH.store(false, Ordering::Relaxed);
    if profile.mode == config::Mode::Present && !crate::schedule::can_schedule(queue, info) {
        let _serialised = queue_guard();
        finish_frame(queue, info, false);
        return present(queue, info);
    }
    let backlog_started = Instant::now();
    let generated_now = profile.factor().generated();
    let generated_before = PREVIOUS_GENERATED.swap(generated_now, Ordering::Relaxed);
    let backlog_limit = 2 * (generated_now.min(generated_before) + 1);
    let deadline = Instant::now() + BACKLOG_PATIENCE;
    let mut backlog_cleared = presenter().wait_until_at_most(backlog_limit, BACKLOG_PATIENCE);
    while backlog_cleared && crate::schedule::frames_in_flight() > MAX_FRAMES_IN_FLIGHT {
        if Instant::now() >= deadline {
            backlog_cleared = false;
        } else {
            std::thread::sleep(Duration::from_micros(300));
        }
    }
    crate::timing::push(&crate::timing::BACKLOG_WAIT, backlog_started);
    if !backlog_cleared && profile.mode == config::Mode::Present {
        bump(&stats().backlog_waits);
        presenter().flush(Duration::from_millis(50));
        let _serialised = queue_guard();
        finish_frame(queue, info, false);
        return present(queue, info);
    }
    let mut guard = queue_guard();
    let copy_started = Instant::now();
    let copy_done = copy_inputs(queue, info, profile.overlay);
    crate::timing::push(&crate::timing::COPY_COST, copy_started);
    let factor = effective_factor(&profile, info);
    let planning = profile.mode == config::Mode::Present && copy_done.is_some();
    let planned_at = Instant::now();
    let mut schedule = if planning {
        let arrival = if resolved.fill { entered } else { Instant::now() };
        crate::schedule::plan_frame(&profile, resolved.fill, factor, arrival)
    } else {
        pacing::Schedule::plain(Instant::now())
    };
    if resolved.warm_up {
        schedule.generated = 0;
    }
    if planning && schedule.generated == 0 {
        bump(&stats().pacer_plain);
    }
    let generate_started = Instant::now();
    let generated = match copy_done {
        Some(copied) if profile.mode != config::Mode::Off => generate_frame(queue, info, copied, &schedule, &profile),
        _ => None,
    };
    crate::timing::push(&crate::timing::GENERATE_COST, generate_started);
    if planning && !resolved.fill {
        schedule.shift(Instant::now().saturating_duration_since(planned_at));
    }
    let copy_done = generated.or(copy_done);

    finish_frame(queue, info, profile.mode == config::Mode::Present);
    if profile.mode == config::Mode::Present {
        if let Some(wait) = copy_done {
            if let Some(result) =
                present_scheduled(queue, info, wait, generated.is_some(), schedule, &profile, &mut guard)
            {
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

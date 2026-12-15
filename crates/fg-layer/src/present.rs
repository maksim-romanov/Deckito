use ash::vk;
use ash::vk::Handle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::copy_stage::copy_inputs;
use crate::frame_report::finish_frame;
use crate::generate_stage::{effective_factor, generate_frame};
use crate::registry::device_fns;
use crate::schedule::{present_scheduled, presenter};
use crate::state::lock;
use crate::sync::{queue_guard, LAST_PRESENT, LAYER_SUBMITTED};
use fg_core::guard;
use fg_core::stats::{bump, stats};
use fg_core::{config, pacing};

/// Generated frames of the previous present: after a factor change the queue still holds jobs of
/// the old shape, so the backlog limit follows the smaller of the two.
static PREVIOUS_GENERATED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

static PASSTHROUGH: AtomicBool = AtomicBool::new(false);
static FILL_CAP_NOTED: AtomicBool = AtomicBool::new(false);

fn note_fill_capped(created: usize) {
    if !FILL_CAP_NOTED.swap(true, Ordering::Relaxed) {
        lock().append(
            "layer.log",
            &format!("fill_cap: the swapchain was created for {created} generated frames, restart the game to get 3\n"),
        );
    }
}

const MAX_FRAMES_IN_FLIGHT: u64 = 2;

const BACKLOG_PATIENCE: Duration = Duration::from_millis(100);

fn limit_frame(profile: &config::Profile) {
    let delay = {
        let mut state = lock();
        let now = Instant::now();
        fg_core::limiter::next_delay(
            &mut state.cadence.limiter,
            profile,
            || fg_core::steam_limit::current_real_cap(profile.factor()),
            now,
        )
    };
    if let Some(delay) = delay {
        fg_core::limiter::wait(delay);
    }
}

pub(crate) unsafe extern "system" fn queue_present(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
) -> vk::Result {
    let Some(present) = device_fns(queue.as_raw()).queue_present else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    if guard::disabled() {
        let _serialised = queue_guard();
        // SAFETY: the next layer's vkQueuePresentKHR with the game's queue and present info, valid for this hook call.
        return unsafe { present(queue, info) };
    }
    LAYER_SUBMITTED.store(false, Ordering::Relaxed);
    fg_core::timing::record_interval(&fg_core::timing::REAL_INTERVAL, &fg_core::overlay::REAL_FRAMES);
    let entered = Instant::now();
    let result = guard::guarded(
        || {
            if LAYER_SUBMITTED.load(Ordering::Relaxed) {
                // SAFETY: the game's present info is valid for this hook call.
                let mut plain = unsafe { *info };
                plain.p_next = std::ptr::null();
                plain.wait_semaphore_count = 0;
                plain.p_wait_semaphores = std::ptr::null();
                // SAFETY: plain is a local copy that outlives the call; the queue is the game's.
                return unsafe { present(queue, &raw const plain) };
            }
            // SAFETY: the next layer's vkQueuePresentKHR with the game's queue and present info, valid for this hook call.
            unsafe { present(queue, info) }
        },
        || {
            // SAFETY: present was resolved for this queue and the info is valid for this hook call.
            unsafe { present_with_layer(present, queue, info) }
        },
    );
    let hook_time = entered.elapsed();
    if fg_core::timing::enabled() {
        fg_core::timing::account(|| fg_core::timing::HOOK_COST.push(hook_time.as_micros() as u64));
    }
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
    let mut profile = crate::profile::profile(crate::lifetime::flush_presents);
    fg_core::timing::set_enabled(profile.telemetry);
    if profile.telemetry {
        crate::frame_clock_thread::start_once();
    }
    crate::logger::set_level(profile.logging);
    crate::record_session::set_enabled(profile.recorder);
    let mut resolved = fg_core::auto_mode::Resolved::default();
    if profile.mode == config::Mode::Present {
        fg_core::steam_limit::start(|line| lock().append("layer.log", line));
        // SAFETY: the game's present info is valid for this hook call.
        let swapchain_count = unsafe { (*info).swapchain_count };
        let extended = swapchain_count > 0 && {
            // SAFETY: swapchain_count > 0, so p_swapchains points to at least one handle.
            let swapchains = unsafe { (*info).p_swapchains };
            // SAFETY: p_swapchains points to at least one handle.
            let swapchain = unsafe { *swapchains };
            lock().devices.extended_swapchains.contains(&swapchain.as_raw())
        };
        if extended {
            // SAFETY: the game's present info is valid for this hook call.
            let most_generated = unsafe { crate::generate_stage::created_factor(info) }.generated();
            resolved = fg_core::auto_mode::resolve(&mut profile, entered, most_generated);
            if let Some(line) = &resolved.log {
                lock().append("layer.log", line);
            }
            profile.generated_frames = profile.generated_frames.min(most_generated);
            if let Some(slot) = resolved.fill_slot {
                let slot_micros = slot.as_micros() as u32;
                profile.min_present_gap_micros = profile.min_present_gap_micros.min(slot_micros * 9 / 10);
                if (profile.fill_cap > 0 || profile.fill_even) && most_generated < pacing::MAX_GENERATED {
                    note_fill_capped(most_generated);
                }
            }
        } else {
            profile.auto = false;
        }
    }
    let limiter_started = Instant::now();
    limit_frame(&profile);
    fg_core::timing::push(&fg_core::timing::LIMITER_WAIT, limiter_started);
    fg_core::trace::note_limiter(limiter_started.elapsed());
    fg_core::auto_mode::note_waited(limiter_started.elapsed());
    let released = Instant::now();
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
        let identify_roles = lock().analysis.roles.is_none();
        let recorded = if crate::record_session::RECORDER_ACTIVE.load(Ordering::Relaxed) {
            // SAFETY: QUEUE_LOCK is held through _serialised; the info is valid for this hook call.
            unsafe { copy_inputs(queue, info, false) }
        } else {
            None
        };
        // SAFETY: QUEUE_LOCK is held through _serialised; the info is valid for this hook call.
        unsafe { finish_frame(queue, info, identify_roles) };
        return match recorded {
            Some(semaphore) => {
                let waits = [semaphore];
                // SAFETY: the game's present info is valid for this hook call.
                let mut modified = unsafe { *info };
                modified.wait_semaphore_count = 1;
                modified.p_wait_semaphores = waits.as_ptr();
                // SAFETY: modified and waits are locals that outlive the call; the queue is the game's.
                unsafe { present(queue, &raw const modified) }
            }
            // SAFETY: the next layer's vkQueuePresentKHR with the game's queue and present info, valid for this hook call.
            None => unsafe { present(queue, info) },
        };
    }
    PASSTHROUGH.store(false, Ordering::Relaxed);
    // SAFETY: the game's present info is valid for this hook call.
    let schedulable = unsafe { crate::schedule::can_schedule(queue, info) };
    if profile.mode == config::Mode::Present && !schedulable {
        let _serialised = queue_guard();
        // SAFETY: QUEUE_LOCK is held through _serialised; the info is valid for this hook call.
        unsafe { finish_frame(queue, info, false) };
        // SAFETY: the next layer's vkQueuePresentKHR with the game's queue and present info, valid for this hook call.
        return unsafe { present(queue, info) };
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
    fg_core::timing::push(&fg_core::timing::BACKLOG_WAIT, backlog_started);
    if !backlog_cleared && profile.mode == config::Mode::Present {
        bump(&stats().backlog_waits);
        presenter().flush(Duration::from_millis(50));
        let _serialised = queue_guard();
        // SAFETY: QUEUE_LOCK is held through _serialised; the info is valid for this hook call.
        unsafe { finish_frame(queue, info, false) };
        // SAFETY: the next layer's vkQueuePresentKHR with the game's queue and present info, valid for this hook call.
        return unsafe { present(queue, info) };
    }
    let _guard = queue_guard();
    let _hold = fg_core::timing::hold_timer(&fg_core::timing::QUEUE_HOLD_HOOK);
    let copy_started = Instant::now();
    // SAFETY: QUEUE_LOCK is held through _guard; the info is valid for this hook call.
    let copy_done = unsafe { copy_inputs(queue, info, profile.overlay) };
    fg_core::timing::push(&fg_core::timing::COPY_COST, copy_started);
    // SAFETY: the game's present info is valid for this hook call.
    let factor = unsafe { effective_factor(&profile, info) };
    let planning = profile.mode == config::Mode::Present && copy_done.is_some();
    let planned_at = Instant::now();
    let mut schedule = if planning {
        let arrival = match resolved.fill_slot {
            Some(_) if profile.fill_cap > 0 => released,
            Some(_) => entered,
            None => Instant::now(),
        };
        crate::schedule::plan_frame(&profile, resolved.fill_slot, factor, arrival)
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
        Some(copied) if profile.mode != config::Mode::Off => {
            // SAFETY: QUEUE_LOCK is held through _guard; copied is the semaphore signalled by this frame's copy.
            unsafe { generate_frame(queue, info, copied, &schedule, &profile) }
        }
        _ => None,
    };
    fg_core::timing::push(&fg_core::timing::GENERATE_COST, generate_started);
    fg_core::trace::note_generate(generate_started.elapsed());
    if planning && resolved.fill_slot.is_none() {
        schedule.shift(Instant::now().saturating_duration_since(planned_at));
    }
    let copy_done = generated.or(copy_done);

    // SAFETY: QUEUE_LOCK is held through _guard; the info is valid for this hook call.
    unsafe { finish_frame(queue, info, profile.mode == config::Mode::Present) };
    if profile.mode == config::Mode::Present {
        if let Some(wait) = copy_done {
            // SAFETY: QUEUE_LOCK is held through _guard; wait is the semaphore of this frame's copy or generation.
            let scheduled = unsafe { present_scheduled(queue, info, wait, generated.is_some(), schedule, &profile) };
            if let Some(result) = scheduled {
                return result;
            }
        }
    }
    match copy_done {
        Some(semaphore) => {
            let waits = [semaphore];
            // SAFETY: the game's present info is valid for this hook call.
            let mut modified = unsafe { *info };
            modified.wait_semaphore_count = 1;
            modified.p_wait_semaphores = waits.as_ptr();
            // SAFETY: modified and waits are locals that outlive the call; the queue is the game's.
            unsafe { present(queue, &raw const modified) }
        }
        // SAFETY: the next layer's vkQueuePresentKHR with the game's queue and present info, valid for this hook call.
        None => unsafe { present(queue, info) },
    }
}
